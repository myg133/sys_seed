//! 租户级 IdP（ADR-0002 D3，阶段 1 的只读切片）。
//!
//! 表 `platform_tenant_idp` 是租户作用域（RLS）；读取走 `TenantDb`。
//! `config` 是 JSONB，sqlx 未开 `json` feature → 用 `config::text` 取回再解析。

use platform_core::RequestContext;
use platform_db::{DbError, TenantDb, TenantQuery};
use serde::Serialize;

/// 一行 IdP（数据库形状）。
#[derive(Debug, Clone)]
pub struct IdpRow {
    /// IdP 标识（租户内唯一）。
    pub id: String,
    /// `oidc` / `oauth2` / `saml` / `ldap`。
    pub protocol: String,
    /// 展示名。
    pub name: String,
    /// 是否启用。
    pub enabled: bool,
    /// 协议配置（JSON 文本；解析后进视图）。
    pub config_text: String,
    /// 邮箱域名路由。
    pub domains: Vec<String>,
    /// 排序（小的优先）。
    pub priority: i32,
}

platform_db::tenant_row!(IdpRow {
    id: "id",
    protocol: "protocol",
    name: "name",
    enabled: "enabled",
    config_text: "config_text",
    domains: "domains",
    priority: "priority",
});

/// IdP 视图（camelCase）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdpView {
    /// IdP 标识。
    pub id: String,
    /// 协议。
    pub protocol: String,
    /// 展示名。
    pub name: String,
    /// 是否启用。
    pub enabled: bool,
    /// 协议配置。
    pub config: serde_json::Value,
    /// 邮箱域名路由。
    pub domains: Vec<String>,
    /// 排序。
    pub priority: i32,
}

impl IdpView {
    fn of(row: &IdpRow) -> Self {
        Self {
            id: row.id.clone(),
            protocol: row.protocol.clone(),
            name: row.name.clone(),
            enabled: row.enabled,
            config: serde_json::from_str(&row.config_text).unwrap_or(serde_json::Value::Null),
            domains: row.domains.clone(),
            priority: row.priority,
        }
    }
}

/// 列出本租户的 IdP（按 `priority`、`id` 升序）。
pub async fn list_idps(db: &TenantDb, ctx: &RequestContext) -> Result<Vec<IdpView>, DbError> {
    // ⚠️ `TenantQuery` 强制一个 `{tenant}` 占位符；本表的租户隔离由 RLS 保证，
    // 这里用恒真条件占位（写法的原因见 `platform-db` 的 `TenantQuery` 文档）。
    let rows = db
        .fetch_all::<IdpRow>(
            ctx,
            &TenantQuery::new(
                "SELECT id, protocol, name, enabled, config::text AS config_text, \
                        domains, priority \
                 FROM platform_tenant_idp \
                 WHERE {tenant} IS NOT NULL \
                 ORDER BY priority, id",
            ),
        )
        .await?;
    Ok(rows.iter().map(IdpView::of).collect())
}
