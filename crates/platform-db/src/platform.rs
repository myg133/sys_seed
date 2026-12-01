//! 平台级数据访问（**无租户上下文**）。
//!
//! # 只用于「平台表」
//!
//! 平台表没有 `tenant_id` 列、也没有 RLS —— 典型就是租户主表 `platform_tenant`：
//! 平台运维要列出**所有**租户，不可能「只看自己那一行」。
//!
//! 租户作用域表（业务数据）请用 [`crate::TenantDb`]。
//!
//! # 为什么必须有这个通道
//!
//! [`crate::TenantQuery`] 强制语句里恰好一个 `{tenant}` 占位符 —— 这对业务表是
//! 正确约束，但拿平台表去凑一个假条件（`WHERE {tenant} IS NOT NULL`）会让人
//! 误以为那是真过滤条件。
//!
//! # 安全：用错通道是 **fail closed**
//!
//! 本通道**不设置** `app.tenant_id`。对租户作用域表执行查询时，
//! RLS 的 `current_setting('app.tenant_id', true)` 为 NULL → 行不可见（读不到）；
//! 写入被 `WITH CHECK` 拒绝。不会静默越权。

use sqlx::postgres::{PgArguments, PgRow, Postgres};
use sqlx::query::{Query, QueryAs};
use sqlx::{FromRow, PgPool};

use crate::error::{DbError, DbResult};
use crate::query::BindValue;
use crate::tenant::{DbOptions, bind_row, bind_statement};

/// 平台级语句（`?` 占位，**不**需要 `{tenant}`）。
#[derive(Debug, Clone, PartialEq)]
pub struct PlatformQuery {
    statement: String,
    args: Vec<BindValue>,
}

impl PlatformQuery {
    /// 新建一条平台级语句。
    pub fn new(statement: impl Into<String>) -> Self {
        Self {
            statement: statement.into(),
            args: Vec::new(),
        }
    }

    /// 追加一个绑定值（对应语句里的下一个 `?`）。
    pub fn bind(mut self, value: impl Into<BindValue>) -> Self {
        self.args.push(value.into());
        self
    }

    /// 把 `?` 依次改写成 `$1..$n`。
    ///
    /// ⚠️ 与 `TenantQuery::render` 同款：语句里**不得**出现字面 `?`
    /// （业务 SQL 不该有，注释里的问号也不行）。
    fn render(&self) -> DbResult<(String, Vec<BindValue>)> {
        let placeholders = self.statement.matches('?').count();
        if placeholders != self.args.len() {
            return Err(DbError::InvalidQuery {
                reason: format!(
                    "the statement has {placeholders} `?` placeholders but {} values are bound: {}",
                    self.args.len(),
                    self.statement
                ),
            });
        }
        let mut sql = String::with_capacity(self.statement.len() + 8);
        let mut next = 1usize;
        for ch in self.statement.chars() {
            if ch == '?' {
                sql.push('$');
                sql.push_str(&next.to_string());
                next += 1;
            } else {
                sql.push(ch);
            }
        }
        Ok((sql, self.args.clone()))
    }
}

/// 平台级数据访问入口。
#[derive(Debug, Clone)]
pub struct PlatformDb {
    pool: PgPool,
    #[allow(dead_code)]
    options: DbOptions,
}

impl PlatformDb {
    /// 连接数据库。
    pub async fn connect(database_url: &str, options: DbOptions) -> DbResult<Self> {
        let pool = PgPool::connect(database_url)
            .await
            .map_err(DbError::Database)?;
        Ok(Self { pool, options })
    }

    /// 查询：返回全部行。
    pub async fn fetch_all<T>(&self, query: &PlatformQuery) -> DbResult<Vec<T>>
    where
        T: for<'r> FromRow<'r, PgRow> + Send + Unpin,
    {
        let (sql, values) = query.render()?;
        let mut statement: QueryAs<Postgres, T, PgArguments> = sqlx::query_as(&sql);
        for value in values {
            statement = bind_row(statement, value);
        }
        Ok(statement.fetch_all(&self.pool).await?)
    }

    /// 查询：返回第一行（没有则 `None`）。
    pub async fn fetch_optional<T>(&self, query: &PlatformQuery) -> DbResult<Option<T>>
    where
        T: for<'r> FromRow<'r, PgRow> + Send + Unpin,
    {
        let (sql, values) = query.render()?;
        let mut statement: QueryAs<Postgres, T, PgArguments> = sqlx::query_as(&sql);
        for value in values {
            statement = bind_row(statement, value);
        }
        Ok(statement.fetch_optional(&self.pool).await?)
    }

    /// 写操作：返回受影响行数（自动提交）。
    pub async fn execute(&self, query: &PlatformQuery) -> DbResult<u64> {
        let (sql, values) = query.render()?;
        let mut statement: Query<Postgres, PgArguments> = sqlx::query(&sql);
        for value in values {
            statement = bind_statement(statement, value);
        }
        Ok(statement.execute(&self.pool).await?.rows_affected())
    }

    /// 多操作形态：开一个事务（**不带**租户上下文）。
    pub async fn begin(&self) -> DbResult<PlatformTx> {
        let tx = self.pool.begin().await?;
        Ok(PlatformTx { tx })
    }
}

/// 平台级的一次事务。
pub struct PlatformTx {
    tx: sqlx::Transaction<'static, Postgres>,
}

impl PlatformTx {
    /// 查询：返回全部行。
    pub async fn fetch_all<T>(&mut self, query: &PlatformQuery) -> DbResult<Vec<T>>
    where
        T: for<'r> FromRow<'r, PgRow> + Send + Unpin,
    {
        let (sql, values) = query.render()?;
        let mut statement: QueryAs<Postgres, T, PgArguments> = sqlx::query_as(&sql);
        for value in values {
            statement = bind_row(statement, value);
        }
        Ok(statement.fetch_all(&mut *self.tx).await?)
    }

    /// 查询：返回第一行（没有则 `None`）。
    pub async fn fetch_optional<T>(&mut self, query: &PlatformQuery) -> DbResult<Option<T>>
    where
        T: for<'r> FromRow<'r, PgRow> + Send + Unpin,
    {
        let (sql, values) = query.render()?;
        let mut statement: QueryAs<Postgres, T, PgArguments> = sqlx::query_as(&sql);
        for value in values {
            statement = bind_row(statement, value);
        }
        Ok(statement.fetch_optional(&mut *self.tx).await?)
    }

    /// 写操作：返回受影响行数。
    pub async fn execute(&mut self, query: &PlatformQuery) -> DbResult<u64> {
        let (sql, values) = query.render()?;
        let mut statement: Query<Postgres, PgArguments> = sqlx::query(&sql);
        for value in values {
            statement = bind_statement(statement, value);
        }
        Ok(statement.execute(&mut *self.tx).await?.rows_affected())
    }

    /// 提交。
    pub async fn commit(self) -> DbResult<()> {
        Ok(self.tx.commit().await?)
    }

    /// 回滚。
    pub async fn rollback(self) -> DbResult<()> {
        Ok(self.tx.rollback().await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `?` 按顺序改成 `$1..$n`，绑定值数量必须与占位符一致。
    #[test]
    fn placeholders_are_rewritten_in_order() {
        let query = PlatformQuery::new(
            "SELECT tenant_id FROM platform_tenant WHERE status = ? AND tenant_id = ?",
        )
        .bind("active")
        .bind("acme");
        let (sql, values) = query.render().expect("应能渲染");
        assert_eq!(
            sql,
            "SELECT tenant_id FROM platform_tenant WHERE status = $1 AND tenant_id = $2"
        );
        assert_eq!(values.len(), 2);
    }

    /// 占位符与绑定值数量不一致 → 明确报错（不是把 `?` 原样发出去）。
    #[test]
    fn a_placeholder_mismatch_is_rejected() {
        let query = PlatformQuery::new("SELECT 1 WHERE a = ?");
        assert!(query.render().is_err());
    }
}
