//! 底座服务二进制：`base`。
//!
//! ```text
//! base serve                 # 启动服务（默认子命令）
//! base migrate up            # 应用待执行迁移
//! base migrate down --target 0   # 回滚到指定版本
//! base migrate status        # 查看迁移状态
//! base tenant-policies       # 按 manifest 生成租户作用域表的 RLS 策略
//! ```
//!
//! 配置校验失败时**立即退出**（退出码 2），不进入监听状态。
//! 租户隔离前提不成立时（连接角色绕过 RLS）同样**立即退出**（退出码 3）。

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::ExitCode;
use std::sync::{Arc, OnceLock};

use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use clap::{Parser, Subcommand};
use platform_core::RequestContext;
use platform_core::extension::expr::CompiledCondition;
use platform_core::extension::permission::{
    DataScope, PermissionChecker, PermissionProvider, PermissionRefresher, ScopeFilter,
};
use platform_iam::config::IamConfig;
use platform_iam::http::IamState;
use platform_iam::service::IamService;
use platform_iam::store::IamStore;
use platform_schema::{SchemaRegistry, SchemaState};
use platform_server::config::{ConfigError, DeployConfig, Environment};
use platform_server::sso_source::ConfigServiceSsoSource;
use platform_server::{db, health, isolation, migrate, policies, probe, static_files};
use serde::Serialize;
use sqlx::PgPool;
use sqlx::migrate::Migrator;

/// 配置校验失败的退出码（与运行期错误区分开）。
const EXIT_CONFIG: u8 = 2;
/// 运行期失败的退出码。
const EXIT_RUNTIME: u8 = 1;
/// 租户隔离前提不成立的退出码（连接角色绕过 RLS）。
const EXIT_ISOLATION: u8 = 3;

/// CLI。
#[derive(Parser, Debug)]
#[command(
    name = "base",
    version,
    about = "底座服务：配置校验 / 健康检查 / 数据库迁移 / 前端托管"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

/// 子命令。
#[derive(Subcommand, Debug)]
enum Command {
    /// 启动服务（默认）。
    Serve,
    /// 数据库迁移（独立步骤，不在服务启动流程里）。
    Migrate {
        #[command(subcommand)]
        action: MigrateAction,
    },
    /// 探针：检查本机健康端点（镜像 HEALTHCHECK 用）。
    Healthcheck {
        /// 要检查的地址。
        #[arg(long, default_value = "http://127.0.0.1:8080/health/ready")]
        url: String,
    },
    /// 租户作用域策略：按业务模块 manifest 统一生成 / 校验 RLS 策略。
    ///
    /// 部署期用（镜像里没有 cargo，但策略必须能落地）。
    /// **必须先跑迁移再跑它** —— 策略是对已建好的表做的。
    TenantPolicies {
        /// 只校验，不改数据库；前提不成立时退出码非 0（让部署失败）。
        #[arg(long)]
        check: bool,
        /// manifest 根目录（其下是 `modules/<模块>/manifest.json`）。
        ///
        /// 缺省用 `BASE_MANIFEST_ROOT`（再缺省是当前目录）。
        #[arg(long)]
        manifest_root: Option<String>,
    },
}

/// 迁移动作。
#[derive(Subcommand, Debug)]
enum MigrateAction {
    /// 应用待执行迁移。
    Up,
    /// 回滚到目标版本（该版本及之前的迁移保留）。
    Down {
        /// 目标版本号。
        #[arg(long)]
        target: i64,
    },
    /// 查看迁移状态。
    Status,
}

/// 服务共享状态。
struct AppState {
    pool: PgPool,
    migrator: Arc<Migrator>,
    environment: Environment,
    static_root: Option<PathBuf>,
    /// 限流中间件状态（**延迟注入**：`config_service` 在 `AppState` 之后才构造）。
    ///
    /// ⚠️ 用 `OnceLock` 而不是 `Option<Arc<..>>`：
    /// 就绪探针要读它（AC-S-038），而它依赖配置服务 ——
    /// 两者构造顺序在本函数里是固定的（`AppState` 先）。
    rate_limit:
        Arc<OnceLock<Option<Arc<platform_observability::rate_limit::middleware::RateLimitState>>>>,
}

/// 统一错误响应体（RFC 9457，见 `api-conventions v1` C6）。
#[derive(Serialize)]
struct ProblemDetails {
    #[serde(rename = "type")]
    kind: String,
    title: String,
    status: u16,
    detail: String,
    instance: String,
    code: String,
    trace_id: String,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Config(err)) => {
            eprintln!("✗ 配置校验失败，进程退出（fail-fast）：");
            eprintln!("{err}");
            eprintln!(
                "提示：必填项见 deploy/RUNBOOK.md 与 .env.example；生产用 K8s Secret / compose .env 注入。"
            );
            ExitCode::from(EXIT_CONFIG)
        }
        Err(Failure::Runtime(err)) => {
            eprintln!("✗ {err}");
            ExitCode::from(EXIT_RUNTIME)
        }
        Err(Failure::Isolation(err)) => {
            eprintln!("✗ 租户隔离前提不成立，进程退出（fail-fast）：");
            eprintln!("{err}");
            ExitCode::from(EXIT_ISOLATION)
        }
    }
}

/// 失败类型。
enum Failure {
    /// 配置校验失败。
    Config(ConfigError),
    /// 运行期失败。
    Runtime(String),
    /// 租户隔离前提不成立。
    Isolation(isolation::IsolationError),
}

impl From<ConfigError> for Failure {
    fn from(err: ConfigError) -> Self {
        Self::Config(err)
    }
}

impl From<anyhow::Error> for Failure {
    fn from(err: anyhow::Error) -> Self {
        Self::Runtime(format!("{err:#}"))
    }
}

impl From<migrate::MigrationError> for Failure {
    fn from(err: migrate::MigrationError) -> Self {
        Self::Runtime(err.to_string())
    }
}

/// 按子命令分发。
async fn run(cli: Cli) -> Result<(), Failure> {
    match cli.command.unwrap_or(Command::Serve) {
        Command::Serve => serve().await,
        Command::Migrate { action } => run_migrate(action).await,
        Command::Healthcheck { url } => run_healthcheck(&url).await,
        Command::TenantPolicies {
            check,
            manifest_root,
        } => run_tenant_policies(check, manifest_root).await,
    }
}

/// 执行健康探针：状态码 200 算通过。
async fn run_healthcheck(url: &str) -> Result<(), Failure> {
    match probe::get_status(url).await {
        Ok(200) => {
            println!("✓ {url} → 200");
            Ok(())
        }
        Ok(status) => {
            println!("✗ {url} → {status}");
            Err(Failure::Runtime(format!("探针 {url} 返回 {status}")))
        }
        Err(err) => Err(Failure::Runtime(format!("探针 {url} 失败：{err}"))),
    }
}

/// 读取配置并校验；失败即 fail-fast。
fn load_config() -> Result<DeployConfig, Failure> {
    DeployConfig::from_env().map_err(Failure::from)
}

/// 日志过滤器：**复用 `platform-core` 的那一份**（`platform_core::log_filter`）。
///
/// # 为什么不再在这里定义
///
/// 曾经它是本地实现、只给 `["base", "platform_server"]` 生成 directive ——
/// 于是 `platform_config` 的 WARN 在默认部署下被**静默丢弃**
/// （REQ-010 QA 判 HIGH）。更根本的问题是：**测试够不着这个函数**，
/// 只能用自定义 `EnvFilter` 近似 → 测过的东西与线上跑的不是同一份代码 → 假绿。
///
/// 抽到 `platform-core` 之后，测试与生产调同一个函数，「测试放行但生产吞掉」结构上不可能。
/// 形态是「全局默认级别 + 噪音库降级」，**新增 crate 不需要改清单**。
/// 实现与守护测试见 `crates/platform-core/src/log.rs`。
///
/// 初始化日志（并在有 OTel provider 时挂上 span 层）。
///
/// # ⚠️ 为什么这里能挂 OTel layer 而 `platform-core` 不能（TD-074）
///
/// `platform-core` **不依赖** `opentelemetry`（否则每个 crate 都编译它，D343）。
/// 而泛型的 `Option<L>` 方案编译不过：两个分支要返回**同一类型**，
/// 但 `Layered<L, Layered<FmtLayer<W>, Registry>>` 与
/// `Layered<FmtLayer<W>, Registry>` 是不同类型。
///
/// → 在**这里**（`platform-server`，它同时依赖 core 与 observability）
/// 用**两个分支各自 `.init()`** 解决 —— `.init()` 消费 self、返回 `()`，
/// 所以两条路径不必类型相同。
///
/// # 参数
///
/// - `level`：日志级别（`RUST_LOG` 优先）
/// - `otel_provider`：`Some` → 挂 span 层（span 会被导出）；`None` → 只打日志
fn init_tracing(level: &str, otel_provider: Option<&opentelemetry_sdk::trace::SdkTracerProvider>) {
    use opentelemetry::trace::TracerProvider as _;
    use tracing_subscriber::util::SubscriberInitExt;

    // ⚠️ **过滤器 / 格式化层 / writer 的组装只有一份实现**（复核 F8 的处置）：
    // 全部来自 `platform-core::log`，测试与生产**走同一份代码**。
    //
    // 原先这里是**手工重建** `registry().with(fmt_layer).with(otel_layer).with(filter)`，
    // 而测试用的是 `build_subscriber`（fmt only）→ 两者共用的只有过滤器，
    // 不是整个 subscriber。生产路径若把 `trace_id` 字段丢了，测试发现不了。
    //
    // ⚠️ 两个分支返回**不同的具体类型**，`impl Trait` 只能对应一个
    // → 各自 `.init()`（本仓踩过「`Option<L>` 两分支返回类型不同」的坑）。
    match otel_provider {
        Some(provider) => {
            // ⚠️ 这里挂 `tracing_opentelemetry` 的 layer → `tracing` 的 span
            // 会被转成 OTel span 并批量导出（AC-S-037 步骤 1 的前提）。
            let otel_layer = tracing_opentelemetry::layer().with_tracer(provider.tracer("base"));
            platform_core::log::build_subscriber_with_layer(level, std::io::stdout, otel_layer)
                .init();
        }
        None => {
            // 未启用 OTel → 走 `build_subscriber`（与测试**同一份代码**）。
            platform_core::log::build_subscriber(level, std::io::stdout).init();
        }
    }
}

/// 加载迁移目录；目录不存在时 fail-fast（readiness 依赖它）。
async fn load_migrator(dir: &str) -> Result<Migrator, Failure> {
    Migrator::new(PathBuf::from(dir))
        .await
        .map_err(|err| Failure::Runtime(format!("加载迁移目录 `{dir}` 失败：{err}")))
}

/// 启动服务。
async fn serve() -> Result<(), Failure> {
    let config = load_config()?;

    // 🔑 REQ-019（AC-S-037）：**先**初始化 OpenTelemetry，**再**初始化日志
    // —— 日志的 subscriber 要挂 OTel 的 span 层（顺序不可换）。
    //
    // ⚠️ `guard` 必须活到进程结束 —— 提前 drop 会让批量导出器停止，
    // 最后一批 span 丢失。
    //
    // ⚠️ 失败**不影响启动**：`init_otel` 内部只 warn，返回 disabled guard。
    // 可观测性是**旁路**，不能成为启动失败的原因（D339）。
    let _otel_guard = platform_observability::otel::init_otel(
        &platform_observability::otel::OtelConfig::from_env(),
    );
    init_tracing(&config.log_level, _otel_guard.provider());

    let migrator = Arc::new(load_migrator(&config.migrations_dir).await?);
    let pool = db::pool(&config.database_url, db::DEFAULT_MAX_CONNECTIONS)
        .await
        .map_err(|err| Failure::Runtime(format!("数据库连接串非法：{err}")))?;

    // 租户隔离前提自检：连接角色**不得**绕过 RLS（超级用户 / BYPASSRLS）。
    // 命中即拒绝启动 —— 否则 RLS 在部署里等于没开（租户隔离 fail open）。
    // 见 deploy/RUNBOOK.md「应用角色与 RLS」。
    let isolation =
        isolation::verify_startup_isolation(&config.database_url, config.allow_superuser)
            .await
            .map_err(Failure::Isolation)?;
    if isolation.superuser_allowed {
        tracing::warn!(
            role = %isolation.report.role,
            "BASE_ALLOW_SUPERUSER=true：放行了绕过 RLS 的连接角色 —— 租户隔离会 fail open（仅限本地开发）"
        );
    } else {
        tracing::info!(role = %isolation.report.role, "租户隔离前提自检通过：连接角色不绕过 RLS");
    }

    // 实体元数据注册表（REQ-012）。**必须在装配业务模块之前**建成：
    //
    // 1. 它是**阶段 2**（跨文件）校验的落点 —— 字段权限点是否已登记、
    //    `reference` 指向的实体是否存在，**只有**在所有 manifest 都加载完后才能判；
    // 2. 失败 → 进程**起不来**（退出码 1），逐条点名「谁的哪个引用指向了不存在的东西」。
    //
    // 顺序放在最前：`platform-config` / `platform-rbac` 也会各自 parse 一遍 manifest，
    // 它们的外层标题是「配置键注册表」「权限点对账」—— 元数据的错不该披着那两张皮
    // （QA #30）。
    let schema_registry = load_schema_registry(&config.manifest_root)?;

    let rate_limit_slot = Arc::new(OnceLock::new());
    let state = Arc::new(AppState {
        pool,
        migrator,
        environment: config.environment,
        static_root: config.static_dir.as_ref().map(PathBuf::from),
        rate_limit: rate_limit_slot.clone(),
    });

    let mut app = Router::new()
        .route("/health/live", get(live))
        .route("/health/ready", get(ready));

    // 配置与开关（REQ-010）的认证 / 鉴权部件。默认 **fail closed**：
    // 没配 IAM 时没有可铸造的令牌、权限判定一律拒绝 —— 但 `/api/config/branding`
    // 是公开接口，仍要能渲染登录页（它不经过认证中间件）。
    let mut config_tokens: Arc<dyn platform_config::http::TokenVerifier> =
        Arc::new(RejectAllTokens);
    // 元数据接口的令牌校验：与配置接口同一个 IAM 实现（没配 IAM → 一律拒绝）。
    let mut schema_tokens: Arc<dyn platform_schema::TokenVerifier> =
        Arc::new(RejectAllSchemaTokens);
    // 业务模块路由的认证层需要 IAM（未配置 → 模块路由一律 401，fail closed）。
    let mut module_iam: Option<Arc<platform_iam::service::IamService>> = None;
    // SSO 入站（REQ-013）的配置源要用 `ConfigService` 实现 —— 而配置服务在本函数
    // 较后才构造（它依赖注册表）。所以先留一个句柄，等配置服务就绪再注入。
    let mut sso_iam: Option<Arc<platform_iam::service::IamService>> = None;
    let mut config_checker: Arc<dyn PermissionChecker> = Arc::new(DenyAllPermissions);
    let mut config_permissions: Arc<dyn PermissionRefresher> = Arc::new(DenyAllPermissions);
    // 出站 IdP（REQ-022）的装配依赖（IAM / RBAC 就绪后才拿得到）。
    //
    // ⚠️ **没有 IAM 就不装配** —— OAuth 令牌与登录令牌共用密钥集，
    //    没有 IAM 就没有可签发的密钥 → 不提供 `/api/oauth/*`。
    let mut oauth_iam: Option<(
        Arc<platform_iam::service::IamService>,
        Arc<platform_rbac::RbacChecker>,
        Arc<platform_rbac::RbacService>,
    )> = None;

    // 应用接入（REQ-016）的装配依赖（IAM / RBAC 就绪后才拿得到）。
    //
    // ⚠️ **没有 IAM 就不装配** —— 应用注册表按「登录用户」隔离，
    //    没有 IAM 就没有可验的登录会话 → 不提供 `/api/apps/*`。
    let mut app_iam: Option<(
        Arc<platform_iam::service::IamService>,
        Arc<platform_rbac::RbacChecker>,
    )> = None;

    // 外部应用内置权限点的登记器（需要 RBAC，所以跟着 IAM 一起有/没有）。
    let mut external_registrar: Option<Arc<dyn platform_external::PermissionRegistrar>> = None;
    // 外部模块用户侧路由的权限缓存刷新器（缺了 → 第一次请求必然 403）。
    let mut external_refresher: Option<
        Arc<dyn platform_core::extension::permission::PermissionRefresher>,
    > = None;

    // 审计 sink（REQ-014 D150）：**平台构造** sink → 以 `Arc<dyn AuditSink>`
    // **向下注入**各业务模块。
    //
    // ⚠️ 数据访问走 `platform-db` 的租户作用域入口（**不得**直连池）。
    let audit_db =
        platform_db::TenantDb::connect(&config.database_url, platform_db::DbOptions::default())
            .await
            .map_err(|err| Failure::Runtime(format!("数据库连接串非法：{err}")))?;
    // 🔑 各业务模块**只认 core 的 trait**（`platform-core/extension/audit.rs`）→
    // 它们**不依赖** `platform-audit` → 不成环（D150）。
    let audit_sink: Arc<dyn platform_core::extension::audit::AuditSink> =
        Arc::new(platform_audit::PgAuditSink::new(audit_db.clone()));

    // 认证与账号体系（REQ-007）：`/api/iam/*` + JWKS。
    //
    // **配了就必须配对**：环境变量里只要出现过一个 IAM 相关变量，就要求整套配置
    // 完整有效 —— 半配置上线（密钥缺失 / 是占位符）一律 fail-fast。
    // 一个都没配 → 平台**不提供**认证接口（服务照常起）。
    if IamConfig::is_configured(|key| std::env::var(key).ok()) {
        let iam_state = build_iam_state(&config).await?;
        app = app
            .nest("/api/iam", platform_iam::http::router(iam_state.clone()))
            .merge(platform_iam::http::jwks_router(iam_state.clone()))
            // SSO 入站（REQ-013）：`/api/iam/sso/*`（与 `/api/iam` 同一层 nest）。
            .nest(
                "/api/iam",
                platform_iam::http::sso_router(iam_state.clone()),
            );
        sso_iam = Some(iam_state.service.clone());

        // 🔑 审计 sink 注入 IAM（REQ-014 D150）：登录埋点靠它。
        if !iam_state.service.with_audit_sink(audit_sink.clone()) {
            tracing::warn!("审计 sink 已经注入过：保留先装好的实现");
        }

        // 角色与权限（REQ-009）：`/api/rbac/*`。
        //
        // **启动时先对账**：manifest 与库里的权限点不一致 → **进程起不来**
        // （退出码非 0，逐条列出差异）。不一致不是告警 —— 告警就是静默放行的一种。
        let rbac_state = build_rbac_state(&config, iam_state.service.clone()).await?;
        reconcile_permissions(&config, &rbac_state).await?;
        app = app.nest("/api/rbac", platform_rbac::http::router(rbac_state.clone()));
        tracing::info!("角色与权限已启用：/api/rbac/*");

        // 用户与组织架构（REQ-008）：`/api/org/*`。
        //
        // **依赖 IAM**：组织数据是租户数据，接口必须验令牌（否则改个请求头就能读别人的组织树）。
        // 所以 IAM 没配 → 不提供 /api/org/*。
        let org_state = build_org_state(
            &config,
            iam_state.service.clone(),
            audit_sink.clone(),
            rbac_state.checker.clone()
                as Arc<dyn platform_core::extension::permission::PermissionChecker>,
            rbac_state.checker.clone()
                as Arc<dyn platform_core::extension::permission::PermissionRefresher>,
        )
        .await?;
        app = app.nest("/api/org", platform_org::http::router(org_state));
        tracing::info!("用户与组织架构已启用：/api/org/*");

        // 🔑 审计 sink 注入 RBAC（REQ-014 D150）：角色 / 授权变更靠它。
        if !rbac_state.service.with_audit_sink(audit_sink.clone()) {
            tracing::warn!("审计 sink 已经注入过：保留先装好的实现");
        }

        // 出站 IdP（REQ-022）：`/api/oauth/*` + `/.well-known/oauth-authorization-server`。
        //
        // **依赖 IAM**：OAuth 令牌与登录令牌**共用同一套 ES256 密钥集**（D198）→
        // 所以 IAM 没配 → 不提供 `/api/oauth/*`（与 `/api/org/*` 同款口径）。
        //
        // ⚠️ 装配**放在这里**（IAM 分支内），但**路由挂载**要等配置服务就绪
        //    （OAuth 的运行期配置读 `platform_config`）→ 见下面 `build_oauth_state`。
        //
        // 依赖的三件套：
        //
        // | 依赖 | 实现 | 用途 |
        // |------|------|------|
        // | `IamService` | 平台既有 | 验登录令牌 + 签发 OAuth 令牌（同一套密钥） |
        // | `PermissionProvider` | `RbacService` | scope 三重交集里的「用户有效权限点」 |
        // | `PermissionChecker` | `RbacChecker` | 鉴权层判定 6 个 `oauth:*` 权限点 |
        oauth_iam = Some((
            iam_state.service.clone(),
            rbac_state.checker.clone(),
            rbac_state.service.clone(),
        ));

        // 应用接入（REQ-016）：`/api/apps/*` + 工作台 / 导航。
        //
        // 依赖的两件套：
        //
        // | 依赖 | 实现 | 用途 |
        // |------|------|------|
        // | `TokenVerifier` | `IamService` | 验登录令牌 → 租户 + 用户 |
        // | `PermissionChecker` / `PermissionRefresher` | `RbacChecker` | 判 3 个 `app:*` 权限点 + 导航过滤 |
        app_iam = Some((iam_state.service.clone(), rbac_state.checker.clone()));
        external_registrar = Some(Arc::new(RbacPermissionRegistrar::new(
            rbac_state.service.clone(),
        )));
        external_refresher = Some(rbac_state.checker.clone()
            as Arc<dyn platform_core::extension::permission::PermissionRefresher>);

        // 审计查询（REQ-014）：`/api/audit/*`。
        //
        // **依赖 IAM / RBAC**：审计记录是租户数据（要验令牌 + 判权限点）。
        // 所以 IAM 没配 → 不提供 /api/audit/*。
        let audit_state = Arc::new(platform_server::audit::AuditState {
            query: Arc::new(platform_audit::AuditQueryService::new(audit_db.clone())),
            verifier: Arc::new(platform_audit::ChainVerifier::new(audit_db.clone())),
            archive: Arc::new(platform_audit::ArchiveService::new(audit_db.clone())),
            tokens: Arc::new(platform_server::audit::IamTokenVerifier::new(
                iam_state.service.clone(),
            )),
            checker: rbac_state.checker.clone(),
            permissions: rbac_state.checker.clone(),
        });
        app = app.nest("/api/audit", platform_server::audit::router(audit_state));
        tracing::info!("审计日志已启用：/api/audit/*");

        // 权限点提供者（REQ-011）：登录响应要带上**真实**的权限点集合。
        //
        // `platform-iam` **不能**依赖 `platform-rbac`（依赖方向是 rbac → iam，
        // 反过来成环）—— 所以 IAM 只认 `platform-core` 的 `PermissionProvider` trait，
        // 由**装配层**在 RBAC 就绪之后注入。
        //
        // 注入的是 `RbacService` 本身 → 登录响应与 `GET /api/rbac/me/permissions`
        // 走**同一套**展开逻辑（两套逻辑分叉 = 前端说有、后端 403）。
        //
        // 未注入时登录**仍然成功**（`permissions` 是空数组）——
        // fail closed 的是「判定」，不是「登录」。
        let permission_provider: Arc<dyn PermissionProvider> = rbac_state.service.clone();
        if !iam_state
            .service
            .set_permission_provider(permission_provider)
        {
            tracing::warn!("权限点提供者已经注入过：保留先装好的实现");
        }

        // 配置接口的令牌校验与权限判定复用同一套 IAM / RBAC 实现：
        // 令牌主体来自 IAM，权限点判定与缓存刷新来自 `RbacChecker`
        // （同一个 `Arc` 同时实现 `PermissionChecker` 与 `PermissionRefresher`）。
        config_tokens = Arc::new(ConfigIamTokenVerifier::new(iam_state.service.clone()));
        schema_tokens = Arc::new(SchemaIamTokenVerifier::new(iam_state.service.clone()));
        module_iam = Some(iam_state.service.clone());
        config_checker = rbac_state.checker.clone();
        config_permissions = rbac_state.checker.clone();
    } else {
        tracing::warn!(
            "未检测到 IAM 环境变量（BASE_JWT_* / BASE_IAM_*）：平台不提供 /api/iam/* 与 /api/org/* 接口"
        );
    }

    // 元数据读取（REQ-012）：`/api/schema/<module>/<entity>`。
    //
    // **不新增权限点**（design §3.1）：元数据是界面的描述，不是数据；要求额外权限点
    // 会让前端「拿到元数据之前先知道该要什么权限」。无权字段在元数据里就被剔掉。
    let schema_state = Arc::new(SchemaState {
        registry: Arc::new(schema_registry),
        tokens: schema_tokens,
        checker: config_checker.clone(),
        permissions: config_permissions.clone(),
    });
    let mut app = app.nest("/api/schema", platform_schema::http::router(schema_state));
    tracing::info!("元数据读取已启用：/api/schema/<module>/<entity>");

    // 平台配置服务（REQ-010）：**先于业务模块装配**构造 ——
    // 通知服务的运行期配置源读它，而通知服务要在业务模块装配前就绪（见下）。
    let config_service = build_config_service(&config).await?;
    // 🔑 审计 sink 注入配置服务（REQ-014 D150）：配置写入靠它。
    if !config_service.with_audit_sink(audit_sink.clone()) {
        tracing::warn!("审计 sink 已经注入过：保留先装好的实现");
    }

    // 通知服务（REQ-015）：**先于业务模块装配**构造。
    //
    // # 为什么必须提前（REQ-020 D354）
    //
    // 业务模块的审批结果要**落进** `platform_notify_delivery`，而唯一写入口是
    // `NotifyService::enqueue`。业务**不得**依赖 `platform-notify`（AC-S-193）→
    // 装配层必须在挂载业务模块**之前**把这个服务交给
    // `platform_notify::db_sender::DbNotificationSender`。
    //
    // # ⚠️ 与 `/api/notify/*` **共用同一个实例**
    //
    // 两个实例会各自读一次配置（行为分叉的经典来源），且业务的落库记录必须能在
    // `GET /api/notify/deliveries` 里查到 —— 那两个实例必须看到同一份数据源，
    // 与其依赖「恰好同库」，不如就一个 `Arc`。
    //
    // # ⚠️ 未配置 IAM 时不构造（与 `/api/notify/*` 同款口径）
    //
    // 通知模板按租户隔离，没有 IAM 就没有可验的登录会话 → 此时业务模块拿不到
    // 落库适配器（审批结果**不会**写投递表），`"leave"` 臂会出声告警。
    let notify_service = match app_iam.as_ref() {
        Some(_) => Some(build_notify_service(&config, config_service.clone()).await?),
        None => None,
    };

    // 业务模块装配（REQ-012 D103）：**编译期注册**的模块由 `discover_enabled()` 决定挂哪些，
    // 路由由装配层接到 `/api/<module-id>` 下。
    //
    // ⚠️ `PlatformModule` trait **没有** router 方法（它的形状是「模块注册」，
    // 不持有数据访问层），所以这里按模块 ID 接线 —— 未接线的已启用模块会**出声**，
    // 不静默跳过（静默跳过 = 部署了却 404，最难查的一类问题）。
    let enabled_modules: Vec<&'static str> = platform_core::extension::registry::discover_enabled()
        .into_iter()
        .map(|module| module.id())
        .collect();
    for module_id in &enabled_modules {
        match *module_id {
            "sandbox" => {
                let router: Router<Arc<AppState>> =
                    sandbox::mount(&config.database_url, Path::new(&config.manifest_root))
                        .await
                        .map_err(|error| {
                            Failure::Runtime(format!("沙箱模块装配失败：{error:#}"))
                        })?;
                // 认证层由**装配层**加（模块不依赖 IAM / RBAC）：
                // 验令牌 → 建上下文 → 注入判定器，之后模块的 `require_permission` 才拿得到用户。
                let router = router.layer(axum::middleware::from_fn_with_state(
                    ModuleAuthState {
                        iam: module_iam.clone(),
                        checker: config_checker.clone(),
                        permissions: config_permissions.clone(),
                    },
                    authenticate_module,
                ));
                app = app.nest("/api/sandbox", router);
                tracing::info!("业务模块已挂载：/api/sandbox/*（sandbox）");
                if module_iam.is_none() {
                    tracing::warn!("未配置 IAM：/api/sandbox/* 的请求一律 401（fail closed）");
                }
            }
            // `leave` 是 REQ-020 的**消费方业务模块**（D348）：
            // 与 sandbox 一样是「业务模块」，区别只在它不读 manifest
            // （请假单没有字段级权限，只有 3 个路由级权限点）。
            //
            // # ⚠️ 为什么**不用** `leave::mount`
            //
            // `leave::mount` 只做「connect + router」，**不透传**两个横切口 →
            // 用它装配出来的 `/api/leave/*` **不写审计、不发通知**，
            // AC-S-189 的计数表就判不了（实测：批次 2 的装配正是这个形态）。
            //
            // → 这里拆开：`connect`（拿状态）→ 显式注入审计与通知 → `router`。
            // 两个注入口都是平台的实现，业务侧只认 trait（AC-S-188 ⑤⑥⑦⑧）。
            "leave" => {
                let mut leave_state = leave::connect(&config.database_url)
                    .await
                    .map_err(|error| Failure::Runtime(format!("请假模块装配失败：{error:#}")))?;
                // 审计：平台 sink（与 IAM / RBAC / 配置同一个实例）。
                leave_state = leave_state.with_audit(audit_sink.clone());
                // 审计补写（TD-092）：业务写入已生效、审计当次失败时入队补写。
                {
                    let audit_db = platform_db::TenantDb::connect(
                        &config.database_url,
                        platform_db::DbOptions::default(),
                    )
                    .await
                    .map_err(|error| {
                        Failure::Runtime(format!("审计补写队列装配失败：{error}"))
                    })?;
                    let outbox =
                        std::sync::Arc::new(platform_audit::outbox::PgAuditOutbox::new(audit_db));
                    leave_state = leave_state.with_audit_outbox(outbox.clone());
                    platform_server::audit_delivery::spawn(outbox, audit_sink.clone());
                }
                // 通知：落库适配器（D354）—— 内部走 `NotifyService::enqueue`，
                // 模板编码由业务模块给出（模板是租户级数据，由业务方自己种）。
                match &notify_service {
                    Some(service) => {
                        leave_state = leave_state.with_notifier(
                            platform_notify::db_sender::DbNotificationSender::new(
                                service.clone(),
                                leave::service::NOTIFICATION_TEMPLATE,
                            ),
                        );
                    }
                    None => tracing::warn!(
                        "未配置 IAM：/api/leave/* 不注入通知落库适配器\
                         （审批结果不会写 platform_notify_delivery）"
                    ),
                }
                let router: Router<Arc<AppState>> = leave::http::router(Arc::new(leave_state));
                // 认证层由装配层加（模块不依赖 IAM / RBAC），与 sandbox 同一条中间件。
                let router = router.layer(axum::middleware::from_fn_with_state(
                    ModuleAuthState {
                        iam: module_iam.clone(),
                        checker: config_checker.clone(),
                        permissions: config_permissions.clone(),
                    },
                    authenticate_module,
                ));
                app = app.nest("/api/leave", router);
                tracing::info!("业务模块已挂载：/api/leave/*（leave，已接入审计与通知）");
                if module_iam.is_none() {
                    tracing::warn!("未配置 IAM：/api/leave/* 的请求一律 401（fail closed）");
                }
            }
            // `org` 是**平台子系统**：它的路由由 `build_org_state` + `/api/org` 单独装配，
            // 不经过「业务模块装配点」。这里静默跳过是**明确列出**的，
            // 不是「反正不认识就不管」。
            "org" => {}
            other => {
                tracing::warn!(
                    module = other,
                    "模块已启用但没有 HTTP 装配点：its routes are not served on this service"
                );
            }
        }
    }

    let app = app.fallback(static_fallback).with_state(state);

    // 配置、品牌与 Feature Flag（REQ-010）：`/api/config/*` + `/api/feature-flags/*`。
    //
    // 品牌接口公开（登录页在认证前就要显示 logo）；其余接口需要令牌 + 权限点。
    //
    // ⚠️ `config_service` 已在业务模块装配**之前**构造（通知服务要用它）——
    //    这里只挂路由，不重复构造。
    let config_state = Arc::new(platform_config::http::ConfigState {
        service: config_service.clone(),
        tokens: config_tokens.clone(),
        checker: config_checker,
        permissions: config_permissions,
    });
    let app = app.merge(platform_config::http::router(config_state));
    tracing::info!("配置与品牌已启用：/api/config/*、/api/feature-flags/*");

    // 出站 IdP（REQ-022）：`/api/oauth/*` + `/.well-known/oauth-authorization-server`。
    //
    // ⚠️ **装配顺序**：OAuth 的运行期配置读 `platform_config` → 必须等配置服务就绪
    //    （上面刚建好）才能装。
    //
    // ⚠️ **IAM 没配 → 不提供 `/api/oauth/*`**（与 `/api/org/*` 同款口径）：
    //    OAuth 令牌与登录令牌**共用同一套 ES256 密钥集**（D198）→ 没有 IAM
    //    就没有可签发的密钥，也没有可验的登录会话。
    // ADR-0002 D4：注册应用时由服务端自动建 client —— 需要 oauth service 的句柄。
    let mut oauth_service: Option<Arc<platform_oauth::service::OAuthService>> = None;
    let app = if let Some((iam, checker, permissions)) = oauth_iam {
        let oauth_state = build_oauth_state(
            &config,
            iam.clone(),
            config_service.clone(),
            audit_sink.clone(),
            checker,
            permissions,
        )
        .await?;
        oauth_service = Some(oauth_state.service.clone());
        let app = app
            .nest(
                "/api/oauth",
                platform_oauth::http::router(oauth_state.clone()),
            )
            .merge(platform_oauth::http::metadata_router(oauth_state.clone()));
        tracing::info!("出站 IdP 已启用：/api/oauth/*、/.well-known/oauth-authorization-server");
        app
    } else {
        tracing::warn!("未配置 IAM：平台不提供 /api/oauth/*（OAuth 令牌与登录令牌共用密钥集）");
        app
    };

    // 应用接入与应用注册表（REQ-016）：`/api/apps/*`。
    //
    // ⚠️ **装配顺序**：应用的运行期配置读 `platform_config`（每请求读）→
    //    必须等配置服务就绪（上面刚建好）才能装。
    //
    // ⚠️ **IAM 没配 → 不提供 `/api/apps/*`**（与 `/api/oauth/*` 同款口径）：
    //    应用注册表按「登录用户 / 租户」隔离，没有 IAM 就没有可验的登录会话。
    let app = if let Some((iam, checker)) = app_iam.clone() {
        let app_state = build_app_state(
            &config,
            iam.clone(),
            config_service.clone(),
            audit_sink.clone(),
            checker,
            external_registrar.clone(),
            oauth_service.clone(),
        )
        .await?;
        // 应用级认证策略（阶段 3）：把会话的 auth_provider / idp_id / MFA 状态
        // 注入请求扩展，`platform-app` 在「打开应用」时据此判定。
        let app_router = platform_app::http::router(app_state).layer(
            axum::middleware::from_fn_with_state(
                platform_server::app_session::AppSessionState { iam: iam.clone() },
                platform_server::app_session::inject_session_auth,
            ),
        );
        let app = app.nest("/api/apps", app_router);
        tracing::info!("应用接入已启用：/api/apps/*（注册表 / 工作台 / 最近 / 导航）");
        app
    } else {
        tracing::warn!("未配置 IAM：平台不提供 /api/apps/*（应用注册表按登录用户隔离）");
        app
    };

    // 外部模块接入（`external-module-integration v1`）：用户侧 /api/config/apps/*。
    //
    // 只挂用户侧：模块侧的 manifest / 审计 / 事件端点要**服务令牌**，
    // 而签名密钥的持久化与轮换还没落地（见 platform-server/src/external.rs）。
    // 配置 descriptor 从已激活 manifest 装载；没有接入的应用 = 空描述符集，
    // 读写会因「键未声明」被拒，这是预期行为。
    let app = if let Some((iam, checker)) = app_iam.clone() {
        let verifier: Arc<dyn platform_app::tokens::TokenVerifier> =
            Arc::new(AppIamTokenVerifier::new(iam));
        let deps = platform_server::external::build_deps(
            &config.database_url,
            verifier,
            checker as Arc<dyn platform_core::extension::permission::PermissionChecker>,
            audit_sink.clone(),
            external_registrar.clone(),
            external_refresher
                .clone()
                .ok_or_else(|| Failure::Runtime("外部模块缺少权限刷新器".to_string()))?,
        )
        .await
        .map_err(Failure::Runtime)?;
        tracing::info!("外部模块配置已启用：/api/config/apps/*");
        // 多副本：配置变更的跨实例失效（TD-096）。
        platform_server::config_notify::spawn(&config.database_url, deps.config.clone());
        // 事件投递 worker（outbox 模式，P0-4d）。
        if let Some(outbox) = &deps.event_outbox {
            platform_server::event_delivery::spawn(&config.database_url, outbox.clone());
        }
        platform_server::external::mount(app, deps)
    } else {
        tracing::warn!("未配置 IAM：平台不提供 /api/config/apps/*（用户级配置按登录用户隔离）");
        app
    };

    // 通知系统（REQ-015）：`/api/notify/*`。
    //
    // ⚠️ **与 `/api/apps/*` 同款口径**：IAM 没配 → 不提供（通知模板按租户隔离，
    //    没有 IAM 就没有可验的登录会话）。
    //
    // ⚠️ **SMTP 凭据走环境变量**（D306）：没配齐 → smtp 通道注册为「未配置」
    //    （投递返回 `NOTIFY_CHANNEL_NOT_CONFIGURED`，**不是静默成功**）。
    //
    // ⚠️ 服务实例在业务模块装配**之前**就已构造（`notify_service`）——
    //    这里只把它接到 HTTP 上，**不**再建第二个实例。
    let app =
        if let (Some((iam, checker)), Some(service)) = (app_iam.clone(), notify_service.clone()) {
            let notify_state = build_notify_state(service, iam, checker);
            let app = app.nest("/api/notify", platform_notify::http::router(notify_state));
            tracing::info!("通知系统已启用：/api/notify/*（模板 / 投递记录 / 订阅偏好）");
            app
        } else {
            tracing::warn!("未配置 IAM：平台不提供 /api/notify/*（通知模板按租户隔离）");
            app
        };

    // 文件存储与导入导出（REQ-018）：`/api/storage/*`。
    //
    // ⚠️ **与 `/api/notify/*` 同款口径**：IAM 没配 → 不提供（对象按租户隔离，
    //    没有 IAM 就没有可验的登录会话）。
    //
    // ⚠️ **存储后端走环境变量**（D319）：`BASE_STORAGE_ROOT` /
    //    `BASE_STORAGE_PRESIGN_SECRET` / `BASE_STORAGE_PRESIGN_KEY_ID` 没配齐
    //    → `build_storage_state` 返回 Err，这里 warn 后**只跳过这组路由**（服务照常起）。
    let app = if let Some((iam, checker)) = app_iam.clone() {
        match build_storage_state(
            &config,
            iam,
            config_service.clone(),
            checker,
            audit_sink.clone(),
        )
        .await
        {
            Ok(storage_state) => {
                let app = app.nest(
                    "/api/storage",
                    platform_storage::http::router(storage_state),
                );
                tracing::info!(
                    "文件存储已启用：/api/storage/*（对象 / 上传会话 / 导入导出 / 预签名下载）"
                );
                app
            }
            Err(Failure::Runtime(reason)) => {
                tracing::warn!("未配置存储后端，平台不提供 /api/storage/*：{reason}");
                app
            }
            Err(_) => {
                tracing::warn!("存储系统装配失败，平台不提供 /api/storage/*");
                app
            }
        }
    } else {
        tracing::warn!("未配置 IAM：平台不提供 /api/storage/*（对象按租户隔离）");
        app
    };

    // 平台租户管理（REQ-023）：super admin（`platform-ops` 租户）建 / 停用租户。
    //
    // 鉴权由 `tenancy::router` 自己的中间件完成：令牌租户必须是 `platform-ops`
    // 且有 `platform:tenant:read|write`（内置 `platform-admin` 拥有注册表全集）。
    let app = if let Some((iam, checker)) = app_iam.clone() {
        match build_tenancy_state(&config, iam, checker).await {
            Ok(state) => {
                tracing::info!(
                    "租户管理已启用：/api/platform/tenants（仅 platform-ops 的 super admin）"
                );
                app.merge(platform_server::tenancy::router(state))
            }
            Err(Failure::Runtime(reason)) => {
                tracing::warn!("租户管理装配失败，平台不提供 /api/platform/*：{reason}");
                app
            }
            Err(_) => {
                tracing::warn!("租户管理装配失败，平台不提供 /api/platform/*");
                app
            }
        }
    } else {
        app
    };

    // 契约在线发布（fixed address，供接入方 / agent 直接访问）：
    //   GET /.well-known/external-module-contract   → index.json（版本 + 文件清单 + sha256）
    //   GET /contracts/external-module/v1/<path>    → 契约文件
    //
    // 不依赖 IAM：契约是**公开**的接入文档。
    let app = app.merge(platform_server::contracts::router(
        platform_server::contracts::ContractsState::from_env(),
    ));

    // SSO 入站（REQ-013）：把「配置源」等后设槽接到 IAM 服务上。
    //
    // 配置源用 `ConfigService::read_entries` 实现 —— 与 `GET /api/config/entries`
    // **同一套解析**（三层覆盖 + manifest 默认值），不另开读路径。
    // ⚠️ 用 `&` 而不是移动 —— 下面的限流装配还要用 `sso_iam`（TD-077）。
    if let Some(service) = sso_iam.clone() {
        let source = Arc::new(ConfigServiceSsoSource::new(config_service.clone()));
        if !service.set_sso_config_source(source) {
            tracing::warn!("SSO 配置源已经注入过：保留先装好的实现");
        }
        // 🔑 审计：把既有的 SSO 审计事件**桥接**到平台 sink（REQ-014 D150）。
        //
        // ⚠️ 桥接器**只**搬 `iam.sso.link.created`；
        //    两个**登录**事件码由 IAM 服务自己写（await 平台 sink）——
        //    否则一次登录会产生**两条**记录（AC-S-127 的「产生 1 条」会失败）。
        //
        // ⚠️ 既有 `SsoAuditRecorder` trait 的**签名不变**（D135）→ 这里只是
        //    换一个实现装进既有的后设槽。
        if !service.with_sso_audit_recorder(Arc::new(
            platform_iam::sso::bridge::PlatformSinkSsoRecorder::new(audit_sink.clone()),
        )) {
            tracing::warn!("SSO 审计 recorder 已经注入过：保留先装好的实现");
        }
        if let Ok(base) = std::env::var("BASE_SSO_FRONTEND_BASE_URL") {
            service.set_sso_frontend_base_url(base);
        }
        // `client_secret` **只从环境变量来**，绝不进 config / 响应 / 日志（AC-S-106）。
        if let Ok(secret) = std::env::var(platform_iam::sso::config::OIDC_CLIENT_SECRET_ENV) {
            service.set_sso_oidc_client_secret(secret);
        }
        // LDAP 服务账号（可选；不配则匿名 bind）。
        if let (Ok(dn), Ok(password)) = (
            std::env::var(platform_iam::sso::config::LDAP_SERVICE_BIND_DN_ENV),
            std::env::var(platform_iam::sso::config::LDAP_SERVICE_BIND_PASSWORD_ENV),
        ) {
            service.set_sso_ldap_service_bind(dn, password);
        }
        tracing::info!("SSO 入站已启用：/api/iam/sso/*");
    }

    // 国际化与本地化（REQ-021）：`/api/i18n/context` + `/api/i18n/fx/convert`。
    //
    // **不新增权限点**（design §5.3.1 / D115）→ 不碰权限点三件套，没有
    // 「manifest 少一项 → 进程起不来」的风险。两个接口都只要**已认证**。
    //
    // 「已注册语言」的唯一来源是 `packages/i18n/src/locales/*.json` 的文件名
    // （裁定 #16），随配置注册表一起扫出来；目录缺失时回退 `zh-CN` 并告警。
    let i18n_locales = config_service.registry().locales().clone();
    if i18n_locales.len() == 1 && i18n_locales.contains("zh-CN") {
        tracing::warn!(
            "已注册语言只有 zh-CN：协商结果只会是基准语言（前端翻译包目录 packages/i18n/src/locales 可能还没生成）"
        );
    }
    let fx_db =
        platform_db::TenantDb::connect(&config.database_url, platform_db::DbOptions::default())
            .await
            .map_err(|err| Failure::Runtime(format!("数据库连接串非法：{err}")))?;
    let i18n_state = Arc::new(platform_server::i18n::I18nState {
        settings: config_service.clone(),
        rates: Arc::new(platform_db::fx::FxRateStore::new(fx_db)),
        tokens: config_tokens,
        locales: Arc::new(i18n_locales),
    });
    let app = app.merge(platform_server::i18n::router(i18n_state));
    tracing::info!("国际化已启用：/api/i18n/context、/api/i18n/fx/convert");

    // 🔑 REQ-019（TD-075）：**中间件装配抽到 `platform_observability`** ——
    // 这样「main 里挂对了没有」终于有判据了（测试能调同一个函数）。
    //
    // 顺序（不可换）：`client_info` → `deprecation` → `trace_id` → `rate_limit` → 业务。
    //
    // ⚠️ **QA 复查修正**：原注释漏了 `deprecation` 一整层。
    // 唯一的装配实现在 `platform_observability::http::apply_all_middlewares_with`，
    // 那里的文档图是完整的四层 —— 以那里为准。
    // ⚠️ `client_info` 必须在最外层：各子系统**各自**建 `RequestContext`，
    // 「对所有路由生效」只能在顶层加一次（REQ-014 D149）。
    //
    // ⚠️ `ip` 是**客户端可控的头**（`x-forwarded-for` 的第一跳）——
    // 用途是**关联与排查**，**不是取证**（D149）。
    //
    // ⚠️ 限流**默认关闭**（D344）：`rateLimit.enabled` 读不到就是 false →
    // 中间件直接放行（零查库）。这让现有 1496 个测试不受影响。
    // ⚠️ **TD-077 / F15**：限流挂在顶层，此时租户还没被填（子系统内层的
    // `authenticate` 才填）→ 必须让它能从**令牌**解析身份，否则限流恒不生效。
    // 用户 2026-11-23 裁定：**顶层验令牌**（改动最小，不动 8+ 个已验收 crate）。
    let rate_limit_state =
        build_rate_limit_state(&config, config_service.clone(), sso_iam.clone()).await;
    // 延迟注入给就绪探针（AC-S-038）。
    let _ = rate_limit_slot.set(rate_limit_state.clone());

    // 🔑 REQ-019（AC-S-034）：新增的分页端点。
    //
    // ⚠️ 它存在的理由不只是「有用」—— **AC-S-034 的「跨 crate 一致性」判据
    // 需要一个新增的分页端点**（否则只能测 audit 一个老端点）。
    let observability_state = Arc::new(platform_server::observability::StatusState {
        rate_limit: rate_limit_state.clone(),
    });
    // ⚠️ **必须认证**（QA 复查 M5 的修复）。
    //
    // 原实现直接 nest 裸 router → 匿名请求 200，可读到全局限流配额
    // （`requests` / `windowSeconds`）→ 攻击者可据此**精确卡配额**、
    // 避开触发 429。平台惯例是 `/api/*` 全部要认证，这个端点不该例外。
    //
    // 复用 `TokenTenantResolverImpl`（走 `IamService::verify_access_token`
    // **真验签**）—— 与限流的顶层解析是**同一份**验签逻辑，不新开第二条路径。
    let app = match sso_iam.clone() {
        Some(service) => {
            let observability_router = platform_server::observability::router(observability_state)
                .layer(axum::middleware::from_fn_with_state(
                    Arc::new(TokenTenantResolverImpl { service }),
                    require_authenticated,
                ));
            tracing::info!("可观测性已启用：/api/observability/*（需认证）");
            app.nest("/api/observability", observability_router)
        }
        None => {
            // ⚠️ 没有 IAM（未配置认证）→ **整个端点不挂**。
            //
            // 宁可 404 也不匿名暴露配额：这个端点本就是运维视图，
            // 没有认证体系时它没有存在意义。
            tracing::warn!("可观测性端点**未挂载**：未配置 IAM，无法认证（避免匿名暴露限流配额）");
            app
        }
    };

    // 租户状态来源（REQ-023）：登录时拒绝已停用的租户。
    //
    // ⚠️ 必须在 `serve` 之前注入 —— IAM 的登录路径读的是后设槽。
    if let Some(service) = sso_iam.clone() {
        match platform_db::PlatformDb::connect(
            &config.database_url,
            platform_db::DbOptions::default(),
        )
        .await
        {
            Ok(platform) => {
                let status: Arc<dyn platform_iam::service::TenantStatusSource> =
                    Arc::new(PlatformTenantStatusSource {
                        platform: platform.clone(),
                    });
                if !service.set_tenant_status_source(status) {
                    tracing::warn!("租户状态来源已经注入过：保留先装好的实现");
                }
                // ADR-0002：登录响应带全局角色（控制面菜单靠它判断）。
                let roles: Arc<dyn platform_iam::service::GlobalRoleSource> =
                    Arc::new(PlatformGlobalRoleSource { platform });
                if !service.set_global_role_source(roles) {
                    tracing::warn!("全局角色来源已经注入过：保留先装好的实现");
                }
            }
            Err(err) => {
                tracing::warn!(
                    error = %err,
                    "租户状态来源装配失败：停用租户**不会**阻止登录"
                );
            }
        }
    }

    // 中间件全部在这里挂（**唯一实现**，见 `apply_all_middlewares_with` 的文档）。
    let app = platform_observability::http::apply_all_middlewares_with(
        app,
        rate_limit_state,
        platform_server::client_info::client_info,
    );

    let addr = config.socket_addr();
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|err| Failure::Runtime(format!("监听 {addr} 失败：{err}")))?;
    tracing::info!(
        %addr,
        environment = config.environment.as_str(),
        tenant_mode = config.tenant_mode.as_str(),
        auth_mode = config.auth_mode.as_str(),
        "底座服务已启动"
    );
    axum::serve(listener, app)
        .await
        .map_err(|err| Failure::Runtime(format!("HTTP 服务退出：{err}")))?;
    Ok(())
}

/// 构建认证与账号体系的状态（配置 + 数据访问 + 服务）。
///
/// 失败即 fail-fast（退出码 2 / 1）：**密钥配错了绝不能带着半套配置上线**。
async fn build_iam_state(config: &DeployConfig) -> Result<Arc<IamState>, Failure> {
    let iam_config = IamConfig::from_env().map_err(|err| {
        Failure::Config(ConfigError {
            problems: err
                .problems
                .into_iter()
                .map(|problem| platform_server::config::ConfigProblem {
                    code: problem.code,
                    key: problem.key,
                    detail: problem.detail,
                })
                .collect(),
        })
    })?;

    // 数据访问走 `platform-db` 的租户作用域入口（**不得**直连池）。
    let tenant_db =
        platform_db::TenantDb::connect(&config.database_url, platform_db::DbOptions::default())
            .await
            .map_err(|err| Failure::Runtime(format!("数据库连接串非法：{err}")))?;

    let service = Arc::new(
        IamService::new(IamStore::new(tenant_db), iam_config)
            .map_err(|err| Failure::Runtime(format!("认证与账号体系初始化失败：{err}")))?,
    );
    Ok(Arc::new(IamState { service }))
}

/// 构建用户与组织架构的状态（数据访问 + 服务 + 令牌校验）。
///
/// 组织接口**必须**验令牌（组织数据是租户数据）—— 所以它依赖 IAM 的认证服务。
///
/// 🔑 审计落库用**平台 sink**（REQ-014 D150）：既有的 `AuditRecorder` trait
/// **签名不变**（D135）→ 这里装的是**桥接实现**（`platform-org` 自带）。
async fn build_org_state(
    config: &DeployConfig,
    iam: Arc<platform_iam::service::IamService>,
    audit_sink: Arc<dyn platform_core::extension::audit::AuditSink>,
    checker: Arc<dyn platform_core::extension::permission::PermissionChecker>,
    refresher: Arc<dyn platform_core::extension::permission::PermissionRefresher>,
) -> Result<Arc<platform_org::http::OrgState>, Failure> {
    // 数据访问走 `platform-db` 的租户作用域入口（**不得**直连池）。
    let tenant_db =
        platform_db::TenantDb::connect(&config.database_url, platform_db::DbOptions::default())
            .await
            .map_err(|err| Failure::Runtime(format!("数据库连接串非法：{err}")))?;

    let service = platform_org::OrgService::new(
        platform_org::OrgStore::new(tenant_db.clone()),
        platform_iam::store::IamStore::new(tenant_db),
        // 通知通道（REQ-015）还没落地：事件照常产生，先写日志。
        std::sync::Arc::new(platform_org::notify::LoggingNotifier),
        // 审计落库（REQ-014）：**桥接**到平台 sink（既有 trait 签名不变）。
        std::sync::Arc::new(platform_org::audit::PlatformSinkAuditRecorder::new(
            audit_sink,
        )),
    );

    Ok(Arc::new(platform_org::http::OrgState {
        service,
        tokens: std::sync::Arc::new(platform_org::http::IamTokenVerifier::new(iam)),
        checker,
        refresher,
    }))
}

/// 构建角色与权限的状态（数据访问 + 服务 + 判定器 + 令牌校验）。
async fn build_rbac_state(
    config: &DeployConfig,
    iam: Arc<platform_iam::service::IamService>,
) -> Result<Arc<platform_rbac::http::RbacState>, Failure> {
    // 数据访问走 `platform-db` 的租户作用域入口（**不得**直连池）。
    let tenant_db =
        platform_db::TenantDb::connect(&config.database_url, platform_db::DbOptions::default())
            .await
            .map_err(|err| Failure::Runtime(format!("数据库连接串非法：{err}")))?;

    let service = Arc::new(platform_rbac::RbacService::new(
        platform_rbac::RbacStore::new(tenant_db),
        platform_rbac::ScopePolicy::default(),
    ));
    let checker = Arc::new(platform_rbac::RbacChecker::new(service.clone()));

    Ok(Arc::new(platform_rbac::http::RbacState {
        service,
        checker,
        tokens: Arc::new(platform_rbac::http::IamTokenVerifier::new(iam)),
    }))
}

/// 构建出站 IdP 的状态（数据访问 + 服务 + 配置源）。
///
/// # 依赖注入的六件套
///
/// | 依赖 | 实现 | 用途 |
/// |------|------|------|
/// | `OAuthStore` | `platform-db` 的租户作用域入口 | 5 张表的数据访问 |
/// | `IamService` | 平台既有 | 验登录令牌 + **签发** OAuth 令牌（同一套 ES256 密钥集，D198） |
/// | `OAuthConfigSource` | [`PlatformOAuthConfigSource`] | 运行期配置（**每请求读**） |
/// | `PermissionProvider` | `RbacService` | scope 三重交集里的「用户有效权限点」 |
/// | `AuditSink` | 平台 sink | 8 个 `oauth.*` 审计事件码 |
/// | `OutboundClient` | `platform-oauth` 自带 | back-channel 登出投递（**独立实现**，D220） |
async fn build_oauth_state(
    config: &DeployConfig,
    iam: Arc<platform_iam::service::IamService>,
    config_service: Arc<platform_config::ConfigService>,
    audit_sink: Arc<dyn platform_core::extension::audit::AuditSink>,
    checker: Arc<platform_rbac::RbacChecker>,
    permissions: Arc<platform_rbac::RbacService>,
) -> Result<Arc<platform_oauth::http::OAuthState>, Failure> {
    // 数据访问走 `platform-db` 的租户作用域入口（**不得**直连池）。
    let tenant_db =
        platform_db::TenantDb::connect(&config.database_url, platform_db::DbOptions::default())
            .await
            .map_err(|err| Failure::Runtime(format!("数据库连接串非法：{err}")))?;

    let service = Arc::new(platform_oauth::service::OAuthService::new(
        Arc::new(platform_oauth::store::OAuthStore::new(tenant_db)),
        iam,
        Arc::new(PlatformOAuthConfigSource::new(config_service)),
        permissions,
        audit_sink,
        // 出站 client 构造失败时**降级成永远不可达**（登出不得因此起不来，D211）。
        Arc::new(platform_oauth::outbound::OutboundClient::default()),
    ));

    // ⚠️ `refresher` 与 `checker` 是**同一个** `RbacChecker`（它同时实现两个 trait）——
    // 少了 `refresher`，用户第一次打受保护的端点必然 403（见 `OAuthState::refresher` 的注释）。
    let refresher: Arc<dyn platform_core::extension::permission::PermissionRefresher> =
        checker.clone();

    // ADR-0002 D4：client 管理只允许平台运维（全局角色）。
    let platform = platform_db::PlatformDb::connect(
        &config.database_url,
        platform_db::DbOptions::default(),
    )
    .await
    .map_err(|err| Failure::Runtime(format!("OAuth 控制面校验连接失败：{err}")))?;
    let operator: Arc<dyn platform_oauth::http::PlatformOperator> =
        Arc::new(PlatformOAuthOperator { platform });

    Ok(Arc::new(platform_oauth::http::OAuthState {
        service,
        operator: Some(operator),
        checker: checker as Arc<dyn PermissionChecker>,
        refresher,
    }))
}

/// 出站 IdP 的**配置源**（每请求读 `platform_config`）。
///
/// # 为什么是「每请求读」而不是「装配时读一次」
///
/// 装配时读一次 = **配置改了永远不生效**（除非重启）→ 用户改了
/// `oauth.accessTokenTtlSeconds` 却看不到变化 → 这类「改了没反应」最难查。
/// → 每请求读；`ConfigService` 自带 epoch 失效的缓存 → 读的开销可控。
///
/// # 读不到怎么办
///
/// **返回 `Err`**（fail closed），**不得**降级成默认值 ——
/// 「读不出来就用默认」会让「配置改了不生效」变成一件看不见的事。
struct PlatformOAuthConfigSource {
    /// 平台配置服务。
    config: Arc<platform_config::ConfigService>,
}

impl PlatformOAuthConfigSource {
    /// 包一个平台配置服务。
    fn new(config: Arc<platform_config::ConfigService>) -> Self {
        Self { config }
    }
}

impl platform_oauth::config::OAuthConfigSource for PlatformOAuthConfigSource {
    fn read<'a>(
        &'a self,
        ctx: &'a RequestContext,
    ) -> platform_oauth::config::OAuthBoxFuture<
        'a,
        Result<platform_oauth::config::OAuthSettings, platform_oauth::config::OAuthConfigError>,
    > {
        Box::pin(async move {
            let keys: Vec<String> = platform_oauth::config::CONFIG_KEYS
                .iter()
                .map(|key| key.to_string())
                .collect();
            let entries = self
                .config
                .read_platform_entries(ctx, &keys)
                .await
                .map_err(|_| platform_oauth::config::OAuthConfigError)?;
            let mut settings = platform_oauth::config::OAuthSettings::default();
            for entry in entries {
                match entry.key.as_str() {
                    platform_oauth::config::CONFIG_KEY_FRONTEND_BASE_URL => {
                        if let Some(value) = entry.value.as_str() {
                            settings.frontend_base_url = value.to_string();
                        }
                    }
                    platform_oauth::config::CONFIG_KEY_ACCESS_TOKEN_TTL => {
                        if let Some(value) = entry.value.as_i64() {
                            settings.access_token_ttl_seconds = value;
                        }
                    }
                    platform_oauth::config::CONFIG_KEY_AUTHORIZATION_CODE_TTL => {
                        if let Some(value) = entry.value.as_i64() {
                            settings.authorization_code_ttl_seconds = value;
                        }
                    }
                    platform_oauth::config::CONFIG_KEY_DEVICE_CODE_TTL => {
                        if let Some(value) = entry.value.as_i64() {
                            settings.device_code_ttl_seconds = value;
                        }
                    }
                    platform_oauth::config::CONFIG_KEY_DEVICE_CODE_POLL_INTERVAL => {
                        if let Some(value) = entry.value.as_i64() {
                            settings.device_code_poll_interval_seconds = value;
                        }
                    }
                    _ => {}
                }
            }
            Ok(settings)
        })
    }
}

/// 构建应用接入的状态（数据访问 + 服务 + 配置源 + 令牌校验 + 模块 manifest）。
///
/// # 依赖注入的五件套
///
/// | 依赖 | 实现 | 用途 |
/// |------|------|------|
/// | `AppStore` | `platform-db` 的租户作用域入口 | 2 张表 + **只读** client 表 |
/// | `AppConfigSource` | [`PlatformAppConfigSource`] | 运行期配置（**每请求读**） |
/// | `AuditSink` | 平台 sink | 3 个 `app.*` 审计事件码 |
/// | `TokenVerifier` | [`AppIamTokenVerifier`] | 验登录令牌 → 租户 + 用户 |
/// | `PermissionChecker` / `PermissionRefresher` | `RbacChecker` | 3 个 `app:*` 权限点 + 导航过滤 |
/// 装配通知**服务**（REQ-015）。
///
/// # 为什么服务与状态要分开构造（REQ-020 D354）
///
/// `/api/notify/*` 要 `NotifyState`（服务 + 令牌校验 + 判定器），而业务模块
/// （`modules/leave`）只要**服务**本身（落库适配器 `DbNotificationSender` 内部调
/// `enqueue`）。业务模块的装配点在 `/api/notify` **之前** → 服务必须先就绪，
/// 路由后挂。两个入口共用同一个 `Arc<NotifyService>`（一个实例，一份配置）。
///
/// ⚠️ 调用方必须保证「未配置 IAM 时不调用」——模板按租户隔离，
/// 没有 IAM 就没有可验的登录会话。
async fn build_notify_service(
    config: &DeployConfig,
    config_service: Arc<platform_config::ConfigService>,
) -> Result<Arc<platform_notify::service::NotifyService>, Failure> {
    // 数据访问走 `platform-db` 的租户作用域入口（**不得**直连池）。
    let tenant_db =
        platform_db::TenantDb::connect(&config.database_url, platform_db::DbOptions::default())
            .await
            .map_err(|err| Failure::Runtime(format!("数据库连接串非法：{err}")))?;

    Ok(Arc::new(platform_notify::service::NotifyService::new(
        platform_notify::store::NotifyStore::new(tenant_db),
        platform_notify::config::NotifyConfig::new(Arc::new(PlatformNotifyConfigSource::new(
            config_service,
        ))),
    )))
}

/// 把通知**服务**接到 `/api/notify/*` 上（REQ-015）。
fn build_notify_state(
    service: Arc<platform_notify::service::NotifyService>,
    iam: Arc<platform_iam::service::IamService>,
    checker: Arc<platform_rbac::RbacChecker>,
) -> Arc<platform_notify::http::NotifyState> {
    // ⚠️ `refresher` 与 `checker` 是**同一个** `RbacChecker`（它同时实现两个 trait）——
    // 少了 `refresher`，用户第一次打受保护的端点必然 403（TD-047）。
    let refresher: Arc<dyn PermissionRefresher> = checker.clone();

    Arc::new(platform_notify::http::NotifyState {
        service,
        tokens: Arc::new(NotifyIamTokenVerifier::new(iam)),
        checker: checker as Arc<dyn PermissionChecker>,
        refresher,
    })
}

/// 通知系统的令牌校验（复用 IAM 的 access token 验签）。
struct NotifyIamTokenVerifier {
    /// IAM 服务。
    inner: Arc<platform_iam::service::IamService>,
}

impl NotifyIamTokenVerifier {
    fn new(inner: Arc<platform_iam::service::IamService>) -> Self {
        Self { inner }
    }
}

impl platform_notify::http::TokenVerifier for NotifyIamTokenVerifier {
    fn verify(&self, token: &str) -> Option<platform_notify::http::VerifiedUser> {
        let claims = self.inner.verify_access_token(token).ok()?;
        Some(platform_notify::http::VerifiedUser {
            user_id: claims.subject,
            tenant_id: claims.tenant_id,
        })
    }
}

/// 通知系统的**配置源**（每请求读 `platform_config`，与 REQ-016 的 `PlatformAppConfigSource` 同款）。
struct PlatformNotifyConfigSource {
    /// 平台配置服务。
    config: Arc<platform_config::ConfigService>,
}

impl PlatformNotifyConfigSource {
    fn new(config: Arc<platform_config::ConfigService>) -> Self {
        Self { config }
    }

    /// 读一个平台级配置项为 `i64`（`number` 型）。
    async fn read_number(&self, ctx: &RequestContext, key: &str) -> Option<i64> {
        let entries = self
            .config
            .read_platform_entries(ctx, &[key.to_string()])
            .await
            .ok()?;
        entries
            .into_iter()
            .find(|entry| entry.key == key)
            .and_then(|entry| entry.value.as_i64())
    }
}

impl platform_notify::config::NotifyConfigSource for PlatformNotifyConfigSource {
    fn read_platform<'a>(
        &'a self,
        ctx: &'a RequestContext,
        key: &'a str,
    ) -> platform_notify::config::NotifyBoxFuture<'a, Option<i64>> {
        Box::pin(async move { self.read_number(ctx, key).await })
    }

    fn tenant_default_locale(
        &self,
        _ctx: &RequestContext,
    ) -> platform_notify::config::NotifyBoxFuture<'_, String> {
        // 与 `platform-config` 的 `FALLBACK_LOCALES` 一致（`registry.rs:44`）。
        // TODO(TD-057)：租户级 locale 偏好还没有存储位；本轮固定基准语言。
        Box::pin(async { "zh-CN".to_string() })
    }
}

/// 装配平台租户管理（REQ-023）。
///
/// 两套数据入口：
/// - [`platform_db::PlatformDb`]：列 / 读 / 改 `platform_tenant`（平台表，无租户上下文）；
/// - [`platform_db::TenantDb`]：建租户事务（以**新租户**为上下文写角色 / 账号 / 绑定 / epoch）。
async fn build_tenancy_state(
    config: &DeployConfig,
    iam: Arc<platform_iam::service::IamService>,
    checker: Arc<platform_rbac::RbacChecker>,
) -> Result<Arc<platform_server::tenancy::TenancyState>, Failure> {
    let platform = platform_db::PlatformDb::connect(
        &config.database_url,
        platform_db::DbOptions::default(),
    )
    .await
    .map_err(|err| Failure::Runtime(format!("平台表连接失败：{err}")))?;
    let tenant =
        platform_db::TenantDb::connect(&config.database_url, platform_db::DbOptions::default())
            .await
            .map_err(|err| Failure::Runtime(format!("租户库连接失败：{err}")))?;

    let refresher: Arc<dyn platform_core::extension::permission::PermissionRefresher> =
        checker.clone();
    Ok(Arc::new(platform_server::tenancy::TenancyState {
        service: Arc::new(platform_server::tenancy::TenantAdminService::new(
            platform, tenant,
        )),
        tokens: Arc::new(platform_server::audit::IamTokenVerifier::new(iam)),
        checker: checker as Arc<dyn platform_core::extension::permission::PermissionChecker>,
        refresher,
    }))
}

/// 租户状态来源：读 `platform_tenant.status`（平台表，无 RLS）。
///
/// 注入 IAM 后，登录会拒绝已停用的租户（`403 TENANT_SUSPENDED`）。
/// ⚠️ 查询失败 → 按「未停用」处理（fail open）+ warn：平台表临时读不到时
/// 把所有租户锁在门外，代价比放行更大。
#[derive(Debug, Clone)]
struct PlatformTenantStatusSource {
    platform: platform_db::PlatformDb,
}

impl platform_iam::service::TenantStatusSource for PlatformTenantStatusSource {
    fn is_suspended<'a>(
        &'a self,
        tenant_id: &'a str,
    ) -> platform_iam::service::TenantStatusFuture<'a> {
        let platform = self.platform.clone();
        Box::pin(async move {
            let query = platform_db::PlatformQuery::new(
                "SELECT status FROM platform_tenant WHERE tenant_id = ?",
            )
            .bind(tenant_id.to_string());
            match platform.fetch_optional::<(String,)>(&query).await {
                Ok(Some((status,))) => status == "suspended",
                Ok(None) => false,
                Err(err) => {
                    tracing::warn!(error = %err, "读取租户状态失败（按未停用处理）");
                    false
                }
            }
        })
    }
}

/// OAuth 客户端的控制面校验（ADR-0002 D4）。
///
/// OAuth 客户端是平台级资源：只有持有 `platform-ops` 全局角色的用户能管理。
#[derive(Debug, Clone)]
struct PlatformOAuthOperator {
    platform: platform_db::PlatformDb,
}

impl platform_oauth::http::PlatformOperator for PlatformOAuthOperator {
    fn is_operator<'a>(
        &'a self,
        user_id: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + 'a>> {
        let platform = self.platform.clone();
        Box::pin(async move {
            let query = platform_db::PlatformQuery::new(
                "SELECT role_code FROM platform_user_global_role \
                 WHERE user_id = ? AND role_code = 'platform-ops'",
            )
            .bind(user_id.to_string());
            platform
                .fetch_optional::<(String,)>(&query)
                .await
                .map(|row| row.is_some())
                .unwrap_or(false)
        })
    }
}

/// 全局角色来源（ADR-0002）：读 `platform_user_global_role`（平台表，无 RLS）。
///
/// 注入 IAM 后，登录响应会带上 `globalRoles`（如 `["platform-ops"]`），
/// 前端据此渲染控制面菜单（租户管理等）。
#[derive(Debug, Clone)]
struct PlatformGlobalRoleSource {
    platform: platform_db::PlatformDb,
}

impl platform_iam::service::GlobalRoleSource for PlatformGlobalRoleSource {
    fn roles<'a>(&'a self, user_id: &'a str) -> platform_iam::service::GlobalRoleFuture<'a> {
        let platform = self.platform.clone();
        Box::pin(async move {
            let query = platform_db::PlatformQuery::new(
                "SELECT role_code FROM platform_user_global_role WHERE user_id = ? ORDER BY role_code",
            )
            .bind(user_id.to_string());
            match platform.fetch_all::<(String,)>(&query).await {
                Ok(rows) => rows.into_iter().map(|(code,)| code).collect(),
                Err(err) => {
                    tracing::warn!(error = %err, "读取全局角色失败（按无角色处理）");
                    Vec::new()
                }
            }
        })
    }
}

/// 装配文件存储系统（REQ-018）。
///
/// # 依赖注入的五件套
///
/// | 依赖 | 实现 | 用途 |
/// |------|------|------|
/// | `StorageStore` | `platform-db` 的租户作用域入口 | 对象 / 上传会话 / 导入导出任务 |
/// | `StorageConfigSource` | [`PlatformStorageConfigSource`] | 运行期配置（**每请求读**） |
/// | `ObjectStore` | `LocalFsStore` / `S3Store` | 按 `BASE_STORAGE_BACKEND` 选择（D319） |
/// | `VirusScanner` | `NoopScanner` | 本轮**不做**病毒扫描（显式 `Skipped`） |
/// | `TokenVerifier` | [`StorageIamTokenVerifier`] | 验登录令牌 → 租户 + 用户 |
///
/// # ⚠️ 存储后端的三个环境变量**必须齐**
///
/// 缺一个 → 返回 `Err`，调用方 warn 后**不挂** `/api/storage/*`
/// （不是静默用默认根目录 —— 那会把对象写到一个运维不知道的地方）。
async fn build_storage_state(
    config: &DeployConfig,
    iam: Arc<platform_iam::service::IamService>,
    config_service: Arc<platform_config::ConfigService>,
    checker: Arc<platform_rbac::RbacChecker>,
    // 审计 sink（D334）：存储的 4 个事件码要落 `platform_audit_log`。
    // ⚠️ 与 IAM / RBAC 同款 —— 各模块只认 core 的 `AuditSink` trait（D150 不成环）。
    audit_sink: Arc<dyn platform_core::extension::audit::AuditSink>,
) -> Result<Arc<platform_storage::http::StorageState>, Failure> {
    // ⚠️ 两个后端（D319）：`BASE_STORAGE_BACKEND=local`（默认）走本地 FS，
    //    `=s3` 走 S3 兼容端点（MinIO / AWS）。S3 后端在装配时**确保桶存在**
    //    —— 桶建不出来就让这组路由不挂（不是运行时才发现每个上传都 500）。
    let backend = platform_storage::config::StorageBackendEnv::from_env().ok_or_else(|| {
        Failure::Runtime(
            "缺少存储后端配置：=local 需要 BASE_STORAGE_ROOT / \
             BASE_STORAGE_PRESIGN_SECRET / BASE_STORAGE_PRESIGN_KEY_ID；=s3 另需 \
             BASE_STORAGE_S3_ENDPOINT / _BUCKET / _ACCESS_KEY / _SECRET_KEY"
                .to_string(),
        )
    })?;

    let (objects, presign_secret, presign_key_id): (
        Arc<dyn platform_storage::object_store::ObjectStore>,
        Vec<u8>,
        String,
    ) = match backend {
        platform_storage::config::StorageBackendEnv::Local(env) => {
            tracing::info!(root = %env.root, "文件存储后端：本地文件系统");
            (
                Arc::new(platform_storage::object_store::local_fs::LocalFsStore::new(
                    env.root,
                )),
                env.presign_secret.into_bytes(),
                env.presign_key_id,
            )
        }
        platform_storage::config::StorageBackendEnv::S3(env) => {
            let store = platform_storage::object_store::s3::S3Store::new(env.config);
            store.ensure_bucket().await.map_err(|err| {
                Failure::Runtime(format!("S3 桶不可用（{err:?}）：检查端点/凭据/网络"))
            })?;
            tracing::info!(
                endpoint = %store.config().endpoint,
                bucket = %store.config().bucket,
                "文件存储后端：S3 兼容端点"
            );
            (
                Arc::new(store) as Arc<dyn platform_storage::object_store::ObjectStore>,
                env.presign_secret.into_bytes(),
                env.presign_key_id,
            )
        }
    };

    // 数据访问走 `platform-db` 的租户作用域入口（**不得**直连池）。
    let tenant_db =
        platform_db::TenantDb::connect(&config.database_url, platform_db::DbOptions::default())
            .await
            .map_err(|err| Failure::Runtime(format!("数据库连接串非法：{err}")))?;

    let service = Arc::new(platform_storage::service::StorageService::new(
        platform_storage::store::StorageStore::new(tenant_db),
        platform_storage::config::StorageConfig::new(Arc::new(PlatformStorageConfigSource::new(
            config_service,
        ))),
        objects,
        Arc::new(platform_storage::scanner::NoopScanner),
        presign_secret,
        presign_key_id,
    ));

    // ⚠️ **必须装配审计 sink**（D334）：不装的话上传/删除/导入/导出
    // 都只打一条 warn 而不落库 → AC-S-184 步骤 5 在生产上是假绿。
    if !service.with_audit_sink(audit_sink) {
        return Err(Failure::Runtime(
            "存储服务装配审计 sink 失败（已经装配过？）".to_string(),
        ));
    }

    // ⚠️ `refresher` 与 `checker` 是**同一个** `RbacChecker`（它同时实现两个 trait）——
    // 少了 `refresher`，用户第一次打受保护的端点必然 403（TD-047）。
    let refresher: Arc<dyn PermissionRefresher> = checker.clone();

    Ok(Arc::new(platform_storage::http::StorageState {
        service,
        tokens: Arc::new(StorageIamTokenVerifier::new(iam)),
        checker: checker as Arc<dyn PermissionChecker>,
        refresher,
    }))
}

/// REQ-019：构造限流中间件的状态（D337 / D344）。
///
/// # ⚠️ 返回 `None` 的语义
///
/// 「**连中间件都不挂**」= 永久关闭限流（零开销）。
/// 只在数据库连不上时发生 —— 而那种情况下服务本身已经起不来，
/// 所以这条路径实际是防御性的。
///
/// # ⚠️ 配置读不到 ≠ 不挂中间件
///
/// 配置读不到（键未登记 / 缓存无快照）由 [`PgRateLimitConfig`] 内部
/// **降级为 `disabled`** → 中间件挂上但直接放行（fail open）。
/// 两者都要支持：前者省开销，后者让**新建的键**在第一次 refresh 前也能正常工作。
async fn build_rate_limit_state(
    config: &DeployConfig,
    config_service: Arc<platform_config::ConfigService>,
    iam: Option<Arc<platform_iam::service::IamService>>,
) -> Option<Arc<platform_observability::rate_limit::middleware::RateLimitState>> {
    let db = match platform_db::TenantDb::connect(
        &config.database_url,
        platform_db::DbOptions::default(),
    )
    .await
    {
        Ok(db) => db,
        Err(err) => {
            tracing::warn!(
                error = %err,
                "rate limiting is not installed: the database handle could not be built"
            );
            return None;
        }
    };

    // ⚠️ **TD-077 / F15**：限流挂在顶层，此时 `ctx` 里没有租户
    // （`client_info` 只填 IP / UA）。没有解析器 → 无租户 → 放行 → **限流恒不生效**。
    let token_resolver = iam.map(|service| {
        Arc::new(TokenTenantResolverImpl { service })
            as Arc<dyn platform_observability::rate_limit::middleware::TokenTenantResolver>
    });
    if token_resolver.is_none() {
        tracing::warn!(
            "rate limiting has no token resolver - requests will not be limited \
             because the tenant is not available at the top-level middleware (TD-072)"
        );
    }

    Some(Arc::new(
        platform_observability::rate_limit::middleware::RateLimitState {
            limiter: Some(platform_observability::pg_rate_limiter(db)),
            config: Arc::new(PgRateLimitConfig {
                service: config_service,
            }),
            token_resolver,
        },
    ))
}

/// 顶层限流的**令牌 → 租户**解析器（TD-077 / F15 的修法）。
///
/// # ⚠️ 它做什么
///
/// 限流中间件挂在**顶层**，此时各子系统的 `authenticate` 还没跑
/// → `RequestContext` 里没有租户。没有本解析器时，限流按 TD-072 的规则
/// 一律放行 → **三级限流在生产路径上完全空转**（复核已带对照组实证）。
///
/// # ⚠️ 安全前提（不可省）
///
/// **必须**走 [IamService::verify_access_token]（真正的签名 + 时效校验），
/// **不能**只把 JWT 的 payload base64 解一遍拿租户 —— 那等于让调用方自报租户，
/// 攻击者可以伪造成任何租户来挤占别人的配额、或绕过自己的配额。
///
/// # ⚠️ 失败语义
///
/// 验不过 → `None` → 中间件按「未认证 → 放行」处理（TD-072）。
/// **不返回 401** —— 认证失败的响应由各子系统的 `authenticate` 负责，
/// 限流中间件不该抢这个职责（否则错误码会变成限流的语义）。
/// 认证中间件：**必须**能验出身份，否则 401（QA 复查 M5 的修复）。
///
/// # 用途
///
/// `/api/observability/*` 是运维视图（暴露限流配额），平台惯例是 `/api/*` 全部要认证。
/// 这个端点原先**没有任何认证层**（匿名 200），本中间件补上。
///
/// # ⚠️ 为什么复用 `TokenTenantResolverImpl`
///
/// 它走的就是 `IamService::verify_access_token`（**真验签**：JWK + exp/nbf/aud/iss），
/// 与限流的顶层解析是**同一份**验签逻辑 —— 不新开第二条认证路径
/// （本仓对「认证入口唯一」有硬要求）。
///
/// # 拒绝语义
///
/// 验不过 → **401** + 统一错误体（`UNAUTHENTICATED`）。
/// ⚠️ 不返回 403：这是「你没登录」，不是「你没权限」。
async fn require_authenticated(
    axum::extract::State(resolver): axum::extract::State<Arc<TokenTenantResolverImpl>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use platform_observability::rate_limit::middleware::TokenTenantResolver as _;

    let resolved = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|raw| resolver.resolve(raw));

    let Some((tenant, user)) = resolved else {
        let ctx = request
            .extensions()
            .get::<RequestContext>()
            .cloned()
            .unwrap_or_else(RequestContext::new);
        let code = platform_core::problem::CODE_UNAUTHENTICATED;
        let problem = ProblemDetails {
            kind: format!(
                "https://errors.base.example/{}",
                platform_core::problem::kebab_case(code)
            ),
            title: platform_core::titles::title_of_code(code).to_string(),
            status: StatusCode::UNAUTHORIZED.as_u16(),
            detail: "the request is not authenticated".to_string(),
            instance: request.uri().path().to_string(),
            code: code.to_string(),
            trace_id: ctx.trace_id().to_string(),
        };
        return (StatusCode::UNAUTHORIZED, Json(problem)).into_response();
    };

    // 把已认证的身份放进上下文，供下游（以及 trace / 日志）使用。
    let mut request = request;
    let ctx = request
        .extensions()
        .get::<RequestContext>()
        .cloned()
        .unwrap_or_else(RequestContext::new)
        .with_tenant(tenant)
        .with_user(user);
    request.extensions_mut().insert(ctx);
    next.run(request).await
}

struct TokenTenantResolverImpl {
    /// 平台的认证服务（唯一的令牌验签入口）。
    service: Arc<platform_iam::service::IamService>,
}

impl platform_observability::rate_limit::middleware::TokenTenantResolver
    for TokenTenantResolverImpl
{
    fn resolve(&self, authorization: &str) -> Option<(String, String)> {
        // 剥 `Bearer ` 前缀（大小写不敏感，与各子系统 `authenticate` 的惯例一致）。
        let token = authorization
            .strip_prefix("Bearer ")
            .or_else(|| authorization.strip_prefix("bearer "))
            .map(str::trim)
            .filter(|token| !token.is_empty())?;
        // ⚠️ **真验签**（不是解 payload）。失败 → None。
        let claims = self.service.verify_access_token(token).ok()?;
        Some((claims.tenant_id, claims.subject))
    }
}

/// 从 `platform-config` 读 `rateLimit.*` 的 7 个键（D344）。
///
/// # ⚠️ **fail open** 是硬要求（挑刺 M8）
///
/// 三种情况都返回 [`RateLimitSettings::disabled()`]，**绝不返回错误**：
/// ① 键未登记（新建的键在迁移前）；② 缓存快照未 refresh；③ 读库失败。
///
/// ⚠️ 若这里返回 `Err` 或 panic，**现有 1496 个测试会集体变红**
/// （它们的数据库里没有这些键）—— 这是实现阶段最容易踩的坑。
struct PgRateLimitConfig {
    service: Arc<platform_config::ConfigService>,
}

impl platform_observability::rate_limit::middleware::RateLimitConfigSource for PgRateLimitConfig {
    fn settings<'a>(
        &'a self,
        ctx: &'a platform_core::RequestContext,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = platform_observability::rate_limit::RateLimitSettings>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            use platform_observability::rate_limit::{RateLimitSettings, WindowLimit};

            /// 7 个键（与 `manifest.json` 的 `config` 段逐字一致）。
            const KEYS: [&str; 7] = [
                "rateLimit.enabled",
                "rateLimit.tenant.requests",
                "rateLimit.tenant.windowSeconds",
                "rateLimit.user.requests",
                "rateLimit.user.windowSeconds",
                "rateLimit.endpoint.requests",
                "rateLimit.endpoint.windowSeconds",
            ];

            let keys: Vec<String> = KEYS.iter().map(|k| (*k).to_string()).collect();
            let entries = match self.service.read_platform_entries(ctx, &keys).await {
                Ok(entries) => entries,
                Err(err) => {
                    // ⚠️ **fail open**：读不到 → 不限流（+ 一条 debug，不是 warn ——
                    // 这在「新键还没迁移」时是**正常状态**，不该刷屏）。
                    tracing::debug!(
                        error = %err,
                        "rate limiting settings are unavailable - failing open (requests are allowed)"
                    );
                    return RateLimitSettings::disabled();
                }
            };

            // 逐键取值；缺失/类型不符一律用默认（同样是 fail open 的一部分）。
            let value_of = |key: &str| -> Option<&serde_json::Value> {
                entries.iter().find(|e| e.key == key).map(|e| &e.value)
            };
            let bool_of = |key: &str, default: bool| -> bool {
                value_of(key).and_then(|v| v.as_bool()).unwrap_or(default)
            };
            let i64_of = |key: &str, default: i64| -> i64 {
                value_of(key).and_then(|v| v.as_i64()).unwrap_or(default)
            };

            RateLimitSettings {
                enabled: bool_of("rateLimit.enabled", false),
                tenant: WindowLimit {
                    requests: i64_of("rateLimit.tenant.requests", 0),
                    window_seconds: i64_of("rateLimit.tenant.windowSeconds", 60).max(1),
                },
                user: WindowLimit {
                    requests: i64_of("rateLimit.user.requests", 0),
                    window_seconds: i64_of("rateLimit.user.windowSeconds", 60).max(1),
                },
                endpoint: WindowLimit {
                    requests: i64_of("rateLimit.endpoint.requests", 0),
                    window_seconds: i64_of("rateLimit.endpoint.windowSeconds", 60).max(1),
                },
            }
        })
    }
}

/// 文件存储的令牌校验（复用 IAM 的 access token 验签）。
struct StorageIamTokenVerifier {
    /// IAM 服务。
    inner: Arc<platform_iam::service::IamService>,
}

impl StorageIamTokenVerifier {
    fn new(inner: Arc<platform_iam::service::IamService>) -> Self {
        Self { inner }
    }
}

impl platform_storage::http::TokenVerifier for StorageIamTokenVerifier {
    fn verify(&self, token: &str) -> Option<platform_storage::http::VerifiedUser> {
        let claims = self.inner.verify_access_token(token).ok()?;
        Some(platform_storage::http::VerifiedUser {
            user_id: claims.subject,
            tenant_id: claims.tenant_id,
        })
    }
}

/// 文件存储的**配置源**（每请求读 `platform_config`，与 `PlatformNotifyConfigSource` 同款）。
struct PlatformStorageConfigSource {
    /// 平台配置服务。
    config: Arc<platform_config::ConfigService>,
}

impl PlatformStorageConfigSource {
    fn new(config: Arc<platform_config::ConfigService>) -> Self {
        Self { config }
    }

    /// 读一个平台级配置项为 `i64`（`number` 型）。
    async fn read_number(&self, ctx: &RequestContext, key: &str) -> Option<i64> {
        let entries = self
            .config
            .read_platform_entries(ctx, &[key.to_string()])
            .await
            .ok()?;
        entries
            .into_iter()
            .find(|entry| entry.key == key)
            .and_then(|entry| entry.value.as_i64())
    }
}

impl platform_storage::config::StorageConfigSource for PlatformStorageConfigSource {
    fn read_platform<'a>(
        &'a self,
        ctx: &'a RequestContext,
        key: &'a str,
    ) -> platform_storage::config::StorageBoxFuture<'a, Option<i64>> {
        Box::pin(async move { self.read_number(ctx, key).await })
    }
}

async fn build_app_state(
    config: &DeployConfig,
    iam: Arc<platform_iam::service::IamService>,
    config_service: Arc<platform_config::ConfigService>,
    audit_sink: Arc<dyn platform_core::extension::audit::AuditSink>,
    checker: Arc<platform_rbac::RbacChecker>,
    registrar: Option<Arc<dyn platform_external::PermissionRegistrar>>,
    oauth: Option<Arc<platform_oauth::service::OAuthService>>,
) -> Result<Arc<platform_app::http::AppState>, Failure> {
    // 数据访问走 `platform-db` 的租户作用域入口（**不得**直连池）。
    let tenant_db =
        platform_db::TenantDb::connect(&config.database_url, platform_db::DbOptions::default())
            .await
            .map_err(|err| Failure::Runtime(format!("数据库连接串非法：{err}")))?;

    // 导航的 `source="module"` 那一半：**全部已启用模块的菜单**。
    //
    // 扫 `modules/` + `crates/` 两处（与 `platform-rbac` / `platform-db` collect_scopes 同口径）。
    let manifests = load_module_manifests(&config.manifest_root)?;

    // 注册应用时生成 manifest 草稿：共用同一个租户作用域入口（克隆 Arc 内部句柄）。
    let draft_store = platform_external::PgManifestStore::new(tenant_db.clone());
    let status_store = draft_store.clone();

    let mut service = platform_app::service::AppService::new(
        Arc::new(platform_app::store::AppStore::new(tenant_db)),
        Arc::new(PlatformAppConfigSource::new(config_service)),
        audit_sink,
        Arc::new(manifests),
        checker.clone() as Arc<dyn PermissionChecker>,
        Arc::new(AppIamTokenVerifier::new(iam)),
    );
    // ADR-0002 D4：注册应用时自动建 OAuth 客户端（租户管理员不直接调 OAuth 管理端点）。
    if let Some(oauth) = oauth {
        service = service.with_oauth(oauth);
    }
    let service = Arc::new(service);

    // ⚠️ `refresher` 与 `checker` 是**同一个** `RbacChecker`（它同时实现两个 trait）——
    // 少了 `refresher`，用户第一次打受保护的端点必然 403（TD-047）。
    let refresher: Arc<dyn PermissionRefresher> = checker.clone();

    Ok(Arc::new(platform_app::http::AppState {
        service,
        manifest_drafts: Some(Arc::new(
            platform_server::external::ExternalManifestDrafts::new(draft_store, registrar.clone()),
        )),
        manifest_status: Some(Arc::new(
            platform_server::external::ExternalManifestStatuses::new(status_store),
        )),
        checker: checker as Arc<dyn PermissionChecker>,
        refresher,
    }))
}

/// 加载**全部已启用模块**的 manifest（导航的 `source="module"` 那一半）。
///
/// 扫两处（与 `platform-rbac::collect_manifest_permissions` 的口径一致）：
///
/// | 目录 | 谁 |
/// |------|-----|
/// | `modules/<模块>/manifest.json` | 业务模块 |
/// | `crates/<crate>/manifest.json` | 平台 crate |
///
/// ⚠️ **单个 manifest 解析失败 → 启动失败**（fail-fast）：导航少一项是**静默**的
/// 功能缺失，比起不来更难查。
fn load_module_manifests(
    manifest_root: &str,
) -> Result<Vec<platform_core::extension::manifest::Manifest>, Failure> {
    let root = Path::new(manifest_root);
    let mut manifests = Vec::new();
    for directory in ["modules", "crates"] {
        let Ok(entries) = std::fs::read_dir(root.join(directory)) else {
            continue;
        };
        let mut names: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        names.sort();
        for module_dir in names {
            let manifest_path = module_dir.join("manifest.json");
            if !manifest_path.is_file() {
                continue;
            }
            let raw = std::fs::read_to_string(&manifest_path).map_err(|error| {
                Failure::Runtime(format!("读不到 {}：{error}", manifest_path.display()))
            })?;
            let manifest = platform_core::extension::manifest::Manifest::parse_checked(&raw)
                .map_err(|issues| {
                    let detail = issues
                        .iter()
                        .map(|issue| format!("{}: {}", issue.field(), issue.reason()))
                        .collect::<Vec<_>>()
                        .join("; ");
                    Failure::Runtime(format!(
                        "{} 不符合 Schema（导航下发要用它的 menus[]）：{detail}",
                        manifest_path.display()
                    ))
                })?;
            if manifest.enabled {
                manifests.push(manifest);
            }
        }
    }
    Ok(manifests)
}

/// 应用接入的**令牌校验**（用 IAM 的验签实现）。
struct AppIamTokenVerifier {
    inner: Arc<platform_iam::service::IamService>,
}

impl AppIamTokenVerifier {
    fn new(inner: Arc<platform_iam::service::IamService>) -> Self {
        Self { inner }
    }
}

/// 把外部应用的内置权限点登记进 RBAC 注册表（`source = external:<appId>`）。
///
/// 登记之后内置管理员角色自动拥有它们（管理员角色是「注册表全集的动态视图」），
/// 所以不需要额外授权步骤。
struct RbacPermissionRegistrar {
    service: Arc<platform_rbac::service::RbacService>,
}

impl RbacPermissionRegistrar {
    fn new(service: Arc<platform_rbac::service::RbacService>) -> Self {
        Self { service }
    }
}

impl platform_external::PermissionRegistrar for RbacPermissionRegistrar {
    fn register<'a>(
        &'a self,
        app_id: &'a str,
        codes: &'a [String],
    ) -> platform_core::extension::audit::BoxFuture<'a, Result<usize, String>> {
        Box::pin(async move {
            platform_rbac::registry::register_external_permissions(
                self.service.store(),
                app_id,
                codes,
            )
            .await
            .map_err(|error| format!("{error:?}"))
        })
    }
}

impl platform_app::tokens::TokenVerifier for AppIamTokenVerifier {
    fn verify(
        &self,
        token: &str,
    ) -> Result<platform_app::tokens::VerifiedToken, platform_app::tokens::AuthError> {
        let claims = self
            .inner
            .verify_access_token(token)
            .map_err(|_| platform_app::tokens::AuthError)?;
        Ok(platform_app::tokens::VerifiedToken {
            user_id: claims.subject,
            tenant_id: claims.tenant_id,
        })
    }
}

/// 应用接入的**配置源**（每请求读 `platform_config`）。
///
/// # 为什么是「每请求读」而不是「装配时读一次」
///
/// 装配时读一次 = **配置改了永远不生效**（除非重启）→ 用户改了
/// `app.workspace.maxApps` 却看不到变化 → 这类「改了没反应」最难查。
/// → 每请求读；`ConfigService` 自带 epoch 失效的缓存 → 读的开销可控。
///
/// # 读不到怎么办
///
/// **返回 `Err`**（fail closed），**不得**降级成默认值 ——
/// 「读不出来就用默认」会让「配置改了不生效」变成一件看不见的事。
struct PlatformAppConfigSource {
    /// 平台配置服务。
    config: Arc<platform_config::ConfigService>,
}

impl PlatformAppConfigSource {
    /// 包一个平台配置服务。
    fn new(config: Arc<platform_config::ConfigService>) -> Self {
        Self { config }
    }
}

impl platform_app::config::AppConfigSource for PlatformAppConfigSource {
    fn read<'a>(
        &'a self,
        ctx: &'a RequestContext,
    ) -> platform_app::config::AppBoxFuture<
        'a,
        Result<platform_app::config::AppSettings, platform_app::config::AppConfigError>,
    > {
        Box::pin(async move {
            let keys: Vec<String> = platform_app::config::CONFIG_KEYS
                .iter()
                .map(|key| key.to_string())
                .collect();
            let entries = self
                .config
                .read_platform_entries(ctx, &keys)
                .await
                .map_err(|_| platform_app::config::AppConfigError)?;
            let mut settings = platform_app::config::AppSettings::default();
            for entry in entries {
                match entry.key.as_str() {
                    platform_app::config::CONFIG_KEY_RECENT_COUNT => {
                        if let Some(value) = entry.value.as_i64() {
                            settings.recent_count = value;
                        }
                    }
                    platform_app::config::CONFIG_KEY_WORKSPACE_MAX_APPS => {
                        if let Some(value) = entry.value.as_i64() {
                            settings.workspace_max_apps = value;
                        }
                    }
                    platform_app::config::CONFIG_KEY_ALLOW_HTTP => {
                        if let Some(value) = entry.value.as_bool() {
                            settings.allow_http = value;
                        }
                    }
                    _ => {}
                }
            }
            Ok(settings)
        })
    }
}

/// 构造配置服务（注册表来自 manifest 根目录，数据访问只走 `platform-db`）。
async fn build_config_service(
    config: &DeployConfig,
) -> Result<Arc<platform_config::ConfigService>, Failure> {
    // 数据访问走 `platform-db` 的租户作用域入口（**不得**直连池）。
    let tenant_db =
        platform_db::TenantDb::connect(&config.database_url, platform_db::DbOptions::default())
            .await
            .map_err(|err| Failure::Runtime(format!("数据库连接串非法：{err}")))?;

    let registry =
        platform_config::ConfigRegistry::from_manifest_root(Path::new(&config.manifest_root))
            .map_err(|err| Failure::Runtime(format!("配置键注册表加载失败：{err}")))?;
    if registry.is_empty() {
        return Err(Failure::Runtime(
            "配置键注册表为空：manifest 根目录下没有找到任何 config 段（检查 BASE_MANIFEST_ROOT）"
                .to_string(),
        ));
    }

    Ok(Arc::new(platform_config::ConfigService::new(
        tenant_db,
        Arc::new(registry),
    )))
}

/// 业务模块路由的**认证层**（装配层的职责）。
///
/// # 为什么必须在装配层
///
/// 业务模块**不依赖** `platform-iam` / `platform-rbac`（AGENTS.md 硬规则 2）——
/// 它只认 `platform-core` 的 `PermissionChecker`，判定实现由**平台通过请求扩展注入**。
/// 所以「验令牌 → 建上下文 → 注入判定器」只能在这里做。
///
/// # 这不是可选的
///
/// 漏了它，`require_permission` 拿不到用户 → **401**（fail closed），
/// 而单测里是手动注入上下文的，**测不出来**（REQ-011 的教训：单测绿 ≠ 能用）。
#[derive(Clone)]
struct ModuleAuthState {
    /// 令牌校验（未配置 IAM 时为 `None` → 一律 401）。
    iam: Option<Arc<platform_iam::service::IamService>>,
    /// 权限判定（字段级权限也用它）。
    checker: Arc<dyn PermissionChecker>,
    /// 判定缓存刷新（授权在下一个请求即生效）。
    permissions: Arc<dyn PermissionRefresher>,
}

/// 业务模块路由的认证中间件：验令牌 → 建立租户/用户上下文 → 注入判定器。
async fn authenticate_module(
    State(auth): State<ModuleAuthState>,
    mut request: Request,
    next: Next,
) -> Response {
    let instance = request
        .extensions()
        .get::<axum::extract::OriginalUri>()
        .map(|uri| uri.0.path().to_string())
        .unwrap_or_else(|| request.uri().path().to_string());
    let mut ctx = request
        .extensions()
        .get::<RequestContext>()
        .cloned()
        .unwrap_or_else(RequestContext::new);

    let Some(iam) = &auth.iam else {
        return platform_core::problem::problem_response(
            &platform_core::problem::ProblemDetails::unauthenticated(&ctx, &instance),
        );
    };
    let Some(token) = bearer_token(request.headers()) else {
        return platform_core::problem::problem_response(
            &platform_core::problem::ProblemDetails::unauthenticated(&ctx, &instance),
        );
    };
    let Ok(claims) = iam.verify_access_token(&token) else {
        return platform_core::problem::problem_response(
            &platform_core::problem::ProblemDetails::unauthenticated(&ctx, &instance),
        );
    };

    // 请求头租户优先；与令牌租户不一致 → 404（不泄露资源存在性，契约 C3）。
    if let Some(tenant) = header_value(request.headers(), "x-tenant-id") {
        ctx = ctx.with_tenant(tenant);
    }
    match ctx.tenant_id() {
        Some(tenant) if tenant != claims.tenant_id => {
            return platform_core::problem::problem_response(
                &platform_core::problem::ProblemDetails::not_found(&ctx, &instance, "resource"),
            );
        }
        Some(_) => {}
        None => ctx = ctx.with_tenant(claims.tenant_id.clone()),
    }
    ctx = ctx.with_user(claims.subject.clone());

    if auth.permissions.ensure_fresh(&ctx).await.is_err() {
        return platform_core::problem::problem_response(
            &platform_core::problem::ProblemDetails::from_context(
                platform_core::problem::CODE_INTERNAL_ERROR,
                platform_core::titles::title_of_code(platform_core::problem::CODE_INTERNAL_ERROR),
                StatusCode::INTERNAL_SERVER_ERROR.as_u16(),
                "the permission cache could not be refreshed",
                &ctx,
                &instance,
                None,
            ),
        );
    }

    request.extensions_mut().insert(ctx);
    request.extensions_mut().insert(auth.checker.clone());
    next.run(request).await
}

/// `Authorization: Bearer <token>`。
fn bearer_token(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let trimmed = raw.trim();
    let token = trimmed
        .strip_prefix("Bearer ")
        .or_else(|| trimmed.strip_prefix("bearer "))?
        .trim();
    (!token.is_empty()).then(|| token.to_string())
}

/// 读一个请求头（去空白；空值视为没有）。
fn header_value(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// 读入 **阶段 1 + 阶段 2** 都通过的实体元数据注册表。
///
/// 失败即 fail-fast：元数据错了前端会渲染出错的表单，而这在启动时就能知道
/// （与 REQ-010 的 config 段同源 —— **告警就是静默放行的一种**）。
fn load_schema_registry(manifest_root: &str) -> Result<SchemaRegistry, Failure> {
    SchemaRegistry::from_manifest_root(Path::new(manifest_root)).map_err(|error| {
        Failure::Runtime(format!(
            "实体元数据注册表不成立，进程退出（fail-fast）：\n{error}\n  \
             提示：阶段 1 的问题在 manifest 的 schema 段本身（类型 / 键名 / 重复 / api 路径）；\
             阶段 2 的问题需要全局上下文（权限点是否已登记、reference 指向的实体是否存在）。"
        ))
    })
}

/// 没配 IAM 时的令牌校验：**一律拒绝**（fail closed）。
struct RejectAllTokens;

impl platform_config::http::TokenVerifier for RejectAllTokens {
    fn verify(
        &self,
        _token: &str,
    ) -> Result<platform_config::http::VerifiedToken, platform_config::ConfigError> {
        Err(platform_config::ConfigError::Unauthenticated)
    }
}

/// 没配 IAM 时的权限判定：**一律拒绝**（fail closed）。
struct DenyAllPermissions;

impl PermissionChecker for DenyAllPermissions {
    fn has(&self, _ctx: &RequestContext, _permission: &str) -> bool {
        false
    }

    fn scope(&self, _ctx: &RequestContext, _scope: DataScope) -> ScopeFilter {
        ScopeFilter::All
    }

    fn effective_scope(&self, _ctx: &RequestContext, _permission: &str) -> ScopeFilter {
        ScopeFilter::All
    }

    fn condition(&self, _ctx: &RequestContext, _permission: &str) -> Option<CompiledCondition> {
        None
    }
}

impl PermissionRefresher for DenyAllPermissions {
    fn ensure_fresh<'a>(
        &'a self,
        _ctx: &'a RequestContext,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

/// IAM 的令牌校验适配器（只转发验签，不重写语义）。
struct ConfigIamTokenVerifier {
    inner: Arc<platform_iam::service::IamService>,
}

impl ConfigIamTokenVerifier {
    fn new(inner: Arc<platform_iam::service::IamService>) -> Self {
        Self { inner }
    }
}

/// 没配 IAM 时元数据接口的令牌校验：**一律拒绝**（fail closed）。
struct RejectAllSchemaTokens;

impl platform_schema::TokenVerifier for RejectAllSchemaTokens {
    fn verify(
        &self,
        _token: &str,
    ) -> Result<platform_schema::VerifiedToken, platform_schema::AuthError> {
        Err(platform_schema::AuthError)
    }
}

/// IAM 的令牌校验适配器（元数据接口用；只转发验签，不重写语义）。
struct SchemaIamTokenVerifier {
    inner: Arc<platform_iam::service::IamService>,
}

impl SchemaIamTokenVerifier {
    fn new(inner: Arc<platform_iam::service::IamService>) -> Self {
        Self { inner }
    }
}

impl platform_schema::TokenVerifier for SchemaIamTokenVerifier {
    fn verify(
        &self,
        token: &str,
    ) -> Result<platform_schema::VerifiedToken, platform_schema::AuthError> {
        let claims = self
            .inner
            .verify_access_token(token)
            .map_err(|_| platform_schema::AuthError)?;
        Ok(platform_schema::VerifiedToken {
            user_id: claims.subject,
            tenant_id: claims.tenant_id,
        })
    }
}

impl platform_config::http::TokenVerifier for ConfigIamTokenVerifier {
    fn verify(
        &self,
        token: &str,
    ) -> Result<platform_config::http::VerifiedToken, platform_config::ConfigError> {
        let claims = self
            .inner
            .verify_access_token(token)
            .map_err(|_| platform_config::ConfigError::Unauthenticated)?;
        Ok(platform_config::http::VerifiedToken {
            user_id: claims.subject,
            tenant_id: claims.tenant_id,
        })
    }
}

/// **权限点注册表的双向对账**：manifest ↔ 库。
///
/// 不一致 → **启动失败**（退出码非 0），逐条列出差异。
///
/// 为什么不是告警：权限点缺失时角色授了也判不出来，表现为「配了权限却不生效」——
/// 排查成本极高，且容易被误判成业务 bug。告警 = 静默放行的一种。
async fn reconcile_permissions(
    config: &DeployConfig,
    state: &Arc<platform_rbac::http::RbacState>,
) -> Result<(), Failure> {
    let manifest_permissions =
        platform_rbac::collect_manifest_permissions(std::path::Path::new(&config.manifest_root))
            .map_err(|err| Failure::Runtime(format!("权限点注册表对账失败：{err}")))?;

    platform_rbac::registry::require_consistent(state.service.store(), &manifest_permissions)
        .await
        .map_err(|err| {
            Failure::Runtime(format!(
                "✗ 权限点注册表与数据库不一致，进程退出（fail-fast）：\n{err}\n  \
                 提示：权限点由**迁移**写入（见 migrations/ 下的权限点种子迁移），\
                 manifest 变更要同时改 manifest 与迁移。"
            ))
        })?;
    Ok(())
}

/// 执行租户作用域策略的生成 / 校验。
///
/// 部署期用（镜像里没有 cargo，但策略必须能落地）。
/// 连接串用**迁移（管理员）连接** —— 建策略需要表的属主权限。
async fn run_tenant_policies(check: bool, manifest_root: Option<String>) -> Result<(), Failure> {
    let config = load_config()?;

    // 🔑 REQ-019（AC-S-037）：**先**初始化 OpenTelemetry，**再**初始化日志
    // —— 日志的 subscriber 要挂 OTel 的 span 层（顺序不可换）。
    //
    // ⚠️ `guard` 必须活到进程结束 —— 提前 drop 会让批量导出器停止，
    // 最后一批 span 丢失。
    //
    // ⚠️ 失败**不影响启动**：`init_otel` 内部只 warn，返回 disabled guard。
    // 可观测性是**旁路**，不能成为启动失败的原因（D339）。
    let _otel_guard = platform_observability::otel::init_otel(
        &platform_observability::otel::OtelConfig::from_env(),
    );
    init_tracing(&config.log_level, _otel_guard.provider());

    let root = manifest_root.unwrap_or_else(|| config.manifest_root.clone());
    policies::run(&root, &config.database_url, check)
        .await
        .map_err(|err| Failure::Runtime(format!("{err:#}")))
}

/// 执行迁移子命令。
async fn run_migrate(action: MigrateAction) -> Result<(), Failure> {
    let config = load_config()?;

    // 🔑 REQ-019（AC-S-037）：**先**初始化 OpenTelemetry，**再**初始化日志
    // —— 日志的 subscriber 要挂 OTel 的 span 层（顺序不可换）。
    //
    // ⚠️ `guard` 必须活到进程结束 —— 提前 drop 会让批量导出器停止，
    // 最后一批 span 丢失。
    //
    // ⚠️ 失败**不影响启动**：`init_otel` 内部只 warn，返回 disabled guard。
    // 可观测性是**旁路**，不能成为启动失败的原因（D339）。
    let _otel_guard = platform_observability::otel::init_otel(
        &platform_observability::otel::OtelConfig::from_env(),
    );
    init_tracing(&config.log_level, _otel_guard.provider());

    let migrator = load_migrator(&config.migrations_dir).await?;
    let pool = db::migration_pool(&config.database_url)
        .await
        .map_err(|err| Failure::Runtime(format!("数据库连接串非法：{err}")))?;

    match action {
        MigrateAction::Up => {
            let applied = migrate::migrate_up(&pool, &migrator).await?;
            if applied.is_empty() {
                println!("迁移：没有待应用的迁移");
            } else {
                println!("迁移：已应用版本 {applied:?}");
            }

            // ⚠️ **模块迁移**（`modules/*/migrations`）—— 平台的 `migrations/` 只含平台表。
            // 不应用的话 `/api/leave/*` 等模块端点会 500（relation "... " does not exist）。
            // 与平台迁移同命令、同连接（超管），部署侧的 migrate Job 不需要改。
            let module_applied =
                migrate::migrate_up_modules(&pool, std::path::Path::new(&config.manifest_root))
                    .await?;
            if module_applied.is_empty() {
                println!("模块迁移：没有待应用的迁移");
            } else {
                println!("模块迁移：已应用 {module_applied:?}");
            }
        }
        MigrateAction::Down { target } => {
            let reverted = migrate::migrate_down(&pool, &migrator, target).await?;
            if reverted.is_empty() {
                println!("迁移：目标版本 {target} 之上没有可回滚的迁移");
            } else {
                println!("迁移：已回滚版本 {reverted:?} → 目标版本 {target}");
            }
        }
        MigrateAction::Status => {
            let status = migrate::migration_status(&pool, &migrator).await?;
            println!("已应用：{:?}", status.applied);
            println!("待应用：{:?}", status.pending);
            println!("不可逆（无配套 down）：{:?}", status.irreversible);
        }
    }
    Ok(())
}

/// liveness：进程活着就返回 200，不查数据库。
async fn live() -> Json<serde_json::Value> {
    let ctx = RequestContext::new();
    Json(serde_json::json!({
        "status": "alive",
        "version": platform_core::VERSION,
        "traceId": ctx.trace_id(),
    }))
}

/// readiness：数据库连通 **且** 迁移已应用才返回 200。
async fn ready(State(state): State<Arc<AppState>>) -> Response {
    let ctx = RequestContext::new();
    let readiness = health::check_readiness(&state.pool, &state.migrator).await;

    // 🔑 REQ-019（AC-S-038）：**限流表**也要可达 —— 但**只在限流启用时**。
    //
    // ⚠️ 为什么「只在启用时」：关闭限流的部署不该因为限流表问题而不就绪
    // （否则「没启用」反而更脆弱 —— 这是 AC-S-038 步骤 4 的判据）。
    //
    // ⚠️ 用 sentinel 租户（`_probe`）做**只读**查询：
    // `TenantQuery` 必须有租户，而就绪探针没有真实租户上下文。
    // 只 SELECT 不 INSERT → 不污染任何真实租户的计数。
    // ⚠️ 逻辑抽在 `platform_observability::http::rate_limit_readiness`
    // —— 那样才有测试能覆盖它（bin crate 的函数测不着）。
    let probe_ctx = RequestContext::new().with_tenant("_probe");
    let rate_limit_slot: Option<Arc<_>> = state.rate_limit.get().cloned().flatten();
    let rate_limit_ok: Option<bool> =
        platform_observability::http::rate_limit_readiness(&rate_limit_slot, &probe_ctx).await;

    // ⚠️ 判定逻辑在 `platform_observability`（F5 的处置）：那段原先内联在这里，
    // 而 bin crate 的函数测试够不着 → 503 分支一行都没被测过。
    // 现在 main 与测试**调同一个函数**。
    let rate_limit_outcome =
        platform_observability::http::readiness_rate_limit_outcome(rate_limit_ok);

    if readiness.is_ready() && rate_limit_outcome.is_ok() {
        let mut body = serde_json::json!({
            "status": "ready",
            "environment": state.environment.as_str(),
            "version": platform_core::VERSION,
            "appliedMigrations": readiness.applied,
            "traceId": ctx.trace_id(),
            "checks": {
                "database": "ok",
            },
        });
        // `Ok(Some((key, value)))` → 往 checks 里加一项（步骤 1）。
        if let Ok(Some((key, value))) = rate_limit_outcome {
            body["checks"][key] = serde_json::Value::from(value);
        }
        return Json(body).into_response();
    }

    // 限流存储不可达 → 503，且**明确指出**是限流存储（不是笼统的数据库错误）。
    if let Err(code) = rate_limit_outcome {
        tracing::warn!(
            code = code,
            "readiness 未通过：限流存储不可达（面向用户的中文文案由前端按 code 渲染）"
        );
        let problem = ProblemDetails {
            kind: format!(
                "https://errors.base.example/{}",
                platform_core::problem::kebab_case(code)
            ),
            title: platform_core::titles::title_of_code(code).to_string(),
            status: StatusCode::SERVICE_UNAVAILABLE.as_u16(),
            // ⚠️ detail 不含表名 / SQL（不泄露实现细节）。
            detail: "the rate limit store is unavailable".to_string(),
            instance: "/health/ready".to_string(),
            code: code.to_string(),
            trace_id: ctx.trace_id().to_string(),
        };
        return (StatusCode::SERVICE_UNAVAILABLE, Json(problem)).into_response();
    }

    let code = readiness.error_code.unwrap_or(health::CODE_DB_UNAVAILABLE);
    let detail = readiness.detail.clone().unwrap_or_default();
    // `detail` 是面向开发者的英文描述（契约 C6），面向用户的中文文案由前端按 `code` 渲染；
    // 运维视角的中文说明放在**日志**里。
    tracing::warn!(
        code = code,
        detail = %detail,
        pending = ?readiness.pending,
        dirty = ?readiness.dirty,
        "readiness 未通过：数据库不可达或迁移未应用（面向用户的中文文案由前端按 code 渲染）"
    );
    let problem = ProblemDetails {
        kind: "https://errors.base.example/service-not-ready".to_string(),
        // `title` 的唯一来源是 `TITLES`（D113）—— 响应体不得出现中文。
        title: platform_core::titles::title_of_code(code).to_string(),
        status: StatusCode::SERVICE_UNAVAILABLE.as_u16(),
        detail,
        instance: "/health/ready".to_string(),
        code: code.to_string(),
        trace_id: ctx.trace_id().to_string(),
    };
    (StatusCode::SERVICE_UNAVAILABLE, Json(problem)).into_response()
}

/// 静态资源回落：配置了静态目录就托管前端，否则 404。
async fn static_fallback(State(state): State<Arc<AppState>>, uri: Uri) -> Response {
    match &state.static_root {
        Some(root) => static_files::serve(root, &uri).await,
        None => (
            StatusCode::NOT_FOUND,
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            "404 Not Found",
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // 测试断言的是「没有 RUST_LOG 时的默认形态」，所以用不受环境影响的入口。
    use platform_core::log_filter_ignoring_env;
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    /// 把格式化后的日志写进内存缓冲（用来断言过滤器有没有命中）。
    #[derive(Clone, Default)]
    struct BufWriter(Arc<Mutex<Vec<u8>>>);

    impl Write for BufWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("日志缓冲锁 poisoned").write(buf)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            self.0.lock().expect("日志缓冲锁 poisoned").flush()
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for BufWriter {
        type Writer = BufWriter;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    /// 用给定过滤器捕获 `emit` 产生的日志，返回格式化后的文本。
    fn capture_logs(filter: tracing_subscriber::EnvFilter, emit: impl FnOnce()) -> String {
        let buf = BufWriter::default();
        let subscriber = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .with_writer(buf.clone())
            .finish();
        tracing::subscriber::with_default(subscriber, emit);
        let bytes = buf.0.lock().expect("日志缓冲锁 poisoned").clone();
        String::from_utf8(bytes).expect("日志是 UTF-8")
    }

    #[test]
    fn cli_defaults_to_serve() {
        let cli = Cli::parse_from(["base"]);
        assert!(cli.command.is_none());
    }

    #[test]
    fn migrate_up_parses() {
        let cli = Cli::parse_from(["base", "migrate", "up"]);
        assert!(matches!(
            cli.command,
            Some(Command::Migrate {
                action: MigrateAction::Up
            })
        ));
    }

    #[test]
    fn migrate_down_requires_target() {
        let cli = Cli::parse_from(["base", "migrate", "down", "--target", "0"]);
        let Some(Command::Migrate {
            action: MigrateAction::Down { target },
        }) = cli.command
        else {
            panic!("应当解析为 migrate down");
        };
        assert_eq!(target, 0);
    }

    #[test]
    fn healthcheck_url_can_be_overridden() {
        let cli = Cli::parse_from([
            "base",
            "healthcheck",
            "--url",
            "http://127.0.0.1:9/health/live",
        ]);
        assert!(matches!(cli.command, Some(Command::Healthcheck { .. })));
    }

    #[test]
    fn migrate_down_without_target_is_rejected() {
        assert!(Cli::try_parse_from(["base", "migrate", "down"]).is_err());
    }

    /// **守护测试**：`platform_config` 的 WARN 经过**生产的**过滤器后仍会输出。
    ///
    /// REQ-010 QA 抓到的 HIGH：默认部署（`BASE_LOG_LEVEL=info`、无 `RUST_LOG`）下
    /// `platform_config::*` 的 WARN 被静默丢弃 —— 旧过滤器只给
    /// `["base", "platform_server"]` 生成 directive。
    ///
    /// ⚠️ 这里用的是 `log_filter_ignoring_env` —— 它构造的 directive 集合与
    /// **没有 `RUST_LOG` 时** `init_tracing` 走的 `log_filter` **完全相同**
    /// （生产入口 `log_filter` 会优先读 `RUST_LOG`；本测试断言的是「默认部署形态」，
    /// 所以必须用不受环境影响的入口，见 [D91]）。
    ///
    /// 关键点是**不再是自定义 `EnvFilter`** —— 本 bug 正是靠「测试自己放行」藏住的。
    #[test]
    fn log_filter_captures_platform_config_warn() {
        let out = capture_logs(log_filter_ignoring_env("info"), || {
            // 与 `platform-config/src/resolver.rs:280` 同一条事件（同 target、同文案）。
            tracing::warn!(
                target: "platform_config::resolver",
                flag = "newinvoice",
                "the feature flag is not registered; returning disabled (fail closed)"
            );
        });
        assert!(
            out.contains("the feature flag is not registered"),
            "生产过滤器吞掉了 platform_config 的 WARN（默认部署会静默）：{out}"
        );
    }

    /// 根因判据：**将来新增的 crate 不需要改任何清单**也能出日志。
    ///
    /// 旧实现（逐个列 target）在这条上必然失败 —— 这正是本 bug 的形态。
    #[test]
    fn log_filter_covers_a_crate_that_nobody_listed() {
        let out = capture_logs(log_filter_ignoring_env("info"), || {
            tracing::warn!(target: "some_future_crate::module", "未来某个 crate 的日志");
        });
        assert!(
            out.contains("未来某个 crate 的日志"),
            "全局默认级别没覆盖未列出的 crate：{out}"
        );
    }

    /// `BASE_LOG_LEVEL=error` 时 info 要被挡掉，error 要留下（级别开关仍然生效）。
    #[test]
    fn log_filter_respects_the_configured_level() {
        let out = capture_logs(log_filter_ignoring_env("error"), || {
            tracing::info!(target: "platform_config::resolver", "不该出现的 info 日志");
            tracing::error!(target: "platform_config::resolver", "该出现的 error 日志");
        });
        assert!(!out.contains("不该出现的 info 日志"), "级别没生效：{out}");
        assert!(
            out.contains("该出现的 error 日志"),
            "error 日志被丢了：{out}"
        );
    }
}
