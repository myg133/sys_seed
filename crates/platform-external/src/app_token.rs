//! 外部模块的**服务令牌**（契约 §4，OpenAPI `serviceToken`）。
//!
//! 方向是**模块 → 平台**：推 manifest、推审计、长轮询事件、问权限。
//! 与 `signing.rs` 的 HMAC 上下文签名是两回事 —— 那是**平台 → 模块**。
//!
//! # 为什么存摘要而不是密文
//!
//! 服务令牌只需要「比对」，不需要「还原」：
//!
//! | 方向 | 平台要不要还原 secret | 存储 |
//! |---|---|---|
//! | 模块 → 平台（本模块） | 不要 | **SHA-256 摘要** |
//! | 平台 → 模块（`signing.rs`） | 要（得能算 HMAC） | 可逆加密 |
//!
//! 存摘要意味着库被拖走也换不出可用令牌；加密在这里反而更弱 ——
//! 主密钥一旦泄露，所有令牌就都能还原。
//!
//! # 令牌格式
//!
//! ```text
//! sat.<appId>.<tokenId>.<secret>
//! ```
//!
//! `appId` 不含 `.`（manifest 的 id 规则已保证），`secret` 是 base64url 无填充。

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use platform_core::extension::audit::BoxFuture;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// 令牌前缀。
pub const TOKEN_PREFIX: &str = "sat";
/// 令牌标识的长度（字节）。
pub const TOKEN_ID_BYTES: usize = 8;
/// secret 的熵（字节）。
pub const SECRET_BYTES: usize = 32;

/// 令牌状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TokenStatus {
    /// 可用。
    #[serde(rename = "active")]
    Active,
    /// 已吊销。
    #[serde(rename = "revoked")]
    Revoked,
}

impl TokenStatus {
    /// 落库字符串。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Revoked => "revoked",
        }
    }
}

/// 一行令牌记录（不含明文）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenRow {
    /// 应用 ID。
    pub app_id: String,
    /// 令牌标识。
    pub token_id: String,
    /// secret 的摘要（十六进制）。
    pub digest: String,
    /// 备注（谁在什么时候签发的）。
    pub label: Option<String>,
    /// 状态。
    pub status: TokenStatus,
}

/// 令牌串的解析结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenParts<'a> {
    /// 应用 ID。
    pub app_id: &'a str,
    /// 令牌标识。
    pub token_id: &'a str,
    /// secret。
    pub secret: &'a str,
}

/// 一次签发的结果：明文只出现一次。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuedToken {
    /// 可直接交给模块的令牌串。
    pub token: String,
    /// 令牌标识。
    pub token_id: String,
    /// 应用 ID。
    pub app_id: String,
}

/// 认证通过的身份。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPrincipal {
    /// 应用 ID。
    pub app_id: String,
    /// 令牌标识。
    pub token_id: String,
}

/// 令牌存储（装配层提供 Postgres 实现）。
pub trait TokenStore: Send + Sync {
    /// 按 (app_id, token_id) 取一行。
    fn find<'a>(
        &'a self,
        app_id: &'a str,
        token_id: &'a str,
    ) -> BoxFuture<'a, Result<Option<TokenRow>, String>>;
    /// 写入一行。
    fn insert<'a>(&'a self, row: &'a TokenRow) -> BoxFuture<'a, Result<(), String>>;
    /// 吊销。
    fn revoke<'a>(
        &'a self,
        app_id: &'a str,
        token_id: &'a str,
    ) -> BoxFuture<'a, Result<bool, String>>;
    /// 列出某应用的全部令牌（不含摘要）。
    fn list<'a>(&'a self, app_id: &'a str) -> BoxFuture<'a, Result<Vec<TokenRow>, String>>;
}

/// 解析令牌串。
pub fn parse(raw: &str) -> Option<TokenParts<'_>> {
    let mut parts = raw.splitn(4, '.');
    if parts.next()? != TOKEN_PREFIX {
        return None;
    }
    let app_id = parts.next()?;
    let token_id = parts.next()?;
    let secret = parts.next()?;
    if app_id.is_empty() || token_id.is_empty() || secret.is_empty() {
        return None;
    }
    Some(TokenParts {
        app_id,
        token_id,
        secret,
    })
}

/// secret 的摘要（十六进制 SHA-256）。
pub fn digest(secret: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(secret.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// 常数时间比对摘要。
pub fn digest_matches(secret: &str, expected: &str) -> bool {
    let actual = digest(secret);
    constant_time_eq(actual.as_bytes(), expected.as_bytes())
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

fn random_base64url(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    rand::rngs::OsRng.fill_bytes(&mut buffer);
    URL_SAFE_NO_PAD.encode(buffer)
}

/// 令牌服务。
pub struct AppTokenService {
    store: std::sync::Arc<dyn TokenStore>,
}

impl AppTokenService {
    /// 构造。
    pub fn new(store: std::sync::Arc<dyn TokenStore>) -> Self {
        Self { store }
    }

    /// 签发一个新令牌。明文只在返回值里出现这一次。
    pub async fn issue(&self, app_id: &str, label: Option<&str>) -> Result<IssuedToken, String> {
        if app_id.trim().is_empty() || app_id.contains('.') {
            return Err("appId must be non-empty and must not contain '.'".to_string());
        }
        let token_id = random_base64url(TOKEN_ID_BYTES);
        let secret = random_base64url(SECRET_BYTES);
        let row = TokenRow {
            app_id: app_id.to_string(),
            token_id: token_id.clone(),
            digest: digest(&secret),
            label: label.map(str::to_string),
            status: TokenStatus::Active,
        };
        self.store.insert(&row).await?;
        Ok(IssuedToken {
            token: format!("{TOKEN_PREFIX}.{app_id}.{token_id}.{secret}"),
            token_id,
            app_id: app_id.to_string(),
        })
    }

    /// 吊销一个令牌。
    pub async fn revoke(&self, app_id: &str, token_id: &str) -> Result<bool, String> {
        self.store.revoke(app_id, token_id).await
    }

    /// 列出某应用的令牌（不含摘要）。
    pub async fn list(&self, app_id: &str) -> Result<Vec<TokenRow>, String> {
        self.store.list(app_id).await
    }

    /// 认证：解析 → 定位 → 比对摘要 → 检查状态。
    ///
    /// 任何一步失败都返回 `None`，调用方统一按 401 处理 ——
    /// 不区分「没这个令牌」与「secret 不对」，避免变成探测工具。
    pub async fn authenticate(&self, raw: &str) -> Option<AppPrincipal> {
        let parts = parse(raw.trim())?;
        let row = self
            .store
            .find(parts.app_id, parts.token_id)
            .await
            .ok()
            .flatten()?;
        if row.status != TokenStatus::Active {
            return None;
        }
        if !digest_matches(parts.secret, &row.digest) {
            return None;
        }
        Some(AppPrincipal {
            app_id: row.app_id,
            token_id: row.token_id,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct MemoryStore {
        rows: Mutex<Vec<TokenRow>>,
    }

    impl TokenStore for MemoryStore {
        fn find<'a>(
            &'a self,
            app_id: &'a str,
            token_id: &'a str,
        ) -> BoxFuture<'a, Result<Option<TokenRow>, String>> {
            Box::pin(async move {
                Ok(self
                    .rows
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|row| row.app_id == app_id && row.token_id == token_id)
                    .cloned())
            })
        }

        fn insert<'a>(&'a self, row: &'a TokenRow) -> BoxFuture<'a, Result<(), String>> {
            Box::pin(async move {
                self.rows.lock().unwrap().push(row.clone());
                Ok(())
            })
        }

        fn revoke<'a>(
            &'a self,
            app_id: &'a str,
            token_id: &'a str,
        ) -> BoxFuture<'a, Result<bool, String>> {
            Box::pin(async move {
                let mut rows = self.rows.lock().unwrap();
                let mut hit = false;
                for row in rows.iter_mut() {
                    if row.app_id == app_id && row.token_id == token_id {
                        row.status = TokenStatus::Revoked;
                        hit = true;
                    }
                }
                Ok(hit)
            })
        }

        fn list<'a>(&'a self, app_id: &'a str) -> BoxFuture<'a, Result<Vec<TokenRow>, String>> {
            Box::pin(async move {
                Ok(self
                    .rows
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|row| row.app_id == app_id)
                    .cloned()
                    .collect())
            })
        }
    }

    fn service() -> AppTokenService {
        AppTokenService::new(std::sync::Arc::new(MemoryStore::default()))
    }

    #[test]
    fn parse_roundtrip() {
        let parts = parse("sat.hello.k1.c2VjcmV0").unwrap();
        assert_eq!(parts.app_id, "hello");
        assert_eq!(parts.token_id, "k1");
        assert_eq!(parts.secret, "c2VjcmV0");
    }

    #[test]
    fn parse_rejects_wrong_shape() {
        assert!(parse("bearer.hello.k1.secret").is_none());
        assert!(parse("sat..k1.secret").is_none());
        assert!(parse("sat.hello.k1").is_none());
        assert!(parse("sat.hello.k1.").is_none());
    }

    #[tokio::test]
    async fn issue_then_authenticate() {
        let service = service();
        let issued = service.issue("hello", Some("test")).await.unwrap();
        assert!(issued.token.starts_with("sat.hello."));

        let principal = service.authenticate(&issued.token).await.unwrap();
        assert_eq!(principal.app_id, "hello");
        assert_eq!(principal.token_id, issued.token_id);
    }

    #[tokio::test]
    async fn wrong_secret_is_rejected() {
        let service = service();
        let issued = service.issue("hello", None).await.unwrap();
        let mut parts = issued.token.split('.');
        let forged = format!(
            "{}.{}.{}.{}",
            parts.next().unwrap(),
            parts.next().unwrap(),
            parts.next().unwrap(),
            "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
        );
        assert!(service.authenticate(&forged).await.is_none());
    }

    #[tokio::test]
    async fn revoked_token_is_rejected() {
        let service = service();
        let issued = service.issue("hello", None).await.unwrap();
        assert!(service.revoke("hello", &issued.token_id).await.unwrap());
        assert!(service.authenticate(&issued.token).await.is_none());
    }

    #[tokio::test]
    async fn other_app_token_is_rejected() {
        let service = service();
        let issued = service.issue("hello", None).await.unwrap();
        // 把 app 段换成别的应用：查不到该 (app, token_id)。
        let forged = issued.token.replacen("sat.hello.", "sat.other.", 1);
        assert!(service.authenticate(&forged).await.is_none());
    }

    #[tokio::test]
    async fn issue_rejects_dotted_app_id() {
        let service = service();
        assert!(service.issue("a.b", None).await.is_err());
        assert!(service.issue("  ", None).await.is_err());
    }

    #[tokio::test]
    async fn list_returns_rows_without_plaintext() {
        let service = service();
        service.issue("hello", Some("first")).await.unwrap();
        let rows = service.list("hello").await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].label.as_deref(), Some("first"));
        assert_eq!(rows[0].status, TokenStatus::Active);
        assert_eq!(rows[0].digest.len(), 64);
    }
}
