//! manifest 持久化的真实数据库冒烟：写入 → 列出 → 改状态。
//!
//! ```bash
//! DATABASE_URL=postgres://base:base@127.0.0.1:5433/base_dev \
//!   cargo run -q -p platform-external --example pg_manifest_smoke
//! ```

use platform_external::manifest::ExternalManifest;
use platform_external::manifest_registry::{ManifestBundle, ManifestStatus};
use platform_external::{PgManifestStore, manifest_hash};

const MANIFEST: &str = r#"{
  "id": "hello",
  "name": "Hello",
  "version": "1.0.0",
  "capabilities": ["manifest", "config"],
  "permissions": [],
  "menus": [],
  "runtime": {
    "kind": "remote",
    "baseUrl": "https://hello.example.com",
    "contract": "1.0",
    "reachability": "bidirectional"
  }
}"#;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::var("DATABASE_URL")?;
    let db = platform_db::TenantDb::connect(&url, platform_db::DbOptions::default()).await?;
    let store = PgManifestStore::new(db);

    let manifest: ExternalManifest = serde_json::from_str(MANIFEST)?;
    let bundle = ManifestBundle {
        app_id: manifest.id.clone(),
        version: manifest.version.clone(),
        contract: "1.0".to_string(),
        content_hash: manifest_hash(&manifest)?,
        manifest,
        published_at: None,
        signature: None,
    };

    store.upsert(&bundle, ManifestStatus::Draft, &[]).await?;
    let rows = store.list("hello").await?;
    println!("rows: {}", rows.len());

    store
        .set_status("hello", "1.0.0", ManifestStatus::Active)
        .await?;
    let rows = store.list("hello").await?;
    println!("status: {:?}", rows[0].status);

    let active = store.list_active().await?;
    println!("active rows: {}", active.len());
    assert!(active.iter().any(|row| row.bundle.app_id == "hello"));
    Ok(())
}
