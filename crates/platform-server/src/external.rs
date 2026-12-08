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
use platform_core::extension::audit::{AuditSink, BoxFuture};
use platform_core::extension::permission::{PermissionChecker, PermissionRefresher};
use platform_external::app_token::{AppPrincipal, AppTokenService, TokenStore};
use platform_external::audit_http::AuditHttpState;
use platform_external::audit_ingest::AuditIngestService;
use platform_external::config::ConfigScope;
use platform_external::events::EventBus;
use platform_external::events_http::EventsHttpState;
use platform_external::http::{AppConfigState, Caller, ConfigAuthorizer};
use platform_external::manifest_http::{ManifestHttpState, ManifestListener};
use platform_external::rbac_http::RbacHttpState;
use platform_external::service_limit::{ServiceRateLimiter, operation_of};
use platform_external::token_http::{AppAdminAuthorizer, TokenHttpState};
use platform_external::app_config::HydratedRow;
use platform_external::{AppConfigService, PgAppTokenStore, PgExternalConfigStore};
use platform_external::{
    ExternalManifest, ManifestBundle, ManifestRegistry, ManifestStatus, PermissionRegistrar,
    PgManifestStore, app_config_permissions, manifest_hash,
};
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
    /// 权限缓存刷新器（`PermissionChecker::has` 只查缓存，不刷新就永远 fail closed）。
    pub refresher: Arc<dyn PermissionRefresher>,
    /// manifest 持久化层（推送 / 激活都要落库，否则重启即丢）。
    pub manifest_store: Option<Arc<PgManifestStore>>,
    /// 审计 sink（配置变更必须入链）。
    pub audit_sink: Arc<dyn AuditSink>,
    /// 服务端点限流器。
    pub rate_limiter: Option<Arc<dyn ServiceRateLimiter>>,
    /// 外部应用内置权限点的登记器（RBAC 实现，未配置 IAM 时为空）。
    pub registrar: Option<Arc<dyn PermissionRegistrar>>,
    /// 应用配置的持久化层（写入先落库再生效）。
    pub config_store: Option<Arc<PgExternalConfigStore>>,
    /// 事件投递队列（outbox 模式；未启用为 `None`）。
    pub event_outbox: Option<Arc<platform_external::PgEventOutbox>>,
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
    registrar: Option<Arc<dyn PermissionRegistrar>>,
    refresher: Arc<dyn PermissionRefresher>,
) -> Result<ExternalDeps, String> {
    let db = platform_db::TenantDb::connect(database_url, platform_db::DbOptions::default())
        .await
        .map_err(|error| format!("外部模块：数据库连接串非法：{error}"))?;
    let store = Arc::new(PgManifestStore::new(db.clone()));
    let active = store
        .list_active()
        .await
        .map_err(|error| format!("外部模块：读取已激活 manifest 失败：{}", error.message))?;

    let mut descriptors = BTreeMap::new();
    let mut registry = ManifestRegistry::new(vec!["1.0".to_string()]);
    for row in &active {
        descriptors.extend(row.bundle.manifest.config.clone());
        // 历史数据可能通不过当前校验：跳过并留痕，不阻断启动。
        match registry.publish(row.bundle.clone()) {
            Ok(_) => {
                // ⚠️ `publish` 只把版本登记为 **draft** —— 启动装载必须再 `activate`，
                // 否则重启后 `/api/apps/{id}/manifest` 一律 `MANIFEST_NOT_ACTIVE`
                // （数据库里明明是 active）。这是「重启即掉线」的根因。
                if let Err(error) = registry.activate(&row.bundle.app_id, &row.bundle.version) {
                    tracing::warn!(
                        app = %row.bundle.app_id,
                        version = %row.bundle.version,
                        %error,
                        "已激活 manifest 未能恢复激活状态"
                    );
                }
            }
            Err(error) => {
                tracing::warn!(app = %row.bundle.app_id, %error, "已激活 manifest 未能装载");
            }
        }
    }
    tracing::info!(
        apps = active.len(),
        keys = descriptors.len(),
        "外部模块配置与 manifest 已装载"
    );

    let active_app_ids: Vec<String> = registry.active_app_ids();

    // 已激活的应用要把内置权限点补齐：否则管理员手上没有 `<app>:config:write`，
    // 签发服务令牌会一直 403（接入卡在第一步）。
    if let Some(registrar) = &registrar {
        for app_id in registry.active_app_ids() {
            let codes = app_config_permissions(&app_id);
            if let Err(error) = registrar.register(&app_id, &codes).await {
                tracing::warn!(app = %app_id, %error, "外部应用权限点登记失败");
            }
        }
    }

    // 应用配置的持久化：启动时把已写入的覆盖装回内存，否则重启即回默认值
    // （契约 §9.1「平台是唯一持久化」）。
    let config_store = Arc::new(PgExternalConfigStore::new(db.clone()));
    let config = Arc::new(AppConfigService::new(descriptors));
    match load_persisted_config(&config_store, &config, &db, &active_app_ids).await {
        Ok(count) => tracing::info!(rows = count, "应用配置已装载"),
        Err(error) => {
            // 配置读不到不能静默放过：宁可带着空配置启动并留下告警，
            // 也不要让应用以为自己的覆盖不存在。
            tracing::warn!(%error, "应用配置装载失败，已写入的覆盖本次不可见");
        }
    }

    let token_store: Arc<dyn TokenStore> = Arc::new(PgAppTokenStore::new(db.clone()));
    let rate_limiter: Arc<dyn ServiceRateLimiter> = Arc::new(PlatformRateLimiter {
        inner: platform_observability::pg_rate_limiter(db.clone()),
    });

    // 事件投递队列（outbox 模式）：默认**不启用** —— 投递 worker 尚未落地，
    // 启用了只会让事件在表里堆积。部署时用 `BASE_EVENT_OUTBOX=1` 打开。
    let mut events = EventBus::default();
    let event_outbox = if std::env::var("BASE_EVENT_OUTBOX").as_deref() == Ok("1") {
        let outbox = Arc::new(platform_external::PgEventOutbox::new(db.clone()));
        events = events.with_outbox(outbox.clone());
        tracing::info!("事件投递队列已启用（outbox 模式）");
        Some(outbox)
    } else {
        None
    };

    Ok(ExternalDeps {
        config,
        manifests: Arc::new(RwLock::new(registry)),
        events: Arc::new(events),
        audit: Arc::new(AuditIngestService::default()),
        tokens: Arc::new(AppTokenService::new(token_store)),
        checker,
        verifier,
        audit_sink,
        rate_limiter: Some(rate_limiter),
        registrar,
        refresher,
        manifest_store: Some(store),
        config_store: Some(config_store),
        event_outbox,
    })
}

/// 把已持久化的应用配置装回内存（platform 行 + 每个租户的 tenant/user 行）。
///
/// RLS 要求租户上下文，所以租户行只能逐租户读；租户清单来自 `platform_tenant`
/// （平台表，无 RLS）。
async fn load_persisted_config(
    store: &PgExternalConfigStore,
    config: &AppConfigService,
    db: &platform_db::TenantDb,
    app_ids: &[String],
) -> Result<usize, String> {
    use platform_db::TenantQuery;

    let platform_ctx = RequestContext::new().with_tenant("platform");
    let tenants_query = TenantQuery::new(
        "SELECT tenant_id FROM platform_tenant WHERE {tenant} IS NOT NULL ORDER BY tenant_id",
    );
    let tenants: Vec<(String,)> = db
        .fetch_all(&platform_ctx, &tenants_query)
        .await
        .map_err(|error| error.to_string())?;

    let mut rows = Vec::new();
    for app_id in app_ids {
        for row in store
            .load_platform(&platform_ctx, app_id)
            .await
            .map_err(|error| error.to_string())?
        {
            rows.push(HydratedRow {
                scope: ConfigScope::Platform,
                tenant_id: String::new(),
                user_id: String::new(),
                app_id: row.app_id,
                key: row.key,
                value: row.value,
            });
        }
        for (tenant_id,) in &tenants {
            let ctx = RequestContext::new().with_tenant(tenant_id.clone());
            for row in store
                .load_tenant(&ctx, app_id)
                .await
                .map_err(|error| error.to_string())?
            {
                let scope = if row.user_id.is_empty() {
                    ConfigScope::Tenant
                } else {
                    ConfigScope::User
                };
                rows.push(HydratedRow {
                    scope,
                    tenant_id: tenant_id.clone(),
                    user_id: row.user_id,
                    app_id: row.app_id,
                    key: row.key,
                    value: row.value,
                });
            }
        }
    }
    let count = rows.len();
    config.hydrate(&rows);
    Ok(count)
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

    // `admin` 描述是前端渲染管理页用的（用户令牌），与 manifest 的推/拉分开挂。
    let admin_state =
        ManifestHttpState::new(deps.manifests.clone()).with_authorizer(config_authorizer.clone());
    let mut config = AppConfigState::new(deps.config.clone())
        .with_bus(deps.events.clone())
        .with_audit_sink(deps.audit_sink.clone())
        .with_authorizer(config_authorizer);
    if let Some(store) = &deps.config_store {
        config = config.with_store(store.clone());
    }
    let tokens = TokenHttpState::new(deps.tokens.clone()).with_authorizer(token_authorizer);

    // ⚠️ layer 只能盖在我们自己的路由上：先 merge 成一个独立 Router 再套中间件，
    // 否则会把用户令牌中间件罩到已有的全部平台路由上。
    // 只允许用户令牌：签发令牌、读 admin 描述。
    let user_only = Router::new()
        .merge(platform_external::manifest_http::admin_router(admin_state))
        .merge(platform_external::token_http::router(tokens))
        .layer(axum::middleware::from_fn_with_state(
            CallerState {
                verifier: deps.verifier.clone(),
                refresher: deps.refresher.clone(),
            },
            inject_caller,
        ));

    // 配置读写：契约里读取接口是**服务间**的（模块后端读租户级/用户级有效值），
    // 平台管理页也用用户令牌读同一路径 —— 所以两种身份都接受，由凭证前缀区分。
    let config_routes = Router::new()
        .merge(platform_external::http::router(config))
        .layer(axum::middleware::from_fn_with_state(
            DualAuthState {
                verifier: deps.verifier.clone(),
                tokens: deps.tokens.clone(),
                refresher: deps.refresher.clone(),
            },
            authenticate_any,
        ));

    app.merge(user_only).merge(config_routes)
}

fn mount_service_routes(
    app: Router,
    deps: ExternalDeps,
    checker: Arc<dyn PermissionChecker>,
) -> Router {
    let mut manifest_state =
        ManifestHttpState::new(deps.manifests.clone()).with_listener(Arc::new(ConfigRefresher {
            config: deps.config.clone(),
            manifests: deps.manifests.clone(),
            registrar: deps.registrar.clone(),
        }));
    if let Some(store) = &deps.manifest_store {
        manifest_state = manifest_state.with_store(store.clone());
    }
    let manifests = platform_external::manifest_http::router(manifest_state);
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
                limiter: deps.rate_limiter,
            },
            require_service_token,
        ));

    app.merge(service_routes)
}

#[derive(Clone)]
struct CallerState {
    verifier: Arc<dyn TokenVerifier>,
    refresher: Arc<dyn PermissionRefresher>,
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
            // `PermissionChecker::has` **只查缓存**。不在这里刷新，第一次请求必然
            // 403（要等别处把缓存填上）—— 这正是"配了权限却不生效"的经典成因。
            let ctx = RequestContext::new()
                .with_tenant(verified.tenant_id.clone())
                .with_user(verified.user_id.clone());
            if let Err(error) = state.refresher.ensure_fresh(&ctx).await {
                tracing::warn!(%error, "刷新权限缓存失败，按 fail closed 处理");
                return problem(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "INTERNAL_ERROR",
                    "permission refresh failed",
                );
            }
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
struct DualAuthState {
    verifier: Arc<dyn TokenVerifier>,
    tokens: Arc<AppTokenService>,
    refresher: Arc<dyn PermissionRefresher>,
}

/// 配置端点的双凭据：`sat.` 前缀走服务令牌，其余走用户 JWT。
async fn authenticate_any(
    State(state): State<DualAuthState>,
    mut request: Request,
    next: Next,
) -> Response {
    let Some(token) = bearer_token(&request) else {
        return unauthenticated("missing bearer token");
    };

    if token.starts_with("sat.") {
        let Some(principal) = state.tokens.authenticate(&token).await else {
            return unauthenticated("invalid service token");
        };
        if let Some(path_app) = config_app_id(request.uri().path()) {
            if path_app != principal.app_id {
                return problem(
                    StatusCode::FORBIDDEN,
                    "INSUFFICIENT_PERMISSION",
                    "service token does not belong to this app",
                );
            }
        }
        request.extensions_mut().insert(principal);
        return next.run(request).await;
    }

    match state.verifier.verify(&token) {
        Ok(verified) => {
            // 与 `inject_caller` 同理：`PermissionChecker::has` 只查缓存，
            // 这里不刷新的话，用户第一次读/写配置必然 403。
            let ctx = RequestContext::new()
                .with_tenant(verified.tenant_id.clone())
                .with_user(verified.user_id.clone());
            if let Err(error) = state.refresher.ensure_fresh(&ctx).await {
                tracing::warn!(%error, "刷新权限缓存失败，按 fail closed 处理");
                return problem(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "INTERNAL_ERROR",
                    "permission refresh failed",
                );
            }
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

/// `/api/config/apps/{appId}/...` 的 appId。
fn config_app_id(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("/api/config/apps/")?;
    let segment = rest.split('/').next()?;
    (!segment.is_empty()).then_some(segment)
}

#[derive(Clone)]
struct ServiceAuthState {
    tokens: Arc<AppTokenService>,
    limiter: Option<Arc<dyn ServiceRateLimiter>>,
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

    // 鉴权之后、进 handler 之前限流：拒掉的请求不该消耗下游资源。
    if let Some(limiter) = &state.limiter {
        let operation = operation_of(request.uri().path());
        if !limiter.allow(&principal.app_id, operation).await {
            return problem(
                StatusCode::TOO_MANY_REQUESTS,
                "RATE_LIMITED",
                format!("{operation} quota exceeded"),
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

/// manifest 激活后刷新配置描述符（热更新）。
struct ConfigRefresher {
    config: Arc<AppConfigService>,
    manifests: Arc<RwLock<ManifestRegistry>>,
    registrar: Option<Arc<dyn PermissionRegistrar>>,
}

impl ManifestListener for ConfigRefresher {
    fn activated<'a>(&'a self, app_id: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let descriptors = {
                let registry = self.manifests.read().unwrap_or_else(|e| e.into_inner());
                registry.active_config()
            };
            self.config.replace_descriptors(descriptors);

            // 新激活的应用要立刻有内置权限点，否则管理端连签令牌都会被拒。
            if let Some(registrar) = &self.registrar {
                let codes = app_config_permissions(app_id);
                if let Err(error) = registrar.register(app_id, &codes).await {
                    tracing::warn!(app = %app_id, %error, "外部应用权限点登记失败");
                }
            }

            tracing::info!(
                keys = self.config.descriptor_count(),
                "配置描述符已随 manifest 刷新"
            );
        })
    }
}

/// 平台限流器（`platform-observability`）到外部模块接缝的适配。
///
/// **fail open**：限流器自身故障时放行。这是审计与配置链路，
/// 多放一次比拒掉一次合法写入更安全。
struct PlatformRateLimiter {
    inner: Arc<dyn platform_observability::RateLimiter>,
}

fn service_limit(operation: &str) -> platform_observability::rate_limit::WindowLimit {
    let (requests, window_seconds) = match operation {
        "audit.ingest" => (600, 60),
        "events" => (1200, 60),
        "manifest" => (60, 60),
        "rbac.evaluate" => (600, 60),
        _ => (0, 60),
    };
    platform_observability::rate_limit::WindowLimit {
        requests,
        window_seconds,
    }
}

impl ServiceRateLimiter for PlatformRateLimiter {
    fn allow<'a>(&'a self, app_id: &'a str, operation: &'a str) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            let limit = service_limit(operation);
            if !limit.enabled() {
                return true;
            }
            let ctx = RequestContext::new()
                .with_tenant("platform")
                .with_user(app_id.to_string());
            self.inner
                .check(&ctx, "external", &format!("{app_id}:{operation}"), limit)
                .await
                .is_ok()
        })
    }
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
        let ctx = PlatformConfigAuthorizer::ctx(caller);
        // 先看应用级权限点；再看平台管理员。
        //
        // ⚠️ 兜底不能省：`<appId>:config:write` 是**激活 manifest 时**才登记的，
        // 而激活本身需要服务令牌 —— 只看应用级权限点会让新应用死锁在第一步。
        // 能写应用注册表（`app:registry:write`）的人本来就是平台管理员，
        // 让他签发首个令牌，链路才走得通。
        self.checker.has(&ctx, &format!("{app_id}:config:write"))
            || self.checker.has(&ctx, "app:registry:write")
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
    fn config_app_id_extracts_first_segment() {
        assert_eq!(config_app_id("/api/config/apps/demo"), Some("demo"));
        assert_eq!(
            config_app_id("/api/config/apps/demo/users/u1"),
            Some("demo")
        );
        assert_eq!(config_app_id("/api/audit/ingest"), None);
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

/// 工作台注册应用时生成 manifest 草稿（`platform-app` 的接缝实现）。
///
/// 草稿是最小合法 manifest：`manifest` + `config` 两个必选能力，没有 `runtime`。
/// 补完 `runtime` / `config` 再激活 —— 激活时 `manifest_http` 会从数据库回查。
pub struct ExternalManifestDrafts {
    store: Arc<PgManifestStore>,
    registrar: Option<Arc<dyn PermissionRegistrar>>,
}

impl ExternalManifestDrafts {
    /// 构造。
    pub fn new(store: PgManifestStore, registrar: Option<Arc<dyn PermissionRegistrar>>) -> Self {
        Self {
            store: Arc::new(store),
            registrar,
        }
    }

    fn draft_manifest(module_id: &str, display_name: &str) -> ExternalManifest {
        ExternalManifest {
            id: module_id.to_string(),
            name: display_name.to_string(),
            version: "0.1.0".to_string(),
            enabled: true,
            capabilities: vec!["manifest".to_string(), "config".to_string()],
            permissions: Vec::new(),
            menus: Vec::new(),
            dependencies: Vec::new(),
            config: BTreeMap::new(),
            runtime: None,
            admin: None,
            error_codes: Vec::new(),
            tenant_scoped: None,
        }
    }
}

impl platform_app::manifest_draft::ManifestDraftSink for ExternalManifestDrafts {
    fn ensure_draft<'a>(
        &'a self,
        module_id: &'a str,
        display_name: &'a str,
    ) -> BoxFuture<'a, Result<platform_app::manifest_draft::DraftOutcome, String>> {
        Box::pin(async move {
            let existing = self
                .store
                .list(module_id)
                .await
                .map_err(|error| format!("读取已有 manifest 失败：{}", error.message))?;
            if let Some(row) = existing.first() {
                return Ok(platform_app::manifest_draft::DraftOutcome {
                    module_id: module_id.to_string(),
                    version: row.bundle.version.clone(),
                    created: false,
                });
            }

            let manifest = Self::draft_manifest(module_id, display_name);
            let issues = manifest.validate();
            let content_hash =
                manifest_hash(&manifest).map_err(|error| format!("草稿哈希计算失败：{error}"))?;
            let bundle = ManifestBundle {
                app_id: module_id.to_string(),
                version: manifest.version.clone(),
                contract: "1.0".to_string(),
                content_hash,
                manifest,
                published_at: None,
                signature: None,
            };
            self.store
                .upsert(&bundle, ManifestStatus::Draft, &issues)
                .await
                .map_err(|error| format!("草稿写入失败：{}", error.message))?;

            // 草稿一出现就登记内置权限点：管理员不必等到激活就能把
            // `<app>:config:read|write` 授给业务角色。
            if let Some(registrar) = &self.registrar {
                let codes = app_config_permissions(module_id);
                if let Err(error) = registrar.register(module_id, &codes).await {
                    tracing::warn!(module = module_id, %error, "草稿阶段登记权限点失败");
                }
            }

            Ok(platform_app::manifest_draft::DraftOutcome {
                module_id: module_id.to_string(),
                version: bundle.version,
                created: true,
            })
        })
    }
}

/// 工作台视图的 manifest 状态探针（`platform-app` 的接缝实现）。
///
/// `platform_app_manifest` 是平台级表（无 RLS），所以可以在这里一次取全量；
/// 查不到状态时返回空映射 —— 视图不显示状态，不影响主流程。
pub struct ExternalManifestStatuses {
    store: Arc<PgManifestStore>,
}

impl ExternalManifestStatuses {
    /// 构造。
    pub fn new(store: PgManifestStore) -> Self {
        Self {
            store: Arc::new(store),
        }
    }
}

impl platform_app::manifest_draft::ManifestStatusProbe for ExternalManifestStatuses {
    fn statuses<'a>(
        &'a self,
        module_ids: &'a [String],
    ) -> BoxFuture<'a, std::collections::HashMap<String, String>> {
        Box::pin(async move {
            let states = match self.store.status_map().await {
                Ok(map) => map,
                Err(error) => {
                    tracing::warn!(%error, "读取 manifest 状态失败，工作台不显示接入状态");
                    return std::collections::HashMap::new();
                }
            };
            let mut out = std::collections::HashMap::new();
            for module_id in module_ids {
                if let Some(state) = states.get(module_id) {
                    out.insert(module_id.clone(), state.as_str().to_string());
                }
            }
            out
        })
    }
}
