//! 审计接收的 HTTP 端点（契约 §8.3）。
//!
//! `POST /api/audit/ingest`：批量接收事件，返回 accepted / duplicates / rejected。
//!
//! # 入链
//!
//! 状态里注入 [`AuditSink`] 时，接收成功的事件会**逐条写入审计链**；
//! 未注入时只做接收与校验（开发期装配）。写链失败的语义按契约 D157 处理：
//! 返回 `500 AUDIT_SINK_UNAVAILABLE`，并把**失败及其之后**的事件从幂等窗口
//! 释放，允许模块端重试；已入链的部分保留占用，重试会被判为重复而不会重复入链。

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use platform_core::context::RequestContext;
use platform_core::extension::audit::AuditSink;
use serde::Deserialize;
use serde_json::json;

use crate::audit_bridge::record_one;
use crate::audit_ingest::{AuditEvent, AuditIngestService, IngestError, IngestResult};

/// 路由状态。
#[derive(Clone)]
pub struct AuditHttpState {
    /// 接收服务（持有幂等窗口）。
    pub service: Arc<AuditIngestService>,
    /// 审计链写入槽；`None` 表示只接收不落链。
    pub sink: Option<Arc<dyn AuditSink>>,
}

impl AuditHttpState {
    /// 构造（不注入审计链）。
    pub fn new(service: Arc<AuditIngestService>) -> Self {
        Self {
            service,
            sink: None,
        }
    }

    /// 注入审计链写入槽。
    pub fn with_sink(mut self, sink: Arc<dyn AuditSink>) -> Self {
        self.sink = Some(sink);
        self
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
    let result = match state.service.ingest(body.events) {
        Ok(result) => result,
        Err(err) => return problem(&err, "/api/audit/ingest"),
    };

    if let Some(sink) = &state.sink {
        for (written, event) in result.accepted_events.iter().enumerate() {
            let ctx = RequestContext::new().with_tenant(event.tenant_id.clone());
            if let Err(detail) = record_one(sink.as_ref(), &ctx, event).await {
                // 失败及其之后的事件退回幂等窗口，模块端可原样重试。
                let start = written.min(result.accepted.len());
                state.service.forget(&result.accepted[start..]);
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({
                        "type": "https://errors.base.example/audit_sink_unavailable",
                        "title": "AUDIT_SINK_UNAVAILABLE",
                        "status": StatusCode::INTERNAL_SERVER_ERROR.as_u16(),
                        "detail": detail,
                        "instance": "/api/audit/ingest",
                        "code": "AUDIT_SINK_UNAVAILABLE",
                        "trace_id": event.trace_id,
                    })),
                )
                    .into_response();
            }
        }
    }

    accepted(&result)
}

fn accepted(result: &IngestResult) -> Response {
    (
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
        .into_response()
}

fn problem(err: &IngestError, instance: &str) -> Response {
    let body = json!({
        "type": format!("https://errors.base.example/{}", err.code.to_ascii_lowercase()),
        "title": err.code,
        "status": StatusCode::BAD_REQUEST.as_u16(),
        "detail": err.message,
        "instance": instance,
        "code": err.code,
        "trace_id": "",
    });
    (StatusCode::BAD_REQUEST, Json(body)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    use axum::body::Body;
    use axum::http::Request;
    use platform_core::extension::audit::{AuditError, AuditEvent as CoreAuditEvent, BoxFuture};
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
            "action": "demo.config.update",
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

    /// 记录写入动作的 sink。
    struct RecordingSink {
        actions: Mutex<Vec<String>>,
    }

    impl RecordingSink {
        fn arc() -> Arc<Self> {
            Arc::new(Self {
                actions: Mutex::new(Vec::new()),
            })
        }
    }

    impl AuditSink for RecordingSink {
        fn record<'a>(
            &'a self,
            _ctx: &'a RequestContext,
            event: &'a CoreAuditEvent,
        ) -> BoxFuture<'a, Result<(), AuditError>> {
            Box::pin(async move {
                self.actions.lock().unwrap().push(event.action.clone());
                Ok(())
            })
        }
    }

    /// 总是失败的 sink。
    struct FailingSink {
        attempts: Mutex<usize>,
    }

    impl AuditSink for FailingSink {
        fn record<'a>(
            &'a self,
            _ctx: &'a RequestContext,
            _event: &'a CoreAuditEvent,
        ) -> BoxFuture<'a, Result<(), AuditError>> {
            Box::pin(async move {
                *self.attempts.lock().unwrap() += 1;
                Err(AuditError::SinkUnavailable {
                    reason: "audit db down".into(),
                })
            })
        }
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

    #[tokio::test]
    async fn writes_accepted_events_to_sink() {
        let service = Arc::new(AuditIngestService::default());
        let sink = RecordingSink::arc();
        let app = router(AuditHttpState::new(service).with_sink(sink.clone()));

        let (status, body) = post(
            app,
            serde_json::json!({"events": [event("e1"), event("e2")]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["accepted"], serde_json::json!(["e1", "e2"]));
        assert_eq!(
            *sink.actions.lock().unwrap(),
            vec!["demo.config.update".to_string(), "demo.config.update".to_string()]
        );
    }

    #[tokio::test]
    async fn sink_failure_returns_500_and_releases_window() {
        let service = Arc::new(AuditIngestService::default());
        let failing = Arc::new(FailingSink {
            attempts: Mutex::new(0),
        });
        let app = router(AuditHttpState::new(service.clone()).with_sink(failing.clone()));

        let (status, body) = post(
            app,
            serde_json::json!({"events": [event("e1"), event("e2")]}),
        )
        .await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(body["code"], "AUDIT_SINK_UNAVAILABLE");
        // 第一条就失败 → 不再继续尝试后面的。
        assert_eq!(*failing.attempts.lock().unwrap(), 1);

        // 换可用的 sink 重试同一批：窗口已回退，必须重新接受而不是判重复。
        let sink = RecordingSink::arc();
        let app = router(AuditHttpState::new(service).with_sink(sink.clone()));
        let (status, body) = post(
            app,
            serde_json::json!({"events": [event("e1"), event("e2")]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["accepted"], serde_json::json!(["e1", "e2"]));
        assert_eq!(sink.actions.lock().unwrap().len(), 2);
    }
}
