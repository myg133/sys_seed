//! 外部模块接入（`external-module-integration v1`）的装配。
//!
//! # 两套凭据，别混用
//!
//! | 方向 | 凭据 | 覆盖的端点 |
//! |---|---|---|
//! | 用户在浏览器操作 | **用户令牌**（Bearer JWT） | `/api/config/apps/*`、`/api/apps/{appId}/tokens*` |
//! | 模块服务端调用 | **服务令牌**（`sat.<app>.<kid>.<secret>`） | manifest / 事件 / 审计 / 权限判定 |
//!
//! 服务令牌只存摘要（`app_token.rs`）；用户令牌由 `platform-app` 的
//! `TokenVerifier` 验签。
//!
//! # 服务令牌的作用域
//!
//! 令牌绑在应用上：`require_service_token` 中间件会把路径里的 `{appId}`
//! 与令牌声明的应用比对，不匹配直接 403 —— 应用 A 的令牌不能碰应用 B。
//!
//! `/api/audit/ingest` 的路径里没有 appId，所以由 `audit_http` 在
//! handler 里比对事件自带的 `module`（见 `require_module_match`）。
//!
//! # 为什么配置服务在启动时装载
//!
//! descriptor 来自**已激活**的 manifest。启动时读一次意味着 manifest
//! 重新激活后要重启才生效 —— 这是当前的已知限制（见
//! `docs/external-module-progress.md`），不是设计意图。

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use platform_app::tokens::TokenVerifier;
use platform_core::context::RequestContext;
use platform_core::extension::audit::AuditSink;
use platform_core::extension::permission::PermissionChecker;
use platform_external::app_token::{AppPrincipal, AppTokenService, TokenStore};
use platform_external::audit_http::AuditHttpState;
use platform_external::audit_ingest::AuditIngestService;
use platform_external::config::ConfigScope;
use platform_external::events::EventBus;
use platform_external::events_http::EventsHttpState;
use platform_external::http::{AppConfigState, Caller, ConfigAuthorizer};
use platform_external::manifest_http::ManifestHttpState;
use platform_external::manifest_registry::ManifestRegistry;
use platform_external::rbac_http::RbacHttpState;
use platform_external::token_http::{AppAdminAuthorizer, TokenHttpState};
use platform_external::{AppConfigService, PgAppTokenStore, PgManifestStore};
use serde_json::json;

/// 装配输入。
pub struct ExternalDeps {
    /// 配置服务（descriptor 来自已激活 manifest）。
    pub config: Arc<AppConfigService>,
    /// manifest 注册表。
    pub manifests: Arc<RwLock<ManifestRegistry>>,
    /// 事件总线。
    pub events: Arc<EventBus>,
    /// 审计接收服务。
    pub audit: Arc<AuditIngestService>,
    /// 服务令牌服务。
    pub tokens: Arc<AppTokenService>,
    /// 权限判定器。
    pub checker: Arc<dyn PermissionChecker>,
    /// 用户令牌校验器。
    pub verifier: Arc<dyn TokenVerifier>,
    /// 审计 sink（配置变更必须入链）。
    pub audit_sink: Arc<dyn AuditSink>,
}

/// 从数据库装载已激活的 manifest，构造装配输入。
///
/// 读不到 manifest 不算致命：没有应用接入时 descriptors 为空，
/// 任何配置读写都会因「键未声明」被拒 —— 这是正确行为，而不是启动失败。
pub async fn build_deps(
    database_url: &str,
    verifier: Arc<dyn TokenVerifier>,
    checker: Arc<dyn PermissionChecker>,
    audit_sink: Arc<dyn AuditSink>,
) -> Result<ExternalDeps, String> {
    let db = platform_db::TenantDb::connect(database_url, platform_db::DbOptions::default())
        .await
        .map_err(|error| format!("外部模块：数据库连接串非法：{error}"))?;
    let store = PgManifestStore::new(db.clone());
    let active = store
        .list_active()
        .await
        .map_err(|error| format!("外部模块：读取已激活 manifest 失败：{}", error.message))?;

    let mut descriptors = BTreeMap::new();
    let mut registry = ManifestRegistry::new(vec!["1.0".to_string()]);
    for row in &active {
        descriptors.extend(row.bundle.manifest.config.clone());
        // 历史数据可能通不过当前校验：跳过并留痕，不阻断启动。
        if let Err(error) = registry.publish(row.bundle.clone()) {
            tracing::warn!(app = %row.bundle.app_id, %error, "已激活 manifest 未能装载");
        }
    }
    tracing::info!(
        apps = active.len(),
        keys = descriptors.len(),
        "外部模块配置与 manifest 已装载"
    );

    let token_store: Arc<dyn TokenStore> = Arc::new(PgAppTokenStore::new(db));

    Ok(ExternalDeps {
        config: Arc::new(AppConfigService::new(descriptors)),
        manifests: Arc::new(RwLock::new(registry)),
        events: Arc::new(EventBus::default()),
        audit: Arc::new(AuditIngestService::default()),
        tokens: Arc::new(AppTokenService::new(token_store)),
        checker,
        verifier,
        audit_sink,
    })
}

/// 挂载全部外部模块路由。
pub fn mount(app: Router, deps: ExternalDeps) -> Router {
    let checker = deps.checker.clone();
    let user_routes = mount_user_routes(app, &deps);
    mount_service_routes(user_routes, deps, checker)
}

fn mount_user_routes(app: Router, deps: &ExternalDeps) -> Router {
    let config_authorizer: Arc<dyn ConfigAuthorizer> = Arc::new(PlatformConfigAuthorizer {
        checker: deps.checker.clone(),
    });
    let token_authorizer: Arc<dyn AppAdminAuthorizer> = Arc::new(PlatformAppAdmin {
        checker: deps.checker.clone(),
    });

    let config = AppConfigState::new(deps.config.clone())
        .with_bus(deps.events.clone())
        .with_audit_sink(deps.audit_sink.clone())
        .with_authorizer(config_authorizer);
    let tokens = TokenHttpState::new(deps.tokens.clone()).with_authorizer(token_authorizer);

    // ⚠️ layer 只能盖在我们自己的路由上：先 merge 成一个独立 Router 再套中间件，
    // 否则会把用户令牌中间件罩到已有的全部平台路由上。
    let user_routes = Router::new()
        .merge(platform_external::http::router(config))
        .merge(platform_external::token_http::router(tokens))
        .layer(axum::middleware::from_fn_with_state(
            CallerState {
                verifier: deps.verifier.clone(),
            },
            inject_caller,
        ));

    app.merge(user_routes)
}

fn mount_service_routes(
    app: Router,
    deps: ExternalDeps,
    checker: Arc<dyn PermissionChecker>,
) -> Router {
    let manifests =
        platform_external::manifest_http::router(ManifestHttpState::new(deps.manifests.clone()));
    let events = platform_external::events_http::router(EventsHttpState::new(deps.events));
    let audit = platform_external::audit_http::router(
        AuditHttpState::new(deps.audit).with_sink(deps.audit_sink),
    )
    .layer(axum::middleware::from_fn(require_module_match));
    let rbac = platform_external::rbac_http::router(RbacHttpState::new(checker));

    let service_routes = Router::new()
        .merge(manifests)
        .merge(events)
        .merge(audit)
        .merge(rbac)
        .layer(axum::middleware::from_fn_with_state(
            ServiceAuthState {
                tokens: deps.tokens,
            },
            require_service_token,
        ));

    app.merge(service_routes)
}

#[derive(Clone)]
struct CallerState {
    verifier: Arc<dyn TokenVerifier>,
}

/// 从 `Authorization: Bearer` 解析用户身份，注入 [`Caller`]。
async fn inject_caller(
    State(state): State<CallerState>,
    mut request: Request,
    next: Next,
) -> Response {
    let Some(token) = bearer_token(&request) else {
        return unauthenticated("missing bearer token");
    };
    match state.verifier.verify(&token) {
        Ok(verified) => {
            request.extensions_mut().insert(Caller::new(
                verified.tenant_id,
                Some(verified.user_id),
                Vec::new(),
            ));
            next.run(request).await
        }
        Err(_) => unauthenticated("invalid bearer token"),
    }
}

#[derive(Clone)]
struct ServiceAuthState {
    tokens: Arc<AppTokenService>,
}

/// 校验服务令牌，注入 [`AppPrincipal`]，并限制令牌只能操作自己的应用。
async fn require_service_token(
    State(state): State<ServiceAuthState>,
    mut request: Request,
    next: Next,
) -> Response {
    let Some(token) = bearer_token(&request) else {
        return unauthenticated("missing service token");
    };
    let Some(principal) = state.tokens.authenticate(&token).await else {
        return unauthenticated("invalid service token");
    };

    if let Some(path_app) = path_app_id(request.uri().path()) {
        if path_app != principal.app_id {
            return problem(
                StatusCode::FORBIDDEN,
                "INSUFFICIENT_PERMISSION",
                "service token does not belong to this app",
            );
        }
    }

    request.extensions_mut().insert(principal);
    next.run(request).await
}

/// `/api/apps/{appId}/...` 的 appId。
fn path_app_id(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("/api/apps/")?;
    let segment = rest.split('/').next()?;
    (!segment.is_empty()).then_some(segment)
}

/// 审计接收没有 appId 路径段，只能比对事件里的 `module`。
async fn require_module_match(request: Request, next: Next) -> Response {
    let Some(principal) = request.extensions().get::<AppPrincipal>().cloned() else {
        return unauthenticated("missing service principal");
    };

    let (parts, body) = request.into_parts();
    let bytes = match axum::body::to_bytes(body, 1024 * 1024).await {
        Ok(bytes) => bytes,
        Err(_) => {
            return problem(
                StatusCode::BAD_REQUEST,
                "AUDIT_BODY_INVALID",
                "request body is not readable",
            );
        }
    };

    let modules: Vec<String> = serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|value| value.get("events").cloned())
        .and_then(|events| events.as_array().cloned())
        .map(|events| {
            events
                .iter()
                .filter_map(|event| event.get("module").and_then(|m| m.as_str()))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    if modules.iter().any(|module| module != &principal.app_id) {
        return problem(
            StatusCode::FORBIDDEN,
            "INSUFFICIENT_PERMISSION",
            "audit event module does not match the service token",
        );
    }

    let request = Request::from_parts(parts, axum::body::Body::from(bytes));
    next.run(request).await
}

fn bearer_token(request: &Request) -> Option<String> {
    let header = request
        .headers()
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?;
    let token = header
        .strip_prefix("Bearer ")
        .or_else(|| header.strip_prefix("bearer "))?
        .trim();
    (!token.is_empty()).then(|| token.to_string())
}

fn unauthenticated(detail: &str) -> Response {
    problem(StatusCode::UNAUTHORIZED, "UNAUTHENTICATED", detail)
}

fn problem(status: StatusCode, code: &str, detail: impl Into<String>) -> Response {
    (
        status,
        Json(json!({
            "type": format!("https://errors.base.example/{}", code.to_ascii_lowercase()),
            "title": code,
            "status": status.as_u16(),
            "detail": detail.into(),
            "instance": "",
            "code": code,
            "trace_id": "",
        })),
    )
        .into_response()
}

/// 用平台权限器实现配置授权。
struct PlatformConfigAuthorizer {
    checker: Arc<dyn PermissionChecker>,
}

impl PlatformConfigAuthorizer {
    fn ctx(caller: &Caller) -> RequestContext {
        let mut ctx = RequestContext::new().with_tenant(caller.tenant_id.clone());
        if let Some(user) = &caller.user_id {
            ctx = ctx.with_user(user.clone());
        }
        ctx
    }
}

impl ConfigAuthorizer for PlatformConfigAuthorizer {
    fn may_read(&self, caller: &Caller, app_id: &str) -> bool {
        self.checker
            .has(&Self::ctx(caller), &format!("{app_id}:config:read"))
    }

    fn may_write(
        &self,
        caller: &Caller,
        app_id: &str,
        scope: ConfigScope,
        target_user: Option<&str>,
    ) -> bool {
        // 用户改**自己的**配置：契约 §9 明确不需要额外权限点。
        if scope == ConfigScope::User
            && target_user.is_some()
            && target_user == caller.user_id.as_deref()
        {
            return true;
        }
        self.checker
            .has(&Self::ctx(caller), &format!("{app_id}:config:write"))
    }
}

/// 管理服务令牌的授权：能写这个应用的配置 = 能管它的令牌。
struct PlatformAppAdmin {
    checker: Arc<dyn PermissionChecker>,
}

impl AppAdminAuthorizer for PlatformAppAdmin {
    fn may_manage(&self, caller: &Caller, app_id: &str) -> bool {
        self.checker.has(
            &PlatformConfigAuthorizer::ctx(caller),
            &format!("{app_id}:config:write"),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use platform_core::extension::expr::CompiledCondition;
    use platform_core::extension::permission::{DataScope, ScopeFilter};

    struct FakeChecker {
        granted: Vec<&'static str>,
    }

    impl PermissionChecker for FakeChecker {
        fn has(&self, _ctx: &RequestContext, permission: &str) -> bool {
            self.granted.contains(&permission)
        }

        fn scope(&self, _ctx: &RequestContext, _scope: DataScope) -> ScopeFilter {
            ScopeFilter::All
        }

        fn effective_scope(&self, _ctx: &RequestContext, _permission: &str) -> ScopeFilter {
            ScopeFilter::All
        }

        fn condition(&self, _ctx: &RequestContext, _permission: &str) -> Option<CompiledCondition> {
            None
        }
    }

    fn authorizer(granted: &[&'static str]) -> PlatformConfigAuthorizer {
        PlatformConfigAuthorizer {
            checker: Arc::new(FakeChecker {
                granted: granted.to_vec(),
            }),
        }
    }

    fn user(id: &str) -> Caller {
        Caller::new("t1", Some(id.to_string()), Vec::new())
    }

    #[test]
    fn user_can_write_own_config_without_permission() {
        let auth = authorizer(&[]);
        assert!(auth.may_write(&user("u1"), "demo", ConfigScope::User, Some("u1")));
    }

    #[test]
    fn user_cannot_write_others_config_without_permission() {
        let auth = authorizer(&[]);
        assert!(!auth.may_write(&user("u1"), "demo", ConfigScope::User, Some("u2")));
    }

    #[test]
    fn write_permission_allows_tenant_scope() {
        let auth = authorizer(&["demo:config:write"]);
        assert!(auth.may_write(&user("u1"), "demo", ConfigScope::Tenant, None));
    }

    #[test]
    fn read_requires_permission() {
        assert!(!authorizer(&[]).may_read(&user("u1"), "demo"));
        assert!(authorizer(&["demo:config:read"]).may_read(&user("u1"), "demo"));
    }

    #[test]
    fn user_scope_without_target_is_not_self_served() {
        let auth = authorizer(&[]);
        assert!(!auth.may_write(&user("u1"), "demo", ConfigScope::User, None));
    }

    #[test]
    fn path_app_id_extracts_first_segment() {
        assert_eq!(path_app_id("/api/apps/hello/manifest"), Some("hello"));
        assert_eq!(path_app_id("/api/apps/hello/events"), Some("hello"));
        assert_eq!(path_app_id("/api/audit/ingest"), None);
        assert_eq!(path_app_id("/api/apps/"), None);
    }

    #[test]
    fn admin_can_manage_tokens_with_write_permission() {
        let admin = PlatformAppAdmin {
            checker: Arc::new(FakeChecker {
                granted: vec!["demo:config:write"],
            }),
        };
        assert!(admin.may_manage(&user("u1"), "demo"));
        assert!(!admin.may_manage(&user("u1"), "other"));
    }
}
