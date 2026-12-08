//! 多 IdP（阶段 1）：`platform_tenant_idp` 驱动登录页的 provider 列表。
//!
//! 覆盖：表里有 IdP 时 `/sso/providers` 的来源、`idpId` 选择、非法的 idpId。

mod sso_support;

use platform_core::RequestContext;
use platform_db::{DbOptions, TenantDb};
use platform_iam::sso::idps::{IdpBody, insert_idp};
use serde_json::json;
use sso_support::{build_stack, setup_database, unique_tenant};

fn oidc_body(id: &str, name: &str) -> IdpBody {
    IdpBody {
        id: Some(id.to_string()),
        protocol: "oidc".to_string(),
        name: name.to_string(),
        enabled: Some(true),
        config: json!({
            "issuer": "https://idp.example.com",
            "clientId": "cid",
            "redirectUri": "https://app.example.com/api/iam/sso/oidc/callback"
        }),
        domains: vec!["example.com".to_string()],
        priority: Some(0),
    }
}

#[tokio::test]
async fn providers_come_from_the_idp_table_not_the_legacy_config() {
    let app_url = setup_database().await;
    let db = TenantDb::connect(&app_url, DbOptions::default())
        .await
        .expect("应用角色连接应可用");
    let tenant = unique_tenant("multi-idp");
    let ctx = RequestContext::new().with_tenant(tenant.clone());

    insert_idp(&db, &ctx, &oidc_body("corp-oidc", "Corp SSO"))
        .await
        .expect("插入 IdP 应成功");

    let stack = build_stack(&app_url).await;
    let providers = stack
        .service
        .sso_providers(&ctx)
        .await
        .expect("provider 列表应可读");

    assert_eq!(providers.len(), 1, "应只返回表里的那一条：{providers:?}");
    assert_eq!(providers[0].id, "corp-oidc");
    assert_eq!(providers[0].kind, "oidc");
    assert_eq!(providers[0].label, "Corp SSO");
    let authorize = providers[0]
        .authorize_url
        .as_deref()
        .expect("OIDC 必须有 authorize_url");
    assert!(authorize.contains("idpId=corp-oidc"), "{authorize}");
    assert!(authorize.contains(&format!("tenant={tenant}")), "{authorize}");
}

#[tokio::test]
async fn unknown_idp_id_is_rejected_without_touching_the_network() {
    let app_url = setup_database().await;
    let tenant = unique_tenant("multi-idp-missing");
    let ctx = RequestContext::new().with_tenant(tenant);
    let stack = build_stack(&app_url).await;

    let error = stack
        .service
        .begin_oidc_authorize(&ctx, Some("does-not-exist"))
        .await
        .expect_err("不存在的 IdP 必须被拒绝");
    assert_eq!(
        error.code(),
        "SSO_PROVIDER_NOT_CONFIGURED",
        "错误码不应泄露内部细节：{}",
        error.code()
    );
}
