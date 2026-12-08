//! 应用配置的 HTTP 端点（可选 feature `http`）。
//!
//! 契约：§9.6（查询）、§9.7（写入）。
//!
//! # 认证与权限不在这里
//!
//! 装配层负责验签/令牌、租户解析与权限判定，然后把 [`Caller`] 放进请求扩展。
//! 本模块只消费它：没有 `Caller` 一律 401，不从 query/header 猜身份。
//!
//! # 路由
//!
//! | 方法 | 路径 | 用途 |
//! |---|---|---|
//! | GET | `/api/config/apps/{app_id}` | 租户级有效值 |
//! | GET | `/api/config/apps/{app_id}/users/{user_id}` | 用户级有效值 |
//! | PUT | `/api/config/apps/{app_id}` | 写入（scope 由 body 指定） |

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use platform_core::context::RequestContext;
use platform_core::extension::audit::{AuditEvent as CoreAuditEvent, AuditSink};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app_config::{AppConfigService, ConfigTarget, EffectiveConfig};
use crate::app_token::AppPrincipal;
use crate::config::ConfigScope;
use crate::events::{EventBus, EventType};

pub use crate::gateway::Caller;

/// 配置读写的授权策略（由装配层提供）。
///
/// 契约 §9：读写分别对应 `<module>:config:read` / `<module>:config:write`；
/// 但**用户改自己的配置不需要额外权限点** —— 这条规则依赖 body 里的 scope，
/// 中间件拦不住，所以判定放在这里，由装配层按平台权限器实现。
pub trait ConfigAuthorizer: Send + Sync {
    /// 能否读该应用的配置（含管理员视角的用户级配置）。
    fn may_read(&self, caller: &Caller, app_id: &str) -> bool;
    /// 能否以 `scope` 写。
    ///
    /// `target_user` 是**实际写入对象**（`user` 层时由 body 的 `userId` 或调用者自身决定）。
    /// 实现方必须比对它与 `caller.user_id`：仅凭 `scope == user` 就放行，
    /// 等于允许任何人改别人的配置。
    fn may_write(
        &self,
        caller: &Caller,
        app_id: &str,
        scope: ConfigScope,
        target_user: Option<&str>,
    ) -> bool;
}

/// Router 状态。
#[derive(Clone)]
pub struct AppConfigState {
    /// 配置服务。
    pub service: Arc<AppConfigService>,
    /// 事件总线；注入后写入成功会通知模块。
    pub bus: Option<Arc<EventBus>>,
    /// 授权策略；未注入时不额外判权（由装配层中间件保证）。
    pub authorizer: Option<Arc<dyn ConfigAuthorizer>>,
    /// 审计 sink；注入后写入成功会落一条 `config.update` / `user.config.update`。
    pub audit: Option<Arc<dyn AuditSink>>,
    /// 持久化存储；注入后写入**先落库再生效**（未注入时退化为纯内存）。
    pub store: Option<Arc<crate::app_config_store::PgExternalConfigStore>>,
}

impl AppConfigState {
    /// 构造。
    pub fn new(service: Arc<AppConfigService>) -> Self {
        Self {
            service,
            bus: None,
            authorizer: None,
            audit: None,
            store: None,
        }
    }

    /// 注入持久化存储：写配置时先落库，成功后才改内存。
    pub fn with_store(
        mut self,
        store: Arc<crate::app_config_store::PgExternalConfigStore>,
    ) -> Self {
        self.store = Some(store);
        self
    }

    /// 注入事件总线：写入成功自动发 `config.changed` / `config.user.changed`。
    pub fn with_bus(mut self, bus: Arc<EventBus>) -> Self {
        self.bus = Some(bus);
        self
    }

    /// 注入授权策略。
    pub fn with_authorizer(mut self, authorizer: Arc<dyn ConfigAuthorizer>) -> Self {
        self.authorizer = Some(authorizer);
        self
    }

    /// 注入审计 sink（契约 §10：配置变更必须进审计）。
    pub fn with_audit_sink(mut self, sink: Arc<dyn AuditSink>) -> Self {
        self.audit = Some(sink);
        self
    }

    /// 鉴权失败时的响应（未注入策略则不拦）。
    fn read_denied(&self, caller: &Caller, app_id: &str) -> Option<Response> {
        let authorizer = self.authorizer.as_ref()?;
        if authorizer.may_read(caller, app_id) {
            None
        } else {
            Some(problem(
                StatusCode::FORBIDDEN,
                "INSUFFICIENT_PERMISSION",
                format!("missing {app_id}:config:read"),
            ))
        }
    }

    /// 写入鉴权（未注入策略则不拦）。
    fn write_denied(
        &self,
        caller: &Caller,
        app_id: &str,
        scope: ConfigScope,
        target_user: Option<&str>,
    ) -> Option<Response> {
        let authorizer = self.authorizer.as_ref()?;
        if authorizer.may_write(caller, app_id, scope, target_user) {
            None
        } else {
            Some(problem(
                StatusCode::FORBIDDEN,
                "INSUFFICIENT_PERMISSION",
                format!("missing {app_id}:config:write"),
            ))
        }
    }
}

/// 构造路由。
pub fn router(state: AppConfigState) -> Router {
    Router::new()
        .route(
            "/api/config/apps/{app_id}",
            get(get_effective).put(put_entries),
        )
        .route(
            "/api/config/apps/{app_id}/users/{user_id}",
            get(get_user_effective),
        )
        // 变更历史与回滚（契约 §9.7）。
        .route("/api/config/apps/{app_id}/history", get(list_history))
        .route("/api/config/apps/{app_id}/rollback", post(rollback))
        // 导出 / 导入（契约 §9.9；用户层禁止导出）。
        .route("/api/config/apps/{app_id}/export", get(export_config))
        .route("/api/config/apps/{app_id}/import", post(import_config))
        .with_state(state)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EffectiveQuery {
    #[serde(default)]
    scope: Option<String>,
    /// 服务令牌读取时必填；用户令牌读取时忽略（租户从令牌取）。
    #[serde(default)]
    tenant_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WriteBody {
    scope: String,
    #[serde(default)]
    tenant_id: Option<String>,
    #[serde(default)]
    user_id: Option<String>,
    entries: Vec<Entry>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    key: String,
    value: Value,
}

async fn get_effective(
    State(state): State<AppConfigState>,
    Path(app_id): Path<String>,
    Query(query): Query<EffectiveQuery>,
    headers: HeaderMap,
    caller: Option<Extension<Caller>>,
    principal: Option<Extension<AppPrincipal>>,
) -> Response {
    if query.scope.as_deref().is_some_and(|s| s != "effective") {
        return problem(
            StatusCode::BAD_REQUEST,
            "INVALID_SCOPE",
            "only scope=effective is supported",
        );
    }

    // 契约 §9.6/§9.12：这个接口本来是**服务间**的（模块后端读租户级有效值）。
    // 平台自己的管理页也用用户令牌读，所以两种身份都接受 —— 区别只在租户从哪来。
    let tenant = match (&caller, &principal) {
        (Some(Extension(caller)), _) => {
            if let Some(response) = state.read_denied(caller, &app_id) {
                return response;
            }
            caller.tenant_id.clone()
        }
        (None, Some(_)) => match query.tenant_id.clone() {
            Some(tenant) if !tenant.trim().is_empty() => tenant,
            _ => {
                return problem(
                    StatusCode::BAD_REQUEST,
                    "CONFIG_TARGET_INVALID",
                    "tenantId is required for service-token reads",
                );
            }
        },
        (None, None) => return unauthorized(),
    };

    let target = ConfigTarget::new(app_id, tenant);
    let config = state.service.effective(&target);
    let etag = config_etag(&config);
    if not_modified(&headers, &etag) {
        return (StatusCode::NOT_MODIFIED, [("etag", etag)]).into_response();
    }
    let ttl = config.ttl.as_secs();
    (
        StatusCode::OK,
        [
            ("etag", etag.clone()),
            ("cache-control", format!("private, max-age={ttl}")),
            ("x-base-config-ttl", ttl.to_string()),
        ],
        Json(config_json(config, &etag)),
    )
        .into_response()
}

async fn get_user_effective(
    State(state): State<AppConfigState>,
    Path((app_id, user_id)): Path<(String, String)>,
    Query(query): Query<EffectiveQuery>,
    headers: HeaderMap,
    caller: Option<Extension<Caller>>,
    principal: Option<Extension<AppPrincipal>>,
) -> Response {
    let tenant = match (&caller, &principal) {
        (Some(Extension(caller)), _) => {
            // 读自己不需要权限点；读别人要有读权限。
            let reading_self = caller.user_id.as_deref() == Some(user_id.as_str());
            if !reading_self {
                if let Some(response) = state.read_denied(caller, &app_id) {
                    return response;
                }
            }
            caller.tenant_id.clone()
        }
        (None, Some(_)) => match query.tenant_id.clone() {
            Some(tenant) if !tenant.trim().is_empty() => tenant,
            _ => {
                return problem(
                    StatusCode::BAD_REQUEST,
                    "CONFIG_TARGET_INVALID",
                    "tenantId is required for service-token reads",
                );
            }
        },
        (None, None) => return unauthorized(),
    };

    let target = ConfigTarget::new(app_id, tenant).with_user(user_id);
    let config = state.service.effective(&target);
    let etag = config_etag(&config);
    if not_modified(&headers, &etag) {
        return (StatusCode::NOT_MODIFIED, [("etag", etag)]).into_response();
    }
    let ttl = config.ttl.as_secs();
    (
        StatusCode::OK,
        [
            ("etag", etag.clone()),
            ("cache-control", format!("private, max-age={ttl}")),
            ("x-base-config-ttl", ttl.to_string()),
        ],
        Json(config_json(config, &etag)),
    )
        .into_response()
}

async fn put_entries(
    State(state): State<AppConfigState>,
    Path(app_id): Path<String>,
    caller: Option<Extension<Caller>>,
    Json(body): Json<WriteBody>,
) -> Response {
    // 契约 §9.7：写入只经平台 UI / 平台管理 API（用户令牌）。
    // 服务令牌是只读的身份，写配置会绕过管理面的审计与权限。
    let Some(Extension(caller)) = caller else {
        return problem(
            StatusCode::FORBIDDEN,
            "INSUFFICIENT_PERMISSION",
            "service tokens cannot write configuration",
        );
    };

    let scope = match body.scope.as_str() {
        "platform" => ConfigScope::Platform,
        "tenant" => ConfigScope::Tenant,
        "user" => ConfigScope::User,
        other => {
            return problem(
                StatusCode::BAD_REQUEST,
                "CONFIG_SCOPE_NOT_ALLOWED",
                format!("unknown scope {other}"),
            );
        }
    };

    // 租户只能来自认证上下文；body 的 tenantId 只允许与之一致（防越权）。
    if body
        .tenant_id
        .as_deref()
        .is_some_and(|tenant| tenant != caller.tenant_id)
    {
        return problem(
            StatusCode::FORBIDDEN,
            "INSUFFICIENT_PERMISSION",
            "tenant mismatch",
        );
    }

    let mut target = ConfigTarget::new(app_id, caller.tenant_id.clone());
    if scope == ConfigScope::User {
        let Some(user) = body.user_id.clone().or(caller.user_id.clone()) else {
            return problem(
                StatusCode::BAD_REQUEST,
                "CONFIG_TARGET_INVALID",
                "user scope requires a user",
            );
        };
        target = target.with_user(user);
    }

    // 鉴权要在**目标用户确定之后**做：user 层可以由 body 指定他人。
    if let Some(response) = state.write_denied(
        &caller,
        target.app_id.as_str(),
        scope,
        target.user_id.as_deref(),
    ) {
        return response;
    }

    let entries: Vec<(String, Value)> = body
        .entries
        .into_iter()
        .map(|entry| (entry.key, entry.value))
        .collect();

    // 先校验（键/类型/scope），再落库，最后才改内存 —— 库写失败时内存不变，
    // 不会出现「接口报错但配置已经改了」。
    let keys = match state.service.validate_write(&target, scope, &entries) {
        Ok(keys) => keys,
        Err(err) => return problem(StatusCode::BAD_REQUEST, err.code, err.message),
    };

    if let Some(store) = &state.store {
        let ctx = RequestContext::new().with_tenant(caller.tenant_id.clone());
        // 变更历史（与写入**同一事务**，见 store::upsert_with_history）。
        let before = serde_json::Value::Object(
            state
                .service
                .layer_values(&target, scope, &keys)
                .into_iter()
                .collect(),
        );
        let after = serde_json::Value::Object(
            entries
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        );
        let history = crate::app_config_store::HistoryWrite {
            revision: i64::try_from(state.service.revision().saturating_add(1))
                .unwrap_or(i64::MAX),
            changed_keys: keys.clone(),
            before,
            after,
            actor_id: caller.user_id.clone().unwrap_or_default(),
        };
        if let Err(error) = store
            .upsert_with_history(
                &ctx,
                scope,
                target.app_id.as_str(),
                target.user_id.as_deref(),
                &entries,
                Some(&history),
            )
            .await
        {
            return problem(
                StatusCode::INTERNAL_SERVER_ERROR,
                "CONFIG_PERSIST_FAILED",
                format!("配置未保存（持久化失败）：{error}"),
            );
        }
    }

    let change = match state.service.apply_write(&target, scope, &entries, keys) {
        Ok(change) => change,
        Err(err) => return problem(StatusCode::BAD_REQUEST, err.code, err.message),
    };
    // 多实例：广播变更，让其它实例清掉自己的缓存（TD-096）。
    if let Some(store) = &state.store {
        store.notify_change(&target.app_id).await;
    }
    {
        {
            // 契约 §10 + D157：变更必须进审计；写不进去就不能假装成功。
            // 配置已经生效（存储层无事务回滚），所以只能报 500 并说清楚。
            if let Some(sink) = &state.audit {
                if let Err(error) = record_config_audit(sink.as_ref(), &change).await {
                    return problem(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "AUDIT_SINK_UNAVAILABLE",
                        format!("配置已保存，但审计写入失败：{error}"),
                    );
                }
            }
            if let Some(bus) = &state.bus {
                let kind = if change.scope == ConfigScope::User {
                    EventType::ConfigUserChanged
                } else {
                    EventType::ConfigChanged
                };
                bus.emit(
                    &change.target.app_id,
                    kind,
                    Some(change.scope.as_str()),
                    Some(&change.target.tenant_id),
                    change.target.user_id.as_deref(),
                    Some(&change.revision.to_string()),
                    change.changed_keys.clone(),
                    None,
                    now_utc(),
                );
            }
            (
                StatusCode::OK,
                Json(json!({
                    "revision": change.revision,
                    "scope": change.scope.as_str(),
                    "changedKeys": change.changed_keys,
                })),
            )
                .into_response()
        }
    }
}

/// 回滚请求体。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RollbackBody {
    /// 要撤销的那条历史（`GET .../history` 返回的 `id`）。
    history_id: i64,
}

/// 变更历史（新的在前）。只允许用户令牌；需要 `<appId>:config:read`。
async fn list_history(
    State(state): State<AppConfigState>,
    Path(app_id): Path<String>,
    Query(query): Query<std::collections::HashMap<String, String>>,
    caller: Option<Extension<Caller>>,
) -> Response {
    let Some(Extension(caller)) = caller else {
        return problem(
            StatusCode::FORBIDDEN,
            "INSUFFICIENT_PERMISSION",
            "service tokens cannot read configuration history",
        );
    };
    if let Some(response) = state.read_denied(&caller, &app_id) {
        return response;
    }
    let Some(store) = &state.store else {
        return problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "CONFIG_HISTORY_UNAVAILABLE",
            "configuration history is not configured in this deployment",
        );
    };
    let limit = query
        .get("limit")
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(50)
        .clamp(1, 200);
    let ctx = RequestContext::new().with_tenant(caller.tenant_id.clone());
    match store.list_history(&ctx, &app_id, limit).await {
        Ok(rows) => Json(json!({ "items": rows })).into_response(),
        Err(error) => problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "CONFIG_HISTORY_UNAVAILABLE",
            format!("configuration history could not be read: {error}"),
        ),
    }
}

/// 撤销一条历史变更（把当时涉及键的**旧值**写回去）。
async fn rollback(
    State(state): State<AppConfigState>,
    Path(app_id): Path<String>,
    caller: Option<Extension<Caller>>,
    Json(body): Json<RollbackBody>,
) -> Response {
    let Some(Extension(caller)) = caller else {
        return problem(
            StatusCode::FORBIDDEN,
            "INSUFFICIENT_PERMISSION",
            "service tokens cannot write configuration",
        );
    };
    let Some(store) = &state.store else {
        return problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "CONFIG_HISTORY_UNAVAILABLE",
            "configuration history is not configured in this deployment",
        );
    };
    let ctx = RequestContext::new().with_tenant(caller.tenant_id.clone());
    let row = match store.get_history(&ctx, &app_id, body.history_id).await {
        Ok(Some(row)) => row,
        Ok(None) => {
            return problem(
                StatusCode::NOT_FOUND,
                "CONFIG_HISTORY_NOT_FOUND",
                format!("history {} was not found for app {app_id}", body.history_id),
            );
        }
        Err(error) => {
            return problem(
                StatusCode::INTERNAL_SERVER_ERROR,
                "CONFIG_HISTORY_UNAVAILABLE",
                format!("configuration history could not be read: {error}"),
            );
        }
    };

    let (scope, user) = match row.scope.as_str() {
        "platform" => (ConfigScope::Platform, None),
        "tenant" => (ConfigScope::Tenant, None),
        "user" => (ConfigScope::User, Some(row.user_id.clone())),
        other => {
            return problem(
                StatusCode::BAD_REQUEST,
                "CONFIG_SCOPE_NOT_ALLOWED",
                format!("unknown scope {other} in history"),
            );
        }
    };
    if let Some(response) = state.write_denied(&caller, &app_id, scope, user.as_deref()) {
        return response;
    }

    let mut target = ConfigTarget::new(app_id.clone(), caller.tenant_id.clone());
    if let Some(user) = &user {
        target = target.with_user(user.clone());
    }
    // 旧值里缺的键 = 当时没有覆盖 → 用 null 删除。
    let entries: Vec<(String, Value)> = row
        .changed_keys
        .iter()
        .map(|key| {
            (
                key.clone(),
                row.before
                    .get(key.as_str())
                    .cloned()
                    .unwrap_or(Value::Null),
            )
        })
        .collect();

    let keys = match state.service.validate_write(&target, scope, &entries) {
        Ok(keys) => keys,
        Err(err) => return problem(StatusCode::BAD_REQUEST, err.code, err.message),
    };
    let before = serde_json::Value::Object(
        state
            .service
            .layer_values(&target, scope, &keys)
            .into_iter()
            .collect(),
    );
    let after = serde_json::Value::Object(
        entries
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
    );
    let history = crate::app_config_store::HistoryWrite {
        revision: i64::try_from(state.service.revision().saturating_add(1))
            .unwrap_or(i64::MAX),
        changed_keys: keys.clone(),
        before,
        after,
        actor_id: caller.user_id.clone().unwrap_or_default(),
    };
    if let Err(error) = store
        .upsert_with_history(
            &ctx,
            scope,
            app_id.as_str(),
            target.user_id.as_deref(),
            &entries,
            Some(&history),
        )
        .await
    {
        return problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "CONFIG_PERSIST_FAILED",
            format!("配置未回滚（持久化失败）：{error}"),
        );
    }

    let change = match state.service.apply_write(&target, scope, &entries, keys) {
        Ok(change) => change,
        Err(err) => return problem(StatusCode::BAD_REQUEST, err.code, err.message),
    };
    store.notify_change(&app_id).await;

    if let Some(sink) = &state.audit {
        if let Err(error) = record_config_audit(sink.as_ref(), &change).await {
            return problem(
                StatusCode::INTERNAL_SERVER_ERROR,
                "AUDIT_SINK_UNAVAILABLE",
                format!("配置已回滚，但审计写入失败：{error}"),
            );
        }
    }
    if let Some(bus) = &state.bus {
        let kind = if change.scope == ConfigScope::User {
            EventType::ConfigUserChanged
        } else {
            EventType::ConfigChanged
        };
        bus.emit(
            &change.target.app_id,
            kind,
            Some(change.scope.as_str()),
            Some(&change.target.tenant_id),
            change.target.user_id.as_deref(),
            Some(&change.revision.to_string()),
            change.changed_keys.clone(),
            None,
            now_utc(),
        );
    }
    (
        StatusCode::OK,
        Json(json!({
            "revision": change.revision,
            "scope": change.scope.as_str(),
            "changedKeys": change.changed_keys,
            "rolledBack": body.history_id,
        })),
    )
        .into_response()
}

/// 解析导出/导入的层（只允许 platform / tenant）。
fn export_scope(raw: Option<&str>) -> Result<ConfigScope, Response> {
    match raw.map(str::trim).filter(|value| !value.is_empty()) {
        None | Some("tenant") => Ok(ConfigScope::Tenant),
        Some("platform") => Ok(ConfigScope::Platform),
        Some("user") => Err(problem(
            StatusCode::BAD_REQUEST,
            "CONFIG_SCOPE_NOT_ALLOWED",
            "user-scoped configuration is not exportable (§9.9)",
        )),
        Some(other) => Err(problem(
            StatusCode::BAD_REQUEST,
            "CONFIG_SCOPE_NOT_ALLOWED",
            format!("unknown scope {other}"),
        )),
    }
}

/// 导出某一层的配置（platform / tenant；用户层禁止）。
async fn export_config(
    State(state): State<AppConfigState>,
    Path(app_id): Path<String>,
    Query(query): Query<std::collections::HashMap<String, String>>,
    caller: Option<Extension<Caller>>,
) -> Response {
    let Some(Extension(caller)) = caller else {
        return problem(
            StatusCode::FORBIDDEN,
            "INSUFFICIENT_PERMISSION",
            "service tokens cannot export configuration",
        );
    };
    if let Some(response) = state.read_denied(&caller, &app_id) {
        return response;
    }
    let scope = match export_scope(query.get("scope").map(String::as_str)) {
        Ok(scope) => scope,
        Err(response) => return response,
    };
    let target = ConfigTarget::new(app_id.clone(), caller.tenant_id.clone());
    let values = state.service.layer_all(&target, scope);
    let entries: Vec<Value> = values
        .into_iter()
        .map(|(key, value)| json!({ "key": key, "value": value }))
        .collect();
    Json(json!({
        "appId": app_id,
        "scope": scope.as_str(),
        "exportedAt": now_utc(),
        "entries": entries,
    }))
    .into_response()
}

/// 导入某一层的配置：走**与正常写入完全相同**的路径
/// （校验 → 落库 + 历史 → 改内存 → 广播 → 审计）。
async fn import_config(
    State(state): State<AppConfigState>,
    Path(app_id): Path<String>,
    caller: Option<Extension<Caller>>,
    Json(body): Json<WriteBody>,
) -> Response {
    let Some(Extension(caller)) = caller else {
        return problem(
            StatusCode::FORBIDDEN,
            "INSUFFICIENT_PERMISSION",
            "service tokens cannot write configuration",
        );
    };
    let scope = match export_scope(Some(body.scope.as_str())) {
        Ok(scope) => scope,
        Err(response) => return response,
    };
    if body
        .tenant_id
        .as_deref()
        .is_some_and(|tenant| tenant != caller.tenant_id)
    {
        return problem(
            StatusCode::FORBIDDEN,
            "INSUFFICIENT_PERMISSION",
            "tenant mismatch",
        );
    }
    if let Some(response) = state.write_denied(&caller, &app_id, scope, None) {
        return response;
    }

    let entries: Vec<(String, Value)> = body
        .entries
        .into_iter()
        .map(|entry| (entry.key, entry.value))
        .collect();
    let target = ConfigTarget::new(app_id.clone(), caller.tenant_id.clone());
    let keys = match state.service.validate_write(&target, scope, &entries) {
        Ok(keys) => keys,
        Err(err) => return problem(StatusCode::BAD_REQUEST, err.code, err.message),
    };

    if let Some(store) = &state.store {
        let ctx = RequestContext::new().with_tenant(caller.tenant_id.clone());
        let before = serde_json::Value::Object(
            state
                .service
                .layer_values(&target, scope, &keys)
                .into_iter()
                .collect(),
        );
        let after = serde_json::Value::Object(
            entries
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        );
        let history = crate::app_config_store::HistoryWrite {
            revision: i64::try_from(state.service.revision().saturating_add(1))
                .unwrap_or(i64::MAX),
            changed_keys: keys.clone(),
            before,
            after,
            actor_id: caller.user_id.clone().unwrap_or_default(),
        };
        if let Err(error) = store
            .upsert_with_history(&ctx, scope, &app_id, None, &entries, Some(&history))
            .await
        {
            return problem(
                StatusCode::INTERNAL_SERVER_ERROR,
                "CONFIG_PERSIST_FAILED",
                format!("配置未导入（持久化失败）：{error}"),
            );
        }
        store.notify_change(&app_id).await;
    }

    let change = match state.service.apply_write(&target, scope, &entries, keys) {
        Ok(change) => change,
        Err(err) => return problem(StatusCode::BAD_REQUEST, err.code, err.message),
    };
    if let Some(sink) = &state.audit {
        if let Err(error) = record_config_audit(sink.as_ref(), &change).await {
            return problem(
                StatusCode::INTERNAL_SERVER_ERROR,
                "AUDIT_SINK_UNAVAILABLE",
                format!("配置已导入，但审计写入失败：{error}"),
            );
        }
    }
    (
        StatusCode::OK,
        Json(json!({
            "imported": change.changed_keys.len(),
            "revision": change.revision,
            "scope": change.scope.as_str(),
            "changedKeys": change.changed_keys,
        })),
    )
        .into_response()
}

/// 当前 UTC 时间（RFC 3339，微秒精度）。
fn now_utc() -> String {
    platform_core::extension::audit::format_timestamp_micros_utc(&time::OffsetDateTime::now_utc())
}

/// 把一次配置变更映射成审计事件（契约 §10）。
async fn record_config_audit(
    sink: &dyn AuditSink,
    change: &crate::app_config::ConfigChange,
) -> Result<(), String> {
    let target = &change.target;
    let mut ctx = RequestContext::new().with_tenant(target.tenant_id.clone());
    if let Some(user) = &target.user_id {
        ctx = ctx.with_user(user.clone());
    }

    let (action, object_type, object_id) = if change.scope == ConfigScope::User {
        (
            "user.config.update",
            "user-preference",
            format!(
                "{}:{}",
                target.app_id,
                target.user_id.as_deref().unwrap_or_default()
            ),
        )
    } else {
        ("config.update", "app", target.app_id.clone())
    };

    let mut event = CoreAuditEvent::new(target.tenant_id.clone(), action, object_type)
        .with_object_id(object_id);
    if let Some(user) = &target.user_id {
        event = event.with_actor(user.clone());
    }
    event = event.with_after(json!({
        "scope": change.scope.as_str(),
        "revision": change.revision,
        "changedKeys": change.changed_keys,
    }));

    sink.record(&ctx, &event)
        .await
        .map_err(|error| format!("{error:?}"))
}

fn config_json(config: crate::app_config::EffectiveConfig, etag: &str) -> Value {
    let items: Vec<Value> = config
        .items
        .into_iter()
        .map(|(key, item)| {
            json!({
                "key": key,
                "value": item.value,
                "source": item.source.as_str(),
            })
        })
        .collect();
    // 契约 §9.6 的示例把 `etag` 写在 body 里；header 也带（304 协商用）。
    // 两处必须是同一个值 —— 客户端按哪种读都行。
    json!({ "revision": config.revision, "etag": etag, "items": items })
}

/// `If-None-Match` 命中（支持 `*` 与逗号列表）。
/// 配置的 ETag：**内容摘要**，不是 revision。
///
/// revision 是进程内单调计数，重启归零；若用 revision 做 ETag，重启后
/// 客户端带着旧 ETag 来会拿到 304，而内容可能已经变了（契约 §9.6 要求
/// ETag 必须随内容变化）。内容摘要还有一个好处：不同 revision、相同
/// 内容的响应 ETag 一致，客户端的 304 语义更准确。
fn config_etag(config: &EffectiveConfig) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let mut hasher = DefaultHasher::new();
    for (key, item) in &config.items {
        key.hash(&mut hasher);
        item.value.to_string().hash(&mut hasher);
        format!("{:?}", item.source).hash(&mut hasher);
    }
    format!("W/\"{:016x}\"", hasher.finish())
}

fn not_modified(headers: &HeaderMap, etag: &str) -> bool {
    let Some(raw) = headers
        .get("if-none-match")
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    raw.split(',').any(|candidate| {
        let candidate = candidate.trim();
        candidate == etag || candidate == "*"
    })
}

fn unauthorized() -> Response {
    problem(
        StatusCode::UNAUTHORIZED,
        "UNAUTHENTICATED",
        "missing or unsupported credential",
    )
}

fn problem(status: StatusCode, code: &str, detail: impl Into<String>) -> Response {
    let body = json!({
        "type": format!("https://errors.base.example/{}", code.to_ascii_lowercase()),
        "title": code,
        "status": status.as_u16(),
        "detail": detail.into(),
        "instance": "",
        "code": code,
        "trace_id": "",
    });
    (status, Json(body)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConfigDescriptor;
    use axum::body::Body;
    use axum::http::Request;
    use serde_json::json;
    use std::collections::BTreeMap;
    use tower::ServiceExt;

    fn service() -> Arc<AppConfigService> {
        let mut descriptors = BTreeMap::new();
        descriptors.insert(
            "app.demo.mode".to_string(),
            ConfigDescriptor {
                kind: "string".into(),
                scopes: vec![
                    ConfigScope::Platform,
                    ConfigScope::Tenant,
                    ConfigScope::User,
                ],
                user_editable: true,
                label_key: Some("demo.mode".into()),
                description_key: None,
                default: Some(json!("guide")),
                options: Vec::new(),
                group: None,
                order: None,
                advanced: false,
                schema: None,
            },
        );
        Arc::new(AppConfigService::new(descriptors))
    }

    fn app() -> Router {
        router(AppConfigState::new(service()))
    }

    async fn get(app: Router, uri: &str, caller: Caller) -> (StatusCode, Value) {
        let response = app
            .oneshot(
                Request::builder()
                    .uri(uri)
                    .extension(caller)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = http_body_util::BodyExt::collect(response.into_body())
            .await
            .unwrap()
            .to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    #[tokio::test]
    async fn get_effective_returns_default() {
        let (status, body) = get(
            app(),
            "/api/config/apps/demo",
            Caller::new("t1", Some("u1".into()), vec![]),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["items"][0]["key"], "app.demo.mode");
        assert_eq!(body["items"][0]["value"], "guide");
        assert_eq!(body["items"][0]["source"], "default");
    }

    #[tokio::test]
    async fn put_then_get() {
        let service = service();
        let app = router(AppConfigState::new(service));
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/config/apps/demo")
                    .header("content-type", "application/json")
                    .extension(Caller::new("t1", Some("admin".into()), vec![]))
                    .body(Body::from(
                        json!({
                            "scope": "tenant",
                            "entries": [{ "key": "app.demo.mode", "value": "assist" }]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let (status, body) = get(
            app,
            "/api/config/apps/demo",
            Caller::new("t1", Some("u1".into()), vec![]),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["items"][0]["value"], "assist");
        assert_eq!(body["items"][0]["source"], "tenant");
    }

    #[tokio::test]
    async fn put_emits_tenant_config_event() {
        let bus = Arc::new(EventBus::default());
        let app = router(AppConfigState::new(service()).with_bus(bus.clone()));
        let response = app
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/config/apps/demo")
                    .header("content-type", "application/json")
                    .extension(Caller::new("t1", Some("admin".into()), vec![]))
                    .body(Body::from(
                        json!({
                            "scope": "tenant",
                            "entries": [{ "key": "app.demo.mode", "value": "assist" }]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let event = bus.latest("demo").expect("tenant write must emit an event");
        assert_eq!(event.kind, EventType::ConfigChanged);
        assert_eq!(event.scope.as_deref(), Some("tenant"));
        assert_eq!(event.tenant_id.as_deref(), Some("t1"));
        assert_eq!(event.changed_keys, vec!["app.demo.mode".to_string()]);
    }

    #[tokio::test]
    async fn user_put_emits_user_config_event() {
        let bus = Arc::new(EventBus::default());
        let app = router(AppConfigState::new(service()).with_bus(bus.clone()));
        let response = app
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/config/apps/demo")
                    .header("content-type", "application/json")
                    .extension(Caller::new("t1", Some("u9".into()), vec![]))
                    .body(Body::from(
                        json!({
                            "scope": "user",
                            "userId": "u9",
                            "entries": [{ "key": "app.demo.mode", "value": "manual" }]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let event = bus.latest("demo").expect("user write must emit an event");
        assert_eq!(event.kind, EventType::ConfigUserChanged);
        assert_eq!(event.scope.as_deref(), Some("user"));
        assert_eq!(event.user_id.as_deref(), Some("u9"));
    }

    struct DenyAll;

    impl ConfigAuthorizer for DenyAll {
        fn may_read(&self, _caller: &Caller, _app_id: &str) -> bool {
            false
        }

        fn may_write(
            &self,
            _caller: &Caller,
            _app_id: &str,
            _scope: ConfigScope,
            _target_user: Option<&str>,
        ) -> bool {
            false
        }
    }

    /// 能读；只能写自己的用户级配置。
    struct SelfServe;

    impl ConfigAuthorizer for SelfServe {
        fn may_read(&self, _caller: &Caller, _app_id: &str) -> bool {
            true
        }

        fn may_write(
            &self,
            caller: &Caller,
            _app_id: &str,
            scope: ConfigScope,
            target_user: Option<&str>,
        ) -> bool {
            scope == ConfigScope::User && target_user == caller.user_id.as_deref()
        }
    }

    async fn put(app: Router, caller: Caller, body: Value) -> StatusCode {
        app.oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/config/apps/demo")
                .header("content-type", "application/json")
                .extension(caller)
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap()
        .status()
    }

    #[tokio::test]
    async fn authorizer_denies_read() {
        let app = router(AppConfigState::new(service()).with_authorizer(Arc::new(DenyAll)));
        let (status, body) = get(
            app,
            "/api/config/apps/demo",
            Caller::new("t1", Some("u1".into()), vec![]),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["code"], "INSUFFICIENT_PERMISSION");
    }

    #[tokio::test]
    async fn authorizer_allows_user_scope_write_only() {
        let app = router(AppConfigState::new(service()).with_authorizer(Arc::new(SelfServe)));

        let tenant_status = put(
            app.clone(),
            Caller::new("t1", Some("u1".into()), vec![]),
            json!({
                "scope": "tenant",
                "entries": [{ "key": "app.demo.mode", "value": "assist" }]
            }),
        )
        .await;
        assert_eq!(tenant_status, StatusCode::FORBIDDEN);

        let user_status = put(
            app,
            Caller::new("t1", Some("u1".into()), vec![]),
            json!({
                "scope": "user",
                "userId": "u1",
                "entries": [{ "key": "app.demo.mode", "value": "manual" }]
            }),
        )
        .await;
        assert_eq!(user_status, StatusCode::OK);
    }

    #[tokio::test]
    async fn cannot_write_other_users_config() {
        let app = router(AppConfigState::new(service()).with_authorizer(Arc::new(SelfServe)));
        let status = put(
            app,
            Caller::new("t1", Some("u1".into()), vec![]),
            json!({
                "scope": "user",
                "userId": "u2",
                "entries": [{ "key": "app.demo.mode", "value": "manual" }]
            }),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    struct AuditRecorder {
        rows: std::sync::Mutex<Vec<(String, String, Option<String>)>>,
    }

    impl AuditRecorder {
        fn arc() -> Arc<Self> {
            Arc::new(Self {
                rows: std::sync::Mutex::new(Vec::new()),
            })
        }
    }

    impl platform_core::extension::audit::AuditSink for AuditRecorder {
        fn record<'a>(
            &'a self,
            _ctx: &'a platform_core::context::RequestContext,
            event: &'a platform_core::extension::audit::AuditEvent,
        ) -> platform_core::extension::audit::BoxFuture<
            'a,
            Result<(), platform_core::extension::audit::AuditError>,
        > {
            Box::pin(async move {
                self.rows.lock().unwrap().push((
                    event.action.clone(),
                    event.object_type.clone(),
                    event.object_id.clone(),
                ));
                Ok(())
            })
        }
    }

    struct FailingAudit;

    impl platform_core::extension::audit::AuditSink for FailingAudit {
        fn record<'a>(
            &'a self,
            _ctx: &'a platform_core::context::RequestContext,
            _event: &'a platform_core::extension::audit::AuditEvent,
        ) -> platform_core::extension::audit::BoxFuture<
            'a,
            Result<(), platform_core::extension::audit::AuditError>,
        > {
            Box::pin(async move {
                Err(
                    platform_core::extension::audit::AuditError::SinkUnavailable {
                        reason: "audit db down".into(),
                    },
                )
            })
        }
    }

    #[tokio::test]
    async fn tenant_write_is_audited() {
        let recorder = AuditRecorder::arc();
        let app = router(AppConfigState::new(service()).with_audit_sink(recorder.clone()));
        let status = put(
            app,
            Caller::new("t1", Some("admin".into()), vec![]),
            json!({
                "scope": "tenant",
                "entries": [{ "key": "app.demo.mode", "value": "assist" }]
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let rows = recorder.rows.lock().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, "config.update");
        assert_eq!(rows[0].1, "app");
        assert_eq!(rows[0].2.as_deref(), Some("demo"));
    }

    #[tokio::test]
    async fn user_write_is_audited_as_user_preference() {
        let recorder = AuditRecorder::arc();
        let app = router(AppConfigState::new(service()).with_audit_sink(recorder.clone()));
        let status = put(
            app,
            Caller::new("t1", Some("u9".into()), vec![]),
            json!({
                "scope": "user",
                "userId": "u9",
                "entries": [{ "key": "app.demo.mode", "value": "manual" }]
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let rows = recorder.rows.lock().unwrap();
        assert_eq!(rows[0].0, "user.config.update");
        assert_eq!(rows[0].1, "user-preference");
        assert_eq!(rows[0].2.as_deref(), Some("demo:u9"));
    }

    #[tokio::test]
    async fn audit_failure_returns_500() {
        let app = router(AppConfigState::new(service()).with_audit_sink(Arc::new(FailingAudit)));
        let status = put(
            app,
            Caller::new("t1", Some("admin".into()), vec![]),
            json!({
                "scope": "tenant",
                "entries": [{ "key": "app.demo.mode", "value": "assist" }]
            }),
        )
        .await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    }

    fn admin_caller() -> Caller {
        Caller::new("t1", Some("u1".into()), vec![])
    }

    async fn fetch(app: Router, if_none_match: Option<&str>) -> (StatusCode, Option<String>) {
        let mut builder = Request::builder().uri("/api/config/apps/demo");
        if let Some(etag) = if_none_match {
            builder = builder.header("if-none-match", etag);
        }
        let response = app
            .oneshot(
                builder
                    .extension(admin_caller())
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let etag = response
            .headers()
            .get("etag")
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        (status, etag)
    }

    #[test]
    fn etag_tracks_content_not_revision() {
        let s = service();
        let target = ConfigTarget::new("demo", "t1");
        let before = s.effective(&target);

        // revision 变了、内容没变 → ETag 不变（重启后 revision 归零也不会误发 304）。
        let mut same_content = before.clone();
        same_content.revision = before.revision + 99;
        assert_eq!(config_etag(&before), config_etag(&same_content));

        // 内容变了 → ETag 必须变。
        s.write(
            &target,
            ConfigScope::Tenant,
            &[("app.demo.mode".into(), json!("act"))],
        )
        .unwrap();
        let after = s.effective(&target);
        assert_ne!(config_etag(&before), config_etag(&after));
    }

    #[tokio::test]
    async fn read_returns_etag_and_honors_if_none_match() {
        let app = router(AppConfigState::new(service()));

        let (status, etag) = fetch(app.clone(), None).await;
        assert_eq!(status, StatusCode::OK);
        let etag = etag.expect("200 必须带 ETag");

        let (status, echoed) = fetch(app.clone(), Some(&etag)).await;
        assert_eq!(status, StatusCode::NOT_MODIFIED);
        assert_eq!(echoed.as_deref(), Some(etag.as_str()));

        // 契约示例把 etag 也放在 body 里 —— 与 header 同值。
        let (status, body) = get(
            app.clone(),
            "/api/config/apps/demo",
            Caller::new("t1", Some("admin".into()), vec![]),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["etag"], etag.as_str());

        // 写入后 revision 变了，旧 ETag 不能再命中。
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/api/config/apps/demo")
                    .header("content-type", "application/json")
                    .extension(Caller::new("t1", Some("admin".into()), vec![]))
                    .body(Body::from(
                        json!({
                            "scope": "tenant",
                            "entries": [{ "key": "app.demo.mode", "value": "assist" }]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let (status, new_etag) = fetch(app, Some(&etag)).await;
        assert_eq!(status, StatusCode::OK);
        assert_ne!(new_etag.as_deref(), Some(etag.as_str()));
    }
}
