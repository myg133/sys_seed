//! 服务令牌的 Postgres 存储（契约 §4）。
//!
//! 平台级表，无 RLS；读写都走 `TenantDb` 的伪租户 `platform`。
//! 只存摘要 —— 这里没有任何路径能把令牌还原成明文。

use platform_core::context::RequestContext;
use platform_core::extension::audit::BoxFuture;
use platform_db::{TenantDb, TenantQuery};

use crate::app_token::{TokenRow, TokenStatus, TokenStore};
use crate::pg_store::PLATFORM_SCOPE_TENANT;

/// Postgres 令牌存储。
#[derive(Clone)]
pub struct PgAppTokenStore {
    db: TenantDb,
}

impl PgAppTokenStore {
    /// 构造。
    pub fn new(db: TenantDb) -> Self {
        Self { db }
    }

    fn ctx() -> RequestContext {
        RequestContext::new().with_tenant(PLATFORM_SCOPE_TENANT)
    }

    async fn find_inner(&self, app_id: &str, token_id: &str) -> Result<Option<TokenRow>, String> {
        let ctx = Self::ctx();
        let query = TenantQuery::new(format!(
            "SELECT token_id, digest, label, status FROM {} \
             WHERE {{tenant}} IS NOT NULL AND app_id = ? AND token_id = ?",
            self.db.table("platform_app_token")
        ))
        .bind(app_id.to_string())
        .bind(token_id.to_string());
        let row: Option<(String, String, Option<String>, String)> = self
            .db
            .fetch_optional(&ctx, &query)
            .await
            .map_err(|error| format!("{error:?}"))?;
        row.map(|(token_id, digest, label, status)| {
            Ok(TokenRow {
                app_id: app_id.to_string(),
                token_id,
                digest,
                label,
                status: parse_status(&status)?,
            })
        })
        .transpose()
    }

    async fn insert_inner(&self, row: &TokenRow) -> Result<(), String> {
        let ctx = Self::ctx();
        let query = TenantQuery::new(format!(
            "INSERT INTO {} (app_id, token_id, digest, label, status) \
             SELECT ?, ?, ?, ?, ? FROM (SELECT 1) AS _token_guard \
             WHERE {{tenant}} IS NOT NULL",
            self.db.table("platform_app_token")
        ))
        .bind(row.app_id.clone())
        .bind(row.token_id.clone())
        .bind(row.digest.clone())
        .bind(row.label.clone())
        .bind(row.status.as_str().to_string());
        self.db
            .execute(&ctx, &query)
            .await
            .map_err(|error| format!("{error:?}"))?;
        Ok(())
    }

    async fn revoke_inner(&self, app_id: &str, token_id: &str) -> Result<bool, String> {
        let ctx = Self::ctx();
        let query = TenantQuery::new(format!(
            "UPDATE {} SET status = 'revoked', revoked_at = now() \
             WHERE {{tenant}} IS NOT NULL AND app_id = ? AND token_id = ? AND status = 'active'",
            self.db.table("platform_app_token")
        ))
        .bind(app_id.to_string())
        .bind(token_id.to_string());
        let affected = self
            .db
            .execute(&ctx, &query)
            .await
            .map_err(|error| format!("{error:?}"))?;
        Ok(affected > 0)
    }

    async fn list_inner(&self, app_id: &str) -> Result<Vec<TokenRow>, String> {
        let ctx = Self::ctx();
        let query = TenantQuery::new(format!(
            "SELECT token_id, digest, label, status FROM {} \
             WHERE {{tenant}} IS NOT NULL AND app_id = ? ORDER BY created_at",
            self.db.table("platform_app_token")
        ))
        .bind(app_id.to_string());
        let rows: Vec<(String, String, Option<String>, String)> = self
            .db
            .fetch_all(&ctx, &query)
            .await
            .map_err(|error| format!("{error:?}"))?;
        rows.into_iter()
            .map(|(token_id, digest, label, status)| {
                Ok(TokenRow {
                    app_id: app_id.to_string(),
                    token_id,
                    digest,
                    label,
                    status: parse_status(&status)?,
                })
            })
            .collect()
    }
}

fn parse_status(raw: &str) -> Result<TokenStatus, String> {
    match raw {
        "active" => Ok(TokenStatus::Active),
        "revoked" => Ok(TokenStatus::Revoked),
        other => Err(format!("unknown token status {other}")),
    }
}

impl TokenStore for PgAppTokenStore {
    fn find<'a>(
        &'a self,
        app_id: &'a str,
        token_id: &'a str,
    ) -> BoxFuture<'a, Result<Option<TokenRow>, String>> {
        Box::pin(async move { self.find_inner(app_id, token_id).await })
    }

    fn insert<'a>(&'a self, row: &'a TokenRow) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move { self.insert_inner(row).await })
    }

    fn revoke<'a>(
        &'a self,
        app_id: &'a str,
        token_id: &'a str,
    ) -> BoxFuture<'a, Result<bool, String>> {
        Box::pin(async move { self.revoke_inner(app_id, token_id).await })
    }

    fn list<'a>(&'a self, app_id: &'a str) -> BoxFuture<'a, Result<Vec<TokenRow>, String>> {
        Box::pin(async move { self.list_inner(app_id).await })
    }
}
