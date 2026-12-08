//! 接收事件 → 平台审计链的桥接（契约 §8）。
//!
//! 接收侧的 [`AuditEvent`] 比 core 的审计事件多 `result` / `errorCode` / `traceId`。
//! core 事件没有这三个字段，映射策略：
//! - `result = failure` → `action` 追加 `.failed`；
//! - `traceId` / `errorCode` 放进 `after` 的 `_traceId` / `_errorCode`（不丢信息）。

use platform_core::context::RequestContext;
use platform_core::extension::audit::{AuditEvent as CoreAuditEvent, AuditSink};
use serde_json::{Map, Value};

use crate::audit_ingest::AuditEvent;

/// 把接收事件转成 core 审计事件。
pub fn to_core_event(event: &AuditEvent) -> CoreAuditEvent {
    let failed = event.result_or_success() == "failure";
    let mut action = event.action.clone();
    if failed {
        action.push_str(".failed");
    }

    let mut core = CoreAuditEvent::new(
        event.tenant_id.clone(),
        action,
        event.resource_type().to_string(),
    );
    if let Some((kind, user)) = event.actor_parts() {
        if kind == "user" && !user.trim().is_empty() {
            core = core.with_actor(user.to_string());
        }
    }
    if let Some(id) = event.resource_id() {
        core = core.with_object_id(id.to_string());
    }
    if let Some(before) = &event.before {
        core = core.with_before(before.clone());
    }

    // core 事件没有 traceId / errorCode / result / payload —— 统一放进 `after`
    // 的 `_` 前缀键（不丢信息，也不和业务字段撞名）。
    let mut extras = Map::new();
    if let Some(object) = event.after.as_ref().and_then(Value::as_object) {
        extras = object.clone();
    }
    extras.insert(
        "_traceId".to_string(),
        Value::String(event.trace_id_or_event_id().to_string()),
    );
    // 审计表没有「来源模块」列 —— 把 module 一起落进 `_module`，
    // 让查询侧能区分平台事件与外部事件。
    extras.insert("_module".to_string(), Value::String(event.module.clone()));
    if let Some(code) = &event.error_code {
        extras.insert("_errorCode".to_string(), Value::String(code.clone()));
    }
    if let Some(payload) = &event.payload {
        extras.insert("_payload".to_string(), payload.clone());
    }
    if let Some(after) = &event.after {
        if !after.is_object() {
            // `after` 不是对象（数组/标量）：原样保留，避免被 object 化吞掉。
            extras.insert("_after".to_string(), after.clone());
        }
    }
    core = core.with_after(Value::Object(extras));

    if let Some(ip) = &event.source_ip {
        core = core.with_ip(ip.clone());
    }
    core
}

/// 把单条接收事件写入审计 sink。
///
/// `ctx` 决定审计归属租户，调用方应使用事件自带的租户。
pub async fn record_one(
    sink: &dyn AuditSink,
    ctx: &RequestContext,
    event: &AuditEvent,
) -> Result<(), String> {
    sink.record(ctx, &to_core_event(event))
        .await
        .map_err(|error| format!("{error:?}"))
}

/// 把一批接收事件逐条写入审计 sink。
///
/// 失败立即返回（契约 D157：审计写不进去时不能假装成功）。
pub async fn record_all(
    sink: &dyn AuditSink,
    ctx: &RequestContext,
    events: &[AuditEvent],
) -> Result<usize, String> {
    let mut count = 0;
    for event in events {
        record_one(sink, ctx, event).await?;
        count += 1;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    use platform_core::extension::audit::{AuditError, BoxFuture};

    struct RecordingSink {
        actions: Mutex<Vec<(String, String)>>,
    }

    impl AuditSink for RecordingSink {
        fn record<'a>(
            &'a self,
            _ctx: &'a RequestContext,
            event: &'a CoreAuditEvent,
        ) -> BoxFuture<'a, Result<(), AuditError>> {
            Box::pin(async move {
                self.actions
                    .lock()
                    .unwrap()
                    .push((event.tenant_id.clone(), event.action.clone()));
                Ok(())
            })
        }
    }

    fn event(result: &str) -> AuditEvent {
        AuditEvent {
            event_id: "e1".into(),
            occurred_at: "2026-11-29T00:00:00Z".into(),
            module: "hello".into(),
            tenant_id: "t1".into(),
            actor: Some(crate::audit_ingest::Actor {
                r#type: "user".into(),
                user_id: "u1".into(),
            }),
            action: "demo.config.update".into(),
            resource: Some(crate::audit_ingest::Resource {
                r#type: "app".into(),
                id: "hello".into(),
            }),
            result: Some(result.into()),
            error_code: if result == "failure" {
                Some("CONFIG_TYPE_MISMATCH".into())
            } else {
                None
            },
            trace_id: Some("tr1".into()),
            source_ip: Some("10.0.0.1".into()),
            changed_keys: vec!["app.hello.mode".into()],
            before: None,
            after: Some(serde_json::json!({"app.hello.mode": "assist"})),
            revision: Some("2".into()),
            payload: None,
        }
    }

    #[test]
    fn payload_is_kept_under_an_underscore_key() {
        let mut with_payload = event("success");
        with_payload.payload = Some(serde_json::json!({"latencyMs": 12}));
        let core = to_core_event(&with_payload);
        let after = core.after.expect("after 必须有值");
        assert_eq!(after["_payload"]["latencyMs"], 12);
        assert_eq!(after["_traceId"], "tr1");
    }

    #[test]
    fn missing_optional_fields_get_safe_defaults() {
        let mut minimal = event("success");
        minimal.actor = None;
        minimal.resource = None;
        minimal.trace_id = None;
        let core = to_core_event(&minimal);
        assert_eq!(core.object_type, "unknown");
        assert!(core.actor_id.is_none());
        let after = core.after.expect("after 必须有值");
        assert_eq!(after["_traceId"], "e1", "traceId 缺省用 eventId");
    }

    #[test]
    fn success_maps_action_and_trace() {
        let core = to_core_event(&event("success"));
        assert_eq!(core.tenant_id, "t1");
        assert_eq!(core.action, "demo.config.update");
        assert_eq!(core.object_type, "app");
        assert_eq!(core.object_id.as_deref(), Some("hello"));
        assert_eq!(core.actor_id.as_deref(), Some("u1"));
        assert_eq!(
            core.after.as_ref().unwrap()["_traceId"],
            serde_json::json!("tr1")
        );
    }

    #[test]
    fn failure_gets_suffix_and_error_code() {
        let core = to_core_event(&event("failure"));
        assert_eq!(core.action, "demo.config.update.failed");
        assert_eq!(
            core.after.as_ref().unwrap()["_errorCode"],
            serde_json::json!("CONFIG_TYPE_MISMATCH")
        );
    }

    #[tokio::test]
    async fn record_all_writes_each_event() {
        let sink = RecordingSink {
            actions: Mutex::new(Vec::new()),
        };
        let ctx = RequestContext::new().with_tenant("t1");
        let count = record_all(&sink, &ctx, &[event("success"), event("failure")])
            .await
            .unwrap();
        assert_eq!(count, 2);
        let actions = sink.actions.lock().unwrap();
        assert_eq!(actions[0].1, "demo.config.update");
        assert_eq!(actions[1].1, "demo.config.update.failed");
    }
}
