//! 服务端点的限流接缝（契约 §4）。
//!
//! `platform-external` 不依赖 `platform-observability`（依赖方向是装配层 → 两者），
//! 所以这里只定义 trait，实现由装配层注入。
//!
//! # fail open 还是 fail closed
//!
//! 实现方在「限流器自身故障」时应当**放行**：这是审计与配置链路，
//! 拒绝一次合法调用比多放一次更糟。真正需要 fail closed 的是鉴权，不是限流。

use platform_core::extension::audit::BoxFuture;

/// 服务端点的限流器。
pub trait ServiceRateLimiter: Send + Sync {
    /// `app_id` 在 `operation` 上这一次调用是否放行。
    ///
    /// `operation` 是稳定的短名（`audit.ingest` / `events` / `manifest` / `rbac.evaluate`），
    /// 实现方据此选不同的配额。
    fn allow<'a>(&'a self, app_id: &'a str, operation: &'a str) -> BoxFuture<'a, bool>;
}

/// 服务端点操作的稳定短名。
pub fn operation_of(path: &str) -> &'static str {
    if path.ends_with("/audit/ingest") {
        "audit.ingest"
    } else if path.ends_with("/events") {
        "events"
    } else if path.ends_with("/rbac/evaluate") {
        "rbac.evaluate"
    } else if path.contains("/manifest") {
        "manifest"
    } else {
        "other"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_paths_to_operations() {
        assert_eq!(operation_of("/api/audit/ingest"), "audit.ingest");
        assert_eq!(operation_of("/api/apps/demo/events"), "events");
        assert_eq!(operation_of("/api/rbac/evaluate"), "rbac.evaluate");
        assert_eq!(operation_of("/api/apps/demo/manifest"), "manifest");
        assert_eq!(operation_of("/api/apps/demo/manifest/activate"), "manifest");
        assert_eq!(operation_of("/api/apps/demo/admin"), "other");
    }
}
