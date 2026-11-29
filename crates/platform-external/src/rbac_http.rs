//! 服务间权限判定端点（契约 §12）。
//!
//! `POST /api/rbac/evaluate`：模块带 `tenantId` + `userId` + `permission` 来问
//! 「这个人有没有这个权限点」。回答 `allow`，并附带数据范围标签与条件片段。
//!
//! # 只回答，不代办
//!
//! 平台不替模块查业务数据：`scope` / `condition` 只是**诊断提示**
//! （`condition` 的 SQL 片段里占位符没有绑定值）。模块要真正按范围过滤，
//! 应当把数据范围的判定留在自己那边，或改用平台托管的配置/列表能力。
//!
//! # 认证
//!
//! 本模块只做判定，不校验调用方身份；装配层必须把它挂在**服务令牌**中间件之后。

use std::sync::Arc;

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use platform_core::context::RequestContext;
use platform_core::extension::permission::{PermissionChecker, ScopeFilter};
use serde::{Deserialize, Serialize};

/// 路由状态。
#[derive(Clone)]
pub struct RbacHttpState {
    /// 平台权限判定器。
    pub checker: Arc<dyn PermissionChecker>,
}

impl RbacHttpState {
    /// 构造。
    pub fn new(checker: Arc<dyn PermissionChecker>) -> Self {
        Self { checker }
    }
}

/// 构造路由。
pub fn router(state: RbacHttpState) -> Router {
    Router::new()
        .route("/api/rbac/evaluate", post(evaluate))
        .with_state(state)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EvaluateBody {
    tenant_id: String,
    user_id: String,
    permission: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct EvaluateResult {
    allow: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    scope: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    condition: Option<String>,
}

async fn evaluate(State(state): State<RbacHttpState>, Json(body): Json<EvaluateBody>) -> Response {
    let ctx = RequestContext::new()
        .with_tenant(body.tenant_id)
        .with_user(body.user_id);

    let allow = state.checker.has(&ctx, &body.permission);
    if !allow {
        return Json(EvaluateResult {
            allow: false,
            scope: None,
            condition: None,
        })
        .into_response();
    }

    let scope = state.checker.effective_scope(&ctx, &body.permission);
    let condition = state
        .checker
        .condition(&ctx, &body.permission)
        .map(|compiled| compiled.sql);

    Json(EvaluateResult {
        allow: true,
        scope: Some(scope_label(&scope)),
        condition,
    })
    .into_response()
}

fn scope_label(filter: &ScopeFilter) -> &'static str {
    match filter {
        ScopeFilter::All => "all",
        ScopeFilter::OrgNodes { .. } => "org",
        ScopeFilter::Owner { .. } => "self",
        ScopeFilter::Custom { .. } => "custom",
        ScopeFilter::CustomOr { .. } => "custom-or",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use platform_core::extension::expr::CompiledCondition;
    use tower::ServiceExt;

    struct FakeChecker {
        granted: Vec<&'static str>,
    }

    impl PermissionChecker for FakeChecker {
        fn has(&self, _ctx: &RequestContext, permission: &str) -> bool {
            self.granted.contains(&permission)
        }

        fn scope(
            &self,
            _ctx: &RequestContext,
            _scope: platform_core::extension::permission::DataScope,
        ) -> ScopeFilter {
            ScopeFilter::All
        }

        fn effective_scope(&self, _ctx: &RequestContext, permission: &str) -> ScopeFilter {
            if permission == "demo:item:read" {
                ScopeFilter::Owner {
                    column: "created_by".into(),
                    user_id: "u1".into(),
                }
            } else {
                ScopeFilter::All
            }
        }

        fn condition(&self, _ctx: &RequestContext, permission: &str) -> Option<CompiledCondition> {
            if permission == "demo:item:write" {
                Some(CompiledCondition {
                    sql: "status = ?".into(),
                    values: vec![],
                })
            } else {
                None
            }
        }
    }

    fn app() -> Router {
        router(RbacHttpState::new(Arc::new(FakeChecker {
            granted: vec!["demo:item:read", "demo:item:write"],
        })))
    }

    async fn post(app: Router, body: serde_json::Value) -> (StatusCode, serde_json::Value) {
        let request = Request::builder()
            .method("POST")
            .uri("/api/rbac/evaluate")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = http_body_util::BodyExt::collect(response.into_body())
            .await
            .unwrap()
            .to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
        )
    }

    #[tokio::test]
    async fn allow_reports_scope() {
        let (status, body) = post(
            app(),
            serde_json::json!({"tenantId": "t1", "userId": "u1", "permission": "demo:item:read"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["allow"], serde_json::json!(true));
        assert_eq!(body["scope"], serde_json::json!("self"));
    }

    #[tokio::test]
    async fn allow_reports_condition() {
        let (_, body) = post(
            app(),
            serde_json::json!({"tenantId": "t1", "userId": "u1", "permission": "demo:item:write"}),
        )
        .await;
        assert_eq!(body["allow"], serde_json::json!(true));
        assert_eq!(body["scope"], serde_json::json!("all"));
        assert_eq!(body["condition"], serde_json::json!("status = ?"));
    }

    #[tokio::test]
    async fn deny_omits_scope() {
        let (status, body) = post(
            app(),
            serde_json::json!({"tenantId": "t1", "userId": "u1", "permission": "demo:item:delete"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["allow"], serde_json::json!(false));
        assert!(body.get("scope").is_none());
    }
}
