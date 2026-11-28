//! 装配示例：把 config / manifest / audit 三组路由组合成一个可运行服务。
//!
//! 用内存实现，不依赖数据库；生产装配把 `AppConfigService` 换成
//! `PgAppConfigStore` + 缓存，并注入真实的 Caller 中间件。
//!
//! ```bash
//! cargo run -p platform-external --example assemble --features http
//! ```

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use axum::extract::Request;
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::Router;

use platform_external::app_config::AppConfigService;
use platform_external::audit_http::{AuditHttpState, router as audit_router};
use platform_external::audit_ingest::AuditIngestService;
use platform_external::config::ConfigDescriptor;
use platform_external::http::{AppConfigState, Caller};
use platform_external::manifest::ExternalManifest;
use platform_external::manifest_http::{ManifestHttpState, router as manifest_router};
use platform_external::manifest_registry::{ManifestBundle, ManifestRegistry};

const MANIFEST: &str = r#"{
  "id": "hello",
  "name": "Hello",
  "version": "1.0.0",
  "capabilities": ["manifest", "config", "admin-ui", "events"],
  "permissions": [
    { "code": "hello:config:read", "name": "read", "type": "menu" }
  ],
  "menus": [],
  "config": {
    "app.hello.mode": {
      "type": "enum",
      "scopes": ["platform", "tenant", "user"],
      "userEditable": true,
      "labelKey": "hello.mode",
      "default": "guide",
      "options": [
        { "value": "guide", "labelKey": "guide" },
        { "value": "assist", "labelKey": "assist" }
      ]
    }
  },
  "runtime": {
    "kind": "remote",
    "baseUrl": "http://127.0.0.1:8099",
    "contract": "1.0",
    "reachability": "bidirectional"
  },
  "admin": {
    "version": "1.1",
    "pages": [
      {
        "id": "settings",
        "placement": "app",
        "title": "Settings",
        "sections": [
          { "component": "form", "title": "General",
            "source": { "type": "config", "scope": "tenant" },
            "fields": [{ "key": "app.hello.mode", "label": "Mode", "type": "select",
                         "options": ["guide", "assist"] }] }
        ]
      }
    ]
  }
}"#;

async fn inject_demo_caller(mut request: Request, next: Next) -> Response {
    let tenant = request
        .headers()
        .get("x-demo-tenant")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("demo")
        .to_string();
    let user = request
        .headers()
        .get("x-demo-user")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    request
        .extensions_mut()
        .insert(Caller::new(tenant, user, vec!["*".to_string()]));
    next.run(request).await
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest: ExternalManifest = serde_json::from_str(MANIFEST)?;
    let mut descriptors: BTreeMap<String, ConfigDescriptor> = BTreeMap::new();
    for (key, descriptor) in &manifest.config {
        descriptors.insert(key.clone(), descriptor.clone());
    }

    let mut registry = ManifestRegistry::default();
    registry.publish(ManifestBundle {
        app_id: manifest.id.clone(),
        version: manifest.version.clone(),
        contract: "1.0".to_string(),
        content_hash: "assemble-h1".to_string(),
        manifest,
        published_at: None,
        signature: None,
    })?;
    registry.activate("hello", "1.0.0")?;

    let config = Arc::new(AppConfigService::new(descriptors));
    let registry = Arc::new(RwLock::new(registry));
    let audit = Arc::new(AuditIngestService::default());

    let config_router = platform_external::http::router(AppConfigState::new(config))
        .layer(middleware::from_fn(inject_demo_caller));
    let app = Router::new()
        .merge(config_router)
        .merge(manifest_router(ManifestHttpState::new(registry)))
        .merge(audit_router(AuditHttpState::new(audit)));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:8099").await?;
    println!("assemble listening on http://127.0.0.1:8099");
    axum::serve(listener, app).await?;
    Ok(())
}
