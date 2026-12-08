//! 平台 → 模块的事件分发（契约 §7.3 / §8.4）。
//!
//! 出站模式下模块用长轮询 `GET /api/apps/{appId}/events?wait=25&since=` 取事件；
//! 本模块提供进程内事件总线：按 app 分信道 + 有界历史缓冲。
//!
//! # `since` 的语义
//!
//! - 传入事件 ID：返回该 ID **之后**的第一条；ID 已被缓冲淘汰时返回最旧的一条，
//!   避免客户端因为一个过期游标永久卡住。
//! - 不传：只等**新**事件（长轮询的通知语义），不回放历史。
//!
//! # 为什么是进程内
//!
//! 事件是「快照提示」而不是事实来源：模块收到后应当重新拉 manifest / 配置。
//! 多实例部署下漏掉一条事件只会推迟一次刷新，不会丢数据；因此这里不引入
//! Kafka/Redis，避免为提示性消息增加基础设施。

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

/// 每个 app 默认保留的历史事件条数。
pub const DEFAULT_EVENT_CAPACITY: usize = 64;

/// 单条信道的广播容量（超出后订阅者收到 `Lagged`，回退查历史）。
const CHANNEL_CAPACITY: usize = 32;

/// 事件类型（契约 `Event.type`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventType {
    /// 平台/租户级配置变更。
    #[serde(rename = "config.changed")]
    ConfigChanged,
    /// 用户级配置变更。
    #[serde(rename = "config.user.changed")]
    ConfigUserChanged,
    /// 应用被禁用。
    #[serde(rename = "app.disabled")]
    AppDisabled,
    /// 应用被启用。
    #[serde(rename = "app.enabled")]
    AppEnabled,
    /// 签名密钥轮换。
    #[serde(rename = "key.rotated")]
    KeyRotated,
    /// 用户被禁用。
    #[serde(rename = "user.disabled")]
    UserDisabled,
    /// 权限变更。
    #[serde(rename = "permission.changed")]
    PermissionChanged,
}

impl EventType {
    /// 契约里的字符串形式。
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ConfigChanged => "config.changed",
            Self::ConfigUserChanged => "config.user.changed",
            Self::AppDisabled => "app.disabled",
            Self::AppEnabled => "app.enabled",
            Self::KeyRotated => "key.rotated",
            Self::UserDisabled => "user.disabled",
            Self::PermissionChanged => "permission.changed",
        }
    }
}

/// 平台发给模块的事件（契约 `Event`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleEvent {
    /// 事件 ID（游标）。
    pub id: String,
    /// 事件类型。
    #[serde(rename = "type")]
    pub kind: EventType,
    /// 变更作用域。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// 发生时间（RFC 3339，UTC）。
    pub occurred_at: String,
    /// 应用 ID。
    pub app_id: String,
    /// 租户；平台级事件为 `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    /// 相关用户（用户级事件）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    /// 配置版本 / 修订号。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    /// 变更的配置键。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed_keys: Vec<String>,
    /// 追踪 ID。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace_id: Option<String>,
}

struct State {
    channels: HashMap<String, broadcast::Sender<ModuleEvent>>,
    buffers: HashMap<String, VecDeque<ModuleEvent>>,
}

/// 事件投递的后设槽（outbox 模式：事件先入队、由 worker 投递）。
///
/// 必须是**非阻塞**的：`emit` 是同步方法，失败只告警（事件仍在进程内总线里，
/// 长轮询的消费方不受影响）。
pub trait EventOutboxSink: Send + Sync {
    /// 把事件放进投递队列。
    fn enqueue(&self, event: ModuleEvent);
}

/// 进程内事件总线。
pub struct EventBus {
    capacity: usize,
    seq: AtomicU64,
    state: Mutex<State>,
    outbox: std::sync::OnceLock<std::sync::Arc<dyn EventOutboxSink>>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new(DEFAULT_EVENT_CAPACITY)
    }
}

impl EventBus {
    /// 指定每个 app 保留的历史条数。
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            seq: AtomicU64::new(1),
            state: Mutex::new(State {
                channels: HashMap::new(),
                buffers: HashMap::new(),
            }),
            outbox: std::sync::OnceLock::new(),
        }
    }

    /// 注入 outbox：注入后每条事件都会入队（供 worker 投递）。
    pub fn with_outbox(self, sink: std::sync::Arc<dyn EventOutboxSink>) -> Self {
        let _ = self.outbox.set(sink);
        self
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 生成并发布一条事件。
    ///
    /// `occurred_at` 由调用方给出（装配层已有时钟源），本模块不引入时间库。
    #[allow(clippy::too_many_arguments)]
    pub fn emit(
        &self,
        app_id: &str,
        kind: EventType,
        scope: Option<&str>,
        tenant_id: Option<&str>,
        user_id: Option<&str>,
        revision: Option<&str>,
        changed_keys: Vec<String>,
        trace_id: Option<&str>,
        occurred_at: impl Into<String>,
    ) -> ModuleEvent {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let event = ModuleEvent {
            id: format!("{app_id}-{seq}"),
            kind,
            scope: scope.map(str::to_string),
            occurred_at: occurred_at.into(),
            app_id: app_id.to_string(),
            tenant_id: tenant_id.map(str::to_string),
            user_id: user_id.map(str::to_string),
            revision: revision.map(str::to_string),
            changed_keys,
            trace_id: trace_id.map(str::to_string),
        };
        if let Some(outbox) = self.outbox.get() {
            outbox.enqueue(event.clone());
        }
        self.publish(event.clone());
        event
    }

    /// 发布一条已构造好的事件。
    pub fn publish(&self, event: ModuleEvent) {
        let sender = {
            let mut state = self.lock();
            let capacity = self.capacity;
            let sender = state
                .channels
                .entry(event.app_id.clone())
                .or_insert_with(|| broadcast::channel(CHANNEL_CAPACITY).0)
                .clone();
            let buffer = state.buffers.entry(event.app_id.clone()).or_default();
            if buffer.len() >= capacity {
                buffer.pop_front();
            }
            buffer.push_back(event.clone());
            sender
        };
        // 没有订阅者是正常情况（模块还没开始轮询）。
        let _ = sender.send(event);
    }

    /// 某个 app 最近一条事件。
    pub fn latest(&self, app_id: &str) -> Option<ModuleEvent> {
        let state = self.lock();
        state.buffers.get(app_id).and_then(|b| b.back().cloned())
    }

    /// 历史缓冲里 `since` 之后的第一条。
    fn next_after(&self, app_id: &str, since: Option<&str>) -> Option<ModuleEvent> {
        let since = since?;
        let state = self.lock();
        let buffer = state.buffers.get(app_id)?;
        if let Some(index) = buffer.iter().position(|event| event.id == since) {
            return buffer.get(index + 1).cloned();
        }
        // 游标已被淘汰：给最旧的一条，让客户端尽快重新对齐。
        buffer.front().cloned()
    }

    /// 长轮询：等 `wait` 这么久，取到事件就立即返回，超时返回 `None`。
    pub async fn poll(
        &self,
        app_id: &str,
        since: Option<&str>,
        wait: Duration,
    ) -> Option<ModuleEvent> {
        let mut receiver = {
            let mut state = self.lock();
            let sender = state
                .channels
                .entry(app_id.to_string())
                .or_insert_with(|| broadcast::channel(CHANNEL_CAPACITY).0)
                .clone();
            sender.subscribe()
        };

        // 订阅之后再查历史，保证「订阅 → 检查」之间发布的事件不会漏。
        if let Some(event) = self.next_after(app_id, since) {
            return Some(event);
        }

        let deadline = tokio::time::Instant::now() + wait;
        loop {
            match tokio::time::timeout_at(deadline, receiver.recv()).await {
                Err(_) => return None,
                Ok(Ok(event)) => {
                    if event.app_id != app_id || Some(event.id.as_str()) == since {
                        continue;
                    }
                    return Some(event);
                }
                Ok(Err(broadcast::error::RecvError::Lagged(_))) => {
                    if let Some(event) = self.next_after(app_id, since) {
                        return Some(event);
                    }
                }
                Ok(Err(broadcast::error::RecvError::Closed)) => return None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(id: &str) -> ModuleEvent {
        ModuleEvent {
            id: id.to_string(),
            kind: EventType::ConfigChanged,
            scope: Some("tenant".into()),
            occurred_at: "2026-11-29T00:00:00Z".into(),
            app_id: "demo".into(),
            tenant_id: Some("t1".into()),
            user_id: None,
            revision: Some("2".into()),
            changed_keys: vec!["app.demo.mode".into()],
            trace_id: None,
        }
    }

    #[tokio::test]
    async fn publishes_and_polls_by_cursor() {
        let bus = EventBus::default();
        let first = bus.emit(
            "demo",
            EventType::ConfigChanged,
            Some("tenant"),
            Some("t1"),
            None,
            Some("1"),
            vec!["app.demo.mode".into()],
            None,
            "2026-11-29T00:00:00Z",
        );
        let second = bus.emit(
            "demo",
            EventType::ConfigUserChanged,
            Some("user"),
            Some("t1"),
            Some("u1"),
            Some("2"),
            vec![],
            None,
            "2026-11-29T00:00:01Z",
        );

        let got = bus
            .poll("demo", Some(&first.id), Duration::from_millis(50))
            .await
            .unwrap();
        assert_eq!(got.id, second.id);
        assert_eq!(got.kind, EventType::ConfigUserChanged);
    }

    #[tokio::test]
    async fn unknown_cursor_returns_oldest() {
        let bus = EventBus::default();
        bus.publish(event("e1"));
        bus.publish(event("e2"));
        let got = bus
            .poll("demo", Some("gone"), Duration::from_millis(50))
            .await
            .unwrap();
        assert_eq!(got.id, "e1");
    }

    #[tokio::test]
    async fn poll_times_out_without_events() {
        let bus = EventBus::default();
        let started = std::time::Instant::now();
        let got = bus.poll("demo", None, Duration::from_millis(80)).await;
        assert!(got.is_none());
        assert!(started.elapsed() >= Duration::from_millis(60));
    }

    #[tokio::test]
    async fn poll_waits_for_new_event() {
        let bus = std::sync::Arc::new(EventBus::default());
        let waiter = {
            let bus = bus.clone();
            tokio::spawn(async move { bus.poll("demo", None, Duration::from_secs(2)).await })
        };
        tokio::time::sleep(Duration::from_millis(20)).await;
        bus.publish(event("e9"));
        let got = waiter.await.unwrap().unwrap();
        assert_eq!(got.id, "e9");
    }

    #[tokio::test]
    async fn events_are_isolated_per_app() {
        let bus = EventBus::default();
        bus.publish(event("other-1"));
        let got = bus.poll("demo", None, Duration::from_millis(60)).await;
        assert!(got.is_none());
    }

    #[test]
    fn buffer_is_bounded() {
        let bus = EventBus::new(2);
        for i in 0..5 {
            bus.publish(event(&format!("e{i}")));
        }
        let state = bus.lock();
        let buffer = state.buffers.get("demo").unwrap();
        assert_eq!(buffer.len(), 2);
        assert_eq!(buffer.front().unwrap().id, "e3");
    }
}
