//! 事件投递 worker（outbox 模式的消费端，契约 §9.10 / §10）。
//!
//! 从 `platform_app_event_outbox` 领取到期事件，`POST {baseUrl}/internal/events`
//! 到模块；成功标记 `delivered_at`，失败按指数退避重试（10 次后不再重试）。
//!
//! # 只支持 `http://`
//!
//! v1 的可达性前提是内网 / 反向代理终止 TLS（§17.4）。这里用最朴素的手写
//! HTTP/1.1（`tokio::net::TcpStream`）避免引入新的 TLS 依赖；`https://` 的
//! webhook 会在领取时被判失败并记录原因 —— 需要时再接入 rustls 连接器。
//!
//! # 至少一次
//!
//! 领取不加锁（单 worker 语义）。部署多副本时同一事件可能被投递两次，
//! 消费方按 `eventId` 幂等即可（与契约 §8.2 的 outbox 语义一致）。

use std::sync::Arc;
use std::time::Duration;

use platform_core::context::RequestContext;
use platform_db::{TenantDb, TenantQuery};
use platform_external::{EVENT_OUTBOX_TABLE, PendingEvent};
use platform_external::PgEventOutbox;

/// 每批领取条数。
const BATCH: usize = 20;
/// 空闲轮询间隔。
const IDLE: Duration = Duration::from_secs(2);
/// 单次投递超时。
const TIMEOUT: Duration = Duration::from_secs(5);
/// 每个应用只投递到 active manifest 声明的 `baseUrl`。
const MANIFEST_TABLE: &str = "platform_app_manifest";

/// 启动投递 worker。
pub fn spawn(database_url: &str, outbox: Arc<PgEventOutbox>) {
    let url = database_url.to_string();
    tokio::spawn(async move {
        let db = match TenantDb::connect(&url, platform_db::DbOptions::default()).await {
            Ok(db) => db,
            Err(error) => {
                tracing::warn!(%error, "事件投递 worker 无法连接数据库");
                return;
            }
        };
        tracing::info!("事件投递 worker 已启动");
        loop {
            match outbox.claim(BATCH).await {
                Ok(events) if events.is_empty() => tokio::time::sleep(IDLE).await,
                Ok(events) => {
                    for event in events {
                        deliver_one(&db, &outbox, &event).await;
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "事件队列读取失败，2 秒后重试");
                    tokio::time::sleep(IDLE).await;
                }
            }
        }
    });
}

async fn deliver_one(db: &TenantDb, outbox: &PgEventOutbox, event: &PendingEvent) {
    let base_url = match webhook_base_url(db, &event.app_id).await {
        Ok(Some(url)) => url,
        Ok(None) => {
            // 没有 webhook 配置：不投递，也不重试（避免无意义堆积）。
            let _ = outbox
                .mark_failed(event.id, event.attempts, "no webhook baseUrl declared")
                .await;
            return;
        }
        Err(error) => {
            let _ = outbox.mark_failed(event.id, event.attempts, &error).await;
            return;
        }
    };
    let body = serde_json::json!({ "events": [event.payload] }).to_string();
    match post_json(&base_url, "/internal/events", &body).await {
        Ok(status) if (200..300).contains(&status) => {
            let _ = outbox.mark_delivered(event.id).await;
        }
        Ok(status) if (400..500).contains(&status) => {
            // 契约 §9.10：4xx 是「配置/实现错误」——**不重试**，直接进死信
            // （attempts 直接推到上限，claim 就不会再选它）。
            let _ = outbox
                .mark_failed(
                    event.id,
                    platform_external::event_outbox::MAX_ATTEMPTS,
                    &format!("http {status} (not retried: 4xx)"),
                )
                .await;
        }
        Ok(status) => {
            let _ = outbox
                .mark_failed(event.id, event.attempts, &format!("http {status}"))
                .await;
        }
        Err(error) => {
            let _ = outbox
                .mark_failed(event.id, event.attempts, &error)
                .await;
        }
    }
}

/// 取应用 active manifest 的 `runtime.baseUrl`（仅 `eventDelivery=webhook`）。
async fn webhook_base_url(db: &TenantDb, app_id: &str) -> Result<Option<String>, String> {
    let ctx = RequestContext::new().with_tenant("platform");
    let query = TenantQuery::new(format!(
        "SELECT manifest::text FROM {table} \
         WHERE {{tenant}} IS NOT NULL AND app_id = ? AND status = 'active' \
         ORDER BY published_at DESC NULLS LAST, created_at DESC LIMIT 1",
        table = db.table(MANIFEST_TABLE)
    ))
    .bind(app_id.to_string());
    let row: Option<(String,)> = db
        .fetch_optional(&ctx, &query)
        .await
        .map_err(|error| error.to_string())?;
    let Some((raw,)) = row else {
        return Ok(None);
    };
    let manifest: serde_json::Value =
        serde_json::from_str(&raw).map_err(|error| error.to_string())?;
    let runtime = manifest.get("runtime");
    let delivery = runtime
        .and_then(|r| r.get("eventDelivery"))
        .and_then(|v| v.as_str())
        .unwrap_or("webhook");
    if delivery != "webhook" {
        return Ok(None);
    }
    Ok(runtime
        .and_then(|r| r.get("baseUrl"))
        .and_then(|v| v.as_str())
        .map(str::to_string))
}

/// 手写 `POST http://host[:port]/path`，返回状态码。
async fn post_json(base_url: &str, path: &str, body: &str) -> Result<u16, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let rest = base_url
        .strip_prefix("http://")
        .ok_or_else(|| format!("unsupported webhook scheme (only http://): {base_url}"))?;
    let (authority, prefix) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, ""),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (
            host.to_string(),
            port.parse::<u16>()
                .map_err(|error| format!("invalid port: {error}"))?,
        ),
        None => (authority.to_string(), 80),
    };
    let target = format!("{prefix}{path}");

    let connect = tokio::net::TcpStream::connect((host.as_str(), port));
    let mut stream = tokio::time::timeout(TIMEOUT, connect)
        .await
        .map_err(|_| "connect timed out".to_string())?
        .map_err(|error| format!("connect failed: {error}"))?;

    let request = format!(
        "POST {target} HTTP/1.1\r\nHost: {authority}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let write = async {
        stream
            .write_all(request.as_bytes())
            .await
            .map_err(|error| format!("write failed: {error}"))?;
        stream
            .flush()
            .await
            .map_err(|error| format!("flush failed: {error}"))
    };
    tokio::time::timeout(TIMEOUT, write)
        .await
        .map_err(|_| "write timed out".to_string())??;

    let mut buffer = vec![0_u8; 512];
    let read = tokio::time::timeout(TIMEOUT, stream.read(&mut buffer))
        .await
        .map_err(|_| "read timed out".to_string())?
        .map_err(|error| format!("read failed: {error}"))?;
    let head = String::from_utf8_lossy(&buffer[..read]);
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| format!("invalid response status line: {head}"))?;
    Ok(status)
}

/// 是否启用了 outbox 模式（装配层用它决定是否起 worker）。
pub fn enabled() -> bool {
    std::env::var("BASE_EVENT_OUTBOX").as_deref() == Ok("1")
}

/// 供 `external::build_deps` 复用的队列表名（保证两边一致）。
pub const OUTBOX_TABLE: &str = EVENT_OUTBOX_TABLE;

#[cfg(test)]
mod tests {
    use super::*;

    /// 起一个最小的 HTTP 服务，验证 `post_json` 真的发出请求并读到状态码。
    #[tokio::test]
    async fn post_json_sends_a_post_and_reads_the_status() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut buffer = vec![0_u8; 1024];
            let read = socket.read(&mut buffer).await.expect("read");
            let request = String::from_utf8_lossy(&buffer[..read]).to_string();
            socket
                .write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\n\r\n")
                .await
                .expect("write");
            request
        });

        let status = post_json(
            &format!("http://{addr}"),
            "/internal/events",
            r#"{"events":[]}"#,
        )
        .await
        .expect("投递应成功");
        assert_eq!(status, 202);

        let request = server.await.expect("server");
        assert!(request.starts_with("POST /internal/events HTTP/1.1"), "{request}");
        assert!(request.contains(r#"{"events":[]}"#), "{request}");
    }

    #[tokio::test]
    async fn https_is_rejected_with_a_clear_reason() {
        let error = post_json("https://example.com", "/x", "{}")
            .await
            .expect_err("https 暂不支持");
        assert!(error.contains("only http://"), "{error}");
    }
}
