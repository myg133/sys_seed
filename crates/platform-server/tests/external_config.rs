//! 外部模块用户侧路由的装配测试。
//!
//! 不连库、不起端口：直接驱动 `external::mount` 之后的 Router，
//! 验证「令牌 → Caller → 授权 → 配置读写」这条链路真的通。

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use platform_app::tokens::{AuthError, TokenVerifier, VerifiedToken};
use platform_core::context::RequestContext;
use platform_core::extension::audit::{AuditError, AuditEvent, AuditSink, BoxFuture};
use platform_core::extension::expr::CompiledCondition;
use platform_core::extension::permission::{DataScope, PermissionChecker, ScopeFilter};
use platform_external::config::{ConfigDescriptor, ConfigScope};
use platform_external::{AppConfigService, EventBus};
use platform_server::external::{ExternalDeps, mount};
use serde_json::{Value, json};
use tower::ServiceExt;

struct FakeVerifier;

impl TokenVerifier for FakeVerifier {
    fn verify(&self, token: &str) -> Result<VerifiedToken, AuthError> {
        if token == "good" {
            Ok(VerifiedToken {
                user_id: "u1".to_string(),
                tenant_id: "t1".to_string(),
            })
        } else {
            Err(AuthError)
        }
    }
}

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

fn config_service() -> Arc<AppConfigService> {
    let mut descriptors = BTreeMap::new();
    descriptors.insert(
        "app.demo.mode".to_string(),
        ConfigDescriptor {
            kind: "string".into(),
            scopes: vec![
                ConfigScope::Platform,
                ConfigScope::Tenant,
                ConfigScope::User,
            ],
            user_editable: true,
            label_key: Some("demo.mode".into()),
            description_key: None,
            default: Some(json!("guide")),
            options: Vec::new(),
            group: None,
            order: None,
            advanced: false,
            schema: None,
        },
    );
    Arc::new(AppConfigService::new(descriptors))
}

fn app(granted: &[&'static str]) -> Router {
    mount(
        Router::new(),
        ExternalDeps {
            config: config_service(),
            events: Arc::new(EventBus::default()),
            checker: Arc::new(FakeChecker {
                granted: granted.to_vec(),
            }),
            verifier: Arc::new(FakeVerifier),
            audit_sink: Arc::new(NoopAudit),
        },
    )
}

/// 装配测试不关心审计链，但配置写入会要求审计成功。
struct NoopAudit;

impl AuditSink for NoopAudit {
    fn record<'a>(
        &'a self,
        _ctx: &'a RequestContext,
        _event: &'a AuditEvent,
    ) -> BoxFuture<'a, Result<(), AuditError>> {
        Box::pin(async { Ok(()) })
    }
}

fn get(uri: &str, token: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder().uri(uri);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    builder.body(Body::empty()).unwrap()
}

fn put(uri: &str, token: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method("PUT")
        .uri(uri)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn json_body(response: axum::response::Response) -> Value {
    let bytes = http_body_util::BodyExt::collect(response.into_body())
        .await
        .unwrap()
        .to_bytes();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

#[tokio::test]
async fn missing_token_is_401() {
    let response = app(&["demo:config:read"])
        .oneshot(get("/api/config/apps/demo", None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn bad_token_is_401() {
    let response = app(&["demo:config:read"])
        .oneshot(get("/api/config/apps/demo", Some("bad")))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn without_read_permission_is_403() {
    let response = app(&[])
        .oneshot(get("/api/config/apps/demo", Some("good")))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn read_permission_returns_effective_config() {
    let response = app(&["demo:config:read"])
        .oneshot(get("/api/config/apps/demo", Some("good")))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert_eq!(body["items"][0]["key"], json!("app.demo.mode"));
    assert_eq!(body["items"][0]["value"], json!("guide"));
}

#[tokio::test]
async fn user_can_write_own_config_without_permission() {
    // 只给 read：写入仍然应该成功 —— 证明「本人写自己的配置」不靠权限点。
    let router = app(&["demo:config:read"]);

    let response = router
        .clone()
        .oneshot(put(
            "/api/config/apps/demo",
            "good",
            json!({
                "scope": "user",
                "userId": "u1",
                "entries": [{ "key": "app.demo.mode", "value": "manual" }]
            }),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let response = router
        .oneshot(get("/api/config/apps/demo/users/u1", Some("good")))
        .await
        .unwrap();
    let body = json_body(response).await;
    assert_eq!(body["items"][0]["value"], json!("manual"));
    assert_eq!(body["items"][0]["source"], json!("user"));
}

#[tokio::test]
async fn user_cannot_write_tenant_scope_without_permission() {
    let response = app(&[])
        .oneshot(put(
            "/api/config/apps/demo",
            "good",
            json!({
                "scope": "tenant",
                "entries": [{ "key": "app.demo.mode", "value": "assist" }]
            }),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}
