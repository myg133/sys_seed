//! 工作台注册应用时顺带生成 manifest 草稿（契约 `external-module-integration v1`）。
//!
//! # 为什么是「草稿」而不是「直接接入」
//!
//! 工作台应用是**租户级**的（`app_<uuid>`，每个租户一份），而外部模块的 manifest
//! 是**平台级全局**的（`platform_app_manifest` 无 `tenant_id`）。两者不能直接等同：
//! 同一个外部应用在多个租户各有工作台条目，但 manifest 只有一份。
//!
//! 所以注册时只做一件事：按**接入标识**（`moduleId`）生成一份最小可用的
//! `draft` 版本。它不生效，等管理员补完 `runtime` / `config` 再 `activate`。
//!
//! # `moduleId` 不是 `app_id`
//!
//! 外部应用的标识要进配置键前缀（`app.<id>.*`）和权限点（`<id>:config:read`），
//! 所以有格式约束（`^[a-z][a-z0-9-]*$`）。工作台的 `app_<uuid>` 不符合，
//! 也不该符合 —— 它不是同一个东西。

use platform_core::extension::audit::BoxFuture;

/// 接入标识的最大长度。
pub const MAX_MODULE_ID_LEN: usize = 64;

/// 接入标识是否合法：小写字母开头，只含小写字母、数字与连字符。
pub fn is_valid_module_id(raw: &str) -> bool {
    if raw.is_empty() || raw.len() > MAX_MODULE_ID_LEN {
        return false;
    }
    let mut chars = raw.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
}

/// 一次草稿生成的結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftOutcome {
    /// 接入标识。
    pub module_id: String,
    /// 草稿版本。
    pub version: String,
    /// `false` 表示该接入标识已有版本，本次只做了关联检查。
    pub created: bool,
}

/// manifest 草稿生成接缝（装配层注入）。
pub trait ManifestDraftSink: Send + Sync {
    /// 确保该接入标识有一份草稿（幂等）。
    fn ensure_draft<'a>(
        &'a self,
        module_id: &'a str,
        display_name: &'a str,
    ) -> BoxFuture<'a, Result<DraftOutcome, String>>;
}

/// 查询接入标识的 manifest 状态（装配层注入）。
///
/// 工作台要显示「这个 `moduleId` 有没有生效」：`active` / `draft` / `rejected`。
/// 查不到的（还没推过任何 manifest）不出现在返回值里。
pub trait ManifestStatusProbe: Send + Sync {
    /// 批量查询：`moduleId` → 状态字符串。
    fn statuses<'a>(
        &'a self,
        module_ids: &'a [String],
    ) -> BoxFuture<'a, std::collections::HashMap<String, String>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_typical_module_ids() {
        for id in ["aibridge", "ai-bridge", "ab", "a1", "x-y-z9"] {
            assert!(is_valid_module_id(id), "{id} should be valid");
        }
    }

    #[test]
    fn rejects_invalid_module_ids() {
        for id in [
            "",          // 空
            "Aibridge",  // 大写
            "1bridge",   // 数字开头
            "-bridge",   // 连字符开头
            "app_3f2a",  // 下划线（工作台 app_id 的形态）
            "ai.bridge", // 点
            "ai bridge", // 空格
            "中文",
        ] {
            assert!(!is_valid_module_id(id), "{id} should be rejected");
        }
        assert!(!is_valid_module_id(&"a".repeat(MAX_MODULE_ID_LEN + 1)));
    }
}
