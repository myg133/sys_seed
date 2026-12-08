//! OAuth2 适配器（ADR-0002 D6 阶段 2）。
//!
//! # 与 OIDC 的差别
//!
//! | | OIDC | 纯 OAuth2 |
//! |---|---|---|
//! | 端点来源 | discovery 文档 | **显式配置**（authorization / token / userinfo） |
//! | 身份凭据 | `id_token`（JWKS 验签 + nonce） | userinfo 端点（Bearer access_token） |
//! | 协议保证 | 有（签名、issuer、aud） | **没有** —— 全靠 HTTPS 与端点配置 |
//!
//! 所以本模块**不做**验签：拿到的 `access_token` 直接去 userinfo 换身份，
//! 唯一的安全边界是「配置里的 userinfo 端点必须是 HTTPS」。
//!
//! # 复用
//!
//! 授权码 + PKCE（S256）流程与 OIDC 相同，`state` 记录也共用
//! `platform_iam_oidc_state`（`provider = oauth2:<idpId>`），回调按前缀分流。

use crate::error::IamError;
use crate::sso::oidc::{OidcHttpClient, percent_encode};

/// 协议标识（会话 `auth_provider` 与 state 前缀）。
pub const PROVIDER: &str = "oauth2";

/// 纯 OAuth2 提供方的配置（没有 discovery 文档）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuth2Settings {
    /// `client_id`。
    pub client_id: String,
    /// 空格分隔的 scope。
    pub scopes: String,
    /// 回调地址（绝对 URL，须与提供方登记逐字一致）。
    pub redirect_uri: String,
    /// 授权端点。
    pub authorization_endpoint: String,
    /// token 端点。
    pub token_endpoint: String,
    /// userinfo 端点。
    pub userinfo_endpoint: String,
    /// userinfo 里表示邮箱的字段（默认 `email`）。
    pub email_field: String,
    /// userinfo 里表示稳定主体的字段（默认 `sub`）。
    pub subject_field: String,
}

impl Default for OAuth2Settings {
    fn default() -> Self {
        Self {
            client_id: String::new(),
            scopes: "email profile".to_string(),
            redirect_uri: String::new(),
            authorization_endpoint: String::new(),
            token_endpoint: String::new(),
            userinfo_endpoint: String::new(),
            email_field: "email".to_string(),
            subject_field: "sub".to_string(),
        }
    }
}

/// 授权 URL。
///
/// OAuth2 没有 `nonce`（那是 OIDC 的）；`state` + PKCE 仍带 ——
/// 与 OIDC 保持同一个回调处理骨架。
pub fn authorization_url(settings: &OAuth2Settings, state: &str, challenge: &str) -> String {
    let endpoint = settings.authorization_endpoint.as_str();
    let separator = if endpoint.contains('?') { '&' } else { '?' };
    let params = [
        ("response_type", "code"),
        ("client_id", settings.client_id.as_str()),
        ("redirect_uri", settings.redirect_uri.as_str()),
        ("scope", settings.scopes.as_str()),
        ("state", state),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
    ];
    let query = params
        .iter()
        .map(|(key, value)| format!("{key}={}", percent_encode(value)))
        .collect::<Vec<_>>()
        .join("&");
    format!("{endpoint}{separator}{query}")
}

/// 用授权码换 `access_token`。
///
/// 错误映射与 OIDC 一致（同一类失败对客户端就是同一件事）：
/// 传输失败 / 5xx → `SSO_OIDC_TOKEN_ENDPOINT_UNAVAILABLE`，
/// 4xx / 响应缺 `access_token` → `SSO_OIDC_TOKEN_EXCHANGE_FAILED`。
pub async fn exchange_access_token(
    http: &OidcHttpClient,
    settings: &OAuth2Settings,
    client_secret: &str,
    code: &str,
    code_verifier: &str,
) -> Result<String, IamError> {
    let form = vec![
        ("grant_type".to_string(), "authorization_code".to_string()),
        ("code".to_string(), code.to_string()),
        ("redirect_uri".to_string(), settings.redirect_uri.clone()),
        ("client_id".to_string(), settings.client_id.clone()),
        ("client_secret".to_string(), client_secret.to_string()),
        ("code_verifier".to_string(), code_verifier.to_string()),
    ];
    let (status, body) = http
        .post_form(&settings.token_endpoint, &form)
        .await
        .map_err(|_| IamError::SsoOidcTokenEndpointUnavailable)?;
    if (500..600).contains(&status) {
        return Err(IamError::SsoOidcTokenEndpointUnavailable);
    }
    if !(200..300).contains(&status) {
        return Err(IamError::SsoOidcTokenExchangeFailed);
    }
    body.and_then(|body| {
        body.get("access_token")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    })
    .ok_or(IamError::SsoOidcTokenExchangeFailed)
}

/// userinfo 里取到的身份。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserInfo {
    /// 稳定主体（`subject_field`，缺省回退 `id`，再缺省用邮箱）。
    pub subject: String,
    /// 邮箱（可选）。
    pub email: Option<String>,
    /// 展示名（可选）。
    pub name: Option<String>,
}

/// 用 `access_token` 调 userinfo 取身份。
///
/// 取不到 `subject` → `SSO_OIDC_TOKEN_INVALID`（「token 换不来身份」，
/// 对客户端就是「这次登录不可用」）。
pub async fn fetch_userinfo(
    http: &OidcHttpClient,
    settings: &OAuth2Settings,
    access_token: &str,
) -> Result<UserInfo, IamError> {
    let (status, body) = http
        .get_json_bearer(&settings.userinfo_endpoint, access_token)
        .await
        .map_err(|_| IamError::SsoOidcTokenEndpointUnavailable)?;
    if (500..600).contains(&status) {
        return Err(IamError::SsoOidcTokenEndpointUnavailable);
    }
    if !(200..300).contains(&status) {
        return Err(IamError::SsoOidcTokenInvalid);
    }
    let Some(body) = body else {
        return Err(IamError::SsoOidcTokenInvalid);
    };

    let text = |value: Option<&serde_json::Value>| {
        value
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    let email = text(body.get(&settings.email_field));
    let subject = text(body.get(&settings.subject_field))
        .or_else(|| text(body.get("id")))
        .or_else(|| email.clone())
        .ok_or(IamError::SsoOidcTokenInvalid)?;
    let name = text(body.get("name")).or_else(|| text(body.get("preferred_username")));

    Ok(UserInfo {
        subject,
        email,
        name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> OAuth2Settings {
        OAuth2Settings {
            client_id: "cid".to_string(),
            scopes: "email profile".to_string(),
            redirect_uri: "https://app.example.com/api/iam/sso/oauth2/callback".to_string(),
            authorization_endpoint: "https://provider.example.com/oauth/authorize".to_string(),
            token_endpoint: "https://provider.example.com/oauth/token".to_string(),
            userinfo_endpoint: "https://provider.example.com/oauth/userinfo".to_string(),
            email_field: "email".to_string(),
            subject_field: "sub".to_string(),
        }
    }

    #[test]
    fn authorization_url_carries_pkce_and_no_nonce() {
        let url = authorization_url(&settings(), "st-1", "ch-1");
        assert!(url.starts_with("https://provider.example.com/oauth/authorize?"));
        assert!(url.contains("response_type=code"));
        assert!(url.contains("client_id=cid"));
        assert!(url.contains("state=st-1"));
        assert!(url.contains("code_challenge=ch-1"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(!url.contains("nonce="), "OAuth2 没有 nonce：{url}");
        // redirect_uri 必须整体编码（含 `://`）。
        assert!(url.contains("redirect_uri=https%3A%2F%2Fapp.example.com"), "{url}");
    }

    #[test]
    fn authorization_url_appends_to_existing_query() {
        let mut s = settings();
        s.authorization_endpoint = "https://provider.example.com/authorize?tenant=a".to_string();
        let url = authorization_url(&s, "st", "ch");
        assert!(url.contains("?tenant=a&response_type=code"), "{url}");
    }
}
