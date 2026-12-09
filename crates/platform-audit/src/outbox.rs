//! 审计补写队列（TD-092）。
//!
//! 业务写入**已经生效**之后审计写失败时，把事件放进 `platform_audit_outbox`，
//! 由后台 worker 补写进审计链（最终一致）。
//!
//! # 与 D157 的边界
//!
//! D157「宁可不登录，不可无审计地登录」只约束**认证路径**（登录 / SSO / 会话签发）——
//! 那里审计失败必须拒绝操作（fail closed）。业务写入不同：数据已经落库，
//! 返回 500 只会让客户端重试并产生重复写入。所以业务路径在审计失败时入队，
//! 接口按「数据是否写入成功」返回。
//!
//! # 入队也失败时
//!
//! 调用方（业务模块）会退回原来的错误语义（500）—— 那时数据库本身有问题，
//! 数据与审计都不可靠，报错才是诚实的。

use platform_core::context::RequestContext;
use platform_core::extension::audit::{AuditEvent, AuditOutboxSink, BoxFuture};
use platform_db::{TenantDb, TenantQuery};
use serde_json::Value;

/// 补写队列表。
pub const AUDIT_OUTBOX_TABLE: &str = "platform_audit_outbox";
/// 超过这个尝试次数进死信。
pub const MAX_ATTEMPTS: i32 = 10;
/// 退避上限（秒）。
const MAX_BACKOFF_SECS: i64 = 300;

/// 一条待补写的审计事件。
#[derive(Debug, Clone)]
pub struct PendingAudit {
    /// 队列行 id。
    pub id: i64,
    /// 事件。
    pub event: AuditEvent,
    /// 已尝试次数。
    pub attempts: i32,
}

/// Postgres 实现。
#[derive(Clone)]
pub struct PgAuditOutbox {
    db: TenantDb,
}

impl PgAuditOutbox {
    /// 构造。
    pub fn new(db: TenantDb) -> Self {
        Self { db }
    }

    /// 入队一条事件（使用事件自己的租户）。
    pub async fn enqueue_event(
        &self,
        _ctx: &RequestContext,
        event: &AuditEvent,
    ) -> Result<(), String> {
        let ctx = RequestContext::new().with_tenant(event.tenant_id.clone());
        let encode = |value: &Option<Value>| -> Result<Option<String>, String> {
            value
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .map_err(|error| error.to_string())
        };
        let query = TenantQuery::new(format!(
            "INSERT INTO {table} \
             (tenant_id, actor_id, action, object_type, object_id, before, after, ip, user_agent) \
             VALUES ({{tenant}}, ?, ?, ?, ?, ?::jsonb, ?::jsonb, ?, ?)",
            table = self.db.table(AUDIT_OUTBOX_TABLE)
        ))
        .bind(event.actor_id.clone())
        .bind(event.action.clone())
        .bind(event.object_type.clone())
        .bind(event.object_id.clone())
        .bind(encode(&event.before)?)
        .bind(encode(&event.after)?)
        .bind(event.ip.clone())
        .bind(event.user_agent.clone());
        self.db
            .execute(&ctx, &query)
            .await
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    /// 领取一批到期事件（平台级读，跨租户）。
    pub async fn claim(&self, limit: usize) -> Result<Vec<PendingAudit>, String> {
        let ctx = RequestContext::new().with_tenant("platform");
        let query = TenantQuery::new(format!(
            "SELECT id, tenant_id, actor_id, action, object_type, object_id, \
             before::text, after::text, ip, user_agent, attempts FROM {table} \
             WHERE {{tenant}} IS NOT NULL AND delivered_at IS NULL \
               AND next_attempt_at <= now() AND attempts < ? \
             ORDER BY id LIMIT ?",
            table = self.db.table(AUDIT_OUTBOX_TABLE)
        ))
        .bind(MAX_ATTEMPTS)
        .bind(i64::try_from(limit).unwrap_or(i64::MAX));
        let rows: Vec<(
            i64,
            String,
            Option<String>,
            String,
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            i32,
        )> = self
            .db
            .fetch_all(&ctx, &query)
            .await
            .map_err(|error| error.to_string())?;
        rows.into_iter()
            .map(
                |(
                    id,
                    tenant_id,
                    actor_id,
                    action,
                    object_type,
                    object_id,
                    before,
                    after,
                    ip,
                    user_agent,
                    attempts,
                )| {
                    let decode = |value: Option<String>| -> Result<Option<Value>, String> {
                        value
                            .map(|raw| serde_json::from_str(&raw).map_err(|e| e.to_string()))
                            .transpose()
                    };
                    let mut event = AuditEvent::new(tenant_id, action, object_type);
                    event.actor_id = actor_id;
                    event.object_id = object_id;
                    event.before = decode(before)?;
                    event.after = decode(after)?;
                    event.ip = ip;
                    event.user_agent = user_agent;
                    Ok(PendingAudit {
                        id,
                        event,
                        attempts,
                    })
                },
            )
            .collect()
    }

    /// 标记补写成功。
    pub async fn mark_delivered(&self, id: i64) -> Result<(), String> {
        let ctx = RequestContext::new().with_tenant("platform");
        let query = TenantQuery::new(format!(
            "UPDATE {table} SET delivered_at = now(), last_error = NULL \
             WHERE {{tenant}} IS NOT NULL AND id = ?",
            table = self.db.table(AUDIT_OUTBOX_TABLE)
        ))
        .bind(id);
        self.db
            .execute(&ctx, &query)
            .await
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    /// 标记补写失败（指数退避；达到上限后不再重试）。
    pub async fn mark_failed(&self, id: i64, attempts: i32, error: &str) -> Result<(), String> {
        let next = attempts.saturating_add(1);
        let backoff = 5_i64
            .saturating_mul(1_i64 << attempts.min(6))
            .min(MAX_BACKOFF_SECS);
        let ctx = RequestContext::new().with_tenant("platform");
        let query = TenantQuery::new(format!(
            "UPDATE {table} SET attempts = ?, \
               next_attempt_at = now() + make_interval(secs => ?), last_error = ? \
             WHERE {{tenant}} IS NOT NULL AND id = ?",
            table = self.db.table(AUDIT_OUTBOX_TABLE)
        ))
        .bind(next)
        .bind(backoff as f64)
        .bind(error.to_string())
        .bind(id);
        self.db
            .execute(&ctx, &query)
            .await
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

impl AuditOutboxSink for PgAuditOutbox {
    fn enqueue<'a>(
        &'a self,
        ctx: &'a RequestContext,
        event: &'a AuditEvent,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move { self.enqueue_event(ctx, event).await })
    }
}
