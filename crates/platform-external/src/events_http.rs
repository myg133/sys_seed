//! 事件长轮询端点（契约 §8.4）。
//!
//! `GET /api/apps/{appId}/events?wait=25&since=`：
//! 有事件返回 `200` + `Event`，超时返回 `204`。
//! `wait` 越界按 `[1, 30]` 截断，不报错 —— 轮询端点的可用性优先于参数严格性。

use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;

use crate::events::EventBus;

/// 默认等待秒数（契约默认 25）。
pub const DEFAULT_WAIT_SECS: u64 = 25;
/// 最大等待秒数（契约上限 30）。
pub const MAX_WAIT_SECS: u64 = 30;

/// 路由状态。
#[derive(Clone)]
pub struct EventsHttpState {
    /// 事件总线。
    pub bus: Arc<EventBus>,
}

impl EventsHttpState {
    /// 构造。
    pub fn new(bus: Arc<EventBus>) -> Self {
        Self { bus }
    }
}

/// 构造路由。
pub fn router(state: EventsHttpState) -> Router {
    Router::new()
        .route("/api/apps/{app_id}/events", get(poll))
        .with_state(state)
}

#[derive(Debug, Deserialize)]
struct PollQuery {
    #[serde(default)]
    wait: Option<u64>,
    #[serde(default)]
    since: Option<String>,
}

async fn poll(
    State(state): State<EventsHttpState>,
    Path(app_id): Path<String>,
    Query(query): Query<PollQuery>,
) -> Response {
    let wait = query
        .wait
        .unwrap_or(DEFAULT_WAIT_SECS)
        .clamp(1, MAX_WAIT_SECS);
    match state
        .bus
        .poll(&app_id, query.since.as_deref(), Duration::from_secs(wait))
        .await
    {
        Some(event) => (StatusCode::OK, Json(event)).into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    #[tokio::test]
    async fn returns_event_immediately_when_since_matches() {
        let bus = Arc::new(EventBus::default());
        let first = bus.emit(
            "demo",
            crate::events::EventType::ConfigChanged,
            Some("tenant"),
            Some("t1"),
            None,
            Some("1"),
            vec![],
            None,
            "2026-11-29T00:00:00Z",
        );
        bus.emit(
            "demo",
            crate::events::EventType::AppDisabled,
            Some("platform"),
            None,
            None,
            None,
            vec![],
            None,
            "2026-11-29T00:00:01Z",
        );

        let app = router(EventsHttpState::new(bus));
        let request = Request::builder()
            .uri(format!("/api/apps/demo/events?wait=1&since={}", first.id))
            .body(Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = http_body_util::BodyExt::collect(response.into_body())
            .await
            .unwrap()
            .to_bytes();
        let event: crate::events::ModuleEvent = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(event.kind, crate::events::EventType::AppDisabled);
        assert_eq!(event.id, "demo-2");
    }

    #[tokio::test]
    async fn times_out_with_204() {
        let bus = Arc::new(EventBus::default());
        let app = router(EventsHttpState::new(bus));
        let request = Request::builder()
            .uri("/api/apps/demo/events?wait=1")
            .body(Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }

    #[test]
    fn wait_is_clamped() {
        assert_eq!(0u64.clamp(1, MAX_WAIT_SECS), 1);
        assert_eq!(120u64.clamp(1, MAX_WAIT_SECS), 30);
    }
}
