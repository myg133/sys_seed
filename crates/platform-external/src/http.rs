//! 应用配置的 HTTP 端点（可选 feature `http`）。
//!
//! 契约：§9.6（查询）、§9.7（写入）。
//!
//! # 认证与权限不在这里
//!
//! 装配层负责验签/令牌、租户解析与权限判定，然后把 [`Caller`] 放进请求扩展。
//! 本模块只消费它：没有 `Caller` 一律 401，不从 query/header 猜身份。
//!
//! # 路由
//!
//! | 方法 | 路径 | 用途 |
//! |---|---|---|
//! | GET | `/api/config/apps/{app_id}` | 租户级有效值 |
//! | GET | `/api/config/apps/{app_id}/users/{user_id}` | 用户级有效值 |
//! | PUT | `/api/config/apps/{app_id}` | 写入（scope 由 body 指定） |

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app_config::{AppConfigService, ConfigTarget};
use crate::config::ConfigScope;
use crate::events::{EventBus, EventType};

pub use crate::gateway::Caller;

/// Router 状态。
#[derive(Clone)]
pub struct AppConfigState {
    /// 配置服务。
    pub service: Arc<AppConfigService>,
    /// 事件总线；注入后写入成功会通知模块。
    pub bus: Option<Arc<EventBus>>,
}

impl AppConfigState {
    /// 构造。
    pub fn new(service: Arc<AppConfigService>) -> Self {
        Self { service, bus: None }
    }

    /// 注入事件总线：写入成功自动发 `config.changed` / `config.user.changed`。
    pub fn with_bus(mut self, bus: Arc<EventBus>) -> Self {
        self.bus = Some(bus);
        self
    }
}

/// 构造路由。
pub fn router(state: AppConfigState) -> Router {
    Router::new()
        .route(
            "/api/config/apps/{app_id}",
            get(get_effective).put(put_entries),
        )
        .route(
            "/api/config/apps/{app_id}/users/{user_id}",
            get(get_user_effective),
        )
        .with_state(state)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EffectiveQuery {
    #[serde(default)]
    scope: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WriteBody {
    scope: String,
    #[serde(default)]
    tenant_id: Option<String>,
    #[serde(default)]
    user_id: Option<String>,
    entries: Vec<Entry>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    key: String,
    value: Value,
}

async fn get_effective(
    State(state): State<AppConfigState>,
    Extension(caller): Extension<Caller>,
    Path(app_id): Path<String>,
    Query(query): Query<EffectiveQuery>,
) -> Response {
    if query.scope.as_deref().is_some_and(|s| s != "effective") {
        return problem(
            StatusCode::BAD_REQUEST,
            "INVALID_SCOPE",
            "only scope=effective is supported",
        );
    }
    let target = ConfigTarget::new(app_id, caller.tenant_id);
    let config = state.service.effective(&target);
    (
        StatusCode::OK,
        [
            (
                "cache-control",
                format!("private, max-age={}", config.ttl.as_secs()),
            ),
            ("x-base-config-ttl", config.ttl.as_secs().to_string()),
        ],
        Json(config_json(config)),
    )
        .into_response()
}

async fn get_user_effective(
    State(state): State<AppConfigState>,
    Extension(caller): Extension<Caller>,
    Path((app_id, user_id)): Path<(String, String)>,
) -> Response {
    let target = ConfigTarget::new(app_id, caller.tenant_id).with_user(user_id);
    let config = state.service.effective(&target);
    (
        StatusCode::OK,
        [
            (
                "cache-control",
                format!("private, max-age={}", config.ttl.as_secs()),
            ),
            ("x-base-config-ttl", config.ttl.as_secs().to_string()),
        ],
        Json(config_json(config)),
    )
        .into_response()
}

async fn put_entries(
    State(state): State<AppConfigState>,
    Extension(caller): Extension<Caller>,
    Path(app_id): Path<String>,
    Json(body): Json<WriteBody>,
) -> Response {
    let scope = match body.scope.as_str() {
        "platform" => ConfigScope::Platform,
        "tenant" => ConfigScope::Tenant,
        "user" => ConfigScope::User,
        other => {
            return problem(
                StatusCode::BAD_REQUEST,
                "CONFIG_SCOPE_NOT_ALLOWED",
                format!("unknown scope {other}"),
            );
        }
    };

    // 租户只能来自认证上下文；body 的 tenantId 只允许与之一致（防越权）。
    if body
        .tenant_id
        .as_deref()
        .is_some_and(|tenant| tenant != caller.tenant_id)
    {
        return problem(
            StatusCode::FORBIDDEN,
            "INSUFFICIENT_PERMISSION",
            "tenant mismatch",
        );
    }

    let mut target = ConfigTarget::new(app_id, caller.tenant_id.clone());
    if scope == ConfigScope::User {
        let Some(user) = body.user_id.clone().or(caller.user_id.clone()) else {
            return problem(
                StatusCode::BAD_REQUEST,
                "CONFIG_TARGET_INVALID",
                "user scope requires a user",
            );
        };
        target = target.with_user(user);
    }

    let entries: Vec<(String, Value)> = body
        .entries
        .into_iter()
        .map(|entry| (entry.key, entry.value))
        .collect();

    match state.service.write(&target, scope, &entries) {
        Ok(change) => {
            if let Some(bus) = &state.bus {
                let kind = if change.scope == ConfigScope::User {
                    EventType::ConfigUserChanged
                } else {
                    EventType::ConfigChanged
                };
                bus.emit(
                    &change.target.app_id,
                    kind,
                    Some(change.scope.as_str()),
                    Some(&change.target.tenant_id),
                    change.target.user_id.as_deref(),
                    Some(&change.revision.to_string()),
                    change.changed_keys.clone(),
                    None,
                    now_utc(),
                );
            }
            (
                StatusCode::OK,
                Json(json!({
                    "revision": change.revision,
                    "scope": change.scope.as_str(),
                    "changedKeys": change.changed_keys,
                })),
            )
                .into_response()
        }
        Err(err) => problem(StatusCode::BAD_REQUEST, err.code, err.message),
    }
}

/// 当前 UTC 时间（RFC 3339，微秒精度）。
fn now_utc() -> String {
    platform_core::extension::audit::format_timestamp_micros_utc(&time::OffsetDateTime::now_utc())
}

fn config_json(config: crate::app_config::EffectiveConfig) -> Value {
    let items: Vec<Value> = config
        .items
        .into_iter()
        .map(|(key, item)| {
            json!({
                "key": key,
                "value": item.value,
                "source": item.source.as_str(),
            })
        })
        .collect();
    json!({ "revision": config.revision, "items": items })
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
    use crate::config::ConfigDescriptor;
    use axum::body::Body;
    use axum::http::Request;
    use serde_json::json;
    use std::collections::BTreeMap;
    use tower::ServiceExt;

    fn service() -> Arc<AppConfigService> {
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

    fn app() -> Router {
        router(AppConfigState::new(service()))
    }

    async fn get(app: Router, uri: &str, caller: Caller) -> (StatusCode, Value) {
        let response = app
            .oneshot(
                Request::builder()
                    .uri(uri)
                    .extension(caller)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = http_body_util::BodyExt::collect(response.into_body())
            .await
            .unwrap()
            .to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    #[tokio::test]
    async fn get_effective_returns_default() {
        let (status, body) = get(
            app(),
            "/api/config/apps/demo",
            Caller::new("t1", Some("u1".into()), vec![]),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["items"][0]["key"], "app.demo.mode");
        assert_eq!(body["items"][0]["value"], "guide");
        assert_eq!(body["items"][0]["source"], "default");
    }

    #[tokio::test]
    async fn put_then_get() {
        let service = service();
        let app = router(AppConfigState::new(service));
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/config/apps/demo")
                    .header("content-type", "application/json")
                    .extension(Caller::new("t1", Some("admin".into()), vec![]))
                    .body(Body::from(
                        json!({
                            "scope": "tenant",
                            "entries": [{ "key": "app.demo.mode", "value": "assist" }]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let (status, body) = get(
            app,
            "/api/config/apps/demo",
            Caller::new("t1", Some("u1".into()), vec![]),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["items"][0]["value"], "assist");
        assert_eq!(body["items"][0]["source"], "tenant");
    }

    #[tokio::test]
    async fn put_emits_tenant_config_event() {
        let bus = Arc::new(EventBus::default());
        let app = router(AppConfigState::new(service()).with_bus(bus.clone()));
        let response = app
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/config/apps/demo")
                    .header("content-type", "application/json")
                    .extension(Caller::new("t1", Some("admin".into()), vec![]))
                    .body(Body::from(
                        json!({
                            "scope": "tenant",
                            "entries": [{ "key": "app.demo.mode", "value": "assist" }]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let event = bus.latest("demo").expect("tenant write must emit an event");
        assert_eq!(event.kind, EventType::ConfigChanged);
        assert_eq!(event.scope.as_deref(), Some("tenant"));
        assert_eq!(event.tenant_id.as_deref(), Some("t1"));
        assert_eq!(event.changed_keys, vec!["app.demo.mode".to_string()]);
    }

    #[tokio::test]
    async fn user_put_emits_user_config_event() {
        let bus = Arc::new(EventBus::default());
        let app = router(AppConfigState::new(service()).with_bus(bus.clone()));
        let response = app
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/config/apps/demo")
                    .header("content-type", "application/json")
                    .extension(Caller::new("t1", Some("u9".into()), vec![]))
                    .body(Body::from(
                        json!({
                            "scope": "user",
                            "userId": "u9",
                            "entries": [{ "key": "app.demo.mode", "value": "manual" }]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let event = bus.latest("demo").expect("user write must emit an event");
        assert_eq!(event.kind, EventType::ConfigUserChanged);
        assert_eq!(event.scope.as_deref(), Some("user"));
        assert_eq!(event.user_id.as_deref(), Some("u9"));
    }
}
