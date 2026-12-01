//! 数据库迁移：独立步骤，不在应用启动流程里跑。
//!
//! 迁移由部署流程显式触发（compose 的 `migrate` profile / Helm 的 pre-install hook），
//! 避免多副本并发迁移互相冲突（REQ-005 AC-S-006）。
//!
//! 迁移文件采用 sqlx 的可逆格式：`<版本>_<描述>.up.sql` + `<版本>_<描述>.down.sql`。
//! 没有 `.down.sql` 的迁移视为**不可逆**，`down` 命令会拒绝回滚越过它。

use std::path::{Path, PathBuf};

use sqlx::PgPool;
use sqlx::migrate::{MigrateError, Migrator};

/// 迁移命令的错误。
#[derive(Debug, thiserror::Error)]
pub enum MigrationError {
    /// 数据库访问失败。
    #[error("数据库访问失败：{0}")]
    Database(#[from] sqlx::Error),
    /// 迁移执行失败。
    #[error("迁移执行失败：{0}")]
    Migrate(#[from] MigrateError),
    /// 读迁移文件失败。
    #[error("读取迁移文件失败：{0}")]
    Io(#[from] std::io::Error),
    /// 目标版本之上存在不可逆迁移，拒绝回滚。
    #[error("目标版本 {target} 之上存在不可逆迁移 {versions:?}（没有配套 down），拒绝回滚")]
    Irreversible {
        /// 目标版本。
        target: i64,
        /// 不可逆的版本列表。
        versions: Vec<i64>,
    },
}

/// 一个待应用的**模块**迁移（`modules/<模块>/migrations/*.up.sql`）。
///
/// # 为什么模块迁移不走 `sqlx::Migrator`
///
/// 每个模块是独立目录；`Migrator::run` 会严格校验「表里的版本都在本 Migrator 里」——
/// 多模块共用 `_sqlx_migrations` 会互相判为「多余的迁移」而报错，
/// 每模块一张表又会在模块名里引入表名限制。所以模块迁移走**自己的记录表**
/// （`_module_migrations(module, version)`）+ 顺序执行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleMigration {
    /// 模块名（`modules/` 下的目录名）。
    pub module: String,
    /// 版本（文件名去掉 `.up.sql`）。
    pub version: String,
    /// 迁移文件路径。
    pub path: PathBuf,
}

/// 扫描 `<manifest_root>/modules/*/migrations/*.up.sql`（按模块名与版本排序）。
pub fn discover_module_migrations(
    manifest_root: &Path,
) -> Result<Vec<ModuleMigration>, MigrationError> {
    let modules_dir = manifest_root.join("modules");
    if !modules_dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut modules: Vec<String> = std::fs::read_dir(&modules_dir)?
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    modules.sort();

    let mut migrations = Vec::new();
    for module in modules {
        let dir = modules_dir.join(&module).join("migrations");
        if !dir.is_dir() {
            continue;
        }
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)?
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().ends_with(".up.sql"))
                    .unwrap_or(false)
            })
            .collect();
        files.sort();
        for path in files {
            let file_name = path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default();
            let version = file_name.trim_end_matches(".up.sql").to_string();
            migrations.push(ModuleMigration {
                module: module.clone(),
                version,
                path,
            });
        }
    }
    Ok(migrations)
}

/// 应用待执行的**模块**迁移，返回本次新应用的 `模块/版本`。
///
/// # 记录表
///
/// `_module_migrations(module, version)` —— 每个文件在**自己的事务**里执行并落记录
/// （SQL 与记录同进同退）。模块迁移本身也写了 `IF NOT EXISTS`，
/// 记录表丢失时重跑是安全的。
pub async fn migrate_up_modules(
    pool: &PgPool,
    manifest_root: &Path,
) -> Result<Vec<String>, MigrationError> {
    let migrations = discover_module_migrations(manifest_root)?;
    if migrations.is_empty() {
        return Ok(Vec::new());
    }
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS _module_migrations (\
           module TEXT NOT NULL,\
           version TEXT NOT NULL,\
           applied_at TIMESTAMPTZ NOT NULL DEFAULT now(),\
           PRIMARY KEY (module, version)\
         )",
    )
    .execute(pool)
    .await?;

    let mut applied = Vec::new();
    for migration in migrations {
        let existing: Option<(String,)> = sqlx::query_as(
            "SELECT version FROM _module_migrations WHERE module = $1 AND version = $2",
        )
        .bind(&migration.module)
        .bind(&migration.version)
        .fetch_optional(pool)
        .await?;
        if existing.is_some() {
            continue;
        }
        let sql = std::fs::read_to_string(&migration.path)?;
        let mut tx = pool.begin().await?;
        sqlx::raw_sql(&sql).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO _module_migrations (module, version) VALUES ($1, $2)")
            .bind(&migration.module)
            .bind(&migration.version)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        applied.push(format!("{}/{}", migration.module, migration.version));
    }
    Ok(applied)
}

/// 迁移状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationStatus {
    /// 已成功应用的版本。
    pub applied: Vec<i64>,
    /// 待应用的版本。
    pub pending: Vec<i64>,
    /// 不可逆（没有配套 down）的已应用版本。
    pub irreversible: Vec<i64>,
}

/// 执行待应用的迁移（`up`），返回本次新应用的版本。
pub async fn migrate_up(pool: &PgPool, migrator: &Migrator) -> Result<Vec<i64>, MigrationError> {
    let before = applied_versions(pool).await?;
    migrator.run(pool).await?;
    let after = applied_versions(pool).await?;
    Ok(after
        .into_iter()
        .filter(|version| !before.contains(version))
        .collect())
}

/// 回滚到目标版本（`down`）：撤销版本号大于 `target` 的迁移，返回被撤销的版本。
///
/// 目标版本之上存在**不可逆**迁移时拒绝回滚 —— 宁可报错也不做半截数据破坏。
pub async fn migrate_down(
    pool: &PgPool,
    migrator: &Migrator,
    target: i64,
) -> Result<Vec<i64>, MigrationError> {
    let applied = applied_versions(pool).await?;
    let irreversible: Vec<i64> = applied
        .iter()
        .copied()
        .filter(|version| *version > target)
        .filter(|version| !has_down_migration(migrator, *version))
        .collect();

    if !irreversible.is_empty() {
        return Err(MigrationError::Irreversible {
            target,
            versions: irreversible,
        });
    }

    migrator.undo(pool, target).await?;
    let after = applied_versions(pool).await?;
    Ok(applied
        .into_iter()
        .filter(|version| !after.contains(version))
        .collect())
}

/// 迁移状态（`status`）。
pub async fn migration_status(
    pool: &PgPool,
    migrator: &Migrator,
) -> Result<MigrationStatus, MigrationError> {
    let applied = applied_versions(pool).await?;
    let expected: Vec<i64> = migrator
        .iter()
        .filter(|migration| migration.migration_type.is_up_migration())
        .map(|migration| migration.version)
        .collect();
    let pending: Vec<i64> = expected
        .into_iter()
        .filter(|version| !applied.contains(version))
        .collect();
    let irreversible: Vec<i64> = applied
        .iter()
        .copied()
        .filter(|version| !has_down_migration(migrator, *version))
        .collect();
    Ok(MigrationStatus {
        applied,
        pending,
        irreversible,
    })
}

/// 某版本是否有配套的 down 迁移。
fn has_down_migration(migrator: &Migrator, version: i64) -> bool {
    migrator.iter().any(|migration| {
        migration.version == version && migration.migration_type.is_down_migration()
    })
}

/// 读取已应用迁移版本；迁移表不存在时返回空列表。
async fn applied_versions(pool: &PgPool) -> Result<Vec<i64>, MigrationError> {
    let rows: Result<Vec<(i64, bool)>, sqlx::Error> =
        sqlx::query_as("SELECT version, success FROM _sqlx_migrations ORDER BY version")
            .fetch_all(pool)
            .await;
    match rows {
        Ok(rows) => Ok(rows
            .into_iter()
            .filter(|(_, success)| *success)
            .map(|(version, _)| version)
            .collect()),
        // 迁移表不存在 = 还没跑过任何迁移。
        Err(sqlx::Error::Database(err)) if err.code().as_deref() == Some("42P01") => Ok(Vec::new()),
        Err(err) => Err(MigrationError::Database(err)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_status_shape_is_stable() {
        let status = MigrationStatus {
            applied: vec![1, 2],
            pending: vec![3],
            irreversible: vec![],
        };
        assert_eq!(status.applied, vec![1, 2]);
        assert_eq!(status.pending, vec![3]);
        assert!(status.irreversible.is_empty());
    }

    /// 扫描：只收 `.up.sql`，按模块名 + 版本排序，忽略没有 migrations 的模块。
    #[test]
    fn module_migrations_are_discovered_in_order() {
        let root = std::env::temp_dir().join(format!(
            "module-migrate-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let leave = root.join("modules/leave/migrations");
        let sandbox = root.join("modules/sandbox/migrations");
        std::fs::create_dir_all(&leave).expect("建目录");
        std::fs::create_dir_all(&sandbox).expect("建目录");
        std::fs::write(leave.join("20260101000000_second.up.sql"), "SELECT 1;").expect("写");
        std::fs::write(leave.join("20260101000000_second.down.sql"), "SELECT 1;").expect("写");
        std::fs::write(leave.join("20251231000000_first.up.sql"), "SELECT 1;").expect("写");
        std::fs::write(sandbox.join("20260102000000_only.up.sql"), "SELECT 1;").expect("写");

        let found = discover_module_migrations(&root).expect("扫描");
        let tags: Vec<String> = found
            .iter()
            .map(|m| format!("{}/{}", m.module, m.version))
            .collect();
        assert_eq!(
            tags,
            vec![
                "leave/20251231000000_first".to_string(),
                "leave/20260101000000_second".to_string(),
                "sandbox/20260102000000_only".to_string(),
            ]
        );
        // `.down.sql` 不进清单。
        assert!(found.iter().all(|m| m.path.extension().is_some_and(|e| e == "sql")));
        assert_eq!(found.len(), 3);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 没有 `modules/` 目录 → 空清单（不是错误）。
    #[test]
    fn a_missing_modules_dir_yields_no_migrations() {
        let root = std::env::temp_dir().join(format!(
            "module-migrate-empty-{}",
            uuid::Uuid::new_v4().simple()
        ));
        assert!(discover_module_migrations(&root).expect("扫描").is_empty());
    }

    #[test]
    fn irreversible_error_names_the_blocking_versions() {
        let err = MigrationError::Irreversible {
            target: 1,
            versions: vec![2, 3],
        };
        let text = err.to_string();
        assert!(text.contains("不可逆"), "text = {text}");
        assert!(text.contains("2"), "text = {text}");
    }
}
