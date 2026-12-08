//! 应用级配置托管：四层解析、写入、TTL 缓存。
//!
//! 契约：`BA/contracts/external-module-integration/v1.md` §9。
//!
//! ```text
//! descriptor.default → platform → tenant → user → effective
//! ```
//!
//! 本模块先提供**进程内实现**：存储是内存快照，便于在没有数据库的
//! 集成测试里验证合并、失效与隔离。持久化（Postgres）由装配层替换
//! 存储实现，接口保持不变。
//!
//! # 边界
//!
//! - 只处理 `app.<appId>.` 前缀的 key；其它 key 不属于应用配置。
//! - 写入只校验「key 已声明 / scope 允许 / 值类型匹配」；
//!   更复杂的格式校验由 manifest 校验与上层负责。
//! - 缓存 TTL 默认 120 秒（契约 §9.12），可按应用配置；
//!   写入会精确失效受影响的目标。

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

use serde_json::Value;

pub use crate::config::ConfigScope;
use crate::config::{ConfigDescriptor, merge_layers};

/// 默认缓存 TTL（契约 §9.12：默认 120 秒）。
pub const DEFAULT_TTL: Duration = Duration::from_secs(120);

/// TTL 上限（契约 §9.12：上限 300 秒）。
pub const MAX_TTL: Duration = Duration::from_secs(300);

/// TTL 下限（§16 P0-4i 的 10–300s 区间；§9.12 说下限「压测后确定」，取较严的一侧）。
pub const MIN_TTL: Duration = Duration::from_secs(10);

/// 单用户有效配置上限 64 KB（契约 §9.6）。
pub const MAX_USER_CONFIG_BYTES: usize = 64 * 1024;

/// 配置目标：应用 + 租户 + 可选用户。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConfigTarget {
    /// 应用 ID（manifest 的 `id`）。
    pub app_id: String,
    /// 租户 ID。
    pub tenant_id: String,
    /// 用户 ID；`None` 表示只看应用/租户层。
    pub user_id: Option<String>,
}

impl ConfigTarget {
    /// 构造一个目标。
    pub fn new(app_id: impl Into<String>, tenant_id: impl Into<String>) -> Self {
        Self {
            app_id: app_id.into(),
            tenant_id: tenant_id.into(),
            user_id: None,
        }
    }

    /// 带上用户。
    pub fn with_user(mut self, user_id: impl Into<String>) -> Self {
        self.user_id = Some(user_id.into());
        self
    }
}

/// 有效值的来源层。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceLayer {
    /// descriptor 默认值。
    Default,
    /// 平台层。
    Platform,
    /// 租户层。
    Tenant,
    /// 用户层。
    User,
}

impl SourceLayer {
    /// 契约里的来源名。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Platform => "platform",
            Self::Tenant => "tenant",
            Self::User => "user",
        }
    }
}

/// 一个有效配置项。
#[derive(Debug, Clone, PartialEq)]
pub struct EffectiveItem {
    /// 合并后的值。
    pub value: Value,
    /// 最高来源层。
    pub source: SourceLayer,
}

/// 有效配置快照。
#[derive(Debug, Clone, PartialEq)]
pub struct EffectiveConfig {
    /// 单调递增的 revision。
    pub revision: u64,
    /// key -> 有效值。
    pub items: BTreeMap<String, EffectiveItem>,
    /// 当前 TTL（供响应头/调用方参考）。
    pub ttl: Duration,
}

/// 一条待装载的持久化配置行（[`AppConfigService::hydrate`] 的输入）。
#[derive(Debug, Clone, PartialEq)]
pub struct HydratedRow {
    /// 层。
    pub scope: ConfigScope,
    /// 租户（`platform` 层为空串）。
    pub tenant_id: String,
    /// 用户（`platform` / `tenant` 层为空串）。
    pub user_id: String,
    /// 应用。
    pub app_id: String,
    /// 完整配置键。
    pub key: String,
    /// 值。
    pub value: Value,
}

/// 一次配置写入。
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigChange {
    /// 目标。
    pub target: ConfigTarget,
    /// 写入层。
    pub scope: ConfigScope,
    /// 变更的 key（排序后）。
    pub changed_keys: Vec<String>,
    /// 写入后的 revision。
    pub revision: u64,
}

/// 配置错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfigError {
    /// 稳定错误码（供 ProblemDetails 使用）。
    pub code: &'static str,
    /// 英文说明。
    pub message: String,
}

impl AppConfigError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for AppConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for AppConfigError {}

const CODE_UNKNOWN_KEY: &str = "CONFIG_KEY_NOT_REGISTERED";
const CODE_SCOPE: &str = "CONFIG_SCOPE_NOT_ALLOWED";
const CODE_TYPE: &str = "CONFIG_TYPE_MISMATCH";
const CODE_TARGET: &str = "CONFIG_TARGET_INVALID";
const CODE_TOO_LARGE: &str = "CONFIG_VALUE_TOO_LARGE";

#[derive(Default)]
struct Layers {
    /// platform: app -> key -> value
    platform: BTreeMap<String, BTreeMap<String, Value>>,
    /// tenant: (tenant, app) -> key -> value
    tenant: BTreeMap<(String, String), BTreeMap<String, Value>>,
    /// user: (tenant, user, app) -> key -> value
    user: BTreeMap<(String, String, String), BTreeMap<String, Value>>,
}

struct CacheEntry {
    at: Instant,
    config: EffectiveConfig,
}

/// 应用配置服务（进程内实现）。
pub struct AppConfigService {
    descriptors: RwLock<BTreeMap<String, ConfigDescriptor>>,
    layers: RwLock<Layers>,
    cache: Mutex<HashMap<ConfigTarget, CacheEntry>>,
    ttl: RwLock<Duration>,
    revision: AtomicU64,
}

impl AppConfigService {
    /// 用应用的 descriptor 集合构造。
    ///
    /// `descriptors` 的键是完整 key（`app.<id>.<...>`）。
    pub fn new(descriptors: BTreeMap<String, ConfigDescriptor>) -> Self {
        Self::with_ttl(descriptors, DEFAULT_TTL)
    }

    /// 指定 TTL 构造。
    pub fn with_ttl(descriptors: BTreeMap<String, ConfigDescriptor>, ttl: Duration) -> Self {
        Self {
            descriptors: RwLock::new(descriptors),
            layers: RwLock::new(Layers::default()),
            cache: Mutex::new(HashMap::new()),
            ttl: RwLock::new(ttl),
            revision: AtomicU64::new(0),
        }
    }

    /// 用新的 descriptor 集合替换（manifest 重新激活后调用）。
    ///
    /// **会清空有效值缓存**：描述符一变，默认值、可用层级、类型校验都可能过期，
    /// 留着旧缓存等于拿旧契约解释新配置。
    ///
    /// 已写入的层数据保持不动 —— 只是不再认得未声明的键（读不到、写不进）。
    pub fn replace_descriptors(&self, descriptors: BTreeMap<String, ConfigDescriptor>) {
        {
            let mut guard = self.descriptors.write().unwrap_or_else(|e| e.into_inner());
            *guard = descriptors;
        }
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.revision.fetch_add(1, Ordering::SeqCst);
    }

    /// 当前声明的配置键数量（观测用）。
    pub fn descriptor_count(&self) -> usize {
        self.descriptors
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    /// 当前 TTL。
    pub fn ttl(&self) -> Duration {
        *self.ttl.read().unwrap_or_else(|e| e.into_inner())
    }

    /// 设置 TTL；会清空缓存（契约 §9.12 的 TTL 变更语义）。
    pub fn set_ttl(&self, ttl: Duration) {
        // 契约 §9.12：范围「下限待定 ～ 300 秒」。超出区间按边界截断，
        // 而不是静默接受 —— 否则一个写错的配置就能把缓存变成永久或零。
        let ttl = ttl.clamp(MIN_TTL, MAX_TTL);
        *self.ttl.write().unwrap_or_else(|e| e.into_inner()) = ttl;
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// 当前 revision。
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// 读取目标的有效配置。
    pub fn effective(&self, target: &ConfigTarget) -> EffectiveConfig {
        {
            let cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = cache.get(target) {
                if entry.at.elapsed() < self.ttl() {
                    return entry.config.clone();
                }
            }
        }

        let layers = self.layers.read().unwrap_or_else(|e| e.into_inner());
        let defaults = self.defaults(&target.app_id);
        let platform = layers
            .platform
            .get(&target.app_id)
            .cloned()
            .unwrap_or_default();
        let tenant = layers
            .tenant
            .get(&(target.tenant_id.clone(), target.app_id.clone()))
            .cloned()
            .unwrap_or_default();
        let user = target
            .user_id
            .as_ref()
            .and_then(|user| {
                layers.user.get(&(
                    target.tenant_id.clone(),
                    user.clone(),
                    target.app_id.clone(),
                ))
            })
            .cloned()
            .unwrap_or_default();

        let merged = merge_layers(&[
            object(&defaults),
            object(&platform),
            object(&tenant),
            object(&user),
        ]);

        let mut items = BTreeMap::new();
        if let Value::Object(map) = merged {
            for (key, value) in map {
                let source = if user.contains_key(&key) {
                    SourceLayer::User
                } else if tenant.contains_key(&key) {
                    SourceLayer::Tenant
                } else if platform.contains_key(&key) {
                    SourceLayer::Platform
                } else {
                    SourceLayer::Default
                };
                items.insert(key, EffectiveItem { value, source });
            }
        }

        let config = EffectiveConfig {
            revision: self.revision(),
            items,
            ttl: self.ttl(),
        };
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).insert(
            target.clone(),
            CacheEntry {
                at: Instant::now(),
                config: config.clone(),
            },
        );
        config
    }

    /// 写入一批配置。
    pub fn write(
        &self,
        target: &ConfigTarget,
        scope: ConfigScope,
        entries: &[(String, Value)],
    ) -> Result<ConfigChange, AppConfigError> {
        let keys = self.validate_write(target, scope, entries)?;
        self.apply_write(target, scope, entries, keys)
    }

    /// 只校验，不落内存（返回排序后的键）。
    ///
    /// 持久化装配用它把「先落库、后生效」拆开：库写失败时内存不变，
    /// 不会出现「接口报错但配置已经改了」。
    pub fn validate_write(
        &self,
        target: &ConfigTarget,
        scope: ConfigScope,
        entries: &[(String, Value)],
    ) -> Result<Vec<String>, AppConfigError> {
        if scope == ConfigScope::User && target.user_id.is_none() {
            return Err(AppConfigError::new(
                CODE_TARGET,
                "user scope requires a user target",
            ));
        }

        let mut keys: Vec<String> = Vec::with_capacity(entries.len());
        for (key, value) in entries {
            self.check_key(key, scope, value)?;
            keys.push(key.clone());
        }
        keys.sort();
        Ok(keys)
    }

    /// 应用一次**已经通过 [`Self::validate_write`]** 的写入。
    ///
    /// 直接调用会绕过键/类型校验 —— 只有装配层在「落库成功之后」才该用它。
    pub fn apply_write(
        &self,
        target: &ConfigTarget,
        scope: ConfigScope,
        entries: &[(String, Value)],
        keys: Vec<String>,
    ) -> Result<ConfigChange, AppConfigError> {
        if scope == ConfigScope::User && target.user_id.is_none() {
            return Err(AppConfigError::new(
                CODE_TARGET,
                "user scope requires a user target",
            ));
        }

        {
            let mut layers = self.layers.write().unwrap_or_else(|e| e.into_inner());
            match scope {
                ConfigScope::Platform => {
                    let layer = layers.platform.entry(target.app_id.clone()).or_default();
                    for (key, value) in entries {
                        put_or_remove(layer, key, value);
                    }
                }
                ConfigScope::Tenant => {
                    let layer = layers
                        .tenant
                        .entry((target.tenant_id.clone(), target.app_id.clone()))
                        .or_default();
                    for (key, value) in entries {
                        put_or_remove(layer, key, value);
                    }
                }
                ConfigScope::User => {
                    let user = target.user_id.clone().unwrap_or_default();
                    let slot = (target.tenant_id.clone(), user, target.app_id.clone());
                    // 先在副本上应用，再整体校验大小 —— 超限时不留半写入的结果。
                    let mut next = layers.user.get(&slot).cloned().unwrap_or_default();
                    for (key, value) in entries {
                        put_or_remove(&mut next, key, value);
                    }
                    let bytes = serde_json::to_string(&next)
                        .map(|raw| raw.len())
                        .unwrap_or(0);
                    if bytes > MAX_USER_CONFIG_BYTES {
                        return Err(AppConfigError::new(
                            CODE_TOO_LARGE,
                            format!(
                                "user config would be {bytes} bytes; limit is \
                                 {MAX_USER_CONFIG_BYTES} (§9.6)"
                            ),
                        ));
                    }
                    layers.user.insert(slot, next);
                }
            }
        }

        let revision = self.revision.fetch_add(1, Ordering::AcqRel) + 1;
        self.invalidate(target, scope);
        Ok(ConfigChange {
            target: target.clone(),
            scope,
            changed_keys: keys,
            revision,
        })
    }

    /// 用持久化的行装载三层数据（启动时调用）。
    ///
    /// 不改变 revision 语义：装载发生在服务开始接受请求之前，
    /// 此时进程内还没有任何客户端拿到过 ETag。
    pub fn hydrate(&self, rows: &[HydratedRow]) {
        let mut layers = self.layers.write().unwrap_or_else(|e| e.into_inner());
        for row in rows {
            let slot = match row.scope {
                ConfigScope::Platform => {
                    layers.platform.entry(row.app_id.clone()).or_default()
                }
                ConfigScope::Tenant => layers
                    .tenant
                    .entry((row.tenant_id.clone(), row.app_id.clone()))
                    .or_default(),
                ConfigScope::User => layers
                    .user
                    .entry((
                        row.tenant_id.clone(),
                        row.user_id.clone(),
                        row.app_id.clone(),
                    ))
                    .or_default(),
            };
            slot.insert(row.key.clone(), row.value.clone());
        }
        drop(layers);
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// 用持久化的行**替换某个应用的全部层**（跨实例广播收到变更时调用，TD-096）。
    ///
    /// ⚠️ 只清缓存不够：`layers` 本身是内存数据，别的实例的 layers 还是旧的 ——
    /// 清完缓存重建时仍会用旧 layers。所以必须按库里的最新值替换。
    pub fn replace_app_layers(&self, app_id: &str, rows: &[HydratedRow]) {
        {
            let mut layers = self.layers.write().unwrap_or_else(|e| e.into_inner());
            layers.platform.remove(app_id);
            layers
                .tenant
                .retain(|(_, app), _| app.as_str() != app_id);
            layers
                .user
                .retain(|(_, _, app), _| app.as_str() != app_id);
            for row in rows {
                let slot = match row.scope {
                    ConfigScope::Platform => {
                        layers.platform.entry(row.app_id.clone()).or_default()
                    }
                    ConfigScope::Tenant => layers
                        .tenant
                        .entry((row.tenant_id.clone(), row.app_id.clone()))
                        .or_default(),
                    ConfigScope::User => layers
                        .user
                        .entry((
                            row.tenant_id.clone(),
                            row.user_id.clone(),
                            row.app_id.clone(),
                        ))
                        .or_default(),
                };
                slot.insert(row.key.clone(), row.value.clone());
            }
        }
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    /// 读某一层里这些键的**当前值**（缺键 = 当时没有覆盖）。
    ///
    /// 写入历史时用它取「旧值」；返回的对象直接序列化进 `before`。
    pub fn layer_values(
        &self,
        target: &ConfigTarget,
        scope: ConfigScope,
        keys: &[String],
    ) -> BTreeMap<String, Value> {
        let layers = self.layers.read().unwrap_or_else(|e| e.into_inner());
        let layer = match scope {
            ConfigScope::Platform => layers.platform.get(&target.app_id),
            ConfigScope::Tenant => layers
                .tenant
                .get(&(target.tenant_id.clone(), target.app_id.clone())),
            ConfigScope::User => layers.user.get(&(
                target.tenant_id.clone(),
                target.user_id.clone().unwrap_or_default(),
                target.app_id.clone(),
            )),
        };
        let mut out = BTreeMap::new();
        if let Some(layer) = layer {
            for key in keys {
                if let Some(value) = layer.get(key) {
                    out.insert(key.clone(), value.clone());
                }
            }
        }
        out
    }

    /// 读某一层的**全部值**（导出用；导入/导出不涉及用户层）。
    pub fn layer_all(
        &self,
        target: &ConfigTarget,
        scope: ConfigScope,
    ) -> BTreeMap<String, Value> {
        let layers = self.layers.read().unwrap_or_else(|e| e.into_inner());
        let layer = match scope {
            ConfigScope::Platform => layers.platform.get(&target.app_id),
            ConfigScope::Tenant => layers
                .tenant
                .get(&(target.tenant_id.clone(), target.app_id.clone())),
            ConfigScope::User => layers.user.get(&(
                target.tenant_id.clone(),
                target.user_id.clone().unwrap_or_default(),
                target.app_id.clone(),
            )),
        };
        layer.cloned().unwrap_or_default()
    }

    /// 清空**全部**缓存（跨实例广播收到变更时调用，TD-096）。
    pub fn invalidate_all(&self) {
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    /// 清空某个目标的缓存（用于外部写入后的失效）。
    pub fn invalidate_target(&self, target: &ConfigTarget) {
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(target);
    }

    /// 清空某应用的全部缓存。
    pub fn invalidate_app(&self, app_id: &str) {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.retain(|target, _| target.app_id != app_id);
    }

    fn invalidate(&self, target: &ConfigTarget, scope: ConfigScope) {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        match scope {
            ConfigScope::Platform => {
                cache.retain(|t, _| t.app_id != target.app_id);
            }
            ConfigScope::Tenant => {
                cache
                    .retain(|t, _| !(t.app_id == target.app_id && t.tenant_id == target.tenant_id));
            }
            ConfigScope::User => {
                cache.remove(target);
            }
        }
    }

    fn defaults(&self, app_id: &str) -> BTreeMap<String, Value> {
        let prefix = format!("app.{app_id}.");
        let descriptors = self.descriptors.read().unwrap_or_else(|e| e.into_inner());
        descriptors
            .iter()
            .filter(|(key, _)| key.starts_with(&prefix))
            .filter_map(|(key, descriptor)| {
                descriptor.default.clone().map(|value| (key.clone(), value))
            })
            .collect()
    }

    fn check_key(
        &self,
        key: &str,
        scope: ConfigScope,
        value: &Value,
    ) -> Result<(), AppConfigError> {
        let descriptors = self.descriptors.read().unwrap_or_else(|e| e.into_inner());
        let descriptor = descriptors.get(key).ok_or_else(|| {
            AppConfigError::new(CODE_UNKNOWN_KEY, format!("{key} is not declared"))
        })?;

        if !descriptor.scopes.contains(&scope) {
            return Err(AppConfigError::new(
                CODE_SCOPE,
                format!("{key} does not allow scope {}", scope.as_str()),
            ));
        }
        if scope == ConfigScope::User && !descriptor.user_editable {
            return Err(AppConfigError::new(
                CODE_SCOPE,
                format!("{key} is not user editable"),
            ));
        }
        // null 表示清除本层覆盖（§9.3），不是类型错误。
        if value.is_null() {
            return Ok(());
        }
        if !value_matches(descriptor, value) {
            return Err(AppConfigError::new(
                CODE_TYPE,
                format!("{key} expects {}", descriptor.kind),
            ));
        }
        Ok(())
    }
}

fn object(map: &BTreeMap<String, Value>) -> Value {
    Value::Object(map.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
}

fn put_or_remove(layer: &mut BTreeMap<String, Value>, key: &str, value: &Value) {
    if value.is_null() {
        layer.remove(key);
    } else {
        layer.insert(key.to_string(), value.clone());
    }
}

fn value_matches(descriptor: &ConfigDescriptor, value: &Value) -> bool {
    match descriptor.kind.as_str() {
        "string" | "secretRef" | "date" | "datetime" | "text" | "textarea" => value.is_string(),
        "number" => value.is_number(),
        "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
        "boolean" => value.is_boolean(),
        "stringList" => value
            .as_array()
            .is_some_and(|items| items.iter().all(Value::is_string)),
        "object" => value.is_object(),
        "array" => value.is_array(),
        "enum" => descriptor
            .options
            .iter()
            .any(|option| &option.value == value),
        // json / 未知类型：结构校验交给 manifest 层。
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConfigOption;
    use serde_json::json;

    fn descriptor(
        kind: &str,
        scopes: &[ConfigScope],
        editable: bool,
        default: Value,
    ) -> ConfigDescriptor {
        ConfigDescriptor {
            kind: kind.to_string(),
            scopes: scopes.to_vec(),
            user_editable: editable,
            label_key: Some("test.label".to_string()),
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
        let mut mode = descriptor(
            "enum",
            &[
                ConfigScope::Platform,
                ConfigScope::Tenant,
                ConfigScope::User,
            ],
            true,
            json!("guide"),
        );
        mode.options = vec![
            ConfigOption {
                value: json!("guide"),
                label_key: "g".into(),
            },
            ConfigOption {
                value: json!("assist"),
                label_key: "a".into(),
            },
            ConfigOption {
                value: json!("act"),
                label_key: "x".into(),
            },
        ];
        descriptors.insert("app.demo.mode".to_string(), mode);
        descriptors.insert(
            "app.demo.max".to_string(),
            descriptor(
                "integer",
                &[ConfigScope::Platform, ConfigScope::Tenant],
                false,
                json!(10),
            ),
        );
        descriptors.insert(
            "app.demo.routing".to_string(),
            descriptor(
                "object",
                &[ConfigScope::Platform, ConfigScope::Tenant],
                false,
                json!({"timeout": 1000}),
            ),
        );
        AppConfigService::new(descriptors)
    }

    fn target() -> ConfigTarget {
        ConfigTarget::new("demo", "t1").with_user("u1")
    }

    #[test]
    fn hydrate_restores_all_layers() {
        let s = service();
        s.hydrate(&[
            HydratedRow {
                scope: ConfigScope::Platform,
                tenant_id: String::new(),
                user_id: String::new(),
                app_id: "demo".into(),
                key: "app.demo.max".into(),
                value: json!(20),
            },
            HydratedRow {
                scope: ConfigScope::Tenant,
                tenant_id: "t1".into(),
                user_id: String::new(),
                app_id: "demo".into(),
                key: "app.demo.max".into(),
                value: json!(30),
            },
            HydratedRow {
                scope: ConfigScope::User,
                tenant_id: "t1".into(),
                user_id: "u1".into(),
                app_id: "demo".into(),
                key: "app.demo.mode".into(),
                value: json!("act"),
            },
        ]);

        let config = s.effective(&target());
        assert_eq!(config.items["app.demo.max"].value, json!(30));
        assert_eq!(config.items["app.demo.max"].source, SourceLayer::Tenant);
        assert_eq!(config.items["app.demo.mode"].value, json!("act"));
        assert_eq!(config.items["app.demo.mode"].source, SourceLayer::User);
    }

    #[test]
    fn validate_then_apply_matches_write() {
        let direct = service();
        direct
            .write(
                &target(),
                ConfigScope::Tenant,
                &[("app.demo.max".into(), json!(40))],
            )
            .unwrap();

        let split = service();
        let keys = split
            .validate_write(
                &target(),
                ConfigScope::Tenant,
                &[("app.demo.max".into(), json!(40))],
            )
            .unwrap();
        split
            .apply_write(
                &target(),
                ConfigScope::Tenant,
                &[("app.demo.max".into(), json!(40))],
                keys,
            )
            .unwrap();

        assert_eq!(direct.effective(&target()), split.effective(&target()));
    }

    #[test]
    fn validate_write_rejects_without_touching_layers() {
        let s = service();
        assert!(
            s.validate_write(
                &target(),
                ConfigScope::Tenant,
                &[("app.demo.unknown".into(), json!(1))],
            )
            .is_err()
        );
        // 未通过校验 → 内存里没有留下任何东西。
        assert_eq!(s.effective(&target()).items["app.demo.max"].value, json!(10));
    }

    #[test]
    fn default_only() {
        let s = service();
        let config = s.effective(&target());
        assert_eq!(config.items["app.demo.mode"].value, json!("guide"));
        assert_eq!(config.items["app.demo.mode"].source, SourceLayer::Default);
        assert_eq!(config.items["app.demo.max"].value, json!(10));
    }

    #[test]
    fn tenant_overrides_platform() {
        let s = service();
        s.write(
            &ConfigTarget::new("demo", "t1"),
            ConfigScope::Platform,
            &[("app.demo.max".into(), json!(20))],
        )
        .unwrap();
        s.write(
            &ConfigTarget::new("demo", "t1"),
            ConfigScope::Tenant,
            &[("app.demo.max".into(), json!(30))],
        )
        .unwrap();
        let config = s.effective(&target());
        assert_eq!(config.items["app.demo.max"].value, json!(30));
        assert_eq!(config.items["app.demo.max"].source, SourceLayer::Tenant);
    }

    #[test]
    fn user_overrides_tenant() {
        let s = service();
        s.write(
            &ConfigTarget::new("demo", "t1"),
            ConfigScope::Tenant,
            &[("app.demo.mode".into(), json!("assist"))],
        )
        .unwrap();
        s.write(
            &target(),
            ConfigScope::User,
            &[("app.demo.mode".into(), json!("act"))],
        )
        .unwrap();
        assert_eq!(
            s.effective(&target()).items["app.demo.mode"].value,
            json!("act")
        );
        assert_eq!(
            s.effective(&target()).items["app.demo.mode"].source,
            SourceLayer::User
        );
    }

    #[test]
    fn object_deep_merge() {
        let s = service();
        s.write(
            &ConfigTarget::new("demo", "t1"),
            ConfigScope::Tenant,
            &[("app.demo.routing".into(), json!({"retries": 3}))],
        )
        .unwrap();
        let value = &s.effective(&target()).items["app.demo.routing"].value;
        assert_eq!(value["timeout"], json!(1000));
        assert_eq!(value["retries"], json!(3));
    }

    #[test]
    fn null_clears_user_override() {
        let s = service();
        s.write(
            &target(),
            ConfigScope::User,
            &[("app.demo.mode".into(), json!("act"))],
        )
        .unwrap();
        assert_eq!(
            s.effective(&target()).items["app.demo.mode"].value,
            json!("act")
        );
        s.write(
            &target(),
            ConfigScope::User,
            &[("app.demo.mode".into(), Value::Null)],
        )
        .unwrap();
        assert_eq!(
            s.effective(&target()).items["app.demo.mode"].value,
            json!("guide")
        );
        assert_eq!(
            s.effective(&target()).items["app.demo.mode"].source,
            SourceLayer::Default
        );
    }

    #[test]
    fn user_write_isolated() {
        let s = service();
        let a = ConfigTarget::new("demo", "t1").with_user("a");
        let b = ConfigTarget::new("demo", "t1").with_user("b");
        s.write(
            &a,
            ConfigScope::User,
            &[("app.demo.mode".into(), json!("act"))],
        )
        .unwrap();
        assert_eq!(s.effective(&a).items["app.demo.mode"].value, json!("act"));
        assert_eq!(s.effective(&b).items["app.demo.mode"].value, json!("guide"));
    }

    #[test]
    fn non_editable_key_rejected_for_user() {
        let s = service();
        let err = s
            .write(
                &target(),
                ConfigScope::User,
                &[("app.demo.max".into(), json!(5))],
            )
            .unwrap_err();
        assert_eq!(err.code, CODE_SCOPE);
    }

    #[test]
    fn unknown_key_rejected() {
        let s = service();
        let err = s
            .write(
                &target(),
                ConfigScope::Tenant,
                &[("app.demo.nope".into(), json!(1))],
            )
            .unwrap_err();
        assert_eq!(err.code, CODE_UNKNOWN_KEY);
    }

    #[test]
    fn type_mismatch_rejected() {
        let s = service();
        let err = s
            .write(
                &target(),
                ConfigScope::Tenant,
                &[("app.demo.max".into(), json!("x"))],
            )
            .unwrap_err();
        assert_eq!(err.code, CODE_TYPE);
    }

    #[test]
    fn write_invalidates_cache() {
        let s = service();
        assert_eq!(
            s.effective(&target()).items["app.demo.max"].value,
            json!(10)
        );
        s.write(
            &ConfigTarget::new("demo", "t1"),
            ConfigScope::Tenant,
            &[("app.demo.max".into(), json!(99))],
        )
        .unwrap();
        assert_eq!(
            s.effective(&target()).items["app.demo.max"].value,
            json!(99)
        );
    }

    #[test]
    fn set_ttl_clears_cache() {
        let s = service();
        let _ = s.effective(&target());
        assert!(!s.cache.lock().unwrap().is_empty());
        s.set_ttl(Duration::from_secs(1));
        assert!(s.cache.lock().unwrap().is_empty());
    }

    #[test]
    fn replace_descriptors_swaps_the_contract() {
        let service = service();
        let target = ConfigTarget::new("demo", "t1");
        assert!(service.descriptor_count() > 0);
        assert!(
            service
                .effective(&target)
                .items
                .contains_key("app.demo.mode")
        );

        service.replace_descriptors(BTreeMap::new());
        assert_eq!(service.descriptor_count(), 0);
        assert!(service.effective(&target).items.is_empty());
    }

    #[test]
    fn replace_descriptors_clears_cached_values() {
        let service = service();
        let target = ConfigTarget::new("demo", "t1");

        // 先让缓存里存一份（第二次读命中缓存）。
        let first = service.effective(&target);
        let second = service.effective(&target);
        assert_eq!(first.items.len(), second.items.len());

        service.replace_descriptors(BTreeMap::new());
        // 缓存必须已经清掉，否则还会返回旧描述符算出来的默认值。
        assert!(service.effective(&target).items.is_empty());
    }

    #[test]
    fn ttl_is_clamped_to_the_contract_range() {
        let service = service();
        service.set_ttl(Duration::from_secs(10_000));
        assert_eq!(service.ttl(), MAX_TTL);
        service.set_ttl(Duration::ZERO);
        assert_eq!(service.ttl(), MIN_TTL);
    }

    #[test]
    fn oversized_user_config_is_rejected_without_partial_write() {
        let mut descriptors = std::collections::BTreeMap::new();
        descriptors.insert(
            "app.demo.blob".to_string(),
            descriptor("string", &[ConfigScope::User], true, json!("")),
        );
        let service = AppConfigService::new(descriptors);
        let target = ConfigTarget::new("demo", "t1").with_user("u1");

        service
            .write(
                &target,
                ConfigScope::User,
                &[("app.demo.blob".to_string(), json!("small"))],
            )
            .unwrap();

        let huge = "x".repeat(MAX_USER_CONFIG_BYTES + 1024);
        let error = service
            .write(
                &target,
                ConfigScope::User,
                &[("app.demo.blob".to_string(), json!(huge))],
            )
            .unwrap_err();
        assert_eq!(error.code, "CONFIG_VALUE_TOO_LARGE");

        // 超限写入必须整体失败：原值不能被改掉一半。
        let effective = service.effective(&target);
        assert_eq!(
            effective
                .items
                .get("app.demo.blob")
                .map(|item| item.value.clone()),
            Some(json!("small"))
        );
    }
}
