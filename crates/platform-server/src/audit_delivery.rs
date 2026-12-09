//! 审计补写 worker（TD-092）。
//!
//! 从 `platform_audit_outbox` 领取「业务写入已生效、但审计当次写失败」的事件，
//! 重新写进审计链；成功标记 `delivered_at`，失败按指数退避重试（10 次后不再重试）。
//!
//! 语义：**最终一致**。D157 的 fail-closed 只约束认证路径；业务写入在数据落地后
//! 不应该因为审计抖动让客户端重试（那会产生重复写入）。

use std::sync::Arc;
use std::time::Duration;

use platform_core::context::RequestContext;
use platform_core::extension::audit::AuditSink;
use platform_audit::outbox::PgAuditOutbox;

/// 每批领取条数。
const BATCH: usize = 20;
/// 空闲轮询间隔。
const IDLE: Duration = Duration::from_secs(2);

/// 启动补写 worker。
pub fn spawn(outbox: Arc<PgAuditOutbox>, sink: Arc<dyn AuditSink>) {
    tokio::spawn(async move {
        tracing::info!("审计补写 worker 已启动");
        loop {
            match outbox.claim(BATCH).await {
                Ok(items) if items.is_empty() => tokio::time::sleep(IDLE).await,
                Ok(items) => {
                    for item in items {
                        let ctx = RequestContext::new().with_tenant(item.event.tenant_id.clone());
                        match sink.record(&ctx, &item.event).await {
                            Ok(()) => {
                                if let Err(error) = outbox.mark_delivered(item.id).await {
                                    tracing::warn!(%error, id = item.id, "审计补写标记失败");
                                } else {
                                    tracing::info!(
                                        id = item.id,
                                        action = item.event.action,
                                        "审计补写成功"
                                    );
                                }
                            }
                            Err(error) => {
                                if let Err(mark_error) = outbox
                                    .mark_failed(item.id, item.attempts, &error.to_string())
                                    .await
                                {
                                    tracing::warn!(%mark_error, id = item.id, "审计补写失败标记失败");
                                }
                            }
                        }
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "审计补写队列读取失败，2 秒后重试");
                    tokio::time::sleep(IDLE).await;
                }
            }
        }
    });
}
