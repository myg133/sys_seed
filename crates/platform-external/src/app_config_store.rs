//! 应用配置的 Postgres 持久化（契约 §9.1「平台是唯一持久化」）。
//!
//! 一张表 [`APP_CONFIG_TABLE`] 装三层：
//!
//! | scope | tenant_id | user_id | 含义 |
//! |---|---|---|---|
//! | `platform` | `''` | `''` | 全局，对所有租户生效 |
//! | `tenant` | `<租户>` | `''` | 租户覆盖 |
//! | `user` | `<租户>` | `<用户>` | 用户覆盖 |
//!
//! 合并顺序（default → platform → tenant → user）仍在
//! [`crate::app_config::AppConfigService`] 里，本模块只负责搬运。
//!
//! # RLS 与 `{tenant}`
//!
//! 表有 RLS：租户行按 `app.tenant_id` 隔离，平台行对所有租户可见。所以：
//!
//! - 读平台行：语句里用 `{tenant} IS NOT NULL`（恒真）满足 [`TenantQuery`] 的占位符要求，
//!   真正的可见性由策略的 `scope = 'platform'` 分支放行；
//! - 读租户/用户行：`tenant_id = {tenant}`，策略与条件双保险；
//! - 写平台行的 `tenant_id` 固定 `''`，不能写成 `{tenant}`（CHECK 约束会拒绝）。

use platform_core::context::RequestContext;
use platform_db::{DbError, TenantDb, TenantQuery};
use serde_json::Value;

use crate::config::ConfigScope;

/// 应用配置表。
pub const APP_CONFIG_TABLE: &str = "platform_app_config";
/// 配置变更的 PG 通知频道（多实例清缓存，TD-096）。
pub const CONFIG_CHANGED_CHANNEL: &str = "app_config_changed";

/// 存储错误（DB 或 JSON 编解码）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfigStoreError {
    /// 英文说明。
    pub message: String,
}

impl std::fmt::Display for AppConfigStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AppConfigStoreError {}

impl From<DbError> for AppConfigStoreError {
    fn from(error: DbError) -> Self {
        Self {
            message: error.to_string(),
        }
    }
}

impl From<serde_json::Error> for AppConfigStoreError {
    fn from(error: serde_json::Error) -> Self {
        Self {
            message: format!("config value is not valid JSON: {error}"),
        }
    }
}

/// 从库里读出的一行覆盖。
#[derive(Debug, Clone, PartialEq)]
pub struct StoredConfigRow {
    /// 租户（`platform` 行为空串）。
    pub tenant_id: String,
    /// 用户（`platform` / `tenant` 行为空串）。
    pub user_id: String,
    /// 应用。
    pub app_id: String,
    /// 配置键（完整键，形如 `app.<id>.<name>`）。
    pub key: String,
    /// 值。
    pub value: Value,
}

/// 外部应用配置的 Postgres 存储。
///
/// 与 `pg_store::PgAppConfigStore`（平台自身配置的三张表）区分开：
/// 这里的表是 `platform_app_config`，带 `app_id` 维度。
#[derive(Clone)]
pub struct PgExternalConfigStore {
    db: TenantDb,
}

impl PgExternalConfigStore {
    /// 用已有的数据库入口构造。
    pub fn new(db: TenantDb) -> Self {
        Self { db }
    }

    /// 租户清单（广播刷新时按租户重新加载用）。
    pub async fn list_tenants(&self) -> Result<Vec<String>, AppConfigStoreError> {
        let ctx = RequestContext::new().with_tenant("platform");
        let query = TenantQuery::new(
            "SELECT tenant_id FROM platform_tenant WHERE {tenant} IS NOT NULL ORDER BY tenant_id",
        );
        let rows: Vec<(String,)> = self.db.fetch_all(&ctx, &query).await?;
        Ok(rows.into_iter().map(|(tenant,)| tenant).collect())
    }

    /// 读平台层（所有租户可见）。
    pub async fn load_platform(
        &self,
        ctx: &RequestContext,
        app_id: &str,
    ) -> Result<Vec<StoredConfigRow>, AppConfigStoreError> {
        let query = TenantQuery::new(format!(
            "SELECT tenant_id, user_id, app_id, key, value::text FROM {} \
             WHERE {{tenant}} IS NOT NULL AND scope = 'platform' AND app_id = ? \
             ORDER BY key",
            self.db.table(APP_CONFIG_TABLE)
        ))
        .bind(app_id.to_string());
        self.decode(self.db.fetch_all(ctx, &query).await?)
    }

    /// 读某租户的 tenant 层与 user 层。
    pub async fn load_tenant(
        &self,
        ctx: &RequestContext,
        app_id: &str,
    ) -> Result<Vec<StoredConfigRow>, AppConfigStoreError> {
        let query = TenantQuery::new(format!(
            "SELECT tenant_id, user_id, app_id, key, value::text FROM {} \
             WHERE tenant_id = {{tenant}} AND scope IN ('tenant', 'user') AND app_id = ? \
             ORDER BY key",
            self.db.table(APP_CONFIG_TABLE)
        ))
        .bind(app_id.to_string());
        self.decode(self.db.fetch_all(ctx, &query).await?)
    }

    /// 广播「配置已变更」（跨实例清缓存，TD-096）。
    ///
    /// 失败只告警：写入已经成功，不能因为广播失败把请求判成失败。
    pub async fn notify_change(&self, app_id: &str) {
        let ctx = RequestContext::new().with_tenant("platform");
        let query = TenantQuery::new(format!(
            "SELECT pg_notify(?, ?) WHERE {{tenant}} IS NOT NULL"
        ))
        .bind(crate::app_config_store::CONFIG_CHANGED_CHANNEL.to_string())
        .bind(app_id.to_string());
        if let Err(error) = self.db.execute(&ctx, &query).await {
            tracing::warn!(%error, app = app_id, "配置变更广播失败");
        }
    }

    /// 写入一批键（同一事务）。
    ///
    /// `null` 值 = 删除该覆盖（契约「清空覆盖」语义）。
    pub async fn upsert(
        &self,
        ctx: &RequestContext,
        scope: ConfigScope,
        app_id: &str,
        user_id: Option<&str>,
        entries: &[(String, Value)],
    ) -> Result<(), AppConfigStoreError> {
        if entries.is_empty() {
            return Ok(());
        }
        let table = self.db.table(APP_CONFIG_TABLE);
        let mut tx = self.db.begin(ctx).await?;
        for (key, value) in entries {
            if value.is_null() {
                tx.execute(&self.delete_query(&table, scope, app_id, user_id, key))
                    .await?;
            } else {
                let json = serde_json::to_string(value)?;
                tx.execute(&self.upsert_query(&table, scope, app_id, user_id, key, json))
                    .await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }

    fn decode(
        &self,
        rows: Vec<(String, String, String, String, String)>,
    ) -> Result<Vec<StoredConfigRow>, AppConfigStoreError> {
        rows.into_iter()
            .map(|(tenant_id, user_id, app_id, key, raw)| {
                Ok(StoredConfigRow {
                    tenant_id,
                    user_id,
                    app_id,
                    key,
                    value: serde_json::from_str(&raw)?,
                })
            })
            .collect()
    }

    fn upsert_query(
        &self,
        table: &str,
        scope: ConfigScope,
        app_id: &str,
        user_id: Option<&str>,
        key: &str,
        json: String,
    ) -> TenantQuery {
        match scope {
            ConfigScope::Platform => TenantQuery::new(format!(
                "INSERT INTO {table} (scope, tenant_id, user_id, app_id, key, value, updated_at) \
                 SELECT 'platform', '', '', ?, ?, ?::jsonb, now() WHERE {{tenant}} IS NOT NULL \
                 ON CONFLICT (scope, tenant_id, user_id, app_id, key) DO UPDATE \
                 SET value = EXCLUDED.value, updated_at = now()"
            ))
            .bind(app_id.to_string())
            .bind(key.to_string())
            .bind(json),
            ConfigScope::Tenant => TenantQuery::new(format!(
                "INSERT INTO {table} (scope, tenant_id, user_id, app_id, key, value, updated_at) \
                 VALUES ('tenant', {{tenant}}, '', ?, ?, ?::jsonb, now()) \
                 ON CONFLICT (scope, tenant_id, user_id, app_id, key) DO UPDATE \
                 SET value = EXCLUDED.value, updated_at = now()"
            ))
            .bind(app_id.to_string())
            .bind(key.to_string())
            .bind(json),
            ConfigScope::User => TenantQuery::new(format!(
                "INSERT INTO {table} (scope, tenant_id, user_id, app_id, key, value, updated_at) \
                 VALUES ('user', {{tenant}}, ?, ?, ?, ?::jsonb, now()) \
                 ON CONFLICT (scope, tenant_id, user_id, app_id, key) DO UPDATE \
                 SET value = EXCLUDED.value, updated_at = now()"
            ))
            .bind(user_id.unwrap_or_default().to_string())
            .bind(app_id.to_string())
            .bind(key.to_string())
            .bind(json),
        }
    }

    fn delete_query(
        &self,
        table: &str,
        scope: ConfigScope,
        app_id: &str,
        user_id: Option<&str>,
        key: &str,
    ) -> TenantQuery {
        match scope {
            ConfigScope::Platform => TenantQuery::new(format!(
                "DELETE FROM {table} \
                 WHERE {{tenant}} IS NOT NULL AND scope = 'platform' \
                   AND tenant_id = '' AND user_id = '' AND app_id = ? AND key = ?"
            ))
            .bind(app_id.to_string())
            .bind(key.to_string()),
            ConfigScope::Tenant => TenantQuery::new(format!(
                "DELETE FROM {table} \
                 WHERE tenant_id = {{tenant}} AND scope = 'tenant' AND user_id = '' \
                   AND app_id = ? AND key = ?"
            ))
            .bind(app_id.to_string())
            .bind(key.to_string()),
            ConfigScope::User => TenantQuery::new(format!(
                "DELETE FROM {table} \
                 WHERE tenant_id = {{tenant}} AND scope = 'user' AND user_id = ? \
                   AND app_id = ? AND key = ?"
            ))
            .bind(user_id.unwrap_or_default().to_string())
            .bind(app_id.to_string())
            .bind(key.to_string()),
        }
    }
}
