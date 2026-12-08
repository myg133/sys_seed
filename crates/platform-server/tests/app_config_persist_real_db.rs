//! 应用配置持久化的真库用例（TD-095）。
//!
//! 覆盖：写入落库、读回、`null` 删覆盖、启动装载（hydrate）后有效值正确。
//! 只在 `base_test` 上跑，需要 `DATABASE_URL_TEST`（见 `support::setup_database`）。

mod support;

use std::collections::BTreeMap;

use platform_core::RequestContext;
use platform_db::{DbOptions, TenantDb};
use platform_external::PgExternalConfigStore;
use platform_external::app_config::{
    AppConfigService, ConfigScope, ConfigTarget, HydratedRow,
};
use platform_external::config::ConfigDescriptor;
use serde_json::{Value, json};

const APP: &str = "cfgpersist-demo";
const KEY: &str = "app.cfgpersist-demo.mode";

fn descriptor(scopes: &[ConfigScope], default: Value) -> ConfigDescriptor {
    ConfigDescriptor {
        kind: "string".to_string(),
        scopes: scopes.to_vec(),
        user_editable: true,
        label_key: None,
        description_key: None,
        default: Some(default),
        options: Vec::new(),
        group: None,
        order: None,
        advanced: false,
        schema: None,
    }
}

fn service() -> AppConfigService {
    let mut descriptors = BTreeMap::new();
    descriptors.insert(
        KEY.to_string(),
        descriptor(
            &[
                ConfigScope::Platform,
                ConfigScope::Tenant,
                ConfigScope::User,
            ],
            json!("guide"),
        ),
    );
    AppConfigService::new(descriptors)
}

async fn store() -> PgExternalConfigStore {
    let url = support::setup_database().await;
    let db = TenantDb::connect(&url, DbOptions::default())
        .await
        .expect("应用角色连接应可用");
    PgExternalConfigStore::new(db)
}

fn tenant_ctx(tenant: &str) -> RequestContext {
    RequestContext::new().with_tenant(tenant.to_string())
}

#[tokio::test]
async fn tenant_override_is_persisted_and_reloads() {
    let store = store().await;
    let tenant = support::unique_tenant("cfg-tenant");
    let ctx = tenant_ctx(&tenant);

    store
        .upsert(
            &ctx,
            ConfigScope::Tenant,
            APP,
            None,
            &[(KEY.to_string(), json!("act"))],
        )
        .await
        .expect("写入应成功");

    let rows = store.load_tenant(&ctx, APP).await.expect("读回应成功");
    assert_eq!(rows.len(), 1, "应正好一行（{rows:?}）");
    assert_eq!(rows[0].value, json!("act"));

    // 模拟平台重启：新服务实例 + 装载。
    let config = service();
    config.hydrate(
        &rows
            .into_iter()
            .map(|row| HydratedRow {
                scope: ConfigScope::Tenant,
                tenant_id: tenant.clone(),
                user_id: row.user_id,
                app_id: row.app_id,
                key: row.key,
                value: row.value,
            })
            .collect::<Vec<_>>(),
    );

    let effective = config.effective(&ConfigTarget::new(APP, tenant.clone()));
    assert_eq!(effective.items[KEY].value, json!("act"));
    assert_eq!(
        effective.items[KEY].source,
        platform_external::app_config::SourceLayer::Tenant
    );
}

#[tokio::test]
async fn null_value_deletes_the_override() {
    let store = store().await;
    let tenant = support::unique_tenant("cfg-null");
    let ctx = tenant_ctx(&tenant);

    store
        .upsert(
            &ctx,
            ConfigScope::Tenant,
            APP,
            None,
            &[(KEY.to_string(), json!("act"))],
        )
        .await
        .expect("写入应成功");
    store
        .upsert(
            &ctx,
            ConfigScope::Tenant,
            APP,
            None,
            &[(KEY.to_string(), Value::Null)],
        )
        .await
        .expect("删除应成功");

    let rows = store.load_tenant(&ctx, APP).await.expect("读回应成功");
    assert!(rows.is_empty(), "null 应删除覆盖，实际 {rows:?}");
}

#[tokio::test]
async fn user_override_is_scoped_to_the_user() {
    let store = store().await;
    let tenant = support::unique_tenant("cfg-user");
    let ctx = tenant_ctx(&tenant);
    let alice = "u-alice";
    let bob = "u-bob";

    store
        .upsert(
            &ctx,
            ConfigScope::User,
            APP,
            Some(alice),
            &[(KEY.to_string(), json!("act"))],
        )
        .await
        .expect("写入应成功");

    let rows = store.load_tenant(&ctx, APP).await.expect("读回应成功");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].user_id, alice);

    let config = service();
    config.hydrate(
        &rows
            .into_iter()
            .map(|row| HydratedRow {
                scope: ConfigScope::User,
                tenant_id: tenant.clone(),
                user_id: row.user_id,
                app_id: row.app_id,
                key: row.key,
                value: row.value,
            })
            .collect::<Vec<_>>(),
    );

    let alice_target = ConfigTarget::new(APP, tenant.clone()).with_user(alice);
    let bob_target = ConfigTarget::new(APP, tenant.clone()).with_user(bob);
    assert_eq!(config.effective(&alice_target).items[KEY].value, json!("act"));
    assert_eq!(
        config.effective(&bob_target).items[KEY].value,
        json!("guide"),
        "别人的用户覆盖不能漏过来"
    );
}

#[tokio::test]
async fn platform_override_is_visible_to_every_tenant() {
    let store = store().await;
    let tenant = support::unique_tenant("cfg-platform");
    let ctx = tenant_ctx(&tenant);

    store
        .upsert(
            &ctx,
            ConfigScope::Platform,
            APP,
            None,
            &[(KEY.to_string(), json!("assist"))],
        )
        .await
        .expect("平台层写入应成功");

    // 平台行对所有租户可见。
    let rows = store
        .load_platform(&ctx, APP)
        .await
        .expect("平台层读回应成功");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].tenant_id, "");
    assert_eq!(rows[0].user_id, "");

    // 清理，避免影响其它用例。
    store
        .upsert(
            &ctx,
            ConfigScope::Platform,
            APP,
            None,
            &[(KEY.to_string(), Value::Null)],
        )
        .await
        .expect("平台层删除应成功");
}
