//! manifest 注册与版本状态机（契约 §9.11）。
//!
//! ```text
//! publish → draft ──activate──▶ active ──supersede──▶ deprecated
//!              └──reject──▶ rejected
//! ```
//!
//! 规则：
//! - 同一应用同时只有一个 `active`；
//! - `contentHash` 重复提交幂等，不产生新版本；
//! - 校验有 `Error` 的版本进入 `rejected`，不影响当前 `active`；
//! - 回滚 = 激活一个历史版本，旧 active 变 `deprecated`。
//!
//! 本模块是**进程内状态机**：持久化（Postgres）由装配层替换存储，
//! 状态迁移规则不变。

use std::collections::BTreeMap;
use std::fmt;

use crate::manifest::{ExternalManifest, Issue, Severity};

/// 契约版本只接受 `x.y`。
fn valid_contract(contract: &str) -> bool {
    let mut parts = contract.split('.');
    matches!(
        (parts.next(), parts.next(), parts.next()),
        (Some(major), Some(minor), None)
            if !major.is_empty()
                && !minor.is_empty()
                && major.chars().all(|c| c.is_ascii_digit())
                && minor.chars().all(|c| c.is_ascii_digit())
    )
}

/// 版本状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManifestStatus {
    /// 已接收、待激活。
    Draft,
    /// 当前生效。
    Active,
    /// 曾被激活、已被替代。
    Deprecated,
    /// 校验失败。
    Rejected,
}

impl ManifestStatus {
    /// 契约里的状态名。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Active => "active",
            Self::Deprecated => "deprecated",
            Self::Rejected => "rejected",
        }
    }
}

/// 一次发布/激活的输入。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestBundle {
    /// 应用 ID；必须与 manifest 的 `id` 一致。
    pub app_id: String,
    /// 版本（`x.y.z`）。
    pub version: String,
    /// 契约版本（`x.y`）。
    pub contract: String,
    /// 规范化 JSON 的 SHA-256。
    pub content_hash: String,
    /// 解析后的 manifest。
    pub manifest: ExternalManifest,
    /// 发布时间（可选，原样保存）。
    pub published_at: Option<String>,
    /// 发布签名（可选，原样保存）。
    pub signature: Option<String>,
}

/// 一个已登记的版本。
#[derive(Debug, Clone)]
pub struct ManifestVersion {
    /// 原始 bundle。
    pub bundle: ManifestBundle,
    /// 状态。
    pub status: ManifestStatus,
    /// 校验问题（`rejected` 时至少一条 Error）。
    pub issues: Vec<Issue>,
}

/// 状态迁移动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManifestAction {
    /// 接收新版本。
    Publish,
    /// 激活。
    Activate,
    /// 回滚。
    Rollback,
    /// 校验失败。
    Reject,
}

impl ManifestAction {
    /// 审计事件里的动作名。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Publish => "app.manifest.publish",
            Self::Activate => "app.manifest.activate",
            Self::Rollback => "app.manifest.rollback",
            Self::Reject => "app.manifest.reject",
        }
    }
}

/// 一次状态迁移的结果（供审计）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestChange {
    /// 应用 ID。
    pub app_id: String,
    /// 版本。
    pub version: String,
    /// 动作。
    pub action: ManifestAction,
    /// 迁移后的 revision。
    pub revision: u64,
    /// 被替代的旧版本（如有）。
    pub previous: Option<String>,
    /// 问题摘要（rejected 时有值）。
    pub issues: Vec<String>,
}

/// 注册错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryError {
    /// 稳定错误码。
    pub code: &'static str,
    /// 英文说明。
    pub message: String,
}

impl RegistryError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for RegistryError {}

const CODE_CONFLICT: &str = "MANIFEST_VERSION_CONFLICT";
const CODE_NOT_FOUND: &str = "MANIFEST_VERSION_NOT_FOUND";
const CODE_ID_MISMATCH: &str = "MANIFEST_APP_ID_MISMATCH";
const CODE_INVALID: &str = "MANIFEST_INVALID";
const CODE_CONTRACT: &str = "MANIFEST_CONTRACT_UNSUPPORTED";

/// manifest 注册表（进程内）。
pub struct ManifestRegistry {
    versions: BTreeMap<String, Vec<ManifestVersion>>,
    active: BTreeMap<String, String>,
    revision: u64,
    supported_contracts: Vec<String>,
}

impl Default for ManifestRegistry {
    fn default() -> Self {
        Self::new(vec!["1.0".to_string()])
    }
}

impl ManifestRegistry {
    /// 指定支持的契约版本。
    pub fn new(supported_contracts: Vec<String>) -> Self {
        Self {
            versions: BTreeMap::new(),
            active: BTreeMap::new(),
            revision: 0,
            supported_contracts,
        }
    }

    /// 当前 revision。
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// 发布一个新版本。
    pub fn publish(&mut self, bundle: ManifestBundle) -> Result<ManifestChange, RegistryError> {
        if bundle.app_id != bundle.manifest.id {
            return Err(RegistryError::new(
                CODE_ID_MISMATCH,
                format!(
                    "bundle appId {} does not match manifest id {}",
                    bundle.app_id, bundle.manifest.id
                ),
            ));
        }
        if !valid_contract(&bundle.contract) {
            return Err(RegistryError::new(
                CODE_CONTRACT,
                format!("contract {} is not x.y", bundle.contract),
            ));
        }
        if !self
            .supported_contracts
            .iter()
            .any(|supported| supported == &bundle.contract)
        {
            return Err(RegistryError::new(
                CODE_CONTRACT,
                format!("contract {} is not supported", bundle.contract),
            ));
        }

        let existing = self.versions.entry(bundle.app_id.clone()).or_default();
        if let Some(version) = existing
            .iter()
            .find(|version| version.bundle.content_hash == bundle.content_hash)
        {
            // 幂等：同一内容重复提交，返回现有版本。
            let issues = version
                .issues
                .iter()
                .filter(|issue| issue.severity == Severity::Error)
                .map(|issue| format!("{}: {}", issue.path, issue.message))
                .collect();
            return Ok(ManifestChange {
                app_id: bundle.app_id,
                version: version.bundle.version.clone(),
                action: if version.status == ManifestStatus::Rejected {
                    ManifestAction::Reject
                } else {
                    ManifestAction::Publish
                },
                revision: self.revision,
                previous: None,
                issues,
            });
        }
        if existing
            .iter()
            .any(|version| version.bundle.version == bundle.version)
        {
            return Err(RegistryError::new(
                CODE_CONFLICT,
                format!(
                    "version {} already exists with a different content hash",
                    bundle.version
                ),
            ));
        }

        let issues = bundle.manifest.validate();
        let has_error = issues.iter().any(|issue| issue.severity == Severity::Error);
        let status = if has_error {
            ManifestStatus::Rejected
        } else {
            ManifestStatus::Draft
        };
        let issue_summary: Vec<String> = issues
            .iter()
            .filter(|issue| issue.severity == Severity::Error)
            .map(|issue| format!("{}: {}", issue.path, issue.message))
            .collect();

        self.revision += 1;
        let version = bundle.version.clone();
        let app_id = bundle.app_id.clone();
        existing.push(ManifestVersion {
            bundle,
            status,
            issues,
        });

        Ok(ManifestChange {
            app_id,
            version,
            action: if has_error {
                ManifestAction::Reject
            } else {
                ManifestAction::Publish
            },
            revision: self.revision,
            previous: None,
            issues: issue_summary,
        })
    }

    /// 激活一个版本。
    pub fn activate(
        &mut self,
        app_id: &str,
        version: &str,
    ) -> Result<ManifestChange, RegistryError> {
        self.activate_inner(app_id, version, ManifestAction::Activate)
    }

    /// 回滚到历史版本。
    pub fn rollback(
        &mut self,
        app_id: &str,
        version: &str,
    ) -> Result<ManifestChange, RegistryError> {
        self.activate_inner(app_id, version, ManifestAction::Rollback)
    }

    fn activate_inner(
        &mut self,
        app_id: &str,
        version: &str,
        action: ManifestAction,
    ) -> Result<ManifestChange, RegistryError> {
        let versions = self
            .versions
            .get_mut(app_id)
            .ok_or_else(|| RegistryError::new(CODE_NOT_FOUND, format!("app {app_id} not found")))?;
        let target = versions
            .iter()
            .find(|candidate| candidate.bundle.version == version)
            .ok_or_else(|| {
                RegistryError::new(
                    CODE_NOT_FOUND,
                    format!("version {version} not found for {app_id}"),
                )
            })?;
        if target.status == ManifestStatus::Rejected {
            return Err(RegistryError::new(
                CODE_INVALID,
                format!("version {version} was rejected"),
            ));
        }

        let previous = self.active.insert(app_id.to_string(), version.to_string());
        if let Some(previous_version) = &previous {
            if previous_version != version {
                if let Some(old) = versions
                    .iter_mut()
                    .find(|candidate| &candidate.bundle.version == previous_version)
                {
                    old.status = ManifestStatus::Deprecated;
                }
            }
        }
        let target = versions
            .iter_mut()
            .find(|candidate| candidate.bundle.version == version)
            .expect("target checked above");
        target.status = ManifestStatus::Active;

        self.revision += 1;
        Ok(ManifestChange {
            app_id: app_id.to_string(),
            version: version.to_string(),
            action,
            revision: self.revision,
            previous,
            issues: Vec::new(),
        })
    }

    /// 某应用的全部版本（按发布顺序）。
    pub fn versions(&self, app_id: &str) -> &[ManifestVersion] {
        self.versions
            .get(app_id)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// 全部已激活的 appId（按字典序）。
    pub fn active_app_ids(&self) -> Vec<String> {
        self.active.keys().cloned().collect()
    }

    /// 全部已激活版本的配置描述符（键为完整 `app.<id>.<name>`）。
    ///
    /// 装配层用它刷新 `AppConfigService`：manifest 重新激活后，
    /// 配置契约应当立刻跟着变，而不是等重启。
    pub fn active_config(&self) -> BTreeMap<String, crate::config::ConfigDescriptor> {
        let mut out = BTreeMap::new();
        for (app_id, version) in &self.active {
            let Some(list) = self.versions.get(app_id) else {
                continue;
            };
            let Some(found) = list.iter().find(|item| &item.bundle.version == version) else {
                continue;
            };
            out.extend(found.bundle.manifest.config.clone());
        }
        out
    }

    /// 当前生效版本。
    pub fn active(&self, app_id: &str) -> Option<&ManifestVersion> {
        let version = self.active.get(app_id)?;
        self.versions(app_id)
            .iter()
            .find(|candidate| &candidate.bundle.version == version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::ExternalManifest;

    const VALID: &str = r#"{
      "id": "demo",
      "name": "Demo",
      "version": "1.0.0",
      "capabilities": ["manifest", "config"],
      "permissions": [
        { "code": "demo:config:read", "name": "read", "type": "menu" }
      ],
      "menus": [],
      "config": {
        "app.demo.mode": {
          "type": "enum",
          "scopes": ["tenant"],
          "labelKey": "demo.mode",
          "default": "a",
          "options": [{ "value": "a", "labelKey": "a" }]
        }
      },
      "runtime": {
        "kind": "remote",
        "baseUrl": "https://demo.example.com",
        "contract": "1.0",
        "reachability": "bidirectional"
      }
    }"#;

    fn bundle(version: &str, hash: &str) -> ManifestBundle {
        let manifest: ExternalManifest = serde_json::from_str(VALID).unwrap();
        ManifestBundle {
            app_id: manifest.id.clone(),
            version: version.to_string(),
            contract: "1.0".to_string(),
            content_hash: hash.to_string(),
            manifest,
            published_at: None,
            signature: None,
        }
    }

    #[test]
    fn publish_creates_draft() {
        let mut registry = ManifestRegistry::default();
        let change = registry.publish(bundle("1.0.0", "h1")).unwrap();
        assert_eq!(change.action, ManifestAction::Publish);
        assert_eq!(registry.versions("demo")[0].status, ManifestStatus::Draft);
        assert!(registry.active("demo").is_none());
    }

    #[test]
    fn activate_switches_active() {
        let mut registry = ManifestRegistry::default();
        registry.publish(bundle("1.0.0", "h1")).unwrap();
        registry.publish(bundle("1.1.0", "h2")).unwrap();
        registry.activate("demo", "1.0.0").unwrap();
        assert_eq!(registry.active("demo").unwrap().bundle.version, "1.0.0");
        registry.activate("demo", "1.1.0").unwrap();
        assert_eq!(registry.active("demo").unwrap().bundle.version, "1.1.0");
        assert_eq!(
            registry
                .versions("demo")
                .iter()
                .find(|v| v.bundle.version == "1.0.0")
                .unwrap()
                .status,
            ManifestStatus::Deprecated
        );
    }

    #[test]
    fn duplicate_hash_is_idempotent() {
        let mut registry = ManifestRegistry::default();
        let first = registry.publish(bundle("1.0.0", "h1")).unwrap();
        let second = registry.publish(bundle("1.0.0", "h1")).unwrap();
        assert_eq!(first.revision, second.revision);
        assert_eq!(registry.versions("demo").len(), 1);
    }

    #[test]
    fn same_version_different_hash_conflicts() {
        let mut registry = ManifestRegistry::default();
        registry.publish(bundle("1.0.0", "h1")).unwrap();
        let err = registry.publish(bundle("1.0.0", "h2")).unwrap_err();
        assert_eq!(err.code, CODE_CONFLICT);
    }

    #[test]
    fn rejected_version_cannot_activate() {
        let mut registry = ManifestRegistry::default();
        let mut invalid = bundle("1.0.0", "h1");
        invalid.manifest.capabilities = vec!["manifest".to_string()];
        let change = registry.publish(invalid).unwrap();
        assert_eq!(change.action, ManifestAction::Reject);
        assert!(!change.issues.is_empty());
        let err = registry.activate("demo", "1.0.0").unwrap_err();
        assert_eq!(err.code, CODE_INVALID);
    }

    #[test]
    fn rollback_activates_previous() {
        let mut registry = ManifestRegistry::default();
        registry.publish(bundle("1.0.0", "h1")).unwrap();
        registry.publish(bundle("1.1.0", "h2")).unwrap();
        registry.activate("demo", "1.1.0").unwrap();
        let change = registry.rollback("demo", "1.0.0").unwrap();
        assert_eq!(change.action, ManifestAction::Rollback);
        assert_eq!(registry.active("demo").unwrap().bundle.version, "1.0.0");
    }

    #[test]
    fn unsupported_contract_is_rejected() {
        let mut registry = ManifestRegistry::new(vec!["1.0".to_string()]);
        let mut bundle = bundle("1.0.0", "h1");
        bundle.contract = "2.0".to_string();
        let err = registry.publish(bundle).unwrap_err();
        assert_eq!(err.code, CODE_CONTRACT);
    }
}
