//! §9 配置契约：descriptor、作用域与分层合并。
//!
//! 平台是配置的唯一持久化（§9.1）；模块只读合并后的有效值。
//! 合并规则逐条对应 §9.3：
//!
//! | 类型 | 规则 |
//! |---|---|
//! | 标量 | 上层整键替换 |
//! | 对象 | 递归深合并 |
//! | 数组 | 整数组替换（不按索引合并） |
//! | `null` | 清除本层覆盖，回落到上一层 |
//!
//! 本模块不读写存储，只做纯函数合并与 descriptor 校验所需的类型识别。

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// 配置作用域（§9.2 的三层覆盖）。
///
/// 注意：外部模块契约只有 `platform` / `tenant` / `user` 三层，
/// 与 `platform_core::config::ConfigScope`（含 `space`）不是同一套枚举，
/// 不能混用。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConfigScope {
    /// 平台层：全局默认覆盖。
    Platform,
    /// 租户层：按租户覆盖。
    Tenant,
    /// 用户层：仅 `userEditable: true` 的 key。
    User,
}

impl ConfigScope {
    /// 契约里的作用域字符串。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Platform => "platform",
            Self::Tenant => "tenant",
            Self::User => "user",
        }
    }
}

impl fmt::Display for ConfigScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 未知作用域。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownConfigScope {
    /// 原样保留的字符串。
    pub value: String,
}

impl fmt::Display for UnknownConfigScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown config scope {:?}", self.value)
    }
}

impl std::error::Error for UnknownConfigScope {}

impl FromStr for ConfigScope {
    type Err = UnknownConfigScope;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "platform" => Ok(Self::Platform),
            "tenant" => Ok(Self::Tenant),
            "user" => Ok(Self::User),
            other => Err(UnknownConfigScope {
                value: other.to_string(),
            }),
        }
    }
}

/// config descriptor 支持的类型（§9.5 / §13.4）。
///
/// descriptor 里以字符串存储（未知类型要能降级告警而不是解析失败），
/// 本枚举只用于校验与展示。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ConfigType {
    /// 对象：用 JSON Schema 子集描述。
    Object,
    /// 数组。
    Array,
    /// 字符串。
    String,
    /// 数字（浮点）。
    Number,
    /// 整数。
    Integer,
    /// 布尔。
    Boolean,
    /// 枚举，必须有 `options`。
    Enum,
    /// 字符串列表。
    StringList,
    /// 密钥引用，用户层禁用。
    SecretRef,
}

impl ConfigType {
    /// 序列化 / descriptor 里的类型名。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Object => "object",
            Self::Array => "array",
            Self::String => "string",
            Self::Number => "number",
            Self::Integer => "integer",
            Self::Boolean => "boolean",
            Self::Enum => "enum",
            Self::StringList => "stringList",
            Self::SecretRef => "secretRef",
        }
    }

    /// 全部类型。
    pub fn all() -> &'static [Self] {
        &[
            Self::Object,
            Self::Array,
            Self::String,
            Self::Number,
            Self::Integer,
            Self::Boolean,
            Self::Enum,
            Self::StringList,
            Self::SecretRef,
        ]
    }
}

impl fmt::Display for ConfigType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ConfigType {
    type Err = UnknownConfigType;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::all()
            .iter()
            .copied()
            .find(|kind| kind.as_str() == value)
            .ok_or_else(|| UnknownConfigType {
                value: value.to_string(),
            })
    }
}

/// 未知配置类型（§13.6：未知字段类型降级展示 + 告警，不阻断解析）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownConfigType {
    /// 原样保留的类型名。
    pub value: String,
}

impl fmt::Display for UnknownConfigType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown config type {:?}", self.value)
    }
}

impl std::error::Error for UnknownConfigType {}

/// 枚举选项（§9.4：只存 i18n key，不存任何语言的文案）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigOption {
    /// 选项值（字符串或数字，原样回传给配置值）。
    pub value: Value,
    /// 选项文案的 i18n key。
    pub label_key: String,
}

/// 单个配置项的 descriptor（§9.4）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigDescriptor {
    /// 类型名，取值见 [`ConfigType`]。
    #[serde(rename = "type")]
    pub kind: String,
    /// 允许出现在哪些层；空表示只读默认值。
    #[serde(default)]
    pub scopes: Vec<ConfigScope>,
    /// 是否允许在个人中心（profile 页）修改。
    #[serde(default)]
    pub user_editable: bool,
    /// 展示名称的 i18n key。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_key: Option<String>,
    /// 说明文案的 i18n key。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description_key: Option<String>,
    /// 默认值；缺省等价于未设置。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    /// 枚举选项；`kind = "enum"` 时必填。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<ConfigOption>,
    /// 渲染分组。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// 组内排序（升序）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<i64>,
    /// 是否默认折叠到「高级」区域。
    #[serde(default)]
    pub advanced: bool,
    /// `kind = "object"` 时描述对象结构的 JSON Schema 子集。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<Value>,
}

impl ConfigDescriptor {
    /// 解析出来的类型；未知类型返回 `None`（由校验产出告警）。
    pub fn config_type(&self) -> Option<ConfigType> {
        self.kind.parse().ok()
    }

    /// 是否允许出现在用户层。
    ///
    /// 依据 §9.2：层可见性由 `scopes` 决定，用户层还额外要求 `userEditable`。
    pub fn is_user_visible(&self) -> bool {
        self.user_editable && self.scopes.contains(&ConfigScope::User)
    }

    /// 是否为密钥引用（用户层禁用）。
    pub fn is_secret_ref(&self) -> bool {
        self.config_type() == Some(ConfigType::SecretRef)
    }
}

/// 按 §9.3 合并多个配置层（调用方把 `descriptor.default` 作为第 0 层传入）。
///
/// - 对象递归深合并；
/// - 数组整替换；
/// - `null` 删除对应 key（回落上一层）；
/// - 未知键只是普通键 —— 「未知键忽略」是写入侧规则，读取时合并结果里
///   出现什么就返回什么，由调用方与 descriptor 对账。
///
/// 纯函数：不修改入参；同一组层值 → 同一结果。
pub fn merge_layers(layers: &[Value]) -> Value {
    let mut merged = Value::Object(Map::new());
    for layer in layers {
        merged = merge_value(&merged, layer);
    }
    merged
}

fn merge_value(base: &Value, incoming: &Value) -> Value {
    match incoming {
        Value::Object(incoming_map) => {
            let mut out = match base {
                Value::Object(base_map) => base_map.clone(),
                _ => Map::new(),
            };
            for (key, value) in incoming_map {
                if value.is_null() {
                    // §9.3：null 清除本层覆盖，回落到上一层。
                    out.remove(key);
                } else {
                    let merged = match out.get(key) {
                        Some(existing) => merge_value(existing, value),
                        None => merge_value(&Value::Null, value),
                    };
                    out.insert(key.clone(), merged);
                }
            }
            Value::Object(out)
        }
        // 标量与数组都是整值替换。
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn objects_are_merged_deeply() {
        let layers = [
            json!({"routing": {"timeoutMs": 1000, "retries": 2}}),
            json!({"routing": {"timeoutMs": 3000}}),
        ];
        assert_eq!(
            merge_layers(&layers),
            json!({"routing": {"timeoutMs": 3000, "retries": 2}})
        );
    }

    #[test]
    fn arrays_are_replaced_not_concatenated() {
        let layers = [
            json!({"allowedOrigins": ["https://a.example", "https://b.example"]}),
            json!({"allowedOrigins": ["https://c.example"]}),
        ];
        assert_eq!(
            merge_layers(&layers),
            json!({"allowedOrigins": ["https://c.example"]})
        );
    }

    #[test]
    fn null_deletes_key_and_falls_back_to_previous_layer() {
        let layers = [
            json!({"maxTrustLevel": "assist", "defaultTrustLevel": "guide"}),
            json!({"maxTrustLevel": null}),
        ];
        assert_eq!(merge_layers(&layers), json!({"defaultTrustLevel": "guide"}));
    }

    #[test]
    fn nested_null_removes_only_that_leaf() {
        let layers = [
            json!({"routing": {"timeoutMs": 1000, "fallback": {"enabled": true, "path": "/x"}}}),
            json!({"routing": {"fallback": {"enabled": null}}}),
        ];
        assert_eq!(
            merge_layers(&layers),
            json!({"routing": {"timeoutMs": 1000, "fallback": {"path": "/x"}}})
        );
    }

    #[test]
    fn scalar_replaces_object_and_vice_versa() {
        let layers = [
            json!({"routing": {"timeoutMs": 1000}}),
            json!({"routing": "disabled"}),
            json!({"routing": {"timeoutMs": 2000}}),
        ];
        assert_eq!(
            merge_layers(&layers),
            json!({"routing": {"timeoutMs": 2000}})
        );
    }

    #[test]
    fn merge_is_pure_and_deterministic() {
        let layers = [json!({"a": {"b": 1}}), json!({"a": {"c": 2}})];
        let first = merge_layers(&layers);
        let second = merge_layers(&layers);
        assert_eq!(first, second);
        assert_eq!(layers[0], json!({"a": {"b": 1}}), "入参不得被修改");
    }
}
