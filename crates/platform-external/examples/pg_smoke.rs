//! pg_store 的真实数据库冒烟：写用户配置 → 读回 → 删除。
//!
//! ```bash
//! DATABASE_URL=postgres://base:base@127.0.0.1:5433/base_dev \
//!   cargo run -q -p platform-external --example pg_smoke
//! ```

use serde_json::json;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::var("DATABASE_URL")?;
    let db = platform_db::TenantDb::connect(&url, platform_db::DbOptions::default()).await?;
    let store = platform_external::PgAppConfigStore::new(db);
    let ctx = platform_core::RequestContext::new()
        .with_tenant("t1")
        .with_user("u1");

    store
        .write_user(
            &ctx,
            "hello",
            "u1",
            &[("app.hello.mode".to_string(), json!("assist"))],
        )
        .await?;
    let values = store.read_user(&ctx, "hello", "u1").await?;
    println!("read: {values:?}");

    store.delete_user_key(&ctx, "u1", "app.hello.mode").await?;
    let after = store.read_user(&ctx, "hello", "u1").await?;
    println!("after delete: {after:?}");
    Ok(())
}
