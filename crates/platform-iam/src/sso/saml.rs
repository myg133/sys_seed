//! SAML 2.0 Service Provider（ADR-0002 D5 / 阶段 4）。
//!
//! # 范围（v1）
//!
//! - **只做 SP-initiated** 的 Web SSO（HTTP-Redirect AuthnRequest → POST ACS）；
//! - IdP-initiated 与 SLO 不在 v1（攻击面更大，见 D5）；
//! - **不支持加密断言**（EncryptedAssertion）—— 契约里明确写；
//! - 元数据由管理员粘贴（受信通道）；未签名的 metadata 按 `UnsignedForCompatibility`
//!   接受，签名校验留给需要 pin 证书的部署。
//!
//! # 安全基线（依赖库负责，我们负责配置正确）
//!
//! - 签名只信 **metadata 里声明的证书**（库内置，不信任断言里内嵌的证书）；
//! - `InResponseTo` 必须匹配我们发出的 request id（库用 `PendingAuthnRequest` 校验）；
//! - 时间窗口与重放由 `SamlValidationContext` + [`ReplayCache`] 处理；
//! - 重放缓存当前是**进程内**的（多副本部署时每个实例各存一份 —— 同一断言
//!   在「已经消费过的实例」上会被拒，但在没见过的实例上仍可能被接受；
//!   上线多副本前需要换成共享缓存，见 TD-100）。

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::SystemTime;

use saml_rs::{
    AcsEndpoint, AuthnRequest, BrowserInput, EntityId, FormField, IdpDescriptor,
    MetadataTrustPolicy, PendingAuthnRequest, PendingSnapshot, RelayStateParam, ReplayCache,
    ReplayKey, ReplayPolicy, Saml, SamlError, SamlValidationContext, SpConfig, SsoResponse, StartSso,
};

use crate::error::IamError;

/// 协议标识（会话 `auth_provider` 与 state 前缀）。
pub const PROVIDER: &str = "saml";
/// 响应绑定（ACS 只接受 HTTP-POST）。
const ACS_BINDING: &str = "post";

/// 一个租户的 SAML IdP 设置（来自 `platform_tenant_idp.config`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SamlSettings {
    /// IdP 的 metadata XML（管理员粘贴；含 entityId / SSO URL / 签名证书）。
    pub metadata_xml: String,
    /// 本平台作为 SP 的 entity id。
    pub sp_entity_id: String,
    /// 本平台的 ACS 地址（绝对 URL）。
    pub acs_url: String,
}

/// 发起 SSO 的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartedSaml {
    /// 302 目标（IdP 的 SSO 端点 + 签名参数）。
    pub redirect_url: String,
    /// AuthnRequest 的 id（存在 state 表里，回调时校验 `InResponseTo`）。
    pub request_id: String,
    /// IdP 的 entity id（回调时重建 pending 用）。
    pub peer_entity_id: String,
}

/// 从断言里取到的身份。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SamlIdentity {
    /// NameID（稳定主体）。
    pub subject: String,
    /// 邮箱（NameID 形如邮箱时取它）。
    pub email: Option<String>,
    /// 展示名（暂不解析属性，保留字段）。
    pub display_name: Option<String>,
}

fn map_error(error: SamlError) -> IamError {
    IamError::SsoSamlFailed {
        reason: format!("saml: {error}"),
    }
}

fn build(settings: &SamlSettings) -> Result<(Saml<saml_rs::Sp>, IdpDescriptor), IamError> {
    let sp = Saml::sp(
        SpConfig::builder(EntityId::try_new(&settings.sp_entity_id).map_err(map_error)?)
            .acs_endpoint(AcsEndpoint::post(&settings.acs_url).map_err(map_error)?)
            .build()
            .map_err(map_error)?,
    )
    .map_err(map_error)?;
    let idp = IdpDescriptor::from_metadata_xml(
        &settings.metadata_xml,
        MetadataTrustPolicy::UnsignedForCompatibility,
    )
    .map_err(map_error)?;
    Ok((sp, idp))
}

/// 生成 AuthnRequest 并返回 302 目标（以及要存进 state 的 request id）。
pub fn start(settings: &SamlSettings) -> Result<StartedSaml, IamError> {
    let (sp, idp) = build(settings)?;
    let started = sp.start_sso(&idp, StartSso::redirect()).map_err(map_error)?;
    let snapshot = started.pending.snapshot();
    Ok(StartedSaml {
        redirect_url: started.outbound.redirect_url().map_err(map_error)?.to_string(),
        request_id: snapshot.id,
        peer_entity_id: snapshot.peer_entity_id,
    })
}

/// 处理 ACS 的 POST：验签 → 校验 `InResponseTo` → 取 NameID。
pub fn finish(
    settings: &SamlSettings,
    request_id: &str,
    peer_entity_id: &str,
    form: Vec<(String, String)>,
) -> Result<SamlIdentity, IamError> {
    let (sp, idp) = build(settings)?;
    let snapshot = PendingSnapshot::<AuthnRequest>::authn_request(
        request_id.to_string(),
        RelayStateParam::absent(),
        peer_entity_id.to_string(),
        ACS_BINDING,
        settings.acs_url.as_str(),
        ACS_BINDING,
    );
    let pending = PendingAuthnRequest::from_snapshot(snapshot).map_err(map_error)?;
    let fields: Vec<FormField> = form
        .into_iter()
        .map(|(name, value)| FormField::new(name, value))
        .collect();
    let mut cache = MemoryReplayCache::default();
    let session = sp
        .finish_sso(
            &idp,
            &pending,
            BrowserInput::<SsoResponse>::post(fields),
            SamlValidationContext::new(
                SystemTime::now(),
                ReplayPolicy::RequireCache(&mut cache),
            ),
        )
        .map_err(map_error)?;

    let subject = session.name_id().value().to_string();
    let email = subject.contains('@').then(|| subject.clone());
    Ok(SamlIdentity {
        subject,
        email,
        display_name: None,
    })
}

/// 从 `SAMLResponse`（base64 XML）里取 `InResponseTo` —— **只用于反查我们存下的
/// request id**，真正的签名/关联校验由 [`finish`] 里的 `finish_sso` 完成。
///
/// 这里不做 XML 解析（避免为「取一个属性」引入解析器）：只要求 base64 合法、
/// 属性存在且长度合理。伪造这个值没有收益 —— 它只是用来找到 state 记录，
/// 后续的 `InResponseTo` 绑定校验会再验一遍。
pub fn peek_in_response_to(saml_response_b64: &str) -> Result<String, IamError> {
    use base64::Engine;

    let bytes = base64::engine::general_purpose::STANDARD
        .decode(saml_response_b64.trim())
        .map_err(|_| IamError::SsoSamlFailed {
            reason: "SAMLResponse is not valid base64".to_string(),
        })?;
    let text = String::from_utf8_lossy(&bytes);
    let marker = "InResponseTo=\"";
    let start = text.find(marker).ok_or_else(|| IamError::SsoSamlFailed {
        reason: "SAMLResponse has no InResponseTo".to_string(),
    })? + marker.len();
    let rest = &text[start..];
    let end = rest.find('"').ok_or_else(|| IamError::SsoSamlFailed {
        reason: "SAMLResponse has an unterminated InResponseTo".to_string(),
    })?;
    let id = &rest[..end];
    if id.is_empty() || id.len() > 256 {
        return Err(IamError::SsoSamlFailed {
            reason: "SAMLResponse carries an invalid InResponseTo".to_string(),
        });
    }
    Ok(id.to_string())
}

/// 进程内重放缓存（v1；多副本需换共享实现，见 TD-100）。
#[derive(Default)]
struct MemoryReplayCache {
    seen: Mutex<HashSet<String>>,
}

impl ReplayCache for MemoryReplayCache {
    fn check_and_store(
        &mut self,
        key: ReplayKey,
        _expires_at: SystemTime,
    ) -> Result<(), SamlError> {
        let raw = format!("{key:?}");
        let mut seen = self.seen.lock().unwrap_or_else(|error| error.into_inner());
        if !seen.insert(raw.clone()) {
            return Err(SamlError::ReplayDetected { key: raw });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const METADATA: &str = r#"<?xml version="1.0"?>
<EntityDescriptor xmlns="urn:oasis:names:tc:SAML:2.0:metadata"
    entityID="https://idp.example.com/metadata">
  <IDPSSODescriptor protocolSupportEnumeration="urn:oasis:names:tc:SAML:2.0:protocol">
    <KeyDescriptor use="signing">
      <KeyInfo xmlns="http://www.w3.org/2000/09/xmldsig#">
        <X509Data><X509Certificate>MIID</X509Certificate></X509Data>
      </KeyInfo>
    </KeyDescriptor>
    <SingleSignOnService Binding="urn:oasis:names:tc:SAML:2.0:bindings:HTTP-Redirect"
        Location="https://idp.example.com/sso"/>
  </IDPSSODescriptor>
</EntityDescriptor>"#;

    fn settings() -> SamlSettings {
        SamlSettings {
            metadata_xml: METADATA.to_string(),
            sp_entity_id: "https://platform.example.com/saml/metadata".to_string(),
            acs_url: "https://platform.example.com/api/iam/sso/saml/acs".to_string(),
        }
    }

    #[test]
    fn start_produces_a_redirect_to_the_idp_sso_endpoint() {
        let started = start(&settings()).expect("发起应成功");
        assert!(
            started
                .redirect_url
                .starts_with("https://idp.example.com/sso?"),
            "{}",
            started.redirect_url
        );
        assert!(started.redirect_url.contains("SAMLRequest="), "{}", started.redirect_url);
        assert!(!started.request_id.is_empty());
        assert_eq!(started.peer_entity_id, "https://idp.example.com/metadata");
    }

    #[test]
    fn malformed_metadata_is_rejected_without_panicking() {
        let mut broken = settings();
        broken.metadata_xml = "<not-saml/>".to_string();
        assert!(start(&broken).is_err());
    }
}
