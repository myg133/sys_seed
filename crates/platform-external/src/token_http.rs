//! 服务令牌的管理端点（契约 §4）。
//!
//! | 方法 | 路径 | 用途 |
//! |---|---|---|
//! | GET | `/api/apps/{appId}/tokens` | 列出令牌（不含摘要） |
//! | POST | `/api/apps/{appId}/tokens` | 签发；**明文只在这里返回一次** |
//! | DELETE | `/api/apps/{appId}/tokens/{tokenId}` | 吊销 |
//!
//! 这些端点用**用户令牌** + 管理员权限（能管这个应用的人才能发令牌），
//! 与模块用的 Bearer 服务令牌是两套凭据。

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Json, Router};
use serde::Deserialize;
use serde_json::json;

use crate::app_token::AppTokenService;
use crate::http::Caller;

/// 管理令牌的授权策略（装配层提供）。
pub trait AppAdminAuthorizer: Send + Sync {
    /// 该调用者能否管理这个应用的令牌。
    fn may_manage(&self, caller: &Caller, app_id: &str) -> bool;
}

/// 路由状态。
#[derive(Clone)]
pub struct TokenHttpState {
    /// 令牌服务。
    pub service: Arc<AppTokenService>,
    /// 授权策略；未注入时不额外判权（由装配层中间件保证）。
    pub authorizer: Option<Arc<dyn AppAdminAuthorizer>>,
}

impl TokenHttpState {
    /// 构造。
    pub fn new(service: Arc<AppTokenService>) -> Self {
        Self {
            service,
            authorizer: None,
        }
    }

    /// 注入授权策略。
    pub fn with_authorizer(mut self, authorizer: Arc<dyn AppAdminAuthorizer>) -> Self {
        self.authorizer = Some(authorizer);
        self
    }

    fn denied(&self, caller: &Caller, app_id: &str) -> Option<Response> {
        let authorizer = self.authorizer.as_ref()?;
        if authorizer.may_manage(caller, app_id) {
            None
        } else {
            Some(problem(
                StatusCode::FORBIDDEN,
                "INSUFFICIENT_PERMISSION",
                format!("missing {app_id}:config:write"),
            ))
        }
    }
}

/// 构造路由。
pub fn router(state: TokenHttpState) -> Router {
    Router::new()
        .route("/api/apps/{app_id}/tokens", get(list).post(issue))
        .route(
            "/api/apps/{app_id}/tokens/{token_id}",
            axum::routing::delete(revoke),
        )
        .with_state(state)
}

#[derive(Debug, Deserialize)]
struct IssueBody {
    #[serde(default)]
    label: Option<String>,
}

async fn list(
    State(state): State<TokenHttpState>,
    Extension(caller): Extension<Caller>,
    Path(app_id): Path<String>,
) -> Response {
    if let Some(response) = state.denied(&caller, &app_id) {
        return response;
    }
    match state.service.list(&app_id).await {
        Ok(rows) => (
            StatusCode::OK,
            Json(json!({
                "tokens": rows.iter().map(|row| json!({
                    "tokenId": row.token_id,
                    "label": row.label,
                    "status": row.status.as_str(),
                })).collect::<Vec<_>>(),
            })),
        )
            .into_response(),
        Err(error) => internal(error),
    }
}

async fn issue(
    State(state): State<TokenHttpState>,
    Extension(caller): Extension<Caller>,
    Path(app_id): Path<String>,
    body: Option<Json<IssueBody>>,
) -> Response {
    if let Some(response) = state.denied(&caller, &app_id) {
        return response;
    }
    let label = body.and_then(|Json(body)| body.label);
    match state.service.issue(&app_id, label.as_deref()).await {
        Ok(issued) => (
            StatusCode::OK,
            Json(json!({
                "token": issued.token,
                "tokenId": issued.token_id,
                "appId": issued.app_id,
            })),
        )
            .into_response(),
        Err(error) => problem(StatusCode::BAD_REQUEST, "TOKEN_ISSUE_FAILED", error),
    }
}

async fn revoke(
    State(state): State<TokenHttpState>,
    Extension(caller): Extension<Caller>,
    Path((app_id, token_id)): Path<(String, String)>,
) -> Response {
    if let Some(response) = state.denied(&caller, &app_id) {
        return response;
    }
    match state.service.revoke(&app_id, &token_id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => problem(
            StatusCode::NOT_FOUND,
            "RESOURCE_NOT_FOUND",
            "token not found or already revoked",
        ),
        Err(error) => internal(error),
    }
}

fn internal(detail: String) -> Response {
    problem(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", detail)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_token::{TokenRow, TokenStatus, TokenStore};
    use platform_core::extension::audit::BoxFuture;

    use axum::body::Body;
    use axum::http::Request;
    use std::sync::Mutex;
    use tower::ServiceExt;

    #[derive(Default)]
    struct MemoryStore {
        rows: Mutex<Vec<TokenRow>>,
    }

    impl TokenStore for MemoryStore {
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

    struct DenyAll;

    impl AppAdminAuthorizer for DenyAll {
        fn may_manage(&self, _caller: &Caller, _app_id: &str) -> bool {
            false
        }
    }

    fn app(authorizer: Option<Arc<dyn AppAdminAuthorizer>>) -> Router {
        let service = Arc::new(AppTokenService::new(Arc::new(MemoryStore::default())));
        let mut state = TokenHttpState::new(service);
        if let Some(authorizer) = authorizer {
            state = state.with_authorizer(authorizer);
        }
        router(state)
    }

    fn caller() -> Caller {
        Caller::new("t1", Some("admin".into()), vec![])
    }

    async fn send(app: Router, mut request: Request<Body>) -> (StatusCode, serde_json::Value) {
        request.extensions_mut().insert(caller());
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
    async fn issue_then_list_hides_digest() {
        let app = app(None);
        let (status, body) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri("/api/apps/demo/tokens")
                .header("content-type", "application/json")
                .body(Body::from(json!({"label": "ci"}).to_string()))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(body["token"].as_str().unwrap().starts_with("sat.demo."));

        let (status, body) = send(
            app,
            Request::builder()
                .uri("/api/apps/demo/tokens")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["tokens"][0]["label"], json!("ci"));
        assert!(body["tokens"][0].get("digest").is_none());
    }

    #[tokio::test]
    async fn revoke_then_revoke_again_is_404() {
        let app = app(None);
        let (_, body) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri("/api/apps/demo/tokens")
                .header("content-type", "application/json")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await;
        let token_id = body["tokenId"].as_str().unwrap().to_string();

        let uri = format!("/api/apps/demo/tokens/{token_id}");
        let (status, _) = send(
            app.clone(),
            Request::builder()
                .method("DELETE")
                .uri(&uri)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);

        let (status, _) = send(
            app,
            Request::builder()
                .method("DELETE")
                .uri(&uri)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn authorizer_blocks_issue() {
        let app = app(Some(Arc::new(DenyAll)));
        let (status, _) = send(
            app,
            Request::builder()
                .method("POST")
                .uri("/api/apps/demo/tokens")
                .header("content-type", "application/json")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
}
