//! 配置变更的**跨实例广播**（TD-096）。
//!
//! `AppConfigService` 的配置数据（`layers`）与缓存都是进程内的：一个实例写配置后，
//! 其它实例要等 TTL（默认 120s）过期才能读到新值 —— 多副本部署时这就是
//! 「写入成功但别的副本仍返回旧值」。
//!
//! 这里用 PostgreSQL 的 `LISTEN/NOTIFY` 补上失效信号：
//!
//! - 写入侧：`PgExternalConfigStore::notify_change` 发 `NOTIFY app_config_changed`
//!   （事务提交后投递）；
//! - 读取侧：每个实例在后台订阅，收到通知后**从库里重新加载该应用的全部层**
//!   并替换本地 `layers`。
//!
//! # 为什么不是「只清缓存」
//!
//! 只清缓存会重建出**同样陈旧**的值：`layers` 是内存数据，别的实例的 layers
//! 里根本没有这次写入。必须回源（按租户逐层读）。
//!
//! # 断线
//!
//! 连接断开后 2s 重连；重连成功先做一次全量刷新（断线期间的通知已经丢了）。

use std::sync::Arc;
use std::time::Duration;

use platform_core::context::RequestContext;
use platform_db::{DbOptions, TenantDb};
use platform_external::app_config::HydratedRow;
use platform_external::app_config_store::CONFIG_CHANGED_CHANNEL;
use platform_external::config::ConfigScope;
use platform_external::{AppConfigService, PgExternalConfigStore};
use sqlx::postgres::PgListener;

/// 启动订阅任务（连接失败只告警，不影响进程启动）。
pub fn spawn(database_url: &str, config: Arc<AppConfigService>) {
    let url = database_url.to_string();
    tokio::spawn(async move {
        let db = match TenantDb::connect(&url, DbOptions::default()).await {
            Ok(db) => db,
            Err(error) => {
                tracing::warn!(%error, "配置变更订阅无法连接数据库，已放弃");
                return;
            }
        };
        let store = Arc::new(PgExternalConfigStore::new(db));
        loop {
            match listen(&url, &config, &store).await {
                Ok(()) => {}
                Err(error) => {
                    tracing::warn!(%error, "配置变更订阅中断，2 秒后重连");
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
            }
        }
    });
}

async fn listen(
    url: &str,
    config: &AppConfigService,
    store: &PgExternalConfigStore,
) -> Result<(), String> {
    let mut listener = PgListener::connect(url)
        .await
        .map_err(|error| error.to_string())?;
    listener
        .listen(CONFIG_CHANGED_CHANNEL)
        .await
        .map_err(|error| error.to_string())?;
    tracing::info!(channel = CONFIG_CHANGED_CHANNEL, "已订阅配置变更广播");

    loop {
        let notification = listener.recv().await.map_err(|error| error.to_string())?;
        let app_id = notification.payload().to_string();
        match reload_app(store, config, &app_id).await {
            Ok(rows) => tracing::info!(app = %app_id, rows, "按广播刷新应用配置"),
            Err(error) => {
                // 回源失败：保守地清空全部缓存（下次读会重建，至少不会长期陈旧）。
                tracing::warn!(app = %app_id, %error, "按广播刷新失败，清空本地缓存");
                config.invalidate_all();
            }
        }
    }
}

/// 从库里重新加载某个应用的全部层（platform + 各租户的 tenant/user）。
async fn reload_app(
    store: &PgExternalConfigStore,
    config: &AppConfigService,
    app_id: &str,
) -> Result<usize, String> {
    let platform_ctx = RequestContext::new().with_tenant("platform");
    let mut rows = Vec::new();

    for row in store
        .load_platform(&platform_ctx, app_id)
        .await
        .map_err(|error| error.to_string())?
    {
        rows.push(HydratedRow {
            scope: ConfigScope::Platform,
            tenant_id: String::new(),
            user_id: String::new(),
            app_id: row.app_id,
            key: row.key,
            value: row.value,
        });
    }

    for tenant in store
        .list_tenants()
        .await
        .map_err(|error| error.to_string())?
    {
        let ctx = RequestContext::new().with_tenant(tenant.clone());
        for row in store
            .load_tenant(&ctx, app_id)
            .await
            .map_err(|error| error.to_string())?
        {
            let scope = if row.user_id.is_empty() {
                ConfigScope::Tenant
            } else {
                ConfigScope::User
            };
            rows.push(HydratedRow {
                scope,
                tenant_id: tenant.clone(),
                user_id: row.user_id,
                app_id: row.app_id,
                key: row.key,
                value: row.value,
            });
        }
    }

    let count = rows.len();
    config.replace_app_layers(app_id, &rows);
    Ok(count)
}
