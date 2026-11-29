//! 网关侧的路由权限与签名转发（契约 §4、§6.2）。
//!
//! 装配层从认证中间件拿到 [`Caller`]，用 [`GatewayPolicy`] 判定
//! 「这个用户能不能打这条路由」，再用 [`signed_headers`] 构造发给模块的签名头。
//!
//! # 默认拒绝
//!
//! `runtime.routes` 未声明的路径一律拒绝（`ROUTE_NOT_DECLARED`），
//! 不做「放行未声明路径」的兼容。

use crate::manifest::RuntimeSpec;
use crate::signing::{SignContext, SignError, Signer};

/// 调用者，由认证中间件注入。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    /// 租户。
    pub tenant_id: String,
    /// 用户；系统调用可为 `None`。
    pub user_id: Option<String>,
    /// 已展开的权限点。
    pub permissions: Vec<String>,
}

impl Caller {
    /// 构造。
    pub fn new(
        tenant_id: impl Into<String>,
        user_id: Option<String>,
        permissions: Vec<String>,
    ) -> Self {
        Self {
            tenant_id: tenant_id.into(),
            user_id,
            permissions,
        }
    }
}

/// 一条路由规则（来自 manifest 的 `runtime.routes`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteRule {
    /// 路径前缀，必须以 `/api/` 开头。
    pub path: String,
    /// HTTP 方法。
    pub method: String,
    /// 需要的权限点；`None` 表示登录即可。
    pub permission: Option<String>,
}

/// 路由策略。
#[derive(Debug, Clone, Default)]
pub struct GatewayPolicy {
    rules: Vec<RouteRule>,
}

impl GatewayPolicy {
    /// 从 manifest 的 runtime 段构造。
    pub fn from_runtime(runtime: &RuntimeSpec) -> Self {
        let rules = runtime
            .routes
            .iter()
            .map(|route| RouteRule {
                path: route.path.clone(),
                method: route.method.to_ascii_uppercase(),
                permission: route.permission.clone(),
            })
            .collect();
        Self { rules }
    }

    /// 规则数量。
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    /// 是否为空。
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// 判定请求。
    ///
    /// 匹配规则：路径前缀 + 方法相等；多条命中取最长前缀。
    pub fn authorize(
        &self,
        caller: Option<&Caller>,
        method: &str,
        path: &str,
    ) -> Result<&RouteRule, GatewayError> {
        let caller = caller.ok_or(GatewayError::Unauthenticated)?;
        self.authorize_with(true, method, path, |required| {
            caller
                .permissions
                .iter()
                .any(|permission| permission == required || permission == "*")
        })
    }

    /// 判定请求（权限判定交给回调）。
    ///
    /// 与 [`Self::authorize`] 同一套规则，但不需要提前展开权限列表 ——
    /// 装配层可以直接接 [`platform_core::extension::permission::PermissionChecker::has`]，
    /// 避免「把用户所有权限点查出来」这种成本随权限规模增长的做法。
    ///
    /// `authenticated` 为 `false` 时任何命中的规则都返回 `Unauthenticated`；
    /// `has` 只在规则声明了权限点且已登录时调用。
    pub fn authorize_with<F>(
        &self,
        authenticated: bool,
        method: &str,
        path: &str,
        has: F,
    ) -> Result<&RouteRule, GatewayError>
    where
        F: FnOnce(&str) -> bool,
    {
        let rule = self
            .rules
            .iter()
            .filter(|rule| path.starts_with(&rule.path) && rule.method.eq_ignore_ascii_case(method))
            .max_by_key(|rule| rule.path.len())
            .ok_or(GatewayError::RouteNotDeclared)?;

        if !authenticated {
            return Err(GatewayError::Unauthenticated);
        }
        if let Some(required) = &rule.permission {
            if !has(required) {
                return Err(GatewayError::Forbidden {
                    required: required.clone(),
                });
            }
        }
        Ok(rule)
    }
}

/// 网关拒绝原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GatewayError {
    /// 未登录。
    Unauthenticated,
    /// 权限不足。
    Forbidden {
        /// 缺少的权限点。
        required: String,
    },
    /// 路径未在 manifest 声明。
    RouteNotDeclared,
}

impl GatewayError {
    /// HTTP 状态码。
    pub fn status(&self) -> u16 {
        match self {
            Self::Unauthenticated => 401,
            Self::Forbidden { .. } => 403,
            Self::RouteNotDeclared => 403,
        }
    }

    /// 稳定错误码。
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unauthenticated => "UNAUTHENTICATED",
            Self::Forbidden { .. } => "INSUFFICIENT_PERMISSION",
            Self::RouteNotDeclared => "ROUTE_NOT_DECLARED",
        }
    }
}

/// 构造发给模块的签名头。
pub fn signed_headers(
    signer: &Signer,
    method: &str,
    path: &str,
    context: &SignContext,
    body: &[u8],
) -> Result<Vec<(&'static str, String)>, SignError> {
    let signed = signer.sign(method, path, context, body)?;
    Ok(vec![
        ("X-Base-Tenant", context.tenant.clone()),
        ("X-Base-User", context.user.clone()),
        ("X-Base-Trace", context.trace.clone()),
        ("X-Base-Scope", context.scope.clone()),
        ("X-Base-Permission", context.permission.clone()),
        ("X-Base-Contract", context.contract.clone()),
        ("X-Base-Timestamp", signed.timestamp.to_string()),
        ("X-Base-Nonce", signed.nonce),
        ("X-Base-Key-Id", signed.key_id),
        ("X-Base-Signature", signed.signature),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{BusinessPath, EventDelivery, Reachability, RuntimeRoute};

    fn runtime() -> RuntimeSpec {
        RuntimeSpec {
            kind: "remote".into(),
            base_url: Some("https://demo.example.com".into()),
            health_path: None,
            ready_path: None,
            contract: Some("1.0".into()),
            reachability: Reachability::Bidirectional,
            event_delivery: EventDelivery::Webhook,
            business_path: BusinessPath::None,
            routes: vec![
                RuntimeRoute {
                    method: "GET".into(),
                    path: "/api/demo/items".into(),
                    permission: Some("demo:item:read".into()),
                    description: None,
                },
                RuntimeRoute {
                    method: "POST".into(),
                    path: "/api/demo/items".into(),
                    permission: Some("demo:item:write".into()),
                    description: None,
                },
            ],
        }
    }

    fn caller(permissions: &[&str]) -> Caller {
        Caller::new(
            "t1",
            Some("u1".to_string()),
            permissions.iter().map(|p| (*p).to_string()).collect(),
        )
    }

    #[test]
    fn allows_declared_route_with_permission() {
        let policy = GatewayPolicy::from_runtime(&runtime());
        let rule = policy
            .authorize(Some(&caller(&["demo:item:read"])), "GET", "/api/demo/items")
            .unwrap();
        assert_eq!(rule.permission.as_deref(), Some("demo:item:read"));
    }

    #[test]
    fn prefix_matches_subpath() {
        let policy = GatewayPolicy::from_runtime(&runtime());
        assert!(
            policy
                .authorize(
                    Some(&caller(&["demo:item:read"])),
                    "GET",
                    "/api/demo/items/42"
                )
                .is_ok()
        );
    }

    #[test]
    fn undeclared_route_rejected() {
        let policy = GatewayPolicy::from_runtime(&runtime());
        let err = policy
            .authorize(Some(&caller(&["demo:item:read"])), "GET", "/api/demo/other")
            .unwrap_err();
        assert_eq!(err.code(), "ROUTE_NOT_DECLARED");
    }

    #[test]
    fn wrong_method_rejected() {
        let policy = GatewayPolicy::from_runtime(&runtime());
        let err = policy
            .authorize(
                Some(&caller(&["demo:item:write"])),
                "DELETE",
                "/api/demo/items",
            )
            .unwrap_err();
        assert_eq!(err.code(), "ROUTE_NOT_DECLARED");
    }

    #[test]
    fn missing_permission_forbidden() {
        let policy = GatewayPolicy::from_runtime(&runtime());
        let err = policy
            .authorize(Some(&caller(&[])), "GET", "/api/demo/items")
            .unwrap_err();
        assert_eq!(err.code(), "INSUFFICIENT_PERMISSION");
    }

    #[test]
    fn unauthenticated_rejected() {
        let policy = GatewayPolicy::from_runtime(&runtime());
        let err = policy
            .authorize(None, "GET", "/api/demo/items")
            .unwrap_err();
        assert_eq!(err.code(), "UNAUTHENTICATED");
    }

    #[test]
    fn authorize_with_uses_checker() {
        let policy = GatewayPolicy::from_runtime(&runtime());
        let mut asked = Vec::new();
        let ok = policy.authorize_with(true, "POST", "/api/demo/items", |required| {
            asked.push(required.to_string());
            required == "demo:item:write"
        });
        assert!(ok.is_ok());
        assert_eq!(asked, vec!["demo:item:write".to_string()]);

        let err = policy
            .authorize_with(true, "GET", "/api/demo/items", |_| false)
            .unwrap_err();
        assert_eq!(err.code(), "INSUFFICIENT_PERMISSION");
    }

    #[test]
    fn authorize_with_unauthenticated_does_not_ask_checker() {
        let policy = GatewayPolicy::from_runtime(&runtime());
        let err = policy
            .authorize_with(false, "GET", "/api/demo/items", |_| {
                panic!("checker must not run for anonymous callers")
            })
            .unwrap_err();
        assert_eq!(err.code(), "UNAUTHENTICATED");
    }

    #[test]
    fn undeclared_route_wins_over_authentication() {
        let policy = GatewayPolicy::from_runtime(&runtime());
        let err = policy
            .authorize_with(false, "GET", "/api/demo/other", |_| true)
            .unwrap_err();
        assert_eq!(err.code(), "ROUTE_NOT_DECLARED");
    }

    #[test]
    fn signed_headers_include_context() {
        let signer = Signer::single("k1", b"secret".to_vec());
        let context = SignContext {
            tenant: "t1".into(),
            user: "u1".into(),
            trace: "tr1".into(),
            scope: "SELF".into(),
            permission: "demo:item:read".into(),
            contract: "1.0".into(),
        };
        let headers = signed_headers(&signer, "GET", "/api/demo/items", &context, b"").unwrap();
        assert!(headers.iter().any(|(k, _)| *k == "X-Base-Tenant"));
        assert!(
            headers
                .iter()
                .any(|(k, v)| *k == "X-Base-Signature" && v.starts_with("v1="))
        );
    }
}
