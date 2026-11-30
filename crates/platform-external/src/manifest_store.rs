//! manifest 的 Postgres 持久化（契约 §9.11）。
//!
//! 平台级表，无 RLS；读写都走 `TenantDb` 的伪租户 `platform`。

use platform_core::context::RequestContext;
use platform_db::{TenantDb, TenantQuery};

use crate::manifest::Issue;
use crate::manifest_registry::{ManifestBundle, ManifestStatus};
use crate::pg_store::{PLATFORM_SCOPE_TENANT, PgStoreError};

/// 一行 manifest 版本。
#[derive(Debug, Clone)]
pub struct ManifestRow {
    /// 原始 bundle。
    pub bundle: ManifestBundle,
    /// 状态。
    pub status: ManifestStatus,
    /// 校验问题。
    pub issues: Vec<Issue>,
}

/// Postgres manifest 存储。
#[derive(Clone)]
pub struct PgManifestStore {
    db: TenantDb,
}

impl PgManifestStore {
    /// 构造。
    pub fn new(db: TenantDb) -> Self {
        Self { db }
    }

    fn ctx() -> RequestContext {
        RequestContext::new().with_tenant(PLATFORM_SCOPE_TENANT)
    }

    /// 列出某应用的全部版本（按发布时间）。
    pub async fn list(&self, app_id: &str) -> Result<Vec<ManifestRow>, PgStoreError> {
        let ctx = Self::ctx();
        let query = TenantQuery::new(format!(
            "SELECT version, contract, content_hash, manifest::text, status, issues::text \
             FROM {} WHERE {{tenant}} IS NOT NULL AND app_id = ? ORDER BY created_at",
            self.db.table("platform_app_manifest")
        ))
        .bind(app_id.to_string());
        let rows: Vec<(String, String, String, String, String, String)> =
            self.db.fetch_all(&ctx, &query).await?;
        let mut out = Vec::with_capacity(rows.len());
        for (version, contract, content_hash, manifest, status, issues) in rows {
            out.push(ManifestRow {
                bundle: ManifestBundle {
                    app_id: app_id.to_string(),
                    version,
                    contract,
                    content_hash,
                    manifest: serde_json::from_str(&manifest)?,
                    published_at: None,
                    signature: None,
                },
                status: parse_status(&status)?,
                issues: serde_json::from_str(&issues)?,
            });
        }
        Ok(out)
    }

    /// 写入一个版本（同版本更新状态与问题）。
    pub async fn upsert(
        &self,
        bundle: &ManifestBundle,
        status: ManifestStatus,
        issues: &[Issue],
    ) -> Result<(), PgStoreError> {
        let ctx = Self::ctx();
        let manifest = serde_json::to_string(&bundle.manifest)?;
        let issues = serde_json::to_string(issues)?;
        let query = TenantQuery::new(format!(
            "INSERT INTO {} \
             (app_id, version, contract, content_hash, manifest, status, issues, published_at, signature) \
             SELECT ?, ?, ?, ?, ?::jsonb, ?, ?::jsonb, ?::timestamptz, ? \
             FROM (SELECT 1) AS _manifest_guard \
             WHERE {{tenant}} IS NOT NULL \
             ON CONFLICT (app_id, version) DO UPDATE \
             SET status = EXCLUDED.status, issues = EXCLUDED.issues",
            self.db.table("platform_app_manifest")
        ))
        .bind(bundle.app_id.clone())
        .bind(bundle.version.clone())
        .bind(bundle.contract.clone())
        .bind(bundle.content_hash.clone())
        .bind(manifest)
        .bind(status.as_str().to_string())
        .bind(issues)
        .bind(bundle.published_at.clone())
        .bind(bundle.signature.clone());
        self.db.execute(&ctx, &query).await?;
        Ok(())
    }

    /// 只更新状态。
    pub async fn set_status(
        &self,
        app_id: &str,
        version: &str,
        status: ManifestStatus,
    ) -> Result<(), PgStoreError> {
        let ctx = Self::ctx();
        let query = TenantQuery::new(format!(
            "UPDATE {} SET status = ? WHERE {{tenant}} IS NOT NULL AND app_id = ? AND version = ?",
            self.db.table("platform_app_manifest")
        ))
        .bind(status.as_str().to_string())
        .bind(app_id.to_string())
        .bind(version.to_string());
        self.db.execute(&ctx, &query).await?;
        Ok(())
    }

    /// 列出所有应用当前**已激活**的版本（启动装配用）。
    pub async fn list_active(&self) -> Result<Vec<ManifestRow>, PgStoreError> {
        let ctx = Self::ctx();
        let query = TenantQuery::new(format!(
            "SELECT app_id, version, contract, content_hash, manifest::text, status, issues::text \
             FROM {} WHERE {{tenant}} IS NOT NULL AND status = ? ORDER BY app_id",
            self.db.table("platform_app_manifest")
        ))
        .bind(ManifestStatus::Active.as_str().to_string());
        let rows: Vec<(String, String, String, String, String, String, String)> =
            self.db.fetch_all(&ctx, &query).await?;
        let mut out = Vec::with_capacity(rows.len());
        for (app_id, version, contract, content_hash, manifest, status, issues) in rows {
            out.push(ManifestRow {
                bundle: ManifestBundle {
                    app_id,
                    version,
                    contract,
                    content_hash,
                    manifest: serde_json::from_str(&manifest)?,
                    published_at: None,
                    signature: None,
                },
                status: parse_status(&status)?,
                issues: serde_json::from_str(&issues)?,
            });
        }
        Ok(out)
    }
}

/// 每个应用「最好的一个状态」（`active` 优先，其次 `draft`），一次查询取全量。
///
/// 工作台列表要显示「这个接入标识有没有生效」，逐条查会变成 N+1。
impl PgManifestStore {
    /// 全量状态映射：`appId -> 状态`。
    pub async fn status_map(
        &self,
    ) -> Result<std::collections::BTreeMap<String, ManifestStatus>, PgStoreError> {
        let ctx = Self::ctx();
        let query = TenantQuery::new(format!(
            "SELECT app_id, \
                    CASE WHEN bool_or(status = 'active') THEN 'active' \
                         WHEN bool_or(status = 'draft') THEN 'draft' \
                         ELSE 'rejected' END AS state \
             FROM {} WHERE {{tenant}} IS NOT NULL GROUP BY app_id",
            self.db.table("platform_app_manifest")
        ));
        let rows: Vec<(String, String)> = self.db.fetch_all(&ctx, &query).await?;
        let mut out = std::collections::BTreeMap::new();
        for (app_id, state) in rows {
            out.insert(app_id, parse_status(&state)?);
        }
        Ok(out)
    }
}

fn parse_status(raw: &str) -> Result<ManifestStatus, PgStoreError> {
    match raw {
        "draft" => Ok(ManifestStatus::Draft),
        "active" => Ok(ManifestStatus::Active),
        "deprecated" => Ok(ManifestStatus::Deprecated),
        "rejected" => Ok(ManifestStatus::Rejected),
        other => Err(PgStoreError {
            message: format!("unknown manifest status {other}"),
        }),
    }
}
