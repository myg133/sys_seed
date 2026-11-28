//! 平台 → 模块的签名上下文（契约 §4）。
//!
//! 签名串：
//!
//! ```text
//! BASE-CONTEXT-V1
//! <METHOD>
//! <path?query>
//! <tenant>
//! <user>
//! <trace>
//! <scope>
//! <permission>
//! <contract>
//! <timestamp>
//! <nonce>
//! <sha256(body) hex>
//! ```
//!
//! 校验：HMAC-SHA256、时间偏移 ±300s、nonce 10 分钟内不重复、未知 `kid` 拒绝。
//!
//! 本模块只做纯逻辑；HTTP 头解析与中间件由装配层负责。

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

type HmacSha256 = Hmac<Sha256>;

/// 允许的时钟偏移。
pub const MAX_CLOCK_SKEW: Duration = Duration::from_secs(300);
/// nonce 保留窗口。
pub const NONCE_WINDOW: Duration = Duration::from_secs(600);

/// 签名上下文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignContext {
    /// 租户。
    pub tenant: String,
    /// 用户。
    pub user: String,
    /// 链路。
    pub trace: String,
    /// 数据范围。
    pub scope: String,
    /// 本次命中的权限点。
    pub permission: String,
    /// 契约版本。
    pub contract: String,
}

/// 一次签名的结果（可直接落 HTTP 头）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedContext {
    /// 上下文。
    pub context: SignContext,
    /// Unix 秒。
    pub timestamp: i64,
    /// 随机串。
    pub nonce: String,
    /// 密钥标识。
    pub key_id: String,
    /// `v1=<hex>`。
    pub signature: String,
}

/// 签名错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignError {
    /// 稳定错误码。
    pub code: &'static str,
    /// 英文说明。
    pub message: String,
}

impl fmt::Display for SignError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for SignError {}

const CODE_KEY: &str = "SIGNING_KEY_UNKNOWN";
const CODE_SIGNATURE: &str = "SIGNATURE_INVALID";
const CODE_TIMESTAMP: &str = "SIGNATURE_TIMESTAMP_INVALID";
const CODE_NONCE: &str = "SIGNATURE_NONCE_REPLAYED";
const CODE_CONTEXT: &str = "SIGNATURE_CONTEXT_INVALID";

/// 签名器 / 验签器。
pub struct Signer {
    keys: Vec<(String, Vec<u8>)>,
    active_key: String,
    nonces: Mutex<HashMap<String, Instant>>,
}

impl Signer {
    /// 用一组 `(kid, secret)` 与当前 `kid` 构造。
    pub fn new(keys: Vec<(String, Vec<u8>)>, active_key: impl Into<String>) -> Self {
        Self {
            keys,
            active_key: active_key.into(),
            nonces: Mutex::new(HashMap::new()),
        }
    }

    /// 单密钥便捷构造。
    pub fn single(kid: impl Into<String>, secret: impl Into<Vec<u8>>) -> Self {
        let kid = kid.into();
        Self::new(vec![(kid.clone(), secret.into())], kid)
    }

    /// 当前时间（Unix 秒）。
    pub fn now_secs() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }

    /// 签发上下文。
    pub fn sign(
        &self,
        method: &str,
        path: &str,
        context: &SignContext,
        body: &[u8],
    ) -> Result<SignedContext, SignError> {
        let timestamp = Self::now_secs();
        let nonce = generate_nonce();
        let key_id = self.active_key.clone();
        let signature = self.compute(method, path, context, timestamp, &nonce, body, &key_id)?;
        Ok(SignedContext {
            context: context.clone(),
            timestamp,
            nonce,
            key_id,
            signature,
        })
    }

    /// 验签（使用系统时间）。
    pub fn verify(
        &self,
        method: &str,
        path: &str,
        signed: &SignedContext,
        body: &[u8],
    ) -> Result<(), SignError> {
        self.verify_at(method, path, signed, body, Self::now_secs())
    }

    /// 指定当前时间验签（测试用）。
    pub fn verify_at(
        &self,
        method: &str,
        path: &str,
        signed: &SignedContext,
        body: &[u8],
        now: i64,
    ) -> Result<(), SignError> {
        if signed.context.tenant.trim().is_empty() || signed.context.user.trim().is_empty() {
            return Err(err(CODE_CONTEXT, "tenant and user are required"));
        }
        let skew = (now - signed.timestamp).unsigned_abs();
        if skew > MAX_CLOCK_SKEW.as_secs() {
            return Err(err(CODE_TIMESTAMP, "timestamp outside ±300s"));
        }

        let secret = self
            .keys
            .iter()
            .find(|(kid, _)| kid == &signed.key_id)
            .map(|(_, secret)| secret)
            .ok_or_else(|| err(CODE_KEY, format!("unknown kid {}", signed.key_id)))?;

        let expected = self.compute_with(
            secret,
            method,
            path,
            &signed.context,
            signed.timestamp,
            &signed.nonce,
            body,
        );
        let expected_hex = expected.trim_start_matches("v1=");
        let actual_hex = signed.signature.trim_start_matches("v1=");
        if !constant_time_eq(expected_hex.as_bytes(), actual_hex.as_bytes()) {
            return Err(err(CODE_SIGNATURE, "signature mismatch"));
        }

        self.remember_nonce(&signed.nonce)
    }

    #[allow(clippy::too_many_arguments)]
    fn compute(
        &self,
        method: &str,
        path: &str,
        context: &SignContext,
        timestamp: i64,
        nonce: &str,
        body: &[u8],
        key_id: &str,
    ) -> Result<String, SignError> {
        let secret = self
            .keys
            .iter()
            .find(|(kid, _)| kid == key_id)
            .map(|(_, secret)| secret)
            .ok_or_else(|| err(CODE_KEY, format!("unknown kid {key_id}")))?;
        Ok(self.compute_with(secret, method, path, context, timestamp, nonce, body))
    }

    #[allow(clippy::too_many_arguments)]
    fn compute_with(
        &self,
        secret: &[u8],
        method: &str,
        path: &str,
        context: &SignContext,
        timestamp: i64,
        nonce: &str,
        body: &[u8],
    ) -> String {
        let body_hash = hex(&Sha256::digest(body));
        let canonical = format!(
            "BASE-CONTEXT-V1\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
            method.to_ascii_uppercase(),
            path,
            context.tenant,
            context.user,
            context.trace,
            context.scope,
            context.permission,
            context.contract,
            timestamp,
            nonce,
            body_hash
        );
        let mut mac = HmacSha256::new_from_slice(secret).expect("HMAC accepts keys of any length");
        mac.update(canonical.as_bytes());
        format!("v1={}", hex(&mac.finalize().into_bytes()))
    }

    fn remember_nonce(&self, nonce: &str) -> Result<(), SignError> {
        let mut nonces = self.nonces.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        nonces.retain(|_, at| now.duration_since(*at) < NONCE_WINDOW);
        if nonces.contains_key(nonce) {
            return Err(err(CODE_NONCE, "nonce already used"));
        }
        nonces.insert(nonce.to_string(), now);
        Ok(())
    }
}

fn err(code: &'static str, message: impl Into<String>) -> SignError {
    SignError {
        code,
        message: message.into(),
    }
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

fn generate_nonce() -> String {
    // 不引入 rand：用时间 + 计数器拼一个 128 位标识的十六进制串。
    // 接入方只要求「10 分钟内不重复」，不要求密码学随机。
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nano = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{nano:016x}{seq:016x}")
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

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> SignContext {
        SignContext {
            tenant: "t1".into(),
            user: "u1".into(),
            trace: "tr1".into(),
            scope: "SELF".into(),
            permission: "demo:config:read".into(),
            contract: "1.0".into(),
        }
    }

    fn signer() -> Signer {
        Signer::single("k1", b"secret".to_vec())
    }

    #[test]
    fn sign_and_verify() {
        let signer = signer();
        let signed = signer.sign("GET", "/api/demo", &context(), b"{}").unwrap();
        signer.verify("GET", "/api/demo", &signed, b"{}").unwrap();
    }

    #[test]
    fn tampered_body_fails() {
        let signer = signer();
        let signed = signer.sign("GET", "/api/demo", &context(), b"{}").unwrap();
        let err = signer
            .verify("GET", "/api/demo", &signed, b"{\"x\":1}")
            .unwrap_err();
        assert_eq!(err.code, CODE_SIGNATURE);
    }

    #[test]
    fn tampered_path_fails() {
        let signer = signer();
        let signed = signer.sign("GET", "/api/demo", &context(), b"").unwrap();
        let err = signer
            .verify("GET", "/api/other", &signed, b"")
            .unwrap_err();
        assert_eq!(err.code, CODE_SIGNATURE);
    }

    #[test]
    fn old_timestamp_fails() {
        let signer = signer();
        let signed = signer.sign("GET", "/api/demo", &context(), b"").unwrap();
        let err = signer
            .verify_at("GET", "/api/demo", &signed, b"", signed.timestamp + 301)
            .unwrap_err();
        assert_eq!(err.code, CODE_TIMESTAMP);
    }

    #[test]
    fn replay_fails() {
        let signer = signer();
        let signed = signer.sign("GET", "/api/demo", &context(), b"").unwrap();
        signer.verify("GET", "/api/demo", &signed, b"").unwrap();
        let err = signer.verify("GET", "/api/demo", &signed, b"").unwrap_err();
        assert_eq!(err.code, CODE_NONCE);
    }

    #[test]
    fn unknown_key_fails() {
        let signer = signer();
        let mut signed = signer.sign("GET", "/api/demo", &context(), b"").unwrap();
        signed.key_id = "k2".into();
        let err = signer.verify("GET", "/api/demo", &signed, b"").unwrap_err();
        assert_eq!(err.code, CODE_KEY);
    }

    #[test]
    fn rotation_accepts_old_and_new() {
        let signer = Signer::new(
            vec![
                ("k2".to_string(), b"new".to_vec()),
                ("k1".to_string(), b"old".to_vec()),
            ],
            "k2",
        );
        let old = Signer::single("k1", b"old".to_vec());
        let signed = old.sign("GET", "/api/demo", &context(), b"").unwrap();
        signer.verify("GET", "/api/demo", &signed, b"").unwrap();
    }
}
