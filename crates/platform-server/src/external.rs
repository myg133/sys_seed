//! 外部模块接入（`external-module-integration v1`）的装配。
//!
//! # 只挂用户侧
//!
//! 契约把平台端点分两类：**用户令牌**（用户改自己的配置、看应用的
//! 管理面描述）与**服务令牌**（模块推 manifest / 推审计 / 长轮询事件）。
//! 服务令牌依赖签名密钥的持久化与轮换，那部分还没落地 —— 所以这里
//! **只挂用户侧**，不把服务端点暴露在用户令牌之下：
//!
//! | 方法 | 路径 | 权限 |
//! |---|---|---|
//! | GET | `/api/config/apps/{appId}` | `<appId>:config:read` |
//! | PUT | `/api/config/apps/{appId}` | `<appId>:config:write`（user 层本人免） |
//! | GET | `/api/config/apps/{appId}/users/{userId}` | `<appId>:config:read` |
//!
//! # 为什么配置服务在启动时装载
//!
//! descriptor 来自**已激活**的 manifest。启动时读一次意味着 manifest
//! 重新激活后要重启才生效 —— 这是当前的已知限制（见
//! `docs/external-module-progress.md`），不是设计意图。

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use platform_app::tokens::TokenVerifier;
use platform_core::context::RequestContext;
use platform_core::extension::audit::AuditSink;
use platform_core::extension::permission::PermissionChecker;
use platform_external::config::ConfigScope;
use platform_external::http::{AppConfigState, Caller, ConfigAuthorizer};
use platform_external::{AppConfigService, EventBus, PgManifestStore};
use serde_json::json;

/// 装配输入。
pub struct ExternalDeps {
    /// 配置服务（descriptor 来自已激活 manifest）。
    pub config: Arc<AppConfigService>,
    /// 事件总线。
    pub events: Arc<EventBus>,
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
    let store = PgManifestStore::new(db);
    let active = store
        .list_active()
        .await
        .map_err(|error| format!("外部模块：读取已激活 manifest 失败：{}", error.message))?;

    let mut descriptors = BTreeMap::new();
    for row in &active {
        descriptors.extend(row.bundle.manifest.config.clone());
    }
    tracing::info!(
        apps = active.len(),
        keys = descriptors.len(),
        "外部模块配置已装载"
    );

    Ok(ExternalDeps {
        config: Arc::new(AppConfigService::new(descriptors)),
        events: Arc::new(EventBus::default()),
        checker,
        verifier,
        audit_sink,
    })
}

/// 挂载用户侧的配置路由。
pub fn mount(app: Router, deps: ExternalDeps) -> Router {
    let authorizer: Arc<dyn ConfigAuthorizer> = Arc::new(PlatformConfigAuthorizer {
        checker: deps.checker,
    });
    let state = AppConfigState::new(deps.config)
        .with_bus(deps.events)
        .with_audit_sink(deps.audit_sink)
        .with_authorizer(authorizer);
    let router =
        platform_external::http::router(state).layer(axum::middleware::from_fn_with_state(
            CallerState {
                verifier: deps.verifier,
            },
            inject_caller,
        ));
    app.merge(router)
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
        return unauthenticated();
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
        Err(_) => unauthenticated(),
    }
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

fn unauthenticated() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({
            "type": "https://errors.base.example/unauthenticated",
            "title": "UNAUTHENTICATED",
            "status": StatusCode::UNAUTHORIZED.as_u16(),
            "detail": "missing or invalid bearer token",
            "instance": "",
            "code": "UNAUTHENTICATED",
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
}
