//! manifest 草稿的真库冒烟：注册应用时生成草稿 → 幂等 → 可查询。
//!
//! ```bash
//! DATABASE_URL=postgres://base:base@127.0.0.1:5433/base_dev \
//!   cargo run -q -p platform-server --example pg_draft_smoke
//! ```

use platform_app::manifest_draft::ManifestDraftSink;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::var("DATABASE_URL")?;
    let db = platform_db::TenantDb::connect(&url, platform_db::DbOptions::default()).await?;
    let drafts = platform_server::external::ExternalManifestDrafts::new(
        platform_external::PgManifestStore::new(db),
        None,
    );

    let first = drafts.ensure_draft("smoke-draft", "Smoke Draft").await?;
    println!(
        "first : created={} version={}",
        first.created, first.version
    );

    let second = drafts.ensure_draft("smoke-draft", "Smoke Draft").await?;
    println!(
        "second: created={} version={}",
        second.created, second.version
    );

    assert!(first.created, "首次必须创建草稿");
    assert!(!second.created, "重复调用必须幂等");
    assert_eq!(first.version, "0.1.0");

    // 回读确认真的落库了。
    let db = platform_db::TenantDb::connect(&url, platform_db::DbOptions::default()).await?;
    let store = platform_external::PgManifestStore::new(db);
    let rows = store.list("smoke-draft").await?;
    println!("rows  : {}", rows.len());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].bundle.version, "0.1.0");

    Ok(())
}
