//! 租户管理（REQ-023）：平台运维建 / 停用租户。
//!
//! # 谁能调
//!
//! **`platform-ops` 租户的 super admin**（内置 `platform-admin` 角色 → 注册表全集，
//! 含 `platform:tenant:read` / `platform:tenant:write`）。
//! 其它租户一律 **404** —— 不暴露「这里有没有租户管理」。
//!
//! # 为什么保留租户用 `platform-ops` 而不是 `platform`
//!
//! `platform` 已被 D72 保留为**配置作用域**的伪租户值（配置服务在对外入口
//! 直接 `403 ReservedTenant`），真实租户取它会撞车。
//!
//! # 创建租户 = 一个事务
//!
//! 平台表行（`platform_tenant`）+ 内置角色 + 管理员账号 + 角色绑定 + 权限 epoch
//! 在**同一个事务**里完成，失败整体回滚 —— 不会留下「有角色没账号」的半成品。
//!
//! 写入用 [`TenantDb`] 并以**新租户**为上下文：RLS 的 `WITH CHECK` 要求
//! `tenant_id = app.tenant_id`，切到新租户后写入合法（不需要超级用户）。

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::Router;
use platform_core::problem::{CODE_INVALID_REQUEST, CODE_NOT_FOUND, ProblemDetails, problem_response};
use platform_core::RequestContext;
use platform_db::{PlatformDb, PlatformQuery, TenantDb, TenantQuery};
use platform_iam::config::Argon2Settings;
use platform_iam::password::hash_password;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// 平台运维租户（保留 ID）。
pub const PLATFORM_OPS_TENANT: &str = "platform-ops";

/// 不允许被创建的保留租户 ID。
///
/// - `platform`：D72 的配置作用域伪租户；
/// - `platform-ops`：平台运维自己。
pub const RESERVED_TENANTS: &[&str] = &["platform", PLATFORM_OPS_TENANT];

/// 租户状态。
pub mod tenant_status {
    /// 正常。
    pub const ACTIVE: &str = "active";
    /// 停用（不删数据）。
    pub const SUSPENDED: &str = "suspended";
}

platform_db::tenant_row!(TenantRow {
    tenant_id: "tenant_id",
    name: "name",
    status: "status",
    created_at: "created_at",
    created_by: "created_by",
});

/// 租户行。
#[derive(Debug, Clone)]
pub struct TenantRow {
    /// 租户 ID。
    pub tenant_id: String,
    /// 展示名。
    pub name: String,
    /// `active` / `suspended`。
    pub status: String,
    /// 创建时间。
    pub created_at: OffsetDateTime,
    /// 创建者（用户 ID 或 `migration`）。
    pub created_by: Option<String>,
}

/// 租户视图（camelCase，契约 C13）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TenantView {
    /// 租户 ID。
    pub tenant_id: String,
    /// 展示名。
    pub name: String,
    /// 状态。
    pub status: String,
    /// 创建时间（RFC 3339）。
    pub created_at: String,
    /// 创建者。
    pub created_by: Option<String>,
}

impl TenantView {
    /// 行 → 视图。
    pub fn of(row: &TenantRow) -> Self {
        Self {
            tenant_id: row.tenant_id.clone(),
            name: row.name.clone(),
            status: row.status.clone(),
            created_at: row
                .created_at
                .format(&Rfc3339)
                .unwrap_or_else(|_| String::new()),
            created_by: row.created_by.clone(),
        }
    }
}

/// 创建租户的请求体。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTenantBody {
    /// 租户 ID（`^[a-z][a-z0-9-]*$`，3–63 字符）。
    pub tenant_id: String,
    /// 展示名。
    pub name: String,
    /// 租户管理员的登录名（email）。
    pub admin_email: String,
    /// 初始密码（首次登录后应改密）。
    pub admin_password: String,
}

/// 改状态的请求体。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTenantBody {
    /// 目标状态（`active` / `suspended`）。
    pub status: String,
}

/// 租户管理的服务。
#[derive(Debug, Clone)]
pub struct TenantAdminService {
    /// 平台表查询（无租户上下文）。
    platform: PlatformDb,
    /// 建租户事务（以**新租户**为上下文）。
    tenant: TenantDb,
}

impl TenantAdminService {
    /// 构造。
    pub fn new(platform: PlatformDb, tenant: TenantDb) -> Self {
        Self { platform, tenant }
    }

    /// 该用户是否持有 `platform-ops` 全局角色（ADR-0002 D2）。
    ///
    /// ⚠️ 查询失败 → `false`（fail closed）：平台表临时读不到时宁可不放行。
    pub async fn is_operator(&self, user_id: &str) -> bool {
        self.platform
            .fetch_optional::<(String,)>(
                &PlatformQuery::new(
                    "SELECT role_code FROM platform_user_global_role \
                     WHERE user_id = ? AND role_code = 'platform-ops'",
                )
                .bind(user_id.to_string()),
            )
            .await
            .map(|row| row.is_some())
            .unwrap_or(false)
    }

    /// 列出全部租户（按创建时间倒序）。
    pub async fn list(&self) -> Result<Vec<TenantRow>, platform_db::DbError> {
        self.platform
            .fetch_all(&PlatformQuery::new(
                "SELECT tenant_id, name, status, created_at, created_by \
                 FROM platform_tenant ORDER BY created_at DESC, tenant_id",
            ))
            .await
    }

    /// 读一个租户。
    pub async fn get(&self, tenant_id: &str) -> Result<Option<TenantRow>, platform_db::DbError> {
        self.platform
            .fetch_optional(
                &PlatformQuery::new(
                    "SELECT tenant_id, name, status, created_at, created_by \
                     FROM platform_tenant WHERE tenant_id = ?",
                )
                .bind(tenant_id.to_string()),
            )
            .await
    }

    /// 创建租户（**单事务**）。
    pub async fn create(
        &self,
        body: &CreateTenantBody,
    ) -> Result<TenantRow, TenancyError> {
        let tenant_id = body.tenant_id.trim().to_string();
        validate_tenant_id(&tenant_id)?;
        if body.name.trim().is_empty() {
            return Err(TenancyError::Invalid("the tenant name is required"));
        }
        let email = body.admin_email.trim();
        if !email.contains('@') {
            return Err(TenancyError::Invalid("the admin email is invalid"));
        }
        if body.admin_password.chars().count() < 12 {
            return Err(TenancyError::Invalid(
                "the admin password must be at least 12 characters",
            ));
        }
        let password_hash = hash_password(&body.admin_password, &Argon2Settings::default())
            .map_err(|_| TenancyError::Invalid("the admin password is rejected by the policy"))?;
        let user_id = format!("admin-{tenant_id}");

        // 以**新租户**为上下文写：RLS 的 WITH CHECK 要求 tenant_id = app.tenant_id。
        let ctx = RequestContext::new().with_tenant(tenant_id.clone());
        let mut tx = self
            .tenant
            .begin(&ctx)
            .await
            .map_err(|err| {
            tracing::warn!(error = %err, "租户操作失败");
            TenancyError::Internal
        })?;

        let inserted = tx
            .execute(
                &TenantQuery::new(
                    "INSERT INTO platform_tenant (tenant_id, name, status, created_by) \
                     VALUES ({tenant}, ?, 'active', ?) ON CONFLICT (tenant_id) DO NOTHING",
                )
                .bind(body.name.trim().to_string())
                .bind(user_id.clone()),
            )
            .await
            .map_err(|err| {
            tracing::warn!(error = %err, "租户操作失败");
            TenancyError::Internal
        })?;
        if inserted == 0 {
            return Err(TenancyError::Exists);
        }

        // 内置角色（与其它租户同款；platform-admin 的权限是注册表全集）。
        tx.execute(
            &TenantQuery::new(
                "INSERT INTO platform_role (tenant_id, id, code, name, data_scope, builtin) \
                 SELECT {tenant}, v.id, v.code, v.name, v.scope, true FROM (VALUES \
                   ('builtin-platform-admin', 'platform-admin', '平台管理员', 'ALL'), \
                   ('builtin-platform-user', 'platform-user', '平台用户', 'SELF') \
                 ) AS v(id, code, name, scope) \
                 ON CONFLICT (tenant_id, id) DO NOTHING",
            ),
        )
        .await
        .map_err(|err| {
            tracing::warn!(error = %err, "租户操作失败");
            TenancyError::Internal
        })?;

        // 管理员账号（email 同时作登录名）。
        tx.execute(
            &TenantQuery::new(
                "INSERT INTO platform_iam_user \
                   (id, tenant_id, username, email, password_hash, status, display_name, must_change_password) \
                 VALUES (?, {tenant}, ?, ?, ?, 'active', ?, true)",
            )
            .bind(user_id.clone())
            .bind(email.to_string())
            .bind(email.to_string())
            .bind(password_hash)
            .bind("租户管理员".to_string()),
        )
        .await
        .map_err(|err| {
            tracing::warn!(error = %err, "租户操作失败");
            TenancyError::Internal
        })?;

        tx.execute(
            &TenantQuery::new(
                "INSERT INTO platform_user_role (tenant_id, user_id, role_id) \
                 VALUES ({tenant}, ?, 'builtin-platform-admin') ON CONFLICT DO NOTHING",
            )
            .bind(user_id.clone()),
        )
        .await
        .map_err(|err| {
            tracing::warn!(error = %err, "租户操作失败");
            TenancyError::Internal
        })?;

        // 权限缓存立刻失效（否则新租户首次请求拿到空缓存 → fail closed）。
        tx.execute(
            &TenantQuery::new(
                "INSERT INTO platform_permission_epoch (tenant_id, epoch) VALUES ({tenant}, 1) \
                 ON CONFLICT (tenant_id) DO UPDATE \
                 SET epoch = platform_permission_epoch.epoch + 1, updated_at = now()",
            ),
        )
        .await
        .map_err(|err| {
            tracing::warn!(error = %err, "租户操作失败");
            TenancyError::Internal
        })?;

        tx.commit().await.map_err(|err| {
            tracing::warn!(error = %err, "租户操作失败");
            TenancyError::Internal
        })?;

        Ok(TenantRow {
            tenant_id,
            name: body.name.trim().to_string(),
            status: tenant_status::ACTIVE.to_string(),
            created_at: OffsetDateTime::now_utc(),
            created_by: Some(user_id),
        })
    }

    /// 改状态（`active` / `suspended`）。
    pub async fn set_status(
        &self,
        tenant_id: &str,
        status: &str,
    ) -> Result<TenantRow, TenancyError> {
        if status != tenant_status::ACTIVE && status != tenant_status::SUSPENDED {
            return Err(TenancyError::Invalid("the tenant status is invalid"));
        }
        if RESERVED_TENANTS.contains(&tenant_id) && status == tenant_status::SUSPENDED {
            return Err(TenancyError::Invalid(
                "the platform tenant cannot be suspended",
            ));
        }
        let updated = self
            .platform
            .execute(
                &PlatformQuery::new(
                    "UPDATE platform_tenant SET status = ?, updated_at = now() \
                     WHERE tenant_id = ?",
                )
                .bind(status.to_string())
                .bind(tenant_id.to_string()),
            )
            .await
            .map_err(|err| {
            tracing::warn!(error = %err, "租户操作失败");
            TenancyError::Internal
        })?;
        if updated == 0 {
            return Err(TenancyError::NotFound);
        }
        self.get(tenant_id)
            .await
            .map_err(|err| {
            tracing::warn!(error = %err, "租户操作失败");
            TenancyError::Internal
        })?
            .ok_or(TenancyError::NotFound)
    }
}

/// 租户 ID 规则：`^[a-z][a-z0-9-]*$`，3–63 字符，且不是保留 ID。
pub fn validate_tenant_id(tenant_id: &str) -> Result<(), TenancyError> {
    let len = tenant_id.len();
    if !(3..=63).contains(&len) {
        return Err(TenancyError::Invalid(
            "the tenant id must be 3-63 characters",
        ));
    }
    let mut chars = tenant_id.chars();
    let Some(first) = chars.next() else {
        return Err(TenancyError::Invalid("the tenant id is required"));
    };
    if !first.is_ascii_lowercase() {
        return Err(TenancyError::Invalid(
            "the tenant id must start with a lowercase letter",
        ));
    }
    if !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        return Err(TenancyError::Invalid(
            "the tenant id may only contain lowercase letters, digits and hyphens",
        ));
    }
    if RESERVED_TENANTS.contains(&tenant_id) {
        return Err(TenancyError::Reserved);
    }
    Ok(())
}

/// 租户管理错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TenancyError {
    /// 输入不合法（400）。
    Invalid(&'static str),
    /// 租户 ID 是保留值（400）。
    Reserved,
    /// 租户已存在（409）。
    Exists,
    /// 租户不存在（404）。
    NotFound,
    /// 内部错误（500）。
    Internal,
}

impl TenancyError {
    /// HTTP 状态码。
    pub fn status(&self) -> StatusCode {
        match self {
            Self::Invalid(_) | Self::Reserved => StatusCode::BAD_REQUEST,
            Self::Exists => StatusCode::CONFLICT,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// Problem Details 的错误码（**沿用平台已登记的码**，不新增死码）。
    pub fn code(&self) -> &'static str {
        match self {
            Self::Invalid(_) | Self::Reserved => CODE_INVALID_REQUEST,
            Self::Exists => CODE_INVALID_REQUEST,
            Self::NotFound => CODE_NOT_FOUND,
            Self::Internal => platform_core::problem::CODE_INTERNAL_ERROR,
        }
    }

    /// 面向开发者的英文原因。
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Invalid(reason) => reason,
            Self::Reserved => "the tenant id is reserved",
            Self::Exists => "the tenant already exists",
            Self::NotFound => "the tenant was not found",
            Self::Internal => "the tenant operation failed",
        }
    }
}

impl IntoResponse for TenancyError {
    fn into_response(self) -> Response {
        let ctx = RequestContext::new();
        problem_response(&ProblemDetails::from_context(
            self.code(),
            platform_core::titles::title_of_code(self.code()),
            self.status().as_u16(),
            self.reason(),
            &ctx,
            "/api/platform/tenants",
            None,
        ))
    }
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

use axum::extract::{Extension, OriginalUri};
use axum::http::{HeaderMap, header};
use axum::middleware::Next;
use crate::audit::TokenVerifier;
use platform_core::extension::permission::{PermissionChecker, PermissionRefresher};

/// 平台端点状态。
pub struct TenancyState {
    /// 租户管理服务。
    pub service: Arc<TenantAdminService>,
    /// 令牌校验。
    pub tokens: Arc<dyn TokenVerifier>,
    /// 权限判定。
    pub checker: Arc<dyn PermissionChecker>,
    /// 判定缓存刷新（TD-047：少了它首次请求必然 403）。
    pub refresher: Arc<dyn PermissionRefresher>,
}

/// `/api/platform` 路由（由装配层 nest）。
///
/// 鉴权：令牌有效 + **租户必须是 `platform-ops`** + 权限点
/// （`GET` → `platform:tenant:read`，写方法 → `platform:tenant:write`）。
pub fn router(state: Arc<TenancyState>) -> Router {
    Router::new()
        .route("/api/platform/tenants", get(list_tenants).post(create_tenant))
        .route("/api/platform/tenants/{id}", get(get_tenant).patch(update_tenant))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            authenticate,
        ))
        .with_state(state)
}

/// 认证 + 平台租户校验 + 权限点校验。
async fn authenticate(
    State(state): State<Arc<TenancyState>>,
    mut request: axum::extract::Request,
    next: Next,
) -> Response {
    let instance = request
        .extensions()
        .get::<OriginalUri>()
        .map(|uri| uri.0.path().to_string())
        .unwrap_or_else(|| request.uri().path().to_string());
    let mut ctx = request
        .extensions()
        .get::<RequestContext>()
        .cloned()
        .unwrap_or_else(RequestContext::new);

    let Some(token) = bearer_token(request.headers()) else {
        return unauthenticated(&ctx, &instance);
    };
    let Ok(user) = state.tokens.verify(&token) else {
        return unauthenticated(&ctx, &instance);
    };

    // ⚠️ 先判**全局角色**（ADR-0002 D2）：平台运维由角色授予，与租户无关。
    // 没有角色一律 404（不暴露端点存在性）。
    if !state.service.is_operator(&user.user_id).await {
        return not_found(&ctx, &instance);
    }
    ctx = ctx.with_tenant(user.tenant_id.clone());
    ctx = ctx.with_user(user.user_id.clone());
    request.extensions_mut().insert(ctx.clone());

    if let Err(reason) = state.refresher.ensure_fresh(&ctx).await {
        tracing::error!(%reason, "刷新权限判定缓存失败");
        return internal(&ctx, &instance);
    }

    let permission = if request.method() == axum::http::Method::GET {
        "platform:tenant:read"
    } else {
        "platform:tenant:write"
    };
    if !state.checker.has(&ctx, permission) {
        return problem_response(&ProblemDetails::from_context(
            platform_core::problem::CODE_INSUFFICIENT_PERMISSION,
            platform_core::titles::title_of_code(platform_core::problem::CODE_INSUFFICIENT_PERMISSION),
            403,
            "the current role does not grant a platform tenant permission",
            &ctx,
            instance.as_str(),
            None,
        ));
    }

    next.run(request).await
}

fn bearer_token(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let trimmed = raw.trim();
    let token = trimmed
        .strip_prefix("Bearer ")
        .or_else(|| trimmed.strip_prefix("bearer "))?;
    let token = token.trim();
    if token.is_empty() { None } else { Some(token.to_string()) }
}

fn unauthenticated(ctx: &RequestContext, instance: &str) -> Response {
    problem_response(&ProblemDetails::unauthenticated(ctx, instance))
}

fn not_found(ctx: &RequestContext, instance: &str) -> Response {
    problem_response(&ProblemDetails::from_context(
        CODE_NOT_FOUND,
        platform_core::titles::title_of_code(CODE_NOT_FOUND),
        404,
        "the requested resource was not found",
        ctx,
        instance,
        None,
    ))
}

fn internal(ctx: &RequestContext, instance: &str) -> Response {
    problem_response(&ProblemDetails::from_context(
        platform_core::problem::CODE_INTERNAL_ERROR,
        platform_core::titles::title_of_code(platform_core::problem::CODE_INTERNAL_ERROR),
        500,
        "the platform tenant operation failed",
        ctx,
        instance,
        None,
    ))
}

async fn list_tenants(
    State(state): State<Arc<TenancyState>>,
    Extension(ctx): Extension<RequestContext>,
) -> Response {
    if platform_guard(&state, &ctx).await.is_err() {
        return not_found(&ctx, "/api/platform/tenants");
    }
    match state.service.list().await {
        Ok(rows) => Json(rows.iter().map(TenantView::of).collect::<Vec<_>>()).into_response(),
        Err(_) => internal(&ctx, "/api/platform/tenants"),
    }
}

async fn create_tenant(
    State(state): State<Arc<TenancyState>>,
    Extension(ctx): Extension<RequestContext>,
    Json(body): Json<CreateTenantBody>,
) -> Response {
    if platform_guard(&state, &ctx).await.is_err() {
        return not_found(&ctx, "/api/platform/tenants");
    }
    match state.service.create(&body).await {
        Ok(row) => (
            StatusCode::CREATED,
            Json(TenantView::of(&row)),
        )
            .into_response(),
        Err(error) => error.into_response(),
    }
}

async fn get_tenant(
    State(state): State<Arc<TenancyState>>,
    Extension(ctx): Extension<RequestContext>,
    Path(tenant_id): Path<String>,
) -> Response {
    if platform_guard(&state, &ctx).await.is_err() {
        return not_found(&ctx, "/api/platform/tenants");
    }
    match state.service.get(&tenant_id).await {
        Ok(Some(row)) => Json(TenantView::of(&row)).into_response(),
        Ok(None) => TenancyError::NotFound.into_response(),
        Err(_) => internal(&ctx, "/api/platform/tenants"),
    }
}

async fn update_tenant(
    State(state): State<Arc<TenancyState>>,
    Extension(ctx): Extension<RequestContext>,
    Path(tenant_id): Path<String>,
    Json(body): Json<UpdateTenantBody>,
) -> Response {
    if platform_guard(&state, &ctx).await.is_err() {
        return not_found(&ctx, "/api/platform/tenants");
    }
    match state.service.set_status(&tenant_id, &body.status).await {
        Ok(row) => Json(TenantView::of(&row)).into_response(),
        Err(error) => error.into_response(),
    }
}

/// 中间件之后的**二次校验**（防中间件配置漂移时静默放大权限）。
async fn platform_guard(state: &TenancyState, ctx: &RequestContext) -> Result<(), TenancyError> {
    let Some(user_id) = ctx.user_id() else {
        return Err(TenancyError::NotFound);
    };
    if state.service.is_operator(user_id).await {
        Ok(())
    } else {
        Err(TenancyError::NotFound)
    }
}
