//! 把当前会话的认证上下文注入 `/api/apps` 的请求扩展。
//!
//! 应用级认证策略（`require_sso` / `allowed_idp_ids` / `require_mfa`，ADR-0002
//! D6 阶段 3）要在「打开应用」时判定，而 `platform-app` 只拿得到
//! [`RequestContext`]，不知道这次请求用的是哪种登录方式。
//!
//! 本中间件补这一块：
//!
//! 1. 从 `Authorization: Bearer` 解析访问令牌（与 IAM 同一套验签）；
//! 2. 用令牌里的 `sid` 查会话（`auth_provider` / `idp_id`）与用户 MFA 状态；
//! 3. 把结果作为 [`SessionAuth`] 放进请求扩展 —— `platform-app` 的 `Ctx` 提取器读它。
//!
//! # fail closed
//!
//! 令牌缺失 / 无效 / 会话已撤销 / 查不到 → **不注入**。带策略的应用在
//! 没有 `SessionAuth` 时一律拒绝（`APP_ACCESS_DENIED`）。不带策略的应用不受影响。

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::header;
use axum::middleware::Next;
use axum::response::Response;
use platform_app::model::SessionAuth;
use platform_core::context::RequestContext;
use platform_iam::service::IamService;

/// 中间件状态。
#[derive(Clone)]
pub struct AppSessionState {
    /// IAM 服务（验签 + 查会话）。
    pub iam: Arc<IamService>,
}

/// 注入 [`SessionAuth`]（成功时）。
pub async fn inject_session_auth(
    State(state): State<AppSessionState>,
    mut request: Request,
    next: Next,
) -> Response {
    if let Some(token) = bearer(&request) {
        match state.iam.verify_access_token(&token) {
            Ok(claims) => {
                // 租户**一律取令牌里的** `tid`：外层 `RequestContext` 可能只有
                // 用户没有租户（租户由 handler 从请求头解析），拿它去查会话会报
                // 「请求上下文里没有绑定租户」。
                let ctx = request
                    .extensions()
                    .get::<RequestContext>()
                    .cloned()
                    .unwrap_or_else(RequestContext::new)
                    .with_tenant(claims.tenant_id.clone());
                match state.iam.session_auth(&ctx, &claims.session_id).await {
                    Ok(Some(info)) => {
                        request.extensions_mut().insert(SessionAuth {
                            auth_provider: info.auth_provider,
                            idp_id: info.idp_id,
                            mfa_enabled: info.mfa_enabled,
                        });
                    }
                    Ok(None) => tracing::warn!(
                        session = %claims.session_id,
                        tenant = %claims.tenant_id,
                        "app session: no live session for the access token"
                    ),
                    Err(error) => tracing::warn!(
                        code = error.code(),
                        "app session: session auth lookup failed"
                    ),
                }
            }
            Err(error) => tracing::warn!(code = error.code(), "app session: token rejected"),
        }
    }
    next.run(request).await
}

fn bearer(request: &Request) -> Option<String> {
    let value = request.headers().get(header::AUTHORIZATION)?.to_str().ok()?;
    let token = value
        .strip_prefix("Bearer ")
        .or_else(|| value.strip_prefix("bearer "))?
        .trim();
    (!token.is_empty()).then(|| token.to_string())
}
