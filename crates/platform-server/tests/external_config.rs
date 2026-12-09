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
use platform_external::app_token::{AppTokenService, TokenRow, TokenStatus, TokenStore};
use platform_external::audit_ingest::AuditIngestService;
use platform_external::config::{ConfigDescriptor, ConfigScope};
use platform_external::manifest_registry::ManifestRegistry;
use platform_external::service_limit::ServiceRateLimiter;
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

/// 权限缓存刷新：测试里不需要真刷新。
struct AlwaysFresh;

impl platform_core::extension::permission::PermissionRefresher for AlwaysFresh {
    fn ensure_fresh<'a>(
        &'a self,
        _ctx: &'a RequestContext,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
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
            manifests: Arc::new(std::sync::RwLock::new(ManifestRegistry::new(vec![
                "1.0".to_string(),
            ]))),
            events: Arc::new(EventBus::default()),
            audit: Arc::new(AuditIngestService::default()),
            tokens: Arc::new(AppTokenService::new(Arc::new(MemoryTokenStore::default()))),
            checker: Arc::new(FakeChecker {
                granted: granted.to_vec(),
            }),
            verifier: Arc::new(FakeVerifier),
            refresher: Arc::new(AlwaysFresh),
            manifest_store: None,
            audit_sink: Arc::new(NoopAudit),
            rate_limiter: None,
            registrar: None,
            config_store: None,
            event_outbox: None,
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

#[derive(Default)]
struct MemoryTokenStore {
    rows: std::sync::Mutex<Vec<TokenRow>>,
}

impl TokenStore for MemoryTokenStore {
    fn find<'a>(
        &'a self,
        app_id: &'a str,
        token_id: &'a str,
    ) -> BoxFuture<'a, Result<Option<TokenRow>, String>> {
        Box::pin(async move {
            Ok(self
                .rows
                .lock()
                .unwrap()
                .iter()
                .find(|row| row.app_id == app_id && row.token_id == token_id)
                .cloned())
        })
    }

    fn insert<'a>(&'a self, row: &'a TokenRow) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.rows.lock().unwrap().push(row.clone());
            Ok(())
        })
    }

    fn revoke<'a>(
        &'a self,
        app_id: &'a str,
        token_id: &'a str,
    ) -> BoxFuture<'a, Result<bool, String>> {
        Box::pin(async move {
            let mut rows = self.rows.lock().unwrap();
            let mut hit = false;
            for row in rows.iter_mut() {
                if row.app_id == app_id
                    && row.token_id == token_id
                    && row.status == TokenStatus::Active
                {
                    row.status = TokenStatus::Revoked;
                    hit = true;
                }
            }
            Ok(hit)
        })
    }

    fn list<'a>(&'a self, app_id: &'a str) -> BoxFuture<'a, Result<Vec<TokenRow>, String>> {
        Box::pin(async move {
            Ok(self
                .rows
                .lock()
                .unwrap()
                .iter()
                .filter(|row| row.app_id == app_id)
                .cloned()
                .collect())
        })
    }
}

/// 带共享令牌服务的装配，便于先签令牌再打服务侧端点。
fn service_app() -> (Router, Arc<AppTokenService>) {
    let tokens = Arc::new(AppTokenService::new(Arc::new(MemoryTokenStore::default())));
    let app = mount(
        Router::new(),
        ExternalDeps {
            config: config_service(),
            manifests: Arc::new(std::sync::RwLock::new(ManifestRegistry::new(vec![
                "1.0".to_string(),
            ]))),
            events: Arc::new(EventBus::default()),
            audit: Arc::new(AuditIngestService::default()),
            tokens: tokens.clone(),
            checker: Arc::new(FakeChecker { granted: vec![] }),
            verifier: Arc::new(FakeVerifier),
            refresher: Arc::new(AlwaysFresh),
            manifest_store: None,
            audit_sink: Arc::new(NoopAudit),
            rate_limiter: None,
            registrar: None,
            config_store: None,
            event_outbox: None,
        },
    );
    (app, tokens)
}

fn service_get(uri: &str, token: &str) -> Request<Body> {
    Request::builder()
        .uri(uri)
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap()
}

#[tokio::test]
async fn service_token_authorizes_its_own_app() {
    let (router, tokens) = service_app();
    let issued = tokens.issue("demo", None).await.unwrap();

    // 事件长轮询：1 秒超时，没有事件 → 204（说明已经过认证进入 handler）。
    let response = router
        .clone()
        .oneshot(service_get("/api/apps/demo/events?wait=1", &issued.token))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn service_token_cannot_touch_another_app() {
    let (router, tokens) = service_app();
    let issued = tokens.issue("demo", None).await.unwrap();

    let response = router
        .oneshot(service_get("/api/apps/other/events?wait=1", &issued.token))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn service_endpoints_reject_user_token() {
    let (router, _tokens) = service_app();
    let response = router
        .oneshot(service_get("/api/apps/demo/events?wait=1", "good"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn service_endpoints_reject_missing_token() {
    let (router, _tokens) = service_app();
    let response = router
        .oneshot(
            Request::builder()
                .uri("/api/apps/demo/events?wait=1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

/// 永远拒绝的限流器。
struct DenyLimiter;

impl ServiceRateLimiter for DenyLimiter {
    fn allow<'a>(&'a self, _app_id: &'a str, _operation: &'a str) -> BoxFuture<'a, bool> {
        Box::pin(async { false })
    }
}

const HOT_MANIFEST: &str = r#"{
  "id": "hot",
  "name": "Hot",
  "version": "1.0.0",
  "capabilities": ["manifest", "config", "admin-ui"],
  "permissions": [],
  "menus": [],
  "config": {
    "app.hot.flag": {
      "type": "boolean",
      "scopes": ["tenant"],
      "labelKey": "hot.flag",
      "default": true
    },
    "app.hot.label": {
      "type": "string",
      "scopes": ["tenant"],
      "labelKey": "hot.label",
      "default": "hot"
    }
  },
  "admin": {
    "version": "1.1",
    "pages": [
      {
        "id": "settings",
        "placement": "app",
        "title": "Settings",
        "sections": [
          {
            "component": "form",
            "title": "General",
            "source": {"type": "config", "scope": "tenant"},
            "fields": [{"key": "app.hot.label", "label": "Label", "type": "text"}]
          }
        ]
      }
    ]
  },
  "runtime": {
    "kind": "remote",
    "baseUrl": "https://hot.example.com",
    "contract": "1.0",
    "reachability": "bidirectional"
  }
}"#;

fn hot_app(limiter: Option<Arc<dyn ServiceRateLimiter>>) -> (Router, Arc<AppTokenService>) {
    let tokens = Arc::new(AppTokenService::new(Arc::new(MemoryTokenStore::default())));
    let app = mount(
        Router::new(),
        ExternalDeps {
            // 启动时还没有任何描述符：热更新测试从这里开始。
            config: Arc::new(AppConfigService::new(BTreeMap::new())),
            manifests: Arc::new(std::sync::RwLock::new(ManifestRegistry::new(vec![
                "1.0".to_string(),
            ]))),
            events: Arc::new(EventBus::default()),
            audit: Arc::new(AuditIngestService::default()),
            tokens: tokens.clone(),
            checker: Arc::new(FakeChecker {
                granted: vec!["hot:config:read"],
            }),
            verifier: Arc::new(FakeVerifier),
            refresher: Arc::new(AlwaysFresh),
            manifest_store: None,
            audit_sink: Arc::new(NoopAudit),
            rate_limiter: limiter,
            registrar: None,
            config_store: None,
            event_outbox: None,
        },
    );
    (app, tokens)
}

fn service_request(method: &str, uri: &str, token: &str, body: Option<Value>) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
        .unwrap()
}

#[tokio::test]
async fn manifest_activation_refreshes_config_descriptors() {
    let (router, tokens) = hot_app(None);
    let service_token = tokens.issue("hot", None).await.unwrap().token;

    // 激活前：这个应用没有任何声明的键。
    let body = json_body(
        router
            .clone()
            .oneshot(get("/api/config/apps/hot", Some("good")))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(body["items"].as_array().unwrap().len(), 0);

    let bundle = json!({
        "appId": "hot",
        "version": "1.0.0",
        "contract": "1.0",
        "contentHash": "h-hot",
        "manifest": serde_json::from_str::<Value>(HOT_MANIFEST).unwrap()
    });
    let response = router
        .clone()
        .oneshot(service_request(
            "PUT",
            "/api/apps/hot/manifest",
            &service_token,
            Some(bundle),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let response = router
        .clone()
        .oneshot(service_request(
            "POST",
            "/api/apps/hot/manifest/activate",
            &service_token,
            Some(json!({"version": "1.0.0"})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    // 激活后：不用重启，描述符已经换了。
    let body = json_body(
        router
            .oneshot(get("/api/config/apps/hot", Some("good")))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(body["items"][0]["key"], json!("app.hot.flag"));
    assert_eq!(body["items"][0]["value"], json!(true));
    assert_eq!(body["items"][0]["source"], json!("default"));
}

#[tokio::test]
async fn rate_limiter_blocks_service_calls_with_429() {
    let (router, tokens) = hot_app(Some(Arc::new(DenyLimiter)));
    let service_token = tokens.issue("hot", None).await.unwrap().token;

    let response = router
        .oneshot(service_request(
            "GET",
            "/api/apps/hot/events?wait=1",
            &service_token,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn admin_spec_is_readable_with_user_token() {
    let (router, tokens) = hot_app(None);
    let service_token = tokens.issue("hot", None).await.unwrap().token;

    let bundle = json!({
        "appId": "hot",
        "version": "1.0.0",
        "contract": "1.0",
        "contentHash": "h-hot",
        "manifest": serde_json::from_str::<Value>(HOT_MANIFEST).unwrap()
    });
    router
        .clone()
        .oneshot(service_request(
            "PUT",
            "/api/apps/hot/manifest",
            &service_token,
            Some(bundle),
        ))
        .await
        .unwrap();
    router
        .clone()
        .oneshot(service_request(
            "POST",
            "/api/apps/hot/manifest/activate",
            &service_token,
            Some(json!({"version": "1.0.0"})),
        ))
        .await
        .unwrap();

    // 前端就是这么读的：用户令牌 + <appId>:config:read。
    let body = json_body(
        router
            .oneshot(get("/api/apps/hot/admin", Some("good")))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(body["pages"][0]["placement"], json!("app"));
    assert_eq!(body["pages"][0]["id"], json!("settings"));
}

#[tokio::test]
async fn admin_spec_requires_user_token() {
    let (router, _tokens) = hot_app(None);
    let response = router
        .oneshot(get("/api/apps/hot/admin", None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn service_token_reads_tenant_level_config() {
    let (router, tokens) = service_app();
    let token = tokens.issue("demo", None).await.unwrap().token;

    let response = router
        .oneshot(service_get("/api/config/apps/demo?tenantId=t1", &token))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert_eq!(body["items"][0]["key"], json!("app.demo.mode"));
    assert_eq!(body["items"][0]["value"], json!("guide"));
    assert_eq!(body["items"][0]["source"], json!("default"));
}

#[tokio::test]
async fn service_token_reads_user_level_config() {
    let (router, tokens) = service_app();
    let token = tokens.issue("demo", None).await.unwrap().token;

    let response = router
        .oneshot(service_get(
            "/api/config/apps/demo/users/u9?tenantId=t1",
            &token,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn service_token_read_requires_tenant_id() {
    let (router, tokens) = service_app();
    let token = tokens.issue("demo", None).await.unwrap().token;

    let response = router
        .oneshot(service_get("/api/config/apps/demo", &token))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = json_body(response).await;
    assert_eq!(body["code"], json!("CONFIG_TARGET_INVALID"));
}

#[tokio::test]
async fn service_token_cannot_write_config() {
    let (router, tokens) = service_app();
    let token = tokens.issue("demo", None).await.unwrap().token;

    let response = router
        .oneshot(service_request(
            "PUT",
            "/api/config/apps/demo",
            &token,
            Some(json!({
                "scope": "tenant",
                "entries": [{ "key": "app.demo.mode", "value": "assist" }]
            })),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn service_token_cannot_read_other_app_config() {
    let (router, tokens) = service_app();
    let token = tokens.issue("demo", None).await.unwrap().token;

    let response = router
        .oneshot(service_get("/api/config/apps/other?tenantId=t1", &token))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

struct RecordingRegistrar {
    calls: std::sync::Mutex<Vec<(String, Vec<String>)>>,
}

impl RecordingRegistrar {
    fn arc() -> Arc<Self> {
        Arc::new(Self {
            calls: std::sync::Mutex::new(Vec::new()),
        })
    }
}

impl platform_external::PermissionRegistrar for RecordingRegistrar {
    fn register<'a>(
        &'a self,
        app_id: &'a str,
        codes: &'a [String],
    ) -> BoxFuture<'a, Result<usize, String>> {
        Box::pin(async move {
            self.calls
                .lock()
                .unwrap()
                .push((app_id.to_string(), codes.to_vec()));
            Ok(codes.len())
        })
    }
}

#[tokio::test]
async fn manifest_activation_registers_builtin_permissions() {
    let registrar = RecordingRegistrar::arc();
    let tokens = Arc::new(AppTokenService::new(Arc::new(MemoryTokenStore::default())));
    let router = mount(
        Router::new(),
        ExternalDeps {
            config: Arc::new(AppConfigService::new(BTreeMap::new())),
            manifests: Arc::new(std::sync::RwLock::new(ManifestRegistry::new(vec![
                "1.0".to_string(),
            ]))),
            events: Arc::new(EventBus::default()),
            audit: Arc::new(AuditIngestService::default()),
            tokens: tokens.clone(),
            checker: Arc::new(FakeChecker { granted: vec![] }),
            verifier: Arc::new(FakeVerifier),
            refresher: Arc::new(AlwaysFresh),
            manifest_store: None,
            audit_sink: Arc::new(NoopAudit),
            rate_limiter: None,
            registrar: Some(registrar.clone()),
            config_store: None,
            event_outbox: None,
        },
    );

    let service_token = tokens.issue("hot", None).await.unwrap().token;
    let bundle = json!({
        "appId": "hot",
        "version": "1.0.0",
        "contract": "1.0",
        "contentHash": "h-hot",
        "manifest": serde_json::from_str::<Value>(HOT_MANIFEST).unwrap()
    });
    router
        .clone()
        .oneshot(service_request(
            "PUT",
            "/api/apps/hot/manifest",
            &service_token,
            Some(bundle),
        ))
        .await
        .unwrap();
    let response = router
        .oneshot(service_request(
            "POST",
            "/api/apps/hot/manifest/activate",
            &service_token,
            Some(json!({"version": "1.0.0"})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let calls = registrar.calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "hot");
    assert_eq!(
        calls[0].1,
        vec![
            "hot:config:read".to_string(),
            "hot:config:write".to_string()
        ]
    );
}
