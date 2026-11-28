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
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use crate::manifest_registry::{ManifestBundle, ManifestRegistry};

/// 路由状态。
#[derive(Clone)]
pub struct ManifestHttpState {
    /// 注册表；装配层持有同一个实例。
    pub registry: Arc<RwLock<ManifestRegistry>>,
}

impl ManifestHttpState {
    /// 构造。
    pub fn new(registry: Arc<RwLock<ManifestRegistry>>) -> Self {
        Self { registry }
    }
}

/// 构造路由。
pub fn router(state: ManifestHttpState) -> Router {
    Router::new()
        .route("/api/apps/{app_id}/admin", get(get_admin))
        .route(
            "/api/apps/{app_id}/manifest",
            get(get_manifest).put(put_manifest),
        )
        .route("/api/apps/{app_id}/manifest/activate", post(activate))
        .with_state(state)
}

async fn get_admin(State(state): State<ManifestHttpState>, Path(app_id): Path<String>) -> Response {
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
    let mut registry = state.registry.write().unwrap_or_else(|e| e.into_inner());
    match registry.publish(bundle) {
        Ok(change) => (
            StatusCode::OK,
            Json(json!({
                "version": change.version,
                "action": change.action.as_str(),
                "revision": change.revision,
                "issues": change.issues,
            })),
        )
            .into_response(),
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
    let mut registry = state.registry.write().unwrap_or_else(|e| e.into_inner());
    match registry.activate(&app_id, &body.version) {
        Ok(change) => (
            StatusCode::OK,
            Json(json!({
                "appId": change.app_id,
                "version": change.version,
                "action": change.action.as_str(),
                "revision": change.revision,
                "previous": change.previous,
            })),
        )
            .into_response(),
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

    fn app() -> Router {
        router(ManifestHttpState::new(Arc::new(RwLock::new(
            ManifestRegistry::default(),
        ))))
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
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json")
            .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
            .unwrap();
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
}
