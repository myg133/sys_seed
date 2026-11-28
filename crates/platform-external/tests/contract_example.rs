//! 用 BA 的契约示例（`examples/manifest.aibridge.json`）做端到端解析。
//!
//! `tests/fixtures/manifest.aibridge.json` 与
//! `BA/contracts/external-module-integration/examples/manifest.aibridge.json`
//! 逐字节一致；BA 目录不在代码 worktree 内，所以复制一份作为测试夹具。

use platform_external::{
    AdminPage, BusinessPath, Capability, ConfigScope, EventDelivery, ExternalManifest, Placement,
    Reachability,
};

const EXAMPLE: &str = include_str!("fixtures/manifest.aibridge.json");

fn example() -> ExternalManifest {
    ExternalManifest::parse_checked(EXAMPLE).expect("BA example must parse and validate")
}

#[test]
fn ba_example_parses_and_has_no_blocking_issues() {
    let manifest = example();

    assert_eq!(manifest.id, "aibridge");
    assert_eq!(manifest.name, "AI-Bridge");
    assert_eq!(manifest.version, "1.4.0");
    assert!(manifest.enabled);
    assert!(
        manifest.is_valid(),
        "expected no errors: {:#?}",
        manifest.validate()
    );

    let capabilities = manifest.known_capabilities();
    assert_eq!(
        capabilities,
        vec![
            Capability::Manifest,
            Capability::Config,
            Capability::AdminUi,
            Capability::Events,
            Capability::AuditManagement,
        ]
    );
}

#[test]
fn ba_example_config_descriptors_are_typed() {
    let manifest = example();
    assert_eq!(manifest.config.len(), 3);

    let max_trust = &manifest.config["app.aibridge.maxTrustLevel"];
    assert_eq!(max_trust.kind, "enum");
    assert_eq!(
        max_trust.scopes,
        vec![ConfigScope::Platform, ConfigScope::Tenant]
    );
    assert!(!max_trust.user_editable);
    assert_eq!(max_trust.order, Some(10));
    assert_eq!(max_trust.group.as_deref(), Some("trust"));
    assert_eq!(max_trust.options.len(), 3);
    assert_eq!(max_trust.options[1].value, serde_json::json!("assist"));
    assert_eq!(max_trust.options[1].label_key, "aibridge.trust.assist");

    let origins = &manifest.config["app.aibridge.allowedOrigins"];
    assert_eq!(origins.kind, "stringList");
    assert_eq!(origins.default, Some(serde_json::json!([])));
    assert!(origins.options.is_empty());
}

#[test]
fn ba_example_runtime_and_admin_are_preserved() {
    let manifest = example();

    let runtime = manifest.runtime.as_ref().expect("runtime");
    assert_eq!(runtime.kind, "remote");
    assert_eq!(
        runtime.base_url.as_deref(),
        Some("https://aibridge.example.com")
    );
    assert_eq!(runtime.health_path.as_deref(), Some("/healthz"));
    assert_eq!(runtime.ready_path.as_deref(), Some("/readyz"));
    assert_eq!(runtime.contract.as_deref(), Some("1.0"));
    assert_eq!(runtime.reachability, Reachability::Bidirectional);
    assert_eq!(runtime.event_delivery, EventDelivery::Webhook);
    assert_eq!(runtime.business_path, BusinessPath::None);
    assert!(runtime.routes.is_empty());

    let admin = manifest.admin.as_ref().expect("admin");
    assert_eq!(admin.version, "1.1");
    assert_eq!(admin.pages.len(), 1);
    let page: &AdminPage = &admin.pages[0];
    assert_eq!(page.id, "settings");
    assert_eq!(page.placement, Placement::App);
    assert_eq!(page.permission.as_deref(), Some("aibridge:config:read"));
    assert_eq!(page.sections.len(), 2);
    assert_eq!(page.sections[0].component(), Some("form"));
}

#[test]
fn ba_example_permissions_and_menus_are_consistent() {
    let manifest = example();
    let codes: Vec<&str> = manifest
        .permissions
        .iter()
        .map(|permission| permission.code.as_str())
        .collect();
    assert_eq!(codes, vec!["aibridge:config:read", "aibridge:config:write"]);
    assert_eq!(manifest.menus.len(), 1);
    assert_eq!(
        manifest.menus[0].perm.as_deref(),
        Some("aibridge:config:read")
    );
    assert!(manifest.dependencies.is_empty());
    assert_eq!(manifest.error_codes.len(), 1);
    assert_eq!(manifest.error_codes[0].code, "AIBRIDGE_ORIGIN_NOT_ALLOWED");
    assert_eq!(manifest.error_codes[0].http_status, Some(403));
}
