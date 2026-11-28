//! §3 能力矩阵：平台提供能力，外部模块按需声明。
//!
//! 声明规则（§3.2）：数组、去重；**未知能力忽略并告警**；缺依赖 → 禁用该能力
//! 并提示，不阻断应用。本模块只负责「认识哪些能力」与「谁依赖谁」，
//! 依赖告警由 [`crate::ExternalManifest::validate`] 产出。

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// 契约 v1 定义的 10 项能力。
///
/// 序列化名即 manifest 里的字符串（带点号 / 连字符，不能用 `rename_all` 自动推导）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Capability {
    /// 必选：能接入的最低要求。
    #[serde(rename = "manifest")]
    Manifest,
    /// 必选：平台托管配置（§9）。
    #[serde(rename = "config")]
    Config,
    /// 可选：平台渲染管理页（§13），依赖 `config`。
    #[serde(rename = "admin-ui")]
    AdminUi,
    /// 可选：配置变更通知（§9.10），依赖 `config`。
    #[serde(rename = "events")]
    Events,
    /// 可选：应用自身管理操作上报审计（§8）。
    #[serde(rename = "audit.management")]
    AuditManagement,
    /// 可选：业务事件上报审计（§8）。
    #[serde(rename = "audit.business")]
    AuditBusiness,
    /// 可选：平台提供业务用户身份（§10）。
    #[serde(rename = "identity")]
    Identity,
    /// 可选：业务权限判定（§6），依赖 `identity`。
    #[serde(rename = "authorization")]
    Authorization,
    /// 可选：网关反代业务请求（§5），依赖 `identity`。
    #[serde(rename = "proxy.http")]
    ProxyHttp,
    /// 可选：指标入口汇聚。
    #[serde(rename = "observability")]
    Observability,
}

impl Capability {
    /// 契约里的能力字符串。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manifest => "manifest",
            Self::Config => "config",
            Self::AdminUi => "admin-ui",
            Self::Events => "events",
            Self::AuditManagement => "audit.management",
            Self::AuditBusiness => "audit.business",
            Self::Identity => "identity",
            Self::Authorization => "authorization",
            Self::ProxyHttp => "proxy.http",
            Self::Observability => "observability",
        }
    }

    /// 全部 10 项（顺序与 §3.1 能力清单一致）。
    pub fn all() -> &'static [Self] {
        &[
            Self::Manifest,
            Self::Config,
            Self::AdminUi,
            Self::Events,
            Self::AuditManagement,
            Self::AuditBusiness,
            Self::Identity,
            Self::Authorization,
            Self::ProxyHttp,
            Self::Observability,
        ]
    }

    /// 是否为必选能力（§3.1）。
    pub fn is_required(self) -> bool {
        matches!(self, Self::Manifest | Self::Config)
    }

    /// 声明本能力时必须同时声明的能力（§3.1「依赖」列）。
    pub fn requires(self) -> &'static [Self] {
        match self {
            Self::AdminUi | Self::Events => &[Self::Config],
            Self::Authorization | Self::ProxyHttp => &[Self::Identity],
            _ => &[],
        }
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Capability {
    type Err = UnknownCapability;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::all()
            .iter()
            .copied()
            .find(|capability| capability.as_str() == value)
            .ok_or_else(|| UnknownCapability {
                value: value.to_string(),
            })
    }
}

/// 未知能力：契约要求「忽略并告警」，不是解析失败。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownCapability {
    /// 原样保留声明里的字符串，便于告警时定位。
    pub value: String,
}

impl fmt::Display for UnknownCapability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown capability {:?}", self.value)
    }
}

impl std::error::Error for UnknownCapability {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_and_from_str_round_trip() {
        for capability in Capability::all() {
            assert_eq!(
                capability.to_string().parse::<Capability>(),
                Ok(*capability)
            );
        }
        assert_eq!("admin-ui".parse::<Capability>(), Ok(Capability::AdminUi));
        assert_eq!(
            "proxy.http".parse::<Capability>(),
            Ok(Capability::ProxyHttp)
        );
    }

    #[test]
    fn unknown_capability_is_reported_not_guessed() {
        let error = "admin_ui".parse::<Capability>().unwrap_err();
        assert_eq!(error.value, "admin_ui");
    }

    #[test]
    fn dependency_table_matches_contract() {
        assert_eq!(Capability::AdminUi.requires(), &[Capability::Config]);
        assert_eq!(Capability::Events.requires(), &[Capability::Config]);
        assert_eq!(
            Capability::Authorization.requires(),
            &[Capability::Identity]
        );
        assert_eq!(Capability::ProxyHttp.requires(), &[Capability::Identity]);
        assert!(Capability::Manifest.requires().is_empty());
        assert!(Capability::Manifest.is_required());
        assert!(Capability::Config.is_required());
    }
}
