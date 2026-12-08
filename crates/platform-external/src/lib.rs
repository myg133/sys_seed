//! 外部模块接入契约（`external-module-integration v1`）的解析与校验。
//!
//! 本 crate 只做**纯逻辑**：不发起 HTTP、不访问数据库、不渲染前端。
//! 契约正文见 `BA/contracts/external-module-integration/v1.md`：
//!
//! | 契约段 | 本 crate 的落点 |
//! |---|---|
//! | §3 能力矩阵与声明 | [`Capability`] / [`ExternalManifest::capabilities`] |
//! | §9 配置契约与托管 | [`ConfigDescriptor`] / [`ConfigOption`] / [`merge_layers`] |
//! | §13 管理面描述契约 | [`AdminSpec`] / [`AdminPage`] / [`AdminSection`] |
//! | §17 网络前提与拓扑 | [`RuntimeSpec`] / [`RuntimeRoute`] / [`Reachability`] |
//!
//! # 为什么不复用 `platform_core::extension::manifest::Manifest`
//!
//! core 的 manifest 带 `deny_unknown_fields`，且 `ConfigSpec` 只有
//! `type` / `default` / `scope` / `label` / `format` 五个字段 —— 外部模块契约的
//! `scopes` / `userEditable` / `labelKey` / `options` / `group` / `order` /
//! `advanced` / `schema` 都会被判为未知字段。两套契约的演进节奏也不同，
//! 因此本 crate 自己定义反序列化结构，**不修改** core。
//!
//! # 与契约的容错取向
//!
//! - 顶层 manifest 不使用 `deny_unknown_fields`：外部模块可能先于平台升级，
//!   未知字段应被忽略而不是解析失败（§3.2「未知能力忽略并告警」同理）。
//! - 未知能力 / 未知配置类型会在 [`ExternalManifest::validate`] 里以
//!   [`Severity::Warning`] 报出，而不是解析失败。
//! - 结构性错误（能力缺依赖、组件不在白名单、profile 引用不可见字段等）
//!   以 [`Severity::Error`] 报出，调用方据此 fail-fast（§13.6）。

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod app_config;
pub mod app_token;
pub mod app_token_store;
pub mod audit_bridge;
pub mod audit_ingest;
pub mod capability;
pub mod config;
pub mod events;
pub mod external_permissions;
pub mod gateway;
mod hash;
pub mod manifest;
pub mod manifest_registry;
mod manifest_store;
pub mod app_config_store;
pub mod event_outbox;
pub mod pg_store;
pub mod service_limit;
pub mod signing;

pub use app_config::{
    AppConfigError, AppConfigService, ConfigChange, ConfigTarget, DEFAULT_TTL, EffectiveConfig,
    EffectiveItem, SourceLayer,
};
pub use app_token::{
    AppPrincipal, AppTokenService, IssuedToken, TOKEN_PREFIX, TokenParts, TokenRow, TokenStatus,
    TokenStore,
};
pub use app_token_store::PgAppTokenStore;
pub use audit_bridge::{record_all, to_core_event};
pub use audit_ingest::{
    Actor, AuditEvent, AuditIngestService, DEFAULT_SEEN_CAPACITY, IngestError, IngestResult,
    MAX_BATCH, MAX_CHANGED_KEYS, RejectedEvent, Resource,
};
pub use service_limit::{ServiceRateLimiter, operation_of};
#[cfg(feature = "http")]
pub mod audit_http;
#[cfg(feature = "http")]
pub mod events_http;
#[cfg(feature = "http")]
pub mod http;
#[cfg(feature = "http")]
pub mod manifest_http;
#[cfg(feature = "http")]
pub mod rbac_http;
#[cfg(feature = "http")]
pub mod token_http;

pub use capability::{Capability, UnknownCapability};
pub use config::{
    ConfigDescriptor, ConfigOption, ConfigScope, ConfigType, UnknownConfigScope, UnknownConfigType,
    merge_layers,
};
pub use events::{DEFAULT_EVENT_CAPACITY, EventBus, EventType, ModuleEvent};
pub use external_permissions::{PermissionRegistrar, app_config_permissions};
pub use gateway::{Caller, GatewayError, GatewayPolicy, RouteRule, signed_headers};
pub use hash::{canonical_json, manifest_hash};
pub use manifest::{
    ADMIN_COMPONENTS, ADMIN_FIELD_TYPES, AdminPage, AdminSection, AdminSpec, BusinessPath,
    ErrorCodeSpec, EventDelivery, ExternalManifest, Issue, MAX_ADMIN_PAGES, MAX_MANIFEST_BYTES,
    ManifestError, MenuSpec, PermissionSpec, PermissionType, Placement, Reachability, RuntimeRoute,
    RuntimeSpec, Severity, TenantScopedSpec,
};
pub use manifest_registry::{
    ManifestAction, ManifestBundle, ManifestChange, ManifestRegistry, ManifestStatus,
    ManifestVersion, RegistryError,
};
pub use manifest_store::{ManifestRow, PgManifestStore};
pub use pg_store::{PgAppConfigStore, PgStoreError};
pub use app_config_store::{
    AppConfigStoreError, ConfigHistoryRow, HistoryWrite, PgExternalConfigStore, StoredConfigRow,
};
pub use event_outbox::{PgEventOutbox, PendingEvent, EVENT_OUTBOX_TABLE};
pub use signing::{MAX_CLOCK_SKEW, NONCE_WINDOW, SignContext, SignError, SignedContext, Signer};
