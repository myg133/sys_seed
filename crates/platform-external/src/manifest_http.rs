//! manifest 注册的 HTTP 端点（契约 §9.11）。
//!
//! | 方法 | 路径 | 用途 |
//! |---|---|---|
//! | GET | `/api/apps/{app_id}/admin` | 当前 active 的管理面描述 |
//! | GET | `/api/apps/{app_id}/manifest` | 当前 active 的 bundle（Pull） |
//! | PUT | `/api/apps/{app_id}/manifest` | 发布新版本（Push） |
//! | POST | `/api/apps/{app_id}/manifest/activate` | 激活版本 |

use std::sync::{Arc, RwLock};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use serde::Deserialize;
use serde_json::json;

use platform_core::extension::audit::BoxFuture;

use crate::http::{Caller, ConfigAuthorizer};
use crate::manifest::Issue;
use crate::manifest_registry::{ManifestAction, ManifestBundle, ManifestRegistry, ManifestStatus};
use crate::manifest_store::PgManifestStore;

/// manifest 激活后的回调（装配层用来刷新配置描述符）。
///
/// 为什么不让 handler 直接改配置服务：`manifest_http` 只认注册表，
/// 让它去认识 `AppConfigService` 会把两个模块耦在一起。
pub trait ManifestListener: Send + Sync {
    /// 某个应用激活了新版本。
    fn activated<'a>(&'a self, app_id: &'a str) -> BoxFuture<'a, ()>;
}

/// 路由状态。
#[derive(Clone)]
pub struct ManifestHttpState {
    /// 注册表；装配层持有同一个实例。
    pub registry: Arc<RwLock<ManifestRegistry>>,
    /// 激活回调。
    pub listener: Option<Arc<dyn ManifestListener>>,
    /// `admin` 描述的读权限（前端用用户令牌读）。
    pub authorizer: Option<Arc<dyn ConfigAuthorizer>>,
    /// 持久化层。注入后 `activate` 会回查数据库 ——
    /// 否则「库里已发布、但本进程没装载」的版本永远激活不了
    /// （工作台注册应用时生成的 manifest 草稿就是这种情况）。
    pub store: Option<Arc<PgManifestStore>>,
}

impl ManifestHttpState {
    /// 构造。
    pub fn new(registry: Arc<RwLock<ManifestRegistry>>) -> Self {
        Self {
            registry,
            listener: None,
            authorizer: None,
            store: None,
        }
    }

    /// 注入激活回调。
    pub fn with_listener(mut self, listener: Arc<dyn ManifestListener>) -> Self {
        self.listener = Some(listener);
        self
    }

    /// 注入 `admin` 描述的读权限判定。
    pub fn with_authorizer(mut self, authorizer: Arc<dyn ConfigAuthorizer>) -> Self {
        self.authorizer = Some(authorizer);
        self
    }

    /// 注入持久化层（`activate` 找不到内存版本时回查数据库）。
    pub fn with_store(mut self, store: Arc<PgManifestStore>) -> Self {
        self.store = Some(store);
        self
    }

    /// 把数据库里该应用的全部版本补进内存注册表（已存在的跳过）。
    async fn hydrate(&self, app_id: &str) {
        let Some(store) = &self.store else {
            return;
        };
        let rows = match store.list(app_id).await {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!(app = %app_id, %error, "从数据库补读 manifest 失败");
                return;
            }
        };
        let mut registry = self.registry.write().unwrap_or_else(|e| e.into_inner());
        for row in rows {
            let known = registry
                .versions(app_id)
                .iter()
                .any(|version| version.bundle.version == row.bundle.version);
            if known {
                continue;
            }
            let bundle = row.bundle;
            let version = bundle.version.clone();
            if let Err(error) = registry.publish(bundle) {
                tracing::warn!(app = %app_id, %version, %error, "数据库里的 manifest 无法装载");
            }
        }
    }
}

/// 构造路由（**服务令牌**侧）：推 / 拉 / 激活 manifest。
pub fn router(state: ManifestHttpState) -> Router {
    Router::new()
        .route(
            "/api/apps/{app_id}/manifest",
            get(get_manifest).put(put_manifest),
        )
        .route("/api/apps/{app_id}/manifest/activate", post(activate))
        .with_state(state)
}

/// 构造 `admin` 描述路由（**用户令牌**侧）。
///
/// 这份描述是前端渲染管理页用的，不是给模块调的 —— 所以不能挂在服务令牌下，
/// 否则浏览器永远 401。
pub fn admin_router(state: ManifestHttpState) -> Router {
    Router::new()
        .route("/api/apps/{app_id}/admin", get(get_admin))
        .with_state(state)
}

async fn get_admin(
    State(state): State<ManifestHttpState>,
    Extension(caller): Extension<Caller>,
    Path(app_id): Path<String>,
) -> Response {
    if let Some(authorizer) = &state.authorizer {
        if !authorizer.may_read(&caller, &app_id) {
            return problem(
                StatusCode::FORBIDDEN,
                "INSUFFICIENT_PERMISSION",
                format!("missing {app_id}:config:read"),
            );
        }
    }
    let registry = state.registry.read().unwrap_or_else(|e| e.into_inner());
    let Some(active) = registry.active(&app_id) else {
        return problem(
            StatusCode::NOT_FOUND,
            "MANIFEST_NOT_ACTIVE",
            "no active manifest",
        );
    };
    match &active.bundle.manifest.admin {
        Some(admin) => (StatusCode::OK, Json(admin.clone())).into_response(),
        None => problem(
            StatusCode::NOT_FOUND,
            "ADMIN_UI_NOT_DECLARED",
            "manifest does not declare admin",
        ),
    }
}

async fn get_manifest(
    State(state): State<ManifestHttpState>,
    Path(app_id): Path<String>,
) -> Response {
    let registry = state.registry.read().unwrap_or_else(|e| e.into_inner());
    let Some(active) = registry.active(&app_id) else {
        return problem(
            StatusCode::NOT_FOUND,
            "MANIFEST_NOT_ACTIVE",
            "no active manifest",
        );
    };
    (
        StatusCode::OK,
        Json(json!({
            "appId": active.bundle.app_id,
            "version": active.bundle.version,
            "contract": active.bundle.contract,
            "contentHash": active.bundle.content_hash,
            "manifest": active.bundle.manifest,
            "status": active.status.as_str(),
        })),
    )
        .into_response()
}

async fn put_manifest(
    State(state): State<ManifestHttpState>,
    Path(app_id): Path<String>,
    Json(mut bundle): Json<ManifestBundle>,
) -> Response {
    if bundle.app_id != app_id {
        return problem(
            StatusCode::BAD_REQUEST,
            "MANIFEST_APP_ID_MISMATCH",
            "path appId does not match body",
        );
    }
    bundle.app_id = app_id;

    // 写锁在块内释放：持久化要 await，持着 `RwLock` 守卫会让 handler 的
    // Future 不再 `Send`（axum 直接拒绝编译）。
    let stored = bundle.clone();
    let outcome = {
        let mut registry = state.registry.write().unwrap_or_else(|e| e.into_inner());
        registry.publish(bundle)
    };

    match outcome {
        Ok(change) => {
            // 只改内存的 manifest 会在重启后消失（启动只从数据库装载）。
            if let Some(store) = &state.store {
                let status = if change.action == ManifestAction::Reject {
                    ManifestStatus::Rejected
                } else {
                    ManifestStatus::Draft
                };
                let issues: Vec<Issue> = change
                    .issues
                    .iter()
                    .map(|text| Issue::error("manifest", text.clone()))
                    .collect();
                if let Err(error) = store.upsert(&stored, status, &issues).await {
                    tracing::warn!(app = %stored.app_id, version = %stored.version, message = %error.message, "manifest 落库失败");
                    return problem(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "MANIFEST_PERSIST_FAILED",
                        error.message,
                    );
                }
            }
            (
                StatusCode::OK,
                Json(json!({
                    "version": change.version,
                    "action": change.action.as_str(),
                    "revision": change.revision,
                    "issues": change.issues,
                })),
            )
                .into_response()
        }
        Err(err) => problem(StatusCode::CONFLICT, err.code, err.message),
    }
}

#[derive(Debug, Deserialize)]
struct ActivateBody {
    version: String,
}

async fn activate(
    State(state): State<ManifestHttpState>,
    Path(app_id): Path<String>,
    Json(body): Json<ActivateBody>,
) -> Response {
    // 内存里没有的版本，先从数据库补 —— 工作台注册应用时生成的草稿就走这条路。
    {
        let known = {
            let registry = state.registry.read().unwrap_or_else(|e| e.into_inner());
            registry
                .versions(&app_id)
                .iter()
                .any(|version| version.bundle.version == body.version)
        };
        if !known {
            state.hydrate(&app_id).await;
        }
    }

    // 锁在块内释放：listener 可能要回读注册表（`active_config`），
    // 持着写锁去调用就是自死锁。
    let outcome = {
        let mut registry = state.registry.write().unwrap_or_else(|e| e.into_inner());
        registry.activate(&app_id, &body.version)
    };

    match outcome {
        Ok(change) => {
            // 激活同样是内存状态机：不写库，重启后这个版本仍是 draft。
            if let Some(store) = &state.store {
                if let Err(error) = store
                    .set_status(&change.app_id, &change.version, ManifestStatus::Active)
                    .await
                {
                    tracing::warn!(app = %change.app_id, version = %change.version, message = %error.message, "manifest 激活状态落库失败");
                }
            }
            if let Some(listener) = &state.listener {
                listener.activated(&change.app_id).await;
            }
            (
                StatusCode::OK,
                Json(json!({
                    "appId": change.app_id,
                    "version": change.version,
                    "action": change.action.as_str(),
                    "revision": change.revision,
                    "previous": change.previous,
                })),
            )
                .into_response()
        }
        Err(err) => problem(StatusCode::BAD_REQUEST, err.code, err.message),
    }
}

fn problem(status: StatusCode, code: &str, detail: impl Into<String>) -> Response {
    let body = json!({
        "type": format!("https://errors.base.example/{}", code.to_ascii_lowercase()),
        "title": code,
        "status": status.as_u16(),
        "detail": detail.into(),
        "instance": "",
        "code": code,
        "trace_id": "",
    });
    (status, Json(body)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest_registry::ManifestRegistry;
    use axum::body::Body;
    use axum::http::Request;
    use serde_json::json;
    use tower::ServiceExt;

    const MANIFEST: &str = r#"{
      "id": "demo",
      "name": "Demo",
      "version": "1.0.0",
      "capabilities": ["manifest", "config", "admin-ui"],
      "permissions": [
        { "code": "demo:config:read", "name": "read", "type": "menu" }
      ],
      "menus": [],
      "config": {
        "app.demo.mode": {
          "type": "string",
          "scopes": ["tenant"],
          "labelKey": "demo.mode",
          "default": "a"
        }
      },
      "runtime": {
        "kind": "remote",
        "baseUrl": "https://demo.example.com",
        "contract": "1.0",
        "reachability": "bidirectional"
      },
      "admin": {
        "version": "1.1",
        "pages": [
          {
            "id": "settings",
            "placement": "app",
            "title": "Settings",
            "sections": [
              { "component": "form", "title": "General",
                "source": { "type": "config", "scope": "tenant" },
                "fields": [{ "key": "app.demo.mode", "label": "Mode", "type": "text" }] }
            ]
          }
        ]
      }
    }"#;

    /// 服务侧 + `admin`（用户侧）合在一起，方便一个测试走完整流程。
    fn app() -> Router {
        let state = ManifestHttpState::new(Arc::new(RwLock::new(ManifestRegistry::default())));
        router(state.clone()).merge(admin_router(state))
    }

    fn admin_app(state: ManifestHttpState) -> Router {
        admin_router(state)
    }

    fn bundle() -> serde_json::Value {
        json!({
            "appId": "demo",
            "version": "1.0.0",
            "contract": "1.0",
            "contentHash": "h1",
            "manifest": serde_json::from_str::<serde_json::Value>(MANIFEST).unwrap()
        })
    }

    async fn send(
        app: Router,
        method: &str,
        uri: &str,
        body: Option<serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json")
            .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
            .unwrap();
        // `admin` 路由要用户身份（`Caller` 由装配层中间件注入）。
        request
            .extensions_mut()
            .insert(Caller::new("t1", Some("u1".into()), vec![]));
        let response = app.oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = http_body_util::BodyExt::collect(response.into_body())
            .await
            .unwrap()
            .to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
        )
    }

    #[tokio::test]
    async fn publish_activate_and_read_admin() {
        let app = app();
        let (status, _) = send(
            app.clone(),
            "PUT",
            "/api/apps/demo/manifest",
            Some(bundle()),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (status, _) = send(app.clone(), "GET", "/api/apps/demo/admin", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "draft is not active yet");

        let (status, _) = send(
            app.clone(),
            "POST",
            "/api/apps/demo/manifest/activate",
            Some(json!({"version": "1.0.0"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (status, body) = send(app.clone(), "GET", "/api/apps/demo/admin", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["pages"][0]["placement"], "app");

        let (status, body) = send(app, "GET", "/api/apps/demo/manifest", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["version"], "1.0.0");
    }

    #[tokio::test]
    async fn path_app_id_must_match_body() {
        let app = app();
        let (status, _) = send(app, "PUT", "/api/apps/other/manifest", Some(bundle())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    struct Recorder {
        hits: std::sync::Mutex<Vec<String>>,
    }

    impl ManifestListener for Recorder {
        fn activated<'a>(&'a self, app_id: &'a str) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                self.hits.lock().unwrap().push(app_id.to_string());
            })
        }
    }

    struct DenyRead;

    impl ConfigAuthorizer for DenyRead {
        fn may_read(&self, _caller: &Caller, _app_id: &str) -> bool {
            false
        }

        fn may_write(
            &self,
            _caller: &Caller,
            _app_id: &str,
            _scope: crate::config::ConfigScope,
            _target_user: Option<&str>,
        ) -> bool {
            false
        }
    }

    #[tokio::test]
    async fn admin_requires_read_permission_when_authorizer_present() {
        let state = ManifestHttpState::new(Arc::new(RwLock::new(ManifestRegistry::default())))
            .with_authorizer(Arc::new(DenyRead));
        let app = admin_app(state);

        // 先走服务侧发布并激活。
        let registry = Arc::new(RwLock::new(ManifestRegistry::default()));
        let _ = registry;
        let (status, _) = send(app.clone(), "GET", "/api/apps/demo/admin", None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn activate_notifies_listener() {
        let recorder = Arc::new(Recorder {
            hits: std::sync::Mutex::new(Vec::new()),
        });
        let app = router(
            ManifestHttpState::new(Arc::new(RwLock::new(ManifestRegistry::default())))
                .with_listener(recorder.clone()),
        );

        send(
            app.clone(),
            "PUT",
            "/api/apps/demo/manifest",
            Some(bundle()),
        )
        .await;
        let (status, _) = send(
            app,
            "POST",
            "/api/apps/demo/manifest/activate",
            Some(json!({"version": "1.0.0"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(*recorder.hits.lock().unwrap(), vec!["demo".to_string()]);
    }
}
