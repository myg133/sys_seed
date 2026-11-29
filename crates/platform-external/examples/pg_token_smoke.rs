//! 服务令牌的真实数据库冒烟：签发 → 认证 → 列表 → 吊销 → 认证失败。
//!
//! ```bash
//! DATABASE_URL=postgres://base:base@127.0.0.1:5433/base_dev \
//!   cargo run -q -p platform-external --example pg_token_smoke
//! ```

use std::sync::Arc;

use platform_external::{AppTokenService, PgAppTokenStore};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::var("DATABASE_URL")?;
    let db = platform_db::TenantDb::connect(&url, platform_db::DbOptions::default()).await?;
    let service = AppTokenService::new(Arc::new(PgAppTokenStore::new(db)));

    let issued = service.issue("smoke", Some("pg-smoke")).await?;
    println!("issued: {} ({})", issued.token_id, issued.token);

    let principal = service
        .authenticate(&issued.token)
        .await
        .expect("新签发的令牌必须能认证");
    println!("authenticated: {} / {}", principal.app_id, principal.token_id);

    let rows = service.list("smoke").await?;
    println!("rows: {}", rows.len());

    let revoked = service.revoke("smoke", &issued.token_id).await?;
    println!("revoked: {revoked}");
    assert!(service.authenticate(&issued.token).await.is_none());
    println!("after revoke: rejected");

    Ok(())
}
