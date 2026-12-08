//! 审计事件接收（契约 §8.3）。
//!
//! 本模块只做**接收侧纯逻辑**：批次上限、必填校验、幂等去重、敏感键拒绝。
//! 真正的入链（哈希链、按租户串行）由装配层调用 `platform-audit` 完成。
//!
//! # 幂等
//!
//! `eventId` 是幂等键。窗口按 FIFO 保留最近 N 条（默认 100k），
//! 超出后淘汰最旧的 —— 足够覆盖接入方的重试窗口，又不会无限增长。
//!
//! # 部分成功
//!
//! 单条事件非法只拒绝该条，不影响同批其它事件；批次级错误（超过 100 条）
//! 直接返回 `Err`，因为那通常是调用方实现问题。

use std::collections::{HashSet, VecDeque};
use std::fmt;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 单批上限（契约 §8.3）。
pub const MAX_BATCH: usize = 100;
/// 单事件 `changedKeys` 上限（契约 §8.4）。
pub const MAX_CHANGED_KEYS: usize = 200;
/// 幂等窗口默认大小。
pub const DEFAULT_SEEN_CAPACITY: usize = 100_000;

/// 敏感键（小写匹配；契约 §8.1 禁止落值）。
const SENSITIVE_KEYS: [&str; 8] = [
    "token",
    "password",
    "secret",
    "authorization",
    "cookie",
    "accesskey",
    "privatekey",
    "credential",
];

/// 事件主体。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEvent {
    /// 全局唯一，幂等键。
    pub event_id: String,
    /// RFC 3339 UTC。
    pub occurred_at: String,
    /// 模块 ID。
    pub module: String,
    /// 租户 ID。
    pub tenant_id: String,
    /// 操作者（可选；缺省视为系统调用）。
    #[serde(default)]
    pub actor: Option<Actor>,
    /// `<resource>.<verb>`。
    pub action: String,
    /// 资源（可选；缺省为 `unknown`）。
    #[serde(default)]
    pub resource: Option<Resource>,
    /// `success` / `failure`（可选；缺省 `success`）。
    #[serde(default)]
    pub result: Option<String>,
    /// 失败时的错误码。
    #[serde(default)]
    pub error_code: Option<String>,
    /// 链路 ID（可选；缺省用 `eventId`）。
    #[serde(default)]
    pub trace_id: Option<String>,
    /// 来源 IP（可选）。
    #[serde(default)]
    pub source_ip: Option<String>,
    /// 配置变更 key（可选）。
    #[serde(default)]
    pub changed_keys: Vec<String>,
    /// 变更前（已脱敏）。
    #[serde(default)]
    pub before: Option<Value>,
    /// 变更后（已脱敏）。
    #[serde(default)]
    pub after: Option<Value>,
    /// 配置 revision（可选）。
    #[serde(default)]
    pub revision: Option<String>,
    /// **自由业务载荷**（可选）：平台只存储、不解析。
    ///
    /// 结构化字段表达「谁、对什么、做了什么」；接入方自己的业务细节
    /// （耗时、变更摘要、上游响应码……）放这里，不用为了塞进 `before/after`
    /// 而扭曲语义。
    #[serde(default)]
    pub payload: Option<Value>,
}

impl AuditEvent {
    /// 结果（缺省 `success`）。
    pub fn result_or_success(&self) -> &str {
        self.result.as_deref().unwrap_or("success")
    }

    /// 链路 ID（缺省用 `eventId`）。
    pub fn trace_id_or_event_id(&self) -> &str {
        self.trace_id.as_deref().unwrap_or(self.event_id.as_str())
    }

    /// 资源类型（缺省 `unknown`）。
    pub fn resource_type(&self) -> &str {
        self.resource
            .as_ref()
            .map(|resource| resource.r#type.as_str())
            .unwrap_or("unknown")
    }

    /// 资源 ID（缺失或空 → `None`）。
    pub fn resource_id(&self) -> Option<&str> {
        self.resource
            .as_ref()
            .map(|resource| resource.id.as_str())
            .filter(|id| !id.trim().is_empty())
    }

    /// 操作者（`type`, `userId`）。
    pub fn actor_parts(&self) -> Option<(&str, &str)> {
        self.actor
            .as_ref()
            .map(|actor| (actor.r#type.as_str(), actor.user_id.as_str()))
    }
}

/// 操作者。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Actor {
    /// `user` / `system`。
    pub r#type: String,
    /// 用户 ID。
    pub user_id: String,
}

/// 资源。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resource {
    /// 资源类型。
    pub r#type: String,
    /// 资源 ID。
    pub id: String,
}

/// 单条被拒绝的事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RejectedEvent {
    /// 事件 ID（缺失时为空）。
    pub event_id: String,
    /// 稳定错误码。
    pub code: &'static str,
    /// 英文说明。
    pub message: String,
}

/// 接收结果。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IngestResult {
    /// 新接受的事件 ID。
    pub accepted: Vec<String>,
    /// 重复事件 ID。
    pub duplicates: Vec<String>,
    /// 被拒绝的事件。
    pub rejected: Vec<RejectedEvent>,
    /// 被接受的事件本体，顺序与 [`Self::accepted`] 一致。
    ///
    /// 装配层据此写审计链；不要只依赖 ID 重新构造事件。
    pub accepted_events: Vec<AuditEvent>,
}

/// 批次级错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestError {
    /// 稳定错误码。
    pub code: &'static str,
    /// 英文说明。
    pub message: String,
}

impl fmt::Display for IngestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for IngestError {}

const CODE_BATCH: &str = "AUDIT_BATCH_TOO_LARGE";
const CODE_EVENT_ID: &str = "AUDIT_EVENT_ID_INVALID";
const CODE_REQUIRED: &str = "AUDIT_EVENT_FIELD_MISSING";
const CODE_ACTION_RESERVED: &str = "AUDIT_ACTION_RESERVED";

/// **平台保留的 action 前缀**（外部模块不得使用）。
///
/// 平台自己的审计事件与外部事件写进同一张 `platform_audit_log`，表里没有
/// 「来源模块」列 —— 不设保留点的话，外部模块上报 `iam.login.succeeded`
/// 就能冒充平台登录事件（审计查询里两者无法区分）。
///
/// 外部模块的 action 请用 `<module>.<domain>.<verb>`（如 `aibridge.site.update`）。
pub const RESERVED_ACTION_PREFIXES: &[&str] = &[
    "app.",
    "audit.",
    "config.",
    "iam.",
    "key.",
    "login.",
    "logout.",
    "mfa.",
    "notify.",
    "oauth.",
    "org.",
    "rbac.",
    "sso.",
    "storage.",
    "tenant.",
    "user.",
];
const CODE_RESULT: &str = "AUDIT_RESULT_INVALID";
const CODE_ERROR_CODE: &str = "AUDIT_ERROR_CODE_MISSING";
const CODE_SENSITIVE: &str = "AUDIT_SENSITIVE_PAYLOAD_REJECTED";
const CODE_CHANGED_KEYS: &str = "AUDIT_CHANGED_KEYS_TOO_LARGE";

struct Seen {
    set: HashSet<String>,
    order: VecDeque<String>,
    capacity: usize,
}

impl Seen {
    fn new(capacity: usize) -> Self {
        Self {
            set: HashSet::new(),
            order: VecDeque::new(),
            capacity,
        }
    }

    fn contains(&self, id: &str) -> bool {
        self.set.contains(id)
    }

    fn insert(&mut self, id: String) {
        if self.set.insert(id.clone()) {
            self.order.push_back(id);
            while self.order.len() > self.capacity {
                if let Some(old) = self.order.pop_front() {
                    self.set.remove(&old);
                }
            }
        }
    }

    fn remove(&mut self, id: &str) {
        if self.set.remove(id) {
            self.order.retain(|queued| queued != id);
        }
    }
}

/// 审计接收服务（进程内幂等窗口）。
pub struct AuditIngestService {
    seen: Mutex<Seen>,
}

impl Default for AuditIngestService {
    fn default() -> Self {
        Self::new(DEFAULT_SEEN_CAPACITY)
    }
}

impl AuditIngestService {
    /// 指定幂等窗口大小。
    pub fn new(capacity: usize) -> Self {
        Self {
            seen: Mutex::new(Seen::new(capacity.max(1))),
        }
    }

    /// 释放幂等窗口里的占用（写审计链失败时回退，允许模块端重试）。
    ///
    /// 契约 D157：审计写不进去时不能假装接收成功。调用方在入链失败后
    /// 必须调用本方法，否则模块端重试会被误判为重复而永久丢失审计。
    pub fn forget(&self, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        for id in ids {
            seen.remove(id);
        }
    }

    /// 接收一批事件。
    pub fn ingest(&self, events: Vec<AuditEvent>) -> Result<IngestResult, IngestError> {
        if events.len() > MAX_BATCH {
            return Err(IngestError {
                code: CODE_BATCH,
                message: format!("batch has {} events; limit is {MAX_BATCH}", events.len()),
            });
        }

        let mut result = IngestResult::default();
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let mut batch_ids: HashSet<String> = HashSet::new();

        for event in events {
            if event.event_id.trim().is_empty() {
                result
                    .rejected
                    .push(reject("", CODE_EVENT_ID, "eventId is empty"));
                continue;
            }
            if !batch_ids.insert(event.event_id.clone()) || seen.contains(&event.event_id) {
                result.duplicates.push(event.event_id);
                continue;
            }
            if let Some((code, message)) = validate(&event) {
                result.rejected.push(reject(&event.event_id, code, message));
                continue;
            }
            seen.insert(event.event_id.clone());
            result.accepted.push(event.event_id.clone());
            result.accepted_events.push(event);
        }

        Ok(result)
    }
}

fn reject(event_id: &str, code: &'static str, message: impl Into<String>) -> RejectedEvent {
    RejectedEvent {
        event_id: event_id.to_string(),
        code,
        message: message.into(),
    }
}

fn validate(event: &AuditEvent) -> Option<(&'static str, String)> {
    // 最小必填集（5 个）：谁对什么做了什么之外，其余全都可以省略。
    for (name, value) in [
        ("eventId", event.event_id.as_str()),
        ("occurredAt", event.occurred_at.as_str()),
        ("module", event.module.as_str()),
        ("tenantId", event.tenant_id.as_str()),
        ("action", event.action.as_str()),
    ] {
        if value.trim().is_empty() {
            return Some((CODE_REQUIRED, format!("{name} is empty")));
        }
    }

    // 平台保留动作（外部不得冒充平台自身的审计点）。
    if let Some(prefix) = RESERVED_ACTION_PREFIXES
        .iter()
        .find(|prefix| event.action.starts_with(**prefix))
    {
        return Some((
            CODE_ACTION_RESERVED,
            format!(
                "action `{}` uses the platform-reserved prefix `{prefix}`; \
                 use `<module>.<domain>.<verb>` instead",
                event.action
            ),
        ));
    }

    // 可选字段：**给了**才校验。
    if let Some((kind, user)) = event.actor_parts() {
        if kind != "user" && kind != "system" {
            return Some((
                CODE_REQUIRED,
                format!("actor.type must be user or system, got {kind}"),
            ));
        }
        if user.trim().is_empty() {
            return Some((CODE_REQUIRED, "actor.userId is empty".into()));
        }
    }

    match event.result_or_success() {
        "success" => {}
        "failure" => {
            if event.error_code.as_deref().unwrap_or("").trim().is_empty() {
                return Some((CODE_ERROR_CODE, "failure requires errorCode".into()));
            }
        }
        other => {
            return Some((
                CODE_RESULT,
                format!("result must be success or failure, got {other}"),
            ));
        }
    }

    if event
        .trace_id
        .as_deref()
        .is_some_and(|trace| trace.chars().count() > 128)
    {
        return Some((CODE_REQUIRED, "traceId is longer than 128 characters".into()));
    }

    if event.changed_keys.len() > MAX_CHANGED_KEYS {
        return Some((
            CODE_CHANGED_KEYS,
            format!(
                "changedKeys has {} items; limit is {MAX_CHANGED_KEYS}",
                event.changed_keys.len()
            ),
        ));
    }

    for payload in [&event.before, &event.after].into_iter().flatten() {
        if let Some(key) = find_sensitive(payload) {
            return Some((
                CODE_SENSITIVE,
                format!("sensitive key `{key}` must not appear in audit payload"),
            ));
        }
    }

    None
}

fn find_sensitive(value: &Value) -> Option<String> {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let lower = key.to_ascii_lowercase();
                if SENSITIVE_KEYS.iter().any(|s| lower.contains(s)) {
                    return Some(key.clone());
                }
                if let Some(found) = find_sensitive(child) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(items) => items.iter().find_map(find_sensitive),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(id: &str) -> AuditEvent {
        AuditEvent {
            event_id: id.to_string(),
            occurred_at: "2026-11-28T06:20:11Z".to_string(),
            module: "demo".to_string(),
            tenant_id: "t1".to_string(),
            actor: Some(Actor {
                r#type: "user".to_string(),
                user_id: "u1".to_string(),
            }),
            action: "demo.config.update".to_string(),
            resource: Some(Resource {
                r#type: "app".to_string(),
                id: "demo".to_string(),
            }),
            result: Some("success".to_string()),
            error_code: None,
            trace_id: Some("trace-1".to_string()),
            source_ip: None,
            changed_keys: vec!["app.demo.mode".to_string()],
            before: None,
            after: None,
            revision: Some("1".to_string()),
            payload: None,
        }
    }

    #[test]
    fn accepts_valid_batch() {
        let service = AuditIngestService::default();
        let result = service.ingest(vec![event("e1"), event("e2")]).unwrap();
        assert_eq!(result.accepted, vec!["e1", "e2"]);
        assert!(result.duplicates.is_empty());
        assert!(result.rejected.is_empty());
    }

    #[test]
    fn duplicate_in_same_batch() {
        let service = AuditIngestService::default();
        let result = service.ingest(vec![event("e1"), event("e1")]).unwrap();
        assert_eq!(result.accepted, vec!["e1"]);
        assert_eq!(result.duplicates, vec!["e1"]);
    }

    #[test]
    fn duplicate_across_batches() {
        let service = AuditIngestService::default();
        service.ingest(vec![event("e1")]).unwrap();
        let result = service.ingest(vec![event("e1")]).unwrap();
        assert!(result.accepted.is_empty());
        assert_eq!(result.duplicates, vec!["e1"]);
    }

    #[test]
    fn missing_required_field_is_rejected() {
        let service = AuditIngestService::default();
        let mut bad = event("e1");
        bad.tenant_id.clear();
        let result = service.ingest(vec![bad]).unwrap();
        assert_eq!(result.rejected[0].code, CODE_REQUIRED);
        assert!(result.accepted.is_empty());
    }

    #[test]
    fn minimal_envelope_without_optional_fields_is_accepted() {
        let service = AuditIngestService::default();
        let minimal = AuditEvent {
            event_id: "e-min".to_string(),
            occurred_at: "2026-12-08T00:00:00Z".to_string(),
            module: "demo".to_string(),
            tenant_id: "t1".to_string(),
            action: "note.created".to_string(),
            actor: None,
            resource: None,
            result: None,
            error_code: None,
            trace_id: None,
            source_ip: None,
            changed_keys: Vec::new(),
            before: None,
            after: None,
            revision: None,
            payload: Some(serde_json::json!({"noteId": "n1"})),
        };
        let result = service.ingest(vec![minimal]).unwrap();
        assert_eq!(result.accepted, vec!["e-min"]);
        assert!(result.rejected.is_empty(), "{:?}", result.rejected);
    }

    #[test]
    fn platform_reserved_action_prefixes_are_rejected() {
        let service = AuditIngestService::default();
        for action in ["iam.login.succeeded", "config.update", "rbac.role.granted"] {
            let mut bad = event("e-reserved");
            bad.action = action.to_string();
            let result = service.ingest(vec![bad]).unwrap();
            assert_eq!(
                result.rejected[0].code, CODE_ACTION_RESERVED,
                "{action} 必须被拒绝"
            );
        }

        // 业务动作（不在保留前缀里）照常接受。
        let mut ok = event("e-ok");
        ok.action = "aibridge.site.update".to_string();
        let result = service.ingest(vec![ok]).unwrap();
        assert_eq!(result.accepted, vec!["e-ok"]);
    }

    #[test]
    fn module_is_carried_into_the_audit_record() {
        let core = crate::audit_bridge::to_core_event(&event("e-mod"));
        let after = core.after.expect("after 必须有值");
        assert_eq!(after["_module"], "demo");
    }

    #[test]
    fn failure_requires_error_code() {
        let service = AuditIngestService::default();
        let mut bad = event("e1");
        bad.result = Some("failure".to_string());
        let result = service.ingest(vec![bad]).unwrap();
        assert_eq!(result.rejected[0].code, CODE_ERROR_CODE);
    }

    #[test]
    fn sensitive_payload_is_rejected() {
        let service = AuditIngestService::default();
        let mut bad = event("e1");
        bad.after = Some(serde_json::json!({"accessToken": "x"}));
        let result = service.ingest(vec![bad]).unwrap();
        assert_eq!(result.rejected[0].code, CODE_SENSITIVE);
    }

    #[test]
    fn batch_limit_is_enforced() {
        let service = AuditIngestService::default();
        let events: Vec<AuditEvent> = (0..=MAX_BATCH).map(|i| event(&format!("e{i}"))).collect();
        let err = service.ingest(events).unwrap_err();
        assert_eq!(err.code, CODE_BATCH);
    }
}
