//! 负向用例：每条对应契约里的一条 fail-fast 规则（§3 / §9 / §13 / §17）。

use platform_external::{ExternalManifest, Issue, Severity};
use serde_json::{Value, json};

fn base_manifest() -> Value {
    json!({
        "id": "demo",
        "name": "Demo",
        "version": "1.0.0",
        "enabled": true,
        "capabilities": ["manifest", "config"],
        "permissions": [
            { "code": "demo:config:read", "name": "查看设置", "type": "menu" }
        ],
        "menus": [],
        "dependencies": [],
        "config": {
            "app.demo.mode": {
                "type": "enum",
                "scopes": ["platform", "tenant"],
                "userEditable": false,
                "labelKey": "demo.mode.label",
                "default": "a",
                "options": [
                    { "value": "a", "labelKey": "demo.mode.a" },
                    { "value": "b", "labelKey": "demo.mode.b" }
                ],
                "group": "general",
                "order": 10
            }
        },
        "runtime": {
            "kind": "remote",
            "baseUrl": "https://demo.example.com",
            "healthPath": "/healthz",
            "contract": "1.0",
            "reachability": "bidirectional",
            "eventDelivery": "webhook",
            "businessPath": "none",
            "routes": []
        },
        "errorCodes": []
    })
}

fn parse(value: &Value) -> ExternalManifest {
    ExternalManifest::parse_str(&value.to_string()).expect("test manifest must deserialize")
}

fn errors(value: &Value) -> Vec<Issue> {
    parse(value)
        .validate()
        .into_iter()
        .filter(Issue::is_error)
        .collect()
}

fn assert_error(value: &Value, path: &str, needle: &str) {
    let issues = errors(value);
    assert!(
        issues
            .iter()
            .any(|issue| issue.path == path && issue.message.contains(needle)),
        "expected an error at {path} containing {needle:?}, got:\n{issues:#?}"
    );
}

fn add_admin(value: &mut Value, page: Value) {
    value["capabilities"] = json!(["manifest", "config", "admin-ui"]);
    value["admin"] = json!({ "version": "1.1", "pages": [page] });
}

#[test]
fn minimal_manifest_is_valid() {
    let manifest = parse(&base_manifest());
    let issues = manifest.validate();
    assert!(manifest.is_valid(), "unexpected issues: {issues:#?}");
}

#[test]
fn missing_config_is_rejected() {
    let mut value = base_manifest();
    value.as_object_mut().unwrap().remove("config");
    assert_error(&value, "config", "at least one descriptor");
}

#[test]
fn admin_ui_without_config_capability_is_rejected() {
    let mut value = base_manifest();
    value["capabilities"] = json!(["manifest", "admin-ui"]);
    value["admin"] = json!({
        "version": "1.1",
        "pages": [{ "id": "settings", "placement": "app", "title": "设置", "sections": [] }]
    });
    assert_error(&value, "capabilities", "admin-ui");
    assert_error(&value, "capabilities", "config");
}

#[test]
fn permission_must_have_exactly_three_segments() {
    let mut value = base_manifest();
    value["permissions"] = json!([
        { "code": "demo:config:read:extra", "name": "四段权限点", "type": "menu" }
    ]);
    assert_error(&value, "permissions[0].code", "three segments");
}

#[test]
fn unknown_admin_component_is_rejected() {
    let mut value = base_manifest();
    add_admin(
        &mut value,
        json!({
            "id": "settings",
            "placement": "app",
            "title": "设置",
            "sections": [{ "component": "chart", "title": "图表" }]
        }),
    );
    assert_error(
        &value,
        "admin.pages[0].sections[0].component",
        "unknown component",
    );
}

#[test]
fn profile_page_rejects_non_user_editable_field() {
    let mut value = base_manifest();
    add_admin(
        &mut value,
        json!({
            "id": "my-preferences",
            "placement": "profile",
            "title": "我的偏好",
            "sections": [{
                "component": "form",
                "title": "偏好",
                "source": { "type": "config", "scope": "user" },
                "fields": [{ "key": "app.demo.mode", "label": "模式", "type": "select" }]
            }]
        }),
    );
    assert_error(
        &value,
        "admin.pages[0].sections[0].fields[0].key",
        "userEditable",
    );
}

#[test]
fn proxy_path_must_start_with_api() {
    let mut value = base_manifest();
    add_admin(
        &mut value,
        json!({
            "id": "settings",
            "placement": "app",
            "title": "设置",
            "sections": [{
                "component": "stats",
                "title": "指标",
                "source": { "type": "proxy", "url": "/metrics" },
                "items": [{ "key": "calls", "label": "调用" }]
            }]
        }),
    );
    assert_error(
        &value,
        "admin.pages[0].sections[0].source.url",
        "must start with /api/",
    );
}

#[test]
fn proxy_path_must_be_declared_in_runtime_routes() {
    let mut value = base_manifest();
    add_admin(
        &mut value,
        json!({
            "id": "settings",
            "placement": "app",
            "title": "设置",
            "sections": [{
                "component": "stats",
                "title": "指标",
                "source": { "type": "proxy", "url": "/api/demo/metrics" },
                "items": [{ "key": "calls", "label": "调用" }]
            }]
        }),
    );
    assert_error(
        &value,
        "admin.pages[0].sections[0].source.url",
        "not declared in runtime.routes",
    );
}

#[test]
fn enum_config_requires_options() {
    let mut value = base_manifest();
    value["config"]["app.demo.mode"]["options"] = json!([]);
    assert_error(&value, "config.app.demo.mode", "at least one option");
}

#[test]
fn secret_ref_must_not_appear_in_user_scope() {
    let mut value = base_manifest();
    value["config"]["app.demo.token"] = json!({
        "type": "secretRef",
        "scopes": ["platform", "user"],
        "userEditable": false,
        "labelKey": "demo.token.label"
    });
    assert_error(&value, "config.app.demo.token", "user scope");
}

#[test]
fn profile_page_rejects_secret_ref_field() {
    let mut value = base_manifest();
    value["config"]["app.demo.token"] = json!({
        "type": "secretRef",
        "scopes": ["platform"],
        "userEditable": false,
        "labelKey": "demo.token.label"
    });
    add_admin(
        &mut value,
        json!({
            "id": "my-preferences",
            "placement": "profile",
            "title": "我的偏好",
            "sections": [{
                "component": "form",
                "title": "密钥",
                "source": { "type": "config", "scope": "user" },
                "fields": [{ "key": "app.demo.token", "label": "令牌", "type": "secretRef" }]
            }]
        }),
    );
    assert_error(
        &value,
        "admin.pages[0].sections[0].fields[0].key",
        "secretRef",
    );
}

#[test]
fn remote_runtime_requires_base_url() {
    let mut value = base_manifest();
    value["runtime"] = json!({ "kind": "remote", "contract": "1.0" });
    assert_error(&value, "runtime.baseUrl", "required");
}

#[test]
fn contract_version_must_be_major_minor() {
    let mut value = base_manifest();
    value["runtime"]["contract"] = json!("v1");
    assert_error(&value, "runtime.contract", "<major>.<minor>");
}

#[test]
fn runtime_route_path_must_start_with_api() {
    let mut value = base_manifest();
    value["runtime"]["routes"] = json!([{ "method": "GET", "path": "/demo/metrics" }]);
    assert_error(&value, "runtime.routes[0].path", "must start with /api/");
}

#[test]
fn admin_page_ids_must_be_unique() {
    let mut value = base_manifest();
    add_admin(
        &mut value,
        json!({
            "id": "settings",
            "placement": "app",
            "title": "设置",
            "sections": []
        }),
    );
    value["admin"]["pages"] = json!([
        { "id": "settings", "placement": "app", "title": "设置", "sections": [] },
        { "id": "settings", "placement": "app", "title": "重复", "sections": [] }
    ]);
    assert_error(&value, "admin.pages[1].id", "duplicate page id");
}

#[test]
fn field_key_must_be_declared_in_config() {
    let mut value = base_manifest();
    add_admin(
        &mut value,
        json!({
            "id": "settings",
            "placement": "app",
            "title": "设置",
            "sections": [{
                "component": "form",
                "title": "表单",
                "source": { "type": "config", "scope": "tenant" },
                "fields": [{ "key": "app.demo.unknown", "label": "未知", "type": "text" }]
            }]
        }),
    );
    assert_error(
        &value,
        "admin.pages[0].sections[0].fields[0].key",
        "not declared in config",
    );
}

#[test]
fn config_key_must_use_app_id_prefix() {
    let mut value = base_manifest();
    value["config"]["demo.mode"] = json!({
        "type": "string",
        "scopes": ["platform"],
        "labelKey": "demo.mode.label"
    });
    assert_error(&value, "config.demo.mode", "app.demo.");
}

#[test]
fn unknown_capability_is_a_warning_not_an_error() {
    let mut value = base_manifest();
    value["capabilities"] = json!(["manifest", "config", "quantum-teleport"]);
    let issues = parse(&value).validate();
    assert!(
        !issues.iter().any(Issue::is_error),
        "unknown capability must not block startup: {issues:#?}"
    );
    assert!(issues.iter().any(|issue| {
        issue.severity == Severity::Warning
            && issue.path == "capabilities[2]"
            && issue.message.contains("ignored")
    }));
}

#[test]
fn valid_profile_page_with_user_editable_field_passes() {
    let mut value = base_manifest();
    value["config"]["app.demo.nickname"] = json!({
        "type": "string",
        "scopes": ["platform", "tenant", "user"],
        "userEditable": true,
        "labelKey": "demo.nickname.label"
    });
    add_admin(
        &mut value,
        json!({
            "id": "my-preferences",
            "placement": "profile",
            "title": "我的偏好",
            "sections": [{
                "component": "form",
                "title": "偏好",
                "source": { "type": "config", "scope": "user" },
                "fields": [{ "key": "app.demo.nickname", "label": "昵称", "type": "text" }]
            }]
        }),
    );
    let manifest = parse(&value);
    let issues = manifest.validate();
    assert!(manifest.is_valid(), "unexpected errors: {issues:#?}");
}
