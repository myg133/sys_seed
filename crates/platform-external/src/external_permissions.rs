//! 外部应用的平台内置权限点（契约 §2.1）。
//!
//! 每个接入的应用都有两个平台生成的权限点：
//!
//! | 权限点 | 用途 |
//! |---|---|
//! | `<appId>:config:read` | 读该应用的配置（管理面） |
//! | `<appId>:config:write` | 写该应用的配置、签发服务令牌 |
//!
//! # 为什么必须自动登记
//!
//! 外部应用的 manifest 不在平台的 `manifest_root` 下，接入时间与数量都不确定，
//! 没法用迁移预置。如果不在 manifest 激活时登记，结果就是：
//! **管理员手上没有 `:config:write`，签发服务令牌永远 403**，接入卡在第一步。
//!
//! 登记之后不需要额外授权：RBAC 的内置管理员角色是「权限点注册表全集的动态视图」。

use platform_core::extension::audit::BoxFuture;

/// 平台为某个应用内置的两个配置权限点。
pub fn app_config_permissions(app_id: &str) -> [String; 2] {
    [
        format!("{app_id}:config:read"),
        format!("{app_id}:config:write"),
    ]
}

/// 权限点登记接缝（装配层注入 RBAC 实现）。
///
/// 幂等：同一个 `(app_id, code)` 重复登记只更新名称与来源。
pub trait PermissionRegistrar: Send + Sync {
    /// 登记一个应用的权限点；返回登记条数。
    fn register<'a>(
        &'a self,
        app_id: &'a str,
        codes: &'a [String],
    ) -> BoxFuture<'a, Result<usize, String>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_the_two_builtin_permissions() {
        assert_eq!(
            app_config_permissions("aibridge").to_vec(),
            vec![
                "aibridge:config:read".to_string(),
                "aibridge:config:write".to_string()
            ]
        );
    }
}
