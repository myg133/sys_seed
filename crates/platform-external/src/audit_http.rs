//! 审计接收的 HTTP 端点（契约 §8.3）。
//!
//! `POST /api/audit/ingest`：批量接收事件，返回 accepted / duplicates / rejected。
//! 入链由装配层在接收之后调用 `platform-audit` 完成；本模块只负责接收与校验。

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use crate::audit_ingest::{AuditEvent, AuditIngestService};

/// 路由状态。
#[derive(Clone)]
pub struct AuditHttpState {
    /// 接收服务（持有幂等窗口）。
    pub service: Arc<AuditIngestService>,
}

impl AuditHttpState {
    /// 构造。
    pub fn new(service: Arc<AuditIngestService>) -> Self {
        Self { service }
    }
}

/// 构造路由。
pub fn router(state: AuditHttpState) -> Router {
    Router::new()
        .route("/api/audit/ingest", post(ingest))
        .with_state(state)
}

#[derive(Debug, Deserialize)]
struct IngestBody {
    events: Vec<AuditEvent>,
}

async fn ingest(State(state): State<AuditHttpState>, Json(body): Json<IngestBody>) -> Response {
    match state.service.ingest(body.events) {
        Ok(result) => (
            StatusCode::OK,
            Json(json!({
                "accepted": result.accepted,
                "duplicates": result.duplicates,
                "rejected": result.rejected.iter().map(|item| json!({
                    "eventId": item.event_id,
                    "code": item.code,
                    "message": item.message,
                })).collect::<Vec<_>>(),
            })),
        )
            .into_response(),
        Err(err) => {
            let body = json!({
                "type": format!("https://errors.base.example/{}", err.code.to_ascii_lowercase()),
                "title": err.code,
                "status": StatusCode::BAD_REQUEST.as_u16(),
                "detail": err.message,
                "instance": "/api/audit/ingest",
                "code": err.code,
                "trace_id": "",
            });
            (StatusCode::BAD_REQUEST, Json(body)).into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    fn app() -> Router {
        router(AuditHttpState::new(Arc::new(AuditIngestService::default())))
    }

    fn event(id: &str) -> serde_json::Value {
        serde_json::json!({
            "eventId": id,
            "occurredAt": "2026-11-28T06:20:11Z",
            "module": "demo",
            "tenantId": "t1",
            "actor": { "type": "user", "userId": "u1" },
            "action": "config.update",
            "resource": { "type": "app", "id": "demo" },
            "result": "success",
            "traceId": "tr1"
        })
    }

    async fn post(app: Router, body: serde_json::Value) -> (StatusCode, serde_json::Value) {
        let request = Request::builder()
            .method("POST")
            .uri("/api/audit/ingest")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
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
    async fn accepts_and_deduplicates() {
        let app = app();
        let (status, body) = post(
            app.clone(),
            serde_json::json!({"events": [event("e1"), event("e2")]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["accepted"], serde_json::json!(["e1", "e2"]));

        let (_, body) = post(app, serde_json::json!({"events": [event("e1")]})).await;
        assert_eq!(body["duplicates"], serde_json::json!(["e1"]));
    }

    #[tokio::test]
    async fn rejects_oversized_batch() {
        let app = app();
        let events: Vec<serde_json::Value> = (0..=100).map(|i| event(&format!("e{i}"))).collect();
        let (status, body) = post(app, serde_json::json!({"events": events})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["code"], "AUDIT_BATCH_TOO_LARGE");
    }
}
