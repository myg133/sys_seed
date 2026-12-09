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

// ---------------------------------------------------------------------------
// 写接口（创建 / 更新 / 删除）
// ---------------------------------------------------------------------------

/// 创建 / 更新 IdP 的请求体。
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdpBody {
    /// IdP 标识（创建必填；`^[a-z][a-z0-9-]*$`）。
    #[serde(default)]
    pub id: Option<String>,
    /// 协议：阶段 1 只支持 `oidc` / `ldap`。
    pub protocol: String,
    /// 展示名。
    pub name: String,
    /// 是否启用（默认 true）。
    #[serde(default)]
    pub enabled: Option<bool>,
    /// 协议配置。
    #[serde(default)]
    pub config: serde_json::Value,
    /// 邮箱域名路由。
    #[serde(default)]
    pub domains: Vec<String>,
    /// 排序（默认 0）。
    #[serde(default)]
    pub priority: Option<i32>,
}

/// 校验一个 IdP 请求体（协议字段按协议分别校验）。
pub fn validate_body(body: &IdpBody, require_id: bool) -> Result<(), &'static str> {
    if body.name.trim().is_empty() {
        return Err("the idp name is required");
    }
    if !matches!(
        body.protocol.as_str(),
        "oidc" | "oauth2" | "ldap" | "saml"
    ) {
        return Err("only oidc, oauth2, ldap and saml are supported in this release");
    }
    if require_id {
        let Some(id) = body.id.as_deref().map(str::trim).filter(|v| !v.is_empty()) else {
            return Err("the idp id is required");
        };
        if !is_slug(id) {
            return Err("the idp id must be a lowercase slug (a-z, 0-9, hyphen)");
        }
    }
    match body.protocol.as_str() {
        "oidc" => {
            let issuer = string_field(&body.config, "issuer")?;
            if !is_http_url(issuer) {
                return Err("sso.oidc.issuer must be an absolute http(s) url");
            }
            if string_field(&body.config, "clientId")?.trim().is_empty() {
                return Err("sso.oidc.clientId is required");
            }
            let redirect = string_field(&body.config, "redirectUri")?;
            if !is_http_url(redirect) {
                return Err("sso.oidc.redirectUri must be an absolute http(s) url");
            }
        }
        "oauth2" => {
            // 纯 OAuth2 没有 discovery 文档 → 三个端点都必须显式配齐。
            for key in ["authorizationEndpoint", "tokenEndpoint", "userinfoEndpoint"] {
                let value = string_field(&body.config, key)?;
                if !is_http_url(value) {
                    return Err("the oauth2 endpoints must be absolute http(s) urls");
                }
            }
            if string_field(&body.config, "clientId")?.trim().is_empty() {
                return Err("the oauth2 clientId is required");
            }
            if !is_http_url(string_field(&body.config, "redirectUri")?) {
                return Err("the oauth2 redirectUri must be an absolute http(s) url");
            }
        }
        "saml" => {
            // SAML：管理员粘贴 IdP metadata；SP 的 entityId 与 ACS 由平台侧给出。
            if string_field(&body.config, "metadataXml")?.trim().is_empty() {
                return Err("the saml metadataXml is required");
            }
            let sp = string_field(&body.config, "spEntityId")?;
            if !is_http_url(sp) {
                return Err("the saml spEntityId must be an absolute http(s) url");
            }
            if !is_http_url(string_field(&body.config, "acsUrl")?) {
                return Err("the saml acsUrl must be an absolute http(s) url");
            }
        }
        "ldap" => {
            let url = string_field(&body.config, "url")?;
            if !(url.starts_with("ldap://") || url.starts_with("ldaps://")) {
                return Err("sso.ldap.url must start with ldap:// or ldaps://");
            }
            if string_field(&body.config, "baseDn")?.trim().is_empty() {
                return Err("sso.ldap.baseDn is required");
            }
            let filter = string_field(&body.config, "userSearchFilter")?;
            if !filter.contains("{username}") {
                return Err("sso.ldap.userSearchFilter must contain {username}");
            }
        }
        _ => {}
    }
    for domain in &body.domains {
        if domain.trim().is_empty() || !domain.contains('.') {
            return Err("each idp domain must look like a domain name");
        }
    }
    Ok(())
}

fn string_field<'a>(config: &'a serde_json::Value, key: &str) -> Result<&'a str, &'static str> {
    match config.get(key).and_then(|value| value.as_str()) {
        Some(value) => Ok(value),
        None => Err("the idp config is missing a required field"),
    }
}

fn is_slug(value: &str) -> bool {
    let mut chars = value.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn is_http_url(value: &str) -> bool {
    value.starts_with("http://") || value.starts_with("https://")
}

/// 创建 IdP；id 冲突 → `false`（调用方映射成 409）。
pub async fn insert_idp(
    db: &TenantDb,
    ctx: &RequestContext,
    body: &IdpBody,
) -> Result<bool, DbError> {
    let id = body.id.as_deref().unwrap_or_default().trim().to_string();
    let affected = db
        .execute(
            ctx,
            &TenantQuery::new(
                "INSERT INTO platform_tenant_idp \
                   (tenant_id, id, protocol, name, enabled, config, domains, priority) \
                 VALUES ({tenant}, ?, ?, ?, ?, ?::jsonb, ?, ?) \
                 ON CONFLICT (tenant_id, id) DO NOTHING",
            )
            .bind(id)
            .bind(body.protocol.clone())
            .bind(body.name.trim().to_string())
            .bind(body.enabled.unwrap_or(true))
            .bind(serde_json::to_string(&body.config).unwrap_or_else(|_| "{}".to_string()))
            .bind(body.domains.clone())
            .bind(body.priority.unwrap_or(0)),
        )
        .await?;
    Ok(affected > 0)
}

/// 更新 IdP；不存在 → `false`。
pub async fn update_idp(
    db: &TenantDb,
    ctx: &RequestContext,
    id: &str,
    body: &IdpBody,
) -> Result<bool, DbError> {
    let affected = db
        .execute(
            ctx,
            &TenantQuery::new(
                "UPDATE platform_tenant_idp \
                 SET protocol = ?, name = ?, enabled = ?, config = ?::jsonb, \
                     domains = ?, priority = ?, updated_at = now() \
                 WHERE {tenant} IS NOT NULL AND id = ?",
            )
            .bind(body.protocol.clone())
            .bind(body.name.trim().to_string())
            .bind(body.enabled.unwrap_or(true))
            .bind(serde_json::to_string(&body.config).unwrap_or_else(|_| "{}".to_string()))
            .bind(body.domains.clone())
            .bind(body.priority.unwrap_or(0))
            .bind(id.to_string()),
        )
        .await?;
    Ok(affected > 0)
}

/// 删除 IdP；不存在 → `false`。
pub async fn delete_idp(db: &TenantDb, ctx: &RequestContext, id: &str) -> Result<bool, DbError> {
    let affected = db
        .execute(
            ctx,
            &TenantQuery::new(
                "DELETE FROM platform_tenant_idp WHERE {tenant} IS NOT NULL AND id = ?",
            )
            .bind(id.to_string()),
        )
        .await?;
    Ok(affected > 0)
}

/// 读一个 IdP（更新后回读用）。
pub async fn get_idp(
    db: &TenantDb,
    ctx: &RequestContext,
    id: &str,
) -> Result<Option<IdpView>, DbError> {
    let row = db
        .fetch_optional::<IdpRow>(
            ctx,
            &TenantQuery::new(
                "SELECT id, protocol, name, enabled, config::text AS config_text, \
                        domains, priority \
                 FROM platform_tenant_idp \
                 WHERE {tenant} IS NOT NULL AND id = ?",
            )
            .bind(id.to_string()),
        )
        .await?;
    Ok(row.as_ref().map(IdpView::of))
}
