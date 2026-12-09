//! SAML 端到端：**IdP 侧用同一个库签发带签名的断言**，验证平台的 SP 侧
//! 真的能验签、校验 InResponseTo、取出 NameID。
//!
//! 这等价于「起一个 mock IdP」：证书与私钥是仓库内的测试 fixture（自签，仅测试用）。
//! 覆盖的链路与线上一致 —— `saml::start` → IdP `respond_sso` → `saml::finish`。

use std::time::SystemTime;

use platform_iam::sso::saml::{self, SamlSettings};
use saml_rs::{
    AcsEndpoint, AuthnRequest, BrowserInput, CertificatePem, Credentials, EntityId, IdpConfig,
    IdpValidationPolicy, MetadataTrustPolicy, NameId, PrivateKeyPem, ReplayPolicy, RespondSso,
    Saml, SamlValidationContext, SpConfig, SpDescriptor, SsoEndpoint, StartSso, Subject,
};

const IDP_KEY: &str = include_str!("fixtures/saml/idp-key.pem");
const IDP_CERT: &str = include_str!("fixtures/saml/idp-cert.pem");

const SP_ENTITY_ID: &str = "https://sp.test/metadata";
const SP_ACS: &str = "https://sp.test/api/iam/sso/saml/acs";
const IDP_ENTITY_ID: &str = "https://idp.test/metadata";

fn validation() -> SamlValidationContext<'static> {
    SamlValidationContext::new(
        SystemTime::now(),
        ReplayPolicy::DisabledForCompatibility,
    )
}

#[test]
fn sp_sign_in_end_to_end_with_a_signed_assertion() {
    // 1) 模拟 IdP：用测试证书签发断言。
    let idp = Saml::idp(
        IdpConfig::builder(EntityId::try_new(IDP_ENTITY_ID).expect("entity id"))
            .sso_endpoint(SsoEndpoint::redirect("https://idp.test/sso").expect("sso endpoint"))
            .credentials(Credentials {
                signing_key: Some(PrivateKeyPem::new(IDP_KEY)),
                signing_certificate: Some(CertificatePem::new(IDP_CERT)),
                ..Credentials::default()
            })
            .validation(IdpValidationPolicy::recommended())
            .build()
            .expect("idp config"),
    )
    .expect("idp");

    // 2) 平台 SP 的设置：metadata 直接用 IdP 生成的（含证书），与线上同一路径。
    let settings = SamlSettings {
        metadata_xml: idp.metadata_xml().to_string(),
        sp_entity_id: SP_ENTITY_ID.to_string(),
        acs_url: SP_ACS.to_string(),
    };

    // 3) SP 发起：生成 AuthnRequest（redirect binding）。
    let started = saml::start(&settings).expect("start");
    assert!(started.redirect_url.contains("SAMLRequest="));
    let query = started
        .redirect_url
        .split_once('?')
        .map(|(_, query)| query.to_string())
        .expect("redirect url 必须带 query");

    // 4) IdP 侧：解析 AuthnRequest，签发带签名断言的 Response。
    let sp_peer = Saml::sp(
        SpConfig::builder(EntityId::try_new(SP_ENTITY_ID).expect("sp entity id"))
            .acs_endpoint(AcsEndpoint::post(SP_ACS).expect("acs"))
            .build()
            .expect("sp config"),
    )
    .expect("sp");
    let sp_descriptor = SpDescriptor::from_metadata_xml_for(
        EntityId::try_new(SP_ENTITY_ID).expect("sp entity id"),
        sp_peer.metadata_xml(),
        MetadataTrustPolicy::UnsignedForCompatibility,
    )
    .expect("sp descriptor");

    let request = idp
        .receive_sso(
            &sp_descriptor,
            BrowserInput::<AuthnRequest>::redirect(query),
            validation(),
        )
        .expect("idp 应能解析 AuthnRequest");
    let response = idp
        .respond_sso(
            &sp_descriptor,
            &request,
            Subject::new(NameId::new("alice@example.com", None), Vec::new()),
            RespondSso::post(),
        )
        .expect("idp 应能签发 Response");
    let form: Vec<(String, String)> = response
        .post_form()
        .expect("POST form")
        .fields()
        .iter()
        .map(|field| (field.name().to_string(), field.value().to_string()))
        .collect();

    // 5) SP 校验：验签 + InResponseTo + 取 NameID。
    let identity = saml::finish(
        &settings,
        &started.request_id,
        &started.peer_entity_id,
        form,
    )
    .expect("平台必须能验签并通过 ACS");
    assert_eq!(identity.subject, "alice@example.com");
    assert_eq!(identity.email.as_deref(), Some("alice@example.com"));
}

#[test]
fn a_tampered_assertion_is_rejected() {
    let idp = Saml::idp(
        IdpConfig::builder(EntityId::try_new(IDP_ENTITY_ID).expect("entity id"))
            .sso_endpoint(SsoEndpoint::redirect("https://idp.test/sso").expect("sso endpoint"))
            .credentials(Credentials {
                signing_key: Some(PrivateKeyPem::new(IDP_KEY)),
                signing_certificate: Some(CertificatePem::new(IDP_CERT)),
                ..Credentials::default()
            })
            .validation(IdpValidationPolicy::recommended())
            .build()
            .expect("idp config"),
    )
    .expect("idp");
    let settings = SamlSettings {
        metadata_xml: idp.metadata_xml().to_string(),
        sp_entity_id: SP_ENTITY_ID.to_string(),
        acs_url: SP_ACS.to_string(),
    };
    let started = saml::start(&settings).expect("start");

    // 自己拼一个**未签名**的 Response：必须被拒绝（签名缺失）。
    let unsigned = format!(
        "<samlp:Response xmlns:samlp=\"urn:oasis:names:tc:SAML:2.0:protocol\" \
         InResponseTo=\"{}\"><saml:Assertion xmlns:saml=\"urn:oasis:names:tc:SAML:2.0:assertion\" \
         ID=\"a1\"><saml:Subject><saml:NameID>x@example.com</saml:NameID></saml:Subject>\
         </saml:Assertion></samlp:Response>",
        started.request_id
    );
    use base64::Engine;
    let encoded = base64::engine::general_purpose::STANDARD.encode(unsigned);
    let result = saml::finish(
        &settings,
        &started.request_id,
        &started.peer_entity_id,
        vec![("SAMLResponse".to_string(), encoded)],
    );
    assert!(result.is_err(), "未签名的断言不能被接受");
}

// 让 clippy 不把 `Standalone` 之类的未用导入提出来（本文件只用上面这些类型）。
#[allow(unused_imports)]
use saml_rs::SsoResponse as _SsoResponse;

/// 签名后的断言被**篡改内容**（改 NameID）必须验签失败。
///
/// 这是 XSW（XML Signature Wrapping）一类攻击的最小回归：攻击者拿一份合法
/// 签名，把断言内容换掉，希望验签仍然通过。
#[test]
fn a_modified_signed_assertion_is_rejected() {
    use base64::Engine;

    let idp = Saml::idp(
        IdpConfig::builder(EntityId::try_new(IDP_ENTITY_ID).expect("entity id"))
            .sso_endpoint(SsoEndpoint::redirect("https://idp.test/sso").expect("sso endpoint"))
            .credentials(Credentials {
                signing_key: Some(PrivateKeyPem::new(IDP_KEY)),
                signing_certificate: Some(CertificatePem::new(IDP_CERT)),
                ..Credentials::default()
            })
            .validation(IdpValidationPolicy::recommended())
            .build()
            .expect("idp config"),
    )
    .expect("idp");
    let settings = SamlSettings {
        metadata_xml: idp.metadata_xml().to_string(),
        sp_entity_id: SP_ENTITY_ID.to_string(),
        acs_url: SP_ACS.to_string(),
    };
    let started = saml::start(&settings).expect("start");
    let query = started
        .redirect_url
        .split_once('?')
        .map(|(_, query)| query.to_string())
        .expect("query");

    let sp_peer = Saml::sp(
        SpConfig::builder(EntityId::try_new(SP_ENTITY_ID).expect("sp entity id"))
            .acs_endpoint(AcsEndpoint::post(SP_ACS).expect("acs"))
            .build()
            .expect("sp config"),
    )
    .expect("sp");
    let sp_descriptor = SpDescriptor::from_metadata_xml_for(
        EntityId::try_new(SP_ENTITY_ID).expect("sp entity id"),
        sp_peer.metadata_xml(),
        MetadataTrustPolicy::UnsignedForCompatibility,
    )
    .expect("sp descriptor");
    let request = idp
        .receive_sso(
            &sp_descriptor,
            BrowserInput::<AuthnRequest>::redirect(query),
            validation(),
        )
        .expect("receive");
    let response = idp
        .respond_sso(
            &sp_descriptor,
            &request,
            Subject::new(NameId::new("alice@example.com", None), Vec::new()),
            RespondSso::post(),
        )
        .expect("respond");
    let mut form: Vec<(String, String)> = response
        .post_form()
        .expect("form")
        .fields()
        .iter()
        .map(|field| (field.name().to_string(), field.value().to_string()))
        .collect();

    // 篡改：解 base64 → 把 NameID 换成攻击者 → 重新编码（签名不再匹配）。
    let encoded = form
        .iter()
        .find(|(name, _)| name == "SAMLResponse")
        .map(|(_, value)| value.clone())
        .expect("SAMLResponse");
    let xml = String::from_utf8(
        base64::engine::general_purpose::STANDARD
            .decode(&encoded)
            .expect("base64"),
    )
    .expect("utf8");
    let tampered = xml.replace("alice@example.com", "attacker@example.com");
    assert_ne!(tampered, xml, "测试本身要真的改到内容");
    let reencoded = base64::engine::general_purpose::STANDARD.encode(tampered);
    for field in &mut form {
        if field.0 == "SAMLResponse" {
            field.1 = reencoded.clone();
        }
    }

    let result = saml::finish(
        &settings,
        &started.request_id,
        &started.peer_entity_id,
        form,
    );
    assert!(result.is_err(), "被篡改的断言必须验签失败");
}
