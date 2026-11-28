//! 应用配置的 Postgres 读写（装配层用）。
//!
//! 复用已有三张表：
//! - `platform_config`：平台层（key 形如 `app.<id>.<...>`）
//! - `platform_tenant_config`：租户层
//! - `platform_user_config`：用户层（迁移 `20261129000100`）
//!
//! 这里只做「按层读 / 按用户写」，四层合并与缓存仍在
//! [`crate::app_config::AppConfigService`]（内存实现）或装配层的缓存里。
//! 本模块**不跑集成测试**时需要 Postgres；迁移与 SQL 已在代码里固定。

use std::collections::BTreeMap;

use platform_core::context::RequestContext;
use platform_db::{DbError, TenantDb, TenantQuery};
use serde_json::Value;

/// 存储错误（DB 或 JSON 编解码）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PgStoreError {
    /// 英文说明。
    pub message: String,
}

impl std::fmt::Display for PgStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for PgStoreError {}

impl From<DbError> for PgStoreError {
    fn from(error: DbError) -> Self {
        Self {
            message: error.to_string(),
        }
    }
}

impl From<serde_json::Error> for PgStoreError {
    fn from(error: serde_json::Error) -> Self {
        Self {
            message: format!("config value is not valid JSON: {error}"),
        }
    }
}

fn decode(rows: Vec<(String, String)>) -> Result<BTreeMap<String, Value>, PgStoreError> {
    let mut map = BTreeMap::new();
    for (key, raw) in rows {
        map.insert(key, serde_json::from_str(&raw)?);
    }
    Ok(map)
}

fn encode(value: &Value) -> Result<String, PgStoreError> {
    Ok(serde_json::to_string(value)?)
}

/// 用户级配置表。
pub const USER_TABLE: &str = "platform_user_config";
/// 租户级配置表。
pub const TENANT_TABLE: &str = "platform_tenant_config";
/// 平台级配置表。
pub const PLATFORM_TABLE: &str = "platform_config";
/// 平台级读取的伪租户。
pub const PLATFORM_SCOPE_TENANT: &str = "platform";

/// Postgres 配置存储。
#[derive(Clone)]
pub struct PgAppConfigStore {
    db: TenantDb,
}

impl PgAppConfigStore {
    /// 用租户作用域入口构造。
    pub fn new(db: TenantDb) -> Self {
        Self { db }
    }

    /// 读平台层（全局）。
    pub async fn read_platform(
        &self,
        app_id: &str,
    ) -> Result<BTreeMap<String, Value>, PgStoreError> {
        let ctx = RequestContext::new().with_tenant(PLATFORM_SCOPE_TENANT);
        let query = TenantQuery::new(format!(
            "SELECT key, value::text FROM {} WHERE {{tenant}} IS NOT NULL AND key LIKE ?",
            self.db.table(PLATFORM_TABLE)
        ))
        .bind(format!("app.{app_id}.%"));
        let rows: Vec<(String, String)> = self.db.fetch_all(&ctx, &query).await?;
        decode(rows)
    }

    /// 读租户层。
    pub async fn read_tenant(
        &self,
        ctx: &RequestContext,
        app_id: &str,
    ) -> Result<BTreeMap<String, Value>, PgStoreError> {
        let query = TenantQuery::new(format!(
            "SELECT key, value::text FROM {} WHERE {{tenant}} IS NOT NULL AND key LIKE ?",
            self.db.table(TENANT_TABLE)
        ))
        .bind(format!("app.{app_id}.%"));
        let rows: Vec<(String, String)> = self.db.fetch_all(ctx, &query).await?;
        decode(rows)
    }

    /// 读用户层。
    pub async fn read_user(
        &self,
        ctx: &RequestContext,
        app_id: &str,
        user_id: &str,
    ) -> Result<BTreeMap<String, Value>, PgStoreError> {
        let query = TenantQuery::new(format!(
            "SELECT key, value::text FROM {} \
             WHERE {{tenant}} IS NOT NULL AND app_id = ? AND user_id = ?",
            self.db.table(USER_TABLE)
        ))
        .bind(app_id.to_string())
        .bind(user_id.to_string());
        let rows: Vec<(String, String)> = self.db.fetch_all(ctx, &query).await?;
        decode(rows)
    }

    /// 写用户层（同一事务；`null` 由调用方转成 DELETE，这里只写非空值）。
    pub async fn write_user(
        &self,
        ctx: &RequestContext,
        app_id: &str,
        user_id: &str,
        entries: &[(String, Value)],
    ) -> Result<(), PgStoreError> {
        let mut tx = self.db.begin(ctx).await?;
        for (key, value) in entries {
            let json = encode(value)?;
            let query = TenantQuery::new(format!(
                "INSERT INTO {} (tenant_id, user_id, app_id, key, value, updated_at) \
                 VALUES ({{tenant}}, ?, ?, ?, ?::jsonb, now()) \
                 ON CONFLICT (tenant_id, user_id, key) DO UPDATE \
                 SET value = EXCLUDED.value, app_id = EXCLUDED.app_id, updated_at = now()",
                self.db.table(USER_TABLE)
            ))
            .bind(user_id.to_string())
            .bind(app_id.to_string())
            .bind(key.clone())
            .bind(json);
            tx.execute(&query).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// 删除用户层的一个覆盖（`null` 语义）。
    pub async fn delete_user_key(
        &self,
        ctx: &RequestContext,
        user_id: &str,
        key: &str,
    ) -> Result<(), PgStoreError> {
        let query = TenantQuery::new(format!(
            "DELETE FROM {} WHERE {{tenant}} IS NOT NULL AND user_id = ? AND key = ?",
            self.db.table(USER_TABLE)
        ))
        .bind(user_id.to_string())
        .bind(key.to_string());
        self.db.execute(ctx, &query).await?;
        Ok(())
    }
}
