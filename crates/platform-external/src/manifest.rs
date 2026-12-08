//! 外部模块 manifest：反序列化、能力/配置/管理面/拓扑校验。
//!
//! 与 `platform_core::extension::manifest::Manifest` 的区别见 crate 文档：
//! 外部契约多出 `capabilities` / `config` 的 UI 描述字段 / `runtime` / `admin`，
//! core 的 `deny_unknown_fields` 会把这些字段一律判为未知，所以这里独立定义。
//!
//! 校验只产出 [`Issue`]，不 panic、不做 I/O；调用方决定 fail-fast 还是降级。

use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::capability::Capability;
use crate::config::{ConfigDescriptor, ConfigScope, ConfigType};

/// 契约 §13.3 的组件白名单（v1 只渲染这 6 个）。
pub const ADMIN_COMPONENTS: [&str; 6] = ["form", "table", "stats", "actions", "tabs", "section"];

/// `form.fields[].type` 的 v1 白名单（契约 §13.4）。
///
/// 未知类型只告警、不阻断：前端渲染不出的字段会降级成文本，
/// 而 manifest 因此被整版拒绝，代价明显更大。
pub const ADMIN_FIELD_TYPES: [&str; 10] = [
    "text",
    "textarea",
    "number",
    "integer",
    "boolean",
    "select",
    "date",
    "datetime",
    "stringList",
    "secretRef",
];

/// 单个页面的区块数不限，但页面数上限 50（§13.7）。
pub const MAX_ADMIN_PAGES: usize = 50;

/// 描述文件大小上限 256 KB（§13.7）。
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;

/// 校验问题的严重级别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// 可降级 / 可忽略（未知能力、未知类型、缺省的可选字段）。
    Warning,
    /// 必须阻断（§13.6 fail-fast 范围）。
    Error,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Warning => f.write_str("warning"),
            Self::Error => f.write_str("error"),
        }
    }
}

/// 一条校验问题：字段路径 + 面向开发者的原因。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    /// 严重级别。
    pub severity: Severity,
    /// 字段路径，如 `admin.pages[0].sections[1].component`。
    pub path: String,
    /// 面向开发者的原因（英文，与 core manifest 的措辞风格一致）。
    pub message: String,
}

impl Issue {
    /// 构造一条错误。
    pub fn error(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            path: path.into(),
            message: message.into(),
        }
    }

    /// 构造一条告警。
    pub fn warning(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            path: path.into(),
            message: message.into(),
        }
    }

    /// 是否为阻断级问题。
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}: {}", self.severity, self.path, self.message)
    }
}

/// manifest 解析 / 校验失败。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    /// JSON 语法错误或文件读取失败。
    Json(String),
    /// 解析成功但存在阻断级校验问题。
    Invalid(Vec<Issue>),
}

impl ManifestError {
    /// 稳定的机器可读错误码。
    pub fn code(&self) -> &'static str {
        match self {
            Self::Json(_) => "EXTERNAL_MANIFEST_JSON_INVALID",
            Self::Invalid(_) => "EXTERNAL_MANIFEST_INVALID",
        }
    }

    /// 校验问题列表；JSON 语法错误时为空。
    pub fn issues(&self) -> &[Issue] {
        match self {
            Self::Json(_) => &[],
            Self::Invalid(issues) => issues,
        }
    }
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(reason) => write!(f, "manifest is not valid JSON: {reason}"),
            Self::Invalid(issues) => {
                let errors = issues.iter().filter(|issue| issue.is_error()).count();
                match issues.iter().find(|issue| issue.is_error()) {
                    Some(first) => {
                        write!(f, "manifest failed validation ({errors} error(s)): {first}")
                    }
                    None => f.write_str("manifest failed validation"),
                }
            }
        }
    }
}

impl std::error::Error for ManifestError {}

/// 权限点类型（与 core `PermissionType` 同名同值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PermissionType {
    /// 菜单。
    Menu,
    /// 按钮。
    Button,
    /// 字段。
    Field,
    /// 数据。
    Data,
}

/// 权限点声明：`module:resource:action`（三段）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionSpec {
    /// 权限点编码。
    pub code: String,
    /// 权限点名称。
    pub name: String,
    /// 权限点类型。
    #[serde(rename = "type")]
    pub kind: PermissionType,
}

/// 菜单声明。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuSpec {
    /// 菜单名称。
    pub label: String,
    /// 图标名。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// 前端路由。
    pub route: String,
    /// 访问所需权限点（必须在 `permissions` 注册）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub perm: Option<String>,
}

/// 错误码声明（附录 B）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorCodeSpec {
    /// 错误码，如 `AIBRIDGE_ORIGIN_NOT_ALLOWED`。
    pub code: String,
    /// 建议的 HTTP 状态码。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_status: Option<u16>,
    /// 文案 i18n key。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_key: Option<String>,
}

/// 租户作用域声明（平台据此生成 RLS 策略，表名会进 DDL，不能放宽）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TenantScopedSpec {
    /// 按租户隔离的表名（不含 schema）。
    pub tables: Vec<String>,
    /// 租户列名，默认 `tenant_id`。
    #[serde(default = "default_tenant_column")]
    pub column: String,
}

fn default_tenant_column() -> String {
    "tenant_id".to_string()
}

/// 可达性（§17.1）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reachability {
    /// A 双向可达：平台能访问模块。
    Bidirectional,
    /// B 仅出站：模块能访问平台，平台访问不到模块。
    OutboundOnly,
}

impl Reachability {
    /// 契约字符串。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bidirectional => "bidirectional",
            Self::OutboundOnly => "outbound-only",
        }
    }
}

impl fmt::Display for Reachability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 配置变更事件的投递方式（§17.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EventDelivery {
    /// 平台 → 模块 webhook。
    Webhook,
    /// 模块 → 平台长轮询。
    LongPoll,
}

impl EventDelivery {
    /// 契约字符串。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Webhook => "webhook",
            Self::LongPoll => "long-poll",
        }
    }
}

impl fmt::Display for EventDelivery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 业务请求路径（§17.5）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BusinessPath {
    /// 网关反代。
    Gateway,
    /// 命令队列。
    CommandQueue,
    /// 不承载业务请求。
    None,
}

impl BusinessPath {
    /// 契约字符串。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gateway => "gateway",
            Self::CommandQueue => "command-queue",
            Self::None => "none",
        }
    }
}

impl fmt::Display for BusinessPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// `runtime.routes[]`：模块暴露的、允许平台访问的路径。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeRoute {
    /// HTTP 方法，默认 `GET`。
    #[serde(default = "default_method")]
    pub method: String,
    /// 路径，必须以 `/api/` 开头。
    pub path: String,
    /// 访问所需权限点。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<String>,
    /// 说明。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

fn default_method() -> String {
    "GET".to_string()
}

/// 运行拓扑声明（§17.5）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeSpec {
    /// 运行形态，如 `remote` / `embedded`。
    pub kind: String,
    /// 远程模块的根地址；`kind = "remote"` 时必填（§17.1）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// 健康检查路径。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health_path: Option<String>,
    /// 就绪检查路径。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_path: Option<String>,
    /// 契约版本，形如 `1.0`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract: Option<String>,
    /// 可达性，默认双向。
    #[serde(default = "default_reachability")]
    pub reachability: Reachability,
    /// 事件投递方式，默认 webhook。
    #[serde(default = "default_event_delivery")]
    pub event_delivery: EventDelivery,
    /// 业务请求路径，默认 none。
    #[serde(default = "default_business_path")]
    pub business_path: BusinessPath,
    /// 对外暴露的路径清单。
    #[serde(
        default,
        deserialize_with = "null_as_default",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub routes: Vec<RuntimeRoute>,
}

/// 把显式的 `null` 当成「未提供」。
///
/// `#[serde(default)]` 只覆盖字段缺失；接入方（尤其是代码生成的客户端）
/// 经常把可选数组写成 `"routes": null`，裸 `Vec<T>` 会直接 422。
/// 契约的宽松原则：可选字段的 `null` 与缺失等价。
fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + serde::Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

fn default_reachability() -> Reachability {
    Reachability::Bidirectional
}

fn default_event_delivery() -> EventDelivery {
    EventDelivery::Webhook
}

fn default_business_path() -> BusinessPath {
    BusinessPath::None
}

impl RuntimeSpec {
    /// 路径是否已在 `routes` 中声明（§13.6 第 4 条）。
    pub fn declares(&self, path: &str) -> bool {
        self.routes.iter().any(|route| route.path == path)
    }
}

/// 页面归属（§13.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Placement {
    /// 应用管理页（管理员，可写 platform / tenant）。
    App,
    /// 个人中心（本人，可写 user）。
    Profile,
}

impl Placement {
    /// 契约字符串。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Profile => "profile",
        }
    }
}

impl fmt::Display for Placement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 一个区块描述。
///
/// §13.3 的区块 props 随组件而异，且平台只做白名单渲染 —— 这里保留原始
/// [`Value`]，校验时再检查 `component` 与各组件的关键 props，避免为每种组件
/// 维护一套互相漂移的结构体。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AdminSection {
    raw: Value,
}

impl AdminSection {
    /// 原始 JSON（不可变）。
    pub fn raw(&self) -> &Value {
        &self.raw
    }

    /// 从任意 JSON 构造（校验时判结构）。
    pub fn from_value(raw: Value) -> Self {
        Self { raw }
    }

    /// 声明的组件名；缺 `component` 或不是字符串时返回 `None`。
    pub fn component(&self) -> Option<&str> {
        self.raw.get("component").and_then(Value::as_str)
    }
}

/// 一个管理页（`app` 或 `profile`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminPage {
    /// 页内唯一 id。
    pub id: String,
    /// 归属。
    #[serde(default = "default_placement")]
    pub placement: Placement,
    /// 页面标题。
    pub title: String,
    /// 图标名。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// 访问所需权限点。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<String>,
    /// 区块列表。
    #[serde(default)]
    pub sections: Vec<AdminSection>,
}

fn default_placement() -> Placement {
    Placement::App
}

/// 管理面描述（§13）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminSpec {
    /// 描述格式版本，形如 `1.1`。
    pub version: String,
    /// 页面列表（上限 50）。
    #[serde(default)]
    pub pages: Vec<AdminPage>,
}

/// 外部模块 manifest（`external-module-integration v1`）。
///
/// 顶层**不**使用 `deny_unknown_fields`：外部模块可能先于平台升级，
/// 未知字段应被忽略；未知能力 / 未知类型由 [`Self::validate`] 告警。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalManifest {
    /// 模块 ID，必须与目录 / 应用标识一致。
    pub id: String,
    /// 模块名称。
    pub name: String,
    /// 语义化版本 `x.y.z`。
    pub version: String,
    /// 是否启用。
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// 能力声明（原样保留，未知能力告警而非解析失败）。
    #[serde(default, deserialize_with = "null_as_default")]
    pub capabilities: Vec<String>,
    /// 权限点。
    #[serde(default, deserialize_with = "null_as_default")]
    pub permissions: Vec<PermissionSpec>,
    /// 菜单。
    #[serde(default, deserialize_with = "null_as_default")]
    pub menus: Vec<MenuSpec>,
    /// 依赖的其它模块 ID。
    #[serde(default, deserialize_with = "null_as_default")]
    pub dependencies: Vec<String>,
    /// 配置 descriptor，键为 `app.<id>.<name>`。
    #[serde(default)]
    pub config: std::collections::BTreeMap<String, ConfigDescriptor>,
    /// 运行拓扑。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<RuntimeSpec>,
    /// 管理面描述。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admin: Option<AdminSpec>,
    /// 错误码。
    #[serde(default, deserialize_with = "null_as_default")]
    pub error_codes: Vec<ErrorCodeSpec>,
    /// 租户作用域。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_scoped: Option<TenantScopedSpec>,
}

fn default_enabled() -> bool {
    true
}

impl ExternalManifest {
    /// 解析 manifest 文本（只反序列化，不校验）。
    pub fn parse_str(raw: &str) -> Result<Self, ManifestError> {
        serde_json::from_str(raw).map_err(|error| ManifestError::Json(error.to_string()))
    }

    /// 从文件读取并解析（只反序列化，不校验）。
    pub fn from_path(path: &Path) -> Result<Self, ManifestError> {
        let raw = std::fs::read_to_string(path)
            .map_err(|error| ManifestError::Json(format!("cannot read file: {error}")))?;
        Self::parse_str(&raw)
    }

    /// 解析 + 校验；存在阻断级问题时返回全部问题。
    pub fn parse_checked(raw: &str) -> Result<Self, ManifestError> {
        if raw.len() > MAX_MANIFEST_BYTES {
            return Err(ManifestError::Invalid(vec![Issue::error(
                "manifest",
                format!("description exceeds the {MAX_MANIFEST_BYTES}-byte limit"),
            )]));
        }
        let manifest = Self::parse_str(raw)?;
        let issues = manifest.validate();
        if issues.iter().any(Issue::is_error) {
            Err(ManifestError::Invalid(issues))
        } else {
            Ok(manifest)
        }
    }

    /// 已知能力（去重，按声明顺序）。
    pub fn known_capabilities(&self) -> Vec<Capability> {
        let mut seen = BTreeSet::new();
        self.capabilities
            .iter()
            .filter_map(|raw| raw.parse::<Capability>().ok())
            .filter(|capability| seen.insert(*capability))
            .collect()
    }

    /// 校验全部规则，返回所有问题（不是只返回第一个）。
    pub fn validate(&self) -> Vec<Issue> {
        let mut issues = Vec::new();

        self.validate_header(&mut issues);
        let permissions = self.validate_permissions(&mut issues);
        self.validate_menus(&permissions, &mut issues);
        self.validate_dependencies(&mut issues);
        let capabilities = self.validate_capabilities(&mut issues);
        self.validate_config(&mut issues);
        self.validate_runtime(&capabilities, &permissions, &mut issues);
        self.validate_admin(&capabilities, &permissions, &mut issues);
        self.validate_error_codes(&mut issues);
        self.validate_tenant_scoped(&mut issues);

        issues
    }

    /// 是否存在阻断级问题。
    pub fn is_valid(&self) -> bool {
        !self.validate().iter().any(Issue::is_error)
    }

    fn validate_header(&self, issues: &mut Vec<Issue>) {
        if !is_module_id(&self.id) {
            issues.push(Issue::error(
                "id",
                "must match ^[a-z][a-z0-9]*(-[a-z][a-z0-9]*)*$",
            ));
        }
        if self.name.trim().is_empty() {
            issues.push(Issue::error("name", "must not be empty"));
        }
        if !is_semver(&self.version) {
            issues.push(Issue::error("version", "must match ^\\d+\\.\\d+\\.\\d+$"));
        }
    }

    fn validate_permissions(&self, issues: &mut Vec<Issue>) -> BTreeSet<String> {
        let mut declared = BTreeSet::new();
        for (index, permission) in self.permissions.iter().enumerate() {
            let path = format!("permissions[{index}]");
            if !is_permission_code(&permission.code) {
                issues.push(Issue::error(
                    format!("{path}.code"),
                    "must be exactly module:resource:action (three segments), each matching ^[a-z][a-z0-9-]*$",
                ));
            }
            if permission.name.trim().is_empty() {
                issues.push(Issue::error(format!("{path}.name"), "must not be empty"));
            }
            if !declared.insert(permission.code.clone()) {
                issues.push(Issue::warning(
                    format!("{path}.code"),
                    format!("duplicate permission code {:?}", permission.code),
                ));
            }
        }
        declared
    }

    fn validate_menus(&self, permissions: &BTreeSet<String>, issues: &mut Vec<Issue>) {
        for (index, menu) in self.menus.iter().enumerate() {
            let path = format!("menus[{index}]");
            if menu.label.trim().is_empty() {
                issues.push(Issue::error(format!("{path}.label"), "must not be empty"));
            }
            if !is_menu_route(&menu.route) {
                issues.push(Issue::error(
                    format!("{path}.route"),
                    "must match ^/[a-z0-9/-]*$",
                ));
            }
            if let Some(perm) = &menu.perm
                && !permissions.contains(perm)
            {
                issues.push(Issue::error(
                    format!("{path}.perm"),
                    format!("permission {perm:?} is not declared in permissions"),
                ));
            }
        }
    }

    fn validate_dependencies(&self, issues: &mut Vec<Issue>) {
        let mut seen = BTreeSet::new();
        for (index, dependency) in self.dependencies.iter().enumerate() {
            let path = format!("dependencies[{index}]");
            if !is_module_id(dependency) {
                issues.push(Issue::error(
                    path,
                    "must match ^[a-z][a-z0-9]*(-[a-z][a-z0-9]*)*$",
                ));
            }
            if dependency == &self.id {
                issues.push(Issue::error(
                    format!("dependencies[{index}]"),
                    "must not depend on itself",
                ));
            }
            if !seen.insert(dependency.clone()) {
                issues.push(Issue::warning(
                    format!("dependencies[{index}]"),
                    format!("duplicate dependency {dependency:?}"),
                ));
            }
        }
    }

    fn validate_capabilities(&self, issues: &mut Vec<Issue>) -> BTreeSet<Capability> {
        let mut declared = BTreeSet::new();
        for (index, raw) in self.capabilities.iter().enumerate() {
            match raw.parse::<Capability>() {
                Ok(capability) => {
                    if !declared.insert(capability) {
                        issues.push(Issue::warning(
                            format!("capabilities[{index}]"),
                            format!("duplicate capability {capability}"),
                        ));
                    }
                }
                // §3.2：未知能力忽略并告警。
                Err(error) => issues.push(Issue::warning(
                    format!("capabilities[{index}]"),
                    format!("{error}; it is ignored"),
                )),
            }
        }

        for required in Capability::all()
            .iter()
            .copied()
            .filter(|capability| capability.is_required())
        {
            if !declared.contains(&required) {
                issues.push(Issue::error(
                    "capabilities",
                    format!("required capability {required} is missing (§3.1)"),
                ));
            }
        }

        for capability in &declared {
            for dependency in capability.requires() {
                if !declared.contains(dependency) {
                    issues.push(Issue::error(
                        "capabilities",
                        format!("capability {capability} requires {dependency}"),
                    ));
                }
            }
        }

        if declared.contains(&Capability::ProxyHttp)
            && self
                .runtime
                .as_ref()
                .is_some_and(|runtime| runtime.reachability == Reachability::OutboundOnly)
        {
            issues.push(Issue::error(
                "capabilities",
                "capability 'proxy.http' is not available with reachability 'outbound-only' (§17.2)",
            ));
        }

        declared
    }

    fn validate_config(&self, issues: &mut Vec<Issue>) {
        if self.config.is_empty() {
            issues.push(Issue::error(
                "config",
                "the 'config' capability is mandatory and needs at least one descriptor (§9.2)",
            ));
        }

        let prefix = format!("app.{}.", self.id);
        for (key, descriptor) in &self.config {
            let path = format!("config.{key}");
            if !key.starts_with(&prefix) || key.len() == prefix.len() {
                issues.push(Issue::error(
                    &path,
                    format!("key must start with {prefix:?} (§9.4)"),
                ));
            }
            if descriptor.scopes.is_empty() {
                issues.push(Issue::warning(
                    &path,
                    "scopes is empty; the key can only use its default",
                ));
            }
            if descriptor.user_editable && !descriptor.scopes.contains(&ConfigScope::User) {
                issues.push(Issue::warning(
                    &path,
                    "userEditable is true but scopes does not include 'user'",
                ));
            }
            if descriptor
                .label_key
                .as_ref()
                .is_none_or(|label| label.trim().is_empty())
            {
                issues.push(Issue::warning(
                    &path,
                    "labelKey is missing; the platform falls back to the key itself (§9.4)",
                ));
            }

            match descriptor.config_type() {
                None => issues.push(Issue::warning(
                    &path,
                    format!(
                        "unknown type {:?}; it is rendered as text with a warning (§13.6)",
                        descriptor.kind
                    ),
                )),
                Some(ConfigType::Enum) if descriptor.options.is_empty() => {
                    issues.push(Issue::error(
                        &path,
                        "enum config must declare at least one option (§9.4)",
                    ));
                }
                Some(ConfigType::SecretRef) => {
                    if descriptor.scopes.contains(&ConfigScope::User) {
                        issues.push(Issue::error(
                            &path,
                            "secretRef must not appear in the user scope (§9.8)",
                        ));
                    }
                    if descriptor.user_editable {
                        issues.push(Issue::error(
                            &path,
                            "secretRef must not be userEditable (§9.8)",
                        ));
                    }
                }
                Some(ConfigType::Object) => match &descriptor.schema {
                    None => issues.push(Issue::warning(
                        &path,
                        "object config should declare a schema (§9.5)",
                    )),
                    Some(schema) => validate_schema(&format!("{path}.schema"), schema, 1, issues),
                },
                Some(_) => {}
            }
        }
    }

    fn validate_runtime(
        &self,
        capabilities: &BTreeSet<Capability>,
        permissions: &BTreeSet<String>,
        issues: &mut Vec<Issue>,
    ) {
        let Some(runtime) = &self.runtime else {
            issues.push(Issue::warning(
                "runtime",
                "runtime topology is not declared (§17.5)",
            ));
            return;
        };

        if runtime.kind.trim().is_empty() {
            issues.push(Issue::error("runtime.kind", "must not be empty"));
        } else if runtime.kind == "remote" {
            match &runtime.base_url {
                None => issues.push(Issue::error(
                    "runtime.baseUrl",
                    "is required when runtime.kind is 'remote' (§17.1)",
                )),
                Some(base_url) if !is_http_url(base_url) => issues.push(Issue::error(
                    "runtime.baseUrl",
                    format!("must start with http:// or https://, got {base_url:?}"),
                )),
                Some(_) => {}
            }
        } else if runtime.kind != "embedded" {
            issues.push(Issue::warning(
                "runtime.kind",
                format!("unknown runtime kind {:?}", runtime.kind),
            ));
        }

        match &runtime.contract {
            None => issues.push(Issue::warning(
                "runtime.contract",
                "contract version is missing; expected <major>.<minor>",
            )),
            Some(contract) if !is_contract_version(contract) => issues.push(Issue::error(
                "runtime.contract",
                "must look like <major>.<minor>, e.g. \"1.0\"",
            )),
            Some(_) => {}
        }

        for (field, value) in [
            ("healthPath", &runtime.health_path),
            ("readyPath", &runtime.ready_path),
        ] {
            if let Some(path) = value
                && !path.starts_with('/')
            {
                issues.push(Issue::warning(
                    format!("runtime.{field}"),
                    "should be an absolute path starting with /",
                ));
            }
        }

        let mut seen = BTreeSet::new();
        for (index, route) in runtime.routes.iter().enumerate() {
            let path = format!("runtime.routes[{index}]");
            if !route.path.starts_with("/api/") {
                issues.push(Issue::error(
                    format!("{path}.path"),
                    "must start with /api/ (§17.1)",
                ));
            }
            if !is_http_method(&route.method) {
                issues.push(Issue::warning(
                    format!("{path}.method"),
                    format!("unknown HTTP method {:?}", route.method),
                ));
            }
            if !seen.insert((route.method.to_ascii_uppercase(), route.path.clone())) {
                issues.push(Issue::warning(path.as_str(), "duplicate runtime route"));
            }
            if let Some(permission) = &route.permission
                && !permissions.contains(permission)
            {
                issues.push(Issue::error(
                    format!("{path}.permission"),
                    format!("permission {permission:?} is not declared in permissions"),
                ));
            }
        }

        if runtime.reachability == Reachability::OutboundOnly
            && runtime.event_delivery == EventDelivery::Webhook
        {
            issues.push(Issue::warning(
                "runtime.eventDelivery",
                "outbound-only modules cannot receive webhooks; use 'long-poll' (§17.2)",
            ));
        }

        if capabilities.contains(&Capability::ProxyHttp)
            && runtime.business_path == BusinessPath::None
        {
            issues.push(Issue::warning(
                "runtime.businessPath",
                "capability 'proxy.http' is declared but businessPath is 'none'",
            ));
        }
    }

    fn validate_admin(
        &self,
        capabilities: &BTreeSet<Capability>,
        permissions: &BTreeSet<String>,
        issues: &mut Vec<Issue>,
    ) {
        let Some(admin) = &self.admin else {
            if capabilities.contains(&Capability::AdminUi) {
                issues.push(Issue::error(
                    "admin",
                    "capability 'admin-ui' requires an admin spec (§13.1)",
                ));
            }
            return;
        };

        if !capabilities.contains(&Capability::AdminUi) {
            issues.push(Issue::warning(
                "admin",
                "admin spec is declared but capability 'admin-ui' is not declared; pages will not be rendered",
            ));
        }
        if !is_ui_version(&admin.version) {
            issues.push(Issue::warning(
                "admin.version",
                "should look like <major>.<minor>, e.g. \"1.1\"",
            ));
        }
        if admin.pages.is_empty() {
            issues.push(Issue::warning(
                "admin.pages",
                "admin spec declares no pages",
            ));
        }
        if admin.pages.len() > MAX_ADMIN_PAGES {
            issues.push(Issue::error(
                "admin.pages",
                format!("page count exceeds the limit of {MAX_ADMIN_PAGES} (§13.7)"),
            ));
        }

        let mut page_ids = BTreeSet::new();
        for (index, page) in admin.pages.iter().enumerate() {
            let base = format!("admin.pages[{index}]");
            if page.id.trim().is_empty() {
                issues.push(Issue::error(format!("{base}.id"), "must not be empty"));
            } else if !page_ids.insert(page.id.as_str()) {
                issues.push(Issue::error(
                    format!("{base}.id"),
                    format!("duplicate page id {:?} (§13.6)", page.id),
                ));
            }
            if page.title.trim().is_empty() {
                issues.push(Issue::error(format!("{base}.title"), "must not be empty"));
            }
            if let Some(permission) = &page.permission {
                if !permissions.contains(permission) {
                    issues.push(Issue::error(
                        format!("{base}.permission"),
                        format!("permission {permission:?} is not declared in permissions"),
                    ));
                }
                if page.placement == Placement::Profile {
                    issues.push(Issue::warning(
                        format!("{base}.permission"),
                        "profile pages do not need an extra permission point (§13.8)",
                    ));
                }
            }

            for (section_index, section) in page.sections.iter().enumerate() {
                self.validate_section(
                    page,
                    permissions,
                    &format!("{base}.sections[{section_index}]"),
                    section.raw(),
                    issues,
                );
            }
        }
    }

    fn validate_section(
        &self,
        page: &AdminPage,
        permissions: &BTreeSet<String>,
        path: &str,
        section: &Value,
        issues: &mut Vec<Issue>,
    ) {
        if !section.is_object() {
            issues.push(Issue::error(path, "section must be an object"));
            return;
        }
        let Some(component) = section.get("component").and_then(Value::as_str) else {
            issues.push(Issue::error(format!("{path}.component"), "is required"));
            return;
        };
        if !ADMIN_COMPONENTS.contains(&component) {
            issues.push(Issue::error(
                format!("{path}.component"),
                format!(
                    "unknown component {component:?}; v1 supports {} (§13.3)",
                    ADMIN_COMPONENTS.join(" / ")
                ),
            ));
            return;
        }

        match component {
            "form" => {
                self.validate_source(page, path, section, issues);
                match section.get("fields").and_then(Value::as_array) {
                    None => issues.push(Issue::error(
                        format!("{path}.fields"),
                        "form requires a fields array (§13.3)",
                    )),
                    Some(fields) => {
                        for (index, field) in fields.iter().enumerate() {
                            self.validate_form_field(
                                page,
                                &format!("{path}.fields[{index}]"),
                                field,
                                issues,
                            );
                        }
                    }
                }
            }
            "table" => {
                self.validate_source(page, path, section, issues);
                if section.get("columns").and_then(Value::as_array).is_none() {
                    issues.push(Issue::error(
                        format!("{path}.columns"),
                        "table requires a columns array (§13.3)",
                    ));
                }
                for (index, action) in child_array(section, "rowActions").iter().enumerate() {
                    self.validate_action(
                        page,
                        permissions,
                        &format!("{path}.rowActions[{index}]"),
                        action,
                        issues,
                    );
                }
            }
            "stats" => {
                self.validate_source(page, path, section, issues);
                if section.get("items").and_then(Value::as_array).is_none() {
                    issues.push(Issue::error(
                        format!("{path}.items"),
                        "stats requires an items array (§13.3)",
                    ));
                }
            }
            "actions" => {
                let items = child_array(section, "items").to_vec();
                if items.is_empty() {
                    issues.push(Issue::error(
                        format!("{path}.items"),
                        "actions requires a non-empty items array (§13.3)",
                    ));
                }
                for (index, action) in items.iter().enumerate() {
                    self.validate_action(
                        page,
                        permissions,
                        &format!("{path}.items[{index}]"),
                        action,
                        issues,
                    );
                }
            }
            "tabs" => {
                let items = child_array(section, "items").to_vec();
                if items.is_empty() {
                    issues.push(Issue::error(
                        format!("{path}.items"),
                        "tabs requires a non-empty items array (§13.3)",
                    ));
                }
                for (index, tab) in items.iter().enumerate() {
                    let tab_path = format!("{path}.items[{index}]");
                    if tab.get("id").and_then(Value::as_str).is_none() {
                        issues.push(Issue::error(format!("{tab_path}.id"), "is required"));
                    }
                    if tab.get("label").and_then(Value::as_str).is_none() {
                        issues.push(Issue::error(format!("{tab_path}.label"), "is required"));
                    }
                    for (section_index, child) in child_array(tab, "sections").iter().enumerate() {
                        self.validate_section(
                            page,
                            permissions,
                            &format!("{tab_path}.sections[{section_index}]"),
                            child,
                            issues,
                        );
                    }
                }
            }
            "section" => {
                for (index, child) in child_array(section, "sections").iter().enumerate() {
                    self.validate_section(
                        page,
                        permissions,
                        &format!("{path}.sections[{index}]"),
                        child,
                        issues,
                    );
                }
            }
            _ => unreachable!("component whitelist checked above"),
        }
    }

    fn validate_form_field(
        &self,
        page: &AdminPage,
        path: &str,
        field: &Value,
        issues: &mut Vec<Issue>,
    ) {
        let Some(key) = field.get("key").and_then(Value::as_str) else {
            issues.push(Issue::error(format!("{path}.key"), "is required"));
            return;
        };
        let Some(descriptor) = self.config.get(key) else {
            issues.push(Issue::error(
                format!("{path}.key"),
                format!("field key {key:?} is not declared in config (§13.6)"),
            ));
            return;
        };

        match field.get("type").and_then(Value::as_str) {
            Some(kind) if ADMIN_FIELD_TYPES.contains(&kind) => {}
            Some(kind) => issues.push(Issue::warning(
                format!("{path}.type"),
                format!(
                    "unknown field type {kind:?}; v1 renders {} (§13.4)",
                    ADMIN_FIELD_TYPES.join(" / ")
                ),
            )),
            None => issues.push(Issue::warning(
                format!("{path}.type"),
                "field type is missing; the renderer falls back to text (§13.4)",
            )),
        }

        if page.placement != Placement::Profile {
            return;
        }
        if !descriptor.user_editable {
            issues.push(Issue::error(
                format!("{path}.key"),
                format!(
                    "profile pages may only reference userEditable fields; {key:?} is not (§13.2)"
                ),
            ));
        }
        if !descriptor.scopes.contains(&ConfigScope::User) {
            issues.push(Issue::error(
                format!("{path}.key"),
                format!("profile fields must include the 'user' scope; {key:?} does not (§13.2)"),
            ));
        }
        if descriptor.advanced {
            issues.push(Issue::error(
                format!("{path}.key"),
                format!(
                    "profile pages must not expose advanced fields; {key:?} is advanced (§13.2)"
                ),
            ));
        }
        if descriptor.is_secret_ref()
            || field.get("type").and_then(Value::as_str) == Some("secretRef")
        {
            issues.push(Issue::error(
                format!("{path}.key"),
                format!(
                    "profile pages must not reference secretRef fields; {key:?} is a secret (§13.2)"
                ),
            ));
        }
    }

    fn validate_action(
        &self,
        page: &AdminPage,
        permissions: &BTreeSet<String>,
        path: &str,
        action: &Value,
        issues: &mut Vec<Issue>,
    ) {
        if page.placement == Placement::Profile {
            issues.push(Issue::error(
                path,
                "profile pages must not declare administrator-only actions (§13.2)",
            ));
        }
        if let Some(permission) = action.get("permission").and_then(Value::as_str)
            && !permissions.contains(permission)
        {
            issues.push(Issue::error(
                format!("{path}.permission"),
                format!("permission {permission:?} is not declared in permissions"),
            ));
        }
        if let Some(method) = action.get("method").and_then(Value::as_str)
            && !is_http_method(method)
        {
            issues.push(Issue::warning(
                format!("{path}.method"),
                format!("unknown HTTP method {method:?}"),
            ));
        }
        match action.get("path").and_then(Value::as_str) {
            None => issues.push(Issue::error(
                format!("{path}.path"),
                "action requires a path",
            )),
            Some(action_path) => {
                self.validate_api_path(&format!("{path}.path"), action_path, issues)
            }
        }
    }

    fn validate_source(
        &self,
        page: &AdminPage,
        path: &str,
        section: &Value,
        issues: &mut Vec<Issue>,
    ) {
        let Some(source) = section.get("source") else {
            issues.push(Issue::error(
                format!("{path}.source"),
                "is required for this component (§13.5)",
            ));
            return;
        };
        if !source.is_object() {
            issues.push(Issue::error(format!("{path}.source"), "must be an object"));
            return;
        }
        let Some(kind) = source.get("type").and_then(Value::as_str) else {
            issues.push(Issue::error(format!("{path}.source.type"), "is required"));
            return;
        };

        match kind {
            "config" => match source.get("scope").and_then(Value::as_str) {
                None => issues.push(Issue::error(
                    format!("{path}.source.scope"),
                    "config source must declare a scope (§13.5)",
                )),
                Some(raw_scope) => match raw_scope.parse::<ConfigScope>() {
                    Err(error) => issues.push(Issue::error(
                        format!("{path}.source.scope"),
                        error.to_string(),
                    )),
                    Ok(scope) => {
                        if page.placement == Placement::Profile && scope != ConfigScope::User {
                            issues.push(Issue::error(
                                format!("{path}.source.scope"),
                                "profile pages may only use scope 'user' (§13.5)",
                            ));
                        }
                        if page.placement == Placement::App && scope == ConfigScope::User {
                            issues.push(Issue::warning(
                                format!("{path}.source.scope"),
                                "app pages normally use scope 'platform' or 'tenant' (§13.5)",
                            ));
                        }
                    }
                },
            },
            "proxy" => {
                if page.placement == Placement::Profile {
                    issues.push(Issue::error(
                        format!("{path}.source.type"),
                        "profile pages cannot use proxy sources (§13.5)",
                    ));
                }
                let mut declared = 0;
                for key in ["url", "list"] {
                    if let Some(value) = source.get(key).and_then(Value::as_str) {
                        declared += 1;
                        self.validate_api_path(&format!("{path}.source.{key}"), value, issues);
                    }
                }
                if declared == 0 {
                    issues.push(Issue::error(
                        format!("{path}.source"),
                        "proxy source requires a url or list path (§13.5)",
                    ));
                }
            }
            "action" => {
                if page.placement == Placement::Profile {
                    issues.push(Issue::error(
                        format!("{path}.source.type"),
                        "profile pages cannot use action sources (§13.5)",
                    ));
                }
                let mut declared = 0;
                for key in ["path", "url"] {
                    if let Some(value) = source.get(key).and_then(Value::as_str) {
                        declared += 1;
                        self.validate_api_path(&format!("{path}.source.{key}"), value, issues);
                    }
                }
                if declared == 0 {
                    issues.push(Issue::error(
                        format!("{path}.source"),
                        "action source requires a path (§13.5)",
                    ));
                }
            }
            other => issues.push(Issue::error(
                format!("{path}.source.type"),
                format!(
                    "unknown source type {other:?}; v1 supports config / proxy / action (§13.5)"
                ),
            )),
        }
    }

    fn validate_api_path(&self, path: &str, value: &str, issues: &mut Vec<Issue>) {
        if !value.starts_with("/api/") {
            issues.push(Issue::error(
                path,
                format!("path {value:?} must start with /api/ (§13.5)"),
            ));
            return;
        }
        if !self
            .runtime
            .as_ref()
            .is_some_and(|runtime| runtime.declares(value))
        {
            issues.push(Issue::error(
                path,
                format!("path {value:?} is not declared in runtime.routes (§13.6)"),
            ));
        }
    }

    fn validate_error_codes(&self, issues: &mut Vec<Issue>) {
        for (index, error) in self.error_codes.iter().enumerate() {
            let path = format!("errorCodes[{index}]");
            if !is_error_code(&error.code) {
                issues.push(Issue::error(
                    format!("{path}.code"),
                    "must match ^[A-Z][A-Z0-9_]*$ (appendix B)",
                ));
            }
            if let Some(status) = error.http_status
                && !(100..=599).contains(&status)
            {
                issues.push(Issue::error(
                    format!("{path}.httpStatus"),
                    "must be an HTTP status between 100 and 599",
                ));
            }
            if error
                .message_key
                .as_ref()
                .is_none_or(|key| key.trim().is_empty())
            {
                issues.push(Issue::warning(
                    format!("{path}.messageKey"),
                    "is missing; clients fall back to the error code",
                ));
            }
        }
    }

    fn validate_tenant_scoped(&self, issues: &mut Vec<Issue>) {
        let Some(tenant_scoped) = &self.tenant_scoped else {
            return;
        };
        let mut seen = BTreeSet::new();
        for (index, table) in tenant_scoped.tables.iter().enumerate() {
            let path = format!("tenantScoped.tables[{index}]");
            if !is_db_identifier(table) {
                issues.push(Issue::error(
                    path,
                    "must match ^[a-z][a-z0-9_]*$ (it is interpolated into DDL)",
                ));
            } else if !seen.insert(table.clone()) {
                issues.push(Issue::warning(
                    format!("tenantScoped.tables[{index}]"),
                    format!("duplicate table {table:?}"),
                ));
            }
        }
        if !is_db_identifier(&tenant_scoped.column) {
            issues.push(Issue::error(
                "tenantScoped.column",
                "must match ^[a-z][a-z0-9_]*$",
            ));
        }
    }
}

fn child_array<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn validate_schema(path: &str, schema: &Value, depth: usize, issues: &mut Vec<Issue>) {
    if depth > 4 {
        issues.push(Issue::error(
            path,
            "schema nesting depth exceeds the limit of 4 (§9.5)",
        ));
        return;
    }
    let Some(object) = schema.as_object() else {
        issues.push(Issue::error(path, "schema must be a JSON object"));
        return;
    };
    for unsupported in ["oneOf", "anyOf", "allOf", "$ref"] {
        if object.contains_key(unsupported) {
            issues.push(Issue::error(
                path,
                format!("{unsupported} is not supported in the v1 schema subset (§9.5)"),
            ));
        }
    }
    if let Some(properties) = object.get("properties").and_then(Value::as_object) {
        if properties.len() > 100 {
            issues.push(Issue::error(
                path,
                "schema property count exceeds the limit of 100 (§9.5)",
            ));
        }
        for (name, child) in properties {
            validate_schema(
                &format!("{path}.properties.{name}"),
                child,
                depth + 1,
                issues,
            );
        }
    }
    if let Some(items) = object.get("items") {
        validate_schema(&format!("{path}.items"), items, depth + 1, issues);
    }
}

fn is_module_id(value: &str) -> bool {
    let mut segments = value.split('-');
    match segments.next() {
        Some(first) => is_lower_alnum_segment(first) && segments.all(is_lower_alnum_segment),
        None => false,
    }
}

fn is_lower_alnum_segment(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {
            chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        }
        _ => false,
    }
}

fn is_semver(value: &str) -> bool {
    let parts: Vec<&str> = value.split('.').collect();
    parts.len() == 3 && parts.iter().all(|part| is_digits(part))
}

fn is_contract_version(value: &str) -> bool {
    let parts: Vec<&str> = value.split('.').collect();
    parts.len() == 2 && parts.iter().all(|part| is_digits(part))
}

fn is_ui_version(value: &str) -> bool {
    is_contract_version(value)
}

fn is_digits(value: &str) -> bool {
    !value.is_empty() && value.chars().all(|c| c.is_ascii_digit())
}

fn is_permission_code(value: &str) -> bool {
    let parts: Vec<&str> = value.split(':').collect();
    parts.len() == 3 && parts.iter().all(|part| is_permission_segment(part))
}

fn is_permission_segment(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {
            chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        }
        _ => false,
    }
}

fn is_menu_route(value: &str) -> bool {
    value.starts_with('/')
        && value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '/' || c == '-')
}

fn is_http_url(value: &str) -> bool {
    value.starts_with("http://") || value.starts_with("https://")
}

fn is_http_method(value: &str) -> bool {
    matches!(
        value,
        "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS"
    )
}

fn is_error_code(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_ascii_uppercase() => {
            chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        }
        _ => false,
    }
}

fn is_db_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {
            chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn explicit_null_optional_arrays_are_tolerated() {
        // 代码生成的客户端常把「没有值」写成 null —— 与缺失等价（契约宽松原则）。
        let value = json!({
            "id": "demo",
            "name": "Demo",
            "version": "1.0.0",
            "capabilities": null,
            "permissions": null,
            "menus": null,
            "dependencies": null,
            "errorCodes": null,
            "runtime": {
                "kind": "remote",
                "baseUrl": "http://127.0.0.1:9001",
                "routes": null
            }
        });
        let manifest: ExternalManifest =
            serde_json::from_value(value).expect("null 可选数组应被容忍");
        assert!(manifest.capabilities.is_empty());
        assert!(manifest.permissions.is_empty());
        assert!(manifest.error_codes.is_empty());
        let runtime = manifest.runtime.expect("runtime 应保留");
        assert!(runtime.routes.is_empty());
    }
}
