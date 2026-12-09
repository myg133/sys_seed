//! 平台 → 模块的事件投递队列（outbox 模式，契约 §9.10 / §10）。
//!
//! 进程内 [`EventBus`](crate::events::EventBus) 只服务于**长轮询**（消费者主动拉）。
//! 双向可达（或模块声明 webhook）时，事件应由平台**推**过去 —— 这里提供入队与
//! 领取/确认的原语，实际投递由装配层的 worker 完成：
//!
//! ```text
//! emit() ──▶ INSERT outbox ──▶ worker claim() ──▶ POST webhook
//!                  ▲                                  │
//!                  └── mark_failed(退避/死信) ◀────────┘
//! ```
//!
//! 语义：**至少一次**（重复投递由消费方按 `eventId` 幂等；契约 §8.2 同款）。
//!
//! # 为什么是平台级表
//!
//! worker 要跨租户投递，无法在单个租户上下文里工作 → 表不加 RLS，
//! 用平台伪租户（`{tenant} IS NOT NULL`）满足 [`TenantQuery`] 的占位符约束。

use platform_core::context::RequestContext;
use platform_db::{TenantDb, TenantQuery};
use serde_json::Value;

use crate::events::{EventOutboxSink, ModuleEvent};

/// 事件投递队列表。
pub const EVENT_OUTBOX_TABLE: &str = "platform_app_event_outbox";

/// 超过这个尝试次数进死信（契约 §8.2：10 次）。
pub const MAX_ATTEMPTS: i32 = 10;
/// 退避上限（秒）。
const MAX_BACKOFF_SECS: i64 = 300;

/// 一条待投递事件。
#[derive(Debug, Clone, PartialEq)]
pub struct PendingEvent {
    /// 队列行 id。
    pub id: i64,
    /// 应用。
    pub app_id: String,
    /// 事件体（完整 `ModuleEvent`）。
    pub payload: Value,
    /// 已尝试次数。
    pub attempts: i32,
}

/// 事件投递队列的 Postgres 实现。
#[derive(Clone)]
pub struct PgEventOutbox {
    db: TenantDb,
}

impl PgEventOutbox {
    /// 构造。
    pub fn new(db: TenantDb) -> Self {
        Self { db }
    }

    fn platform_ctx() -> RequestContext {
        RequestContext::new().with_tenant("platform")
    }

    /// 入队一条事件。
    pub async fn enqueue(&self, event: &ModuleEvent) -> Result<(), String> {
        let ctx = Self::platform_ctx();
        let query = TenantQuery::new(format!(
            "INSERT INTO {} (app_id, event_id, payload) \
             SELECT ?, ?, ?::jsonb WHERE {{tenant}} IS NOT NULL",
            self.db.table(EVENT_OUTBOX_TABLE)
        ))
        .bind(event.app_id.clone())
        .bind(event.id.clone())
        .bind(serde_json::to_string(event).map_err(|error| error.to_string())?);
        self.db
            .execute(&ctx, &query)
            .await
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    /// 领取一批到期事件（**不**加锁：单 worker 语义；多副本会重复投递，
    /// 消费方按 `eventId` 幂等即可）。
    pub async fn claim(&self, limit: usize) -> Result<Vec<PendingEvent>, String> {
        let ctx = Self::platform_ctx();
        let query = TenantQuery::new(format!(
            "SELECT id, app_id, payload::text, attempts FROM {} \
             WHERE {{tenant}} IS NOT NULL AND delivered_at IS NULL \
               AND next_attempt_at <= now() AND attempts < ? \
             ORDER BY id LIMIT ?",
            self.db.table(EVENT_OUTBOX_TABLE)
        ))
        .bind(MAX_ATTEMPTS)
        .bind(i64::try_from(limit).unwrap_or(i64::MAX));
        let rows: Vec<(i64, String, String, i32)> = self
            .db
            .fetch_all(&ctx, &query)
            .await
            .map_err(|error| error.to_string())?;
        rows.into_iter()
            .map(|(id, app_id, payload, attempts)| {
                Ok(PendingEvent {
                    id,
                    app_id,
                    payload: serde_json::from_str(&payload)
                        .map_err(|error| error.to_string())?,
                    attempts,
                })
            })
            .collect()
    }

    /// 标记投递成功。
    pub async fn mark_delivered(&self, id: i64) -> Result<(), String> {
        let ctx = Self::platform_ctx();
        let query = TenantQuery::new(format!(
            "UPDATE {} SET delivered_at = now(), last_error = NULL \
             WHERE {{tenant}} IS NOT NULL AND id = ?",
            self.db.table(EVENT_OUTBOX_TABLE)
        ))
        .bind(id);
        self.db
            .execute(&ctx, &query)
            .await
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    /// 标记失败：指数退避（5s × 2^n，上限 300s）；达到上限后不再重试（死信）。
    pub async fn mark_failed(&self, id: i64, attempts: i32, error: &str) -> Result<(), String> {
        let next = attempts.saturating_add(1);
        // 契约 §9.10：1s → 2s → 4s … 上限 5 分钟。
        let backoff = 1_i64
            .saturating_mul(1_i64 << attempts.min(9))
            .min(MAX_BACKOFF_SECS);
        let ctx = Self::platform_ctx();
        let query = TenantQuery::new(format!(
            "UPDATE {} SET attempts = ?, \
               next_attempt_at = now() + make_interval(secs => ?), \
               last_error = ? \
             WHERE {{tenant}} IS NOT NULL AND id = ?",
            self.db.table(EVENT_OUTBOX_TABLE)
        ))
        .bind(next)
        .bind(backoff as f64)
        .bind(error.to_string())
        .bind(id);
        self.db
            .execute(&ctx, &query)
            .await
            .map_err(|db_error| db_error.to_string())?;
        Ok(())
    }
}

impl EventOutboxSink for PgEventOutbox {
    fn enqueue(&self, event: ModuleEvent) {
        let outbox = self.clone();
        tokio::spawn(async move {
            if let Err(error) = outbox.enqueue(&event).await {
                tracing::warn!(app = %event.app_id, %error, "事件入队失败");
            }
        });
    }
}
