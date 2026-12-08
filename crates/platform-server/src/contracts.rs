//! 外部模块契约的**在线发布**（固定地址，供接入方 / agent 直接访问）。
//!
//! **所有内容都在同一个路径下**（契约正文、说明文档、schema、示例、索引）：
//!
//! | 端点 | 内容 |
//! |---|---|
//! | `GET /contracts/external-module/v1/` | 契约索引（版本 + 文件清单 + sha256） |
//! | `GET /contracts/external-module/v1/index.json` | 同上（显式文件名，便于脚本取） |
//! | `GET /contracts/external-module/v1/<path>` | 契约文件（v1.md / INTEGRATION-GUIDE.md / schema/ …） |
//!
//! `/.well-known/external-module-contract` 只做 **301 重定向** 到 `index.json`（兼容旧地址）。
//!
//! # 为什么要有固定地址
//!
//! 接入方（尤其 agent）需要按 URL 取契约，而不是拿一个仓库压缩包。契约随平台发布
//! → 地址随平台版本固定，内容随发布更新；index 里带每个文件的 sha256，接入方可校验。
//!
//! # 安全
//!
//! 只允许读 `<root>` 之内的普通文件：`..` / 绝对路径 / 符号链接逃逸一律 404。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::{Path as AxumPath, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use serde_json::json;
use sha2::{Digest, Sha256};

/// 契约根目录的环境变量。
pub const CONTRACT_ROOT_ENV: &str = "BASE_CONTRACT_ROOT";
/// 默认根（镜像内随 `/app/contracts` 一起发布）。
const DEFAULT_ROOT: &str = "contracts/external-module-integration";
/// 契约名（index 里的 `contract`）。
const CONTRACT_NAME: &str = "external-module-integration";
/// 文件下载前缀（index 里的 `baseUrl`）。
const PUBLIC_PREFIX: &str = "/contracts/external-module/v1";

/// 契约发布状态。
#[derive(Clone)]
pub struct ContractsState {
    root: Arc<PathBuf>,
    index: Arc<serde_json::Value>,
}

impl ContractsState {
    /// 从环境变量构造（默认 `./contracts/external-module-integration`）。
    pub fn from_env() -> Self {
        Self::new(
            std::env::var(CONTRACT_ROOT_ENV).unwrap_or_else(|_| DEFAULT_ROOT.to_string()),
        )
    }

    /// 用指定根目录构造（启动时扫描一次并计算 sha256）。
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root: PathBuf = root.into();
        let index = build_index(&root);
        Self {
            root: Arc::new(root),
            index: Arc::new(index),
        }
    }
}

/// 构造路由（由装配层 merge 到根）。
pub fn router(state: ContractsState) -> Router {
    Router::new()
        // 旧地址只做重定向：契约内容**只在一个路径**下（不分裂成两处）。
        .route(
            "/.well-known/external-module-contract",
            get(|| async {
                axum::response::Redirect::permanent(&format!("{PUBLIC_PREFIX}/index.json"))
            }),
        )
        // 不带尾斜杠也进同一入口（避免「两个看起来像目录的地址返回不同东西」）。
        .route(
            PUBLIC_PREFIX,
            get(|| async { axum::response::Redirect::permanent(&format!("{PUBLIC_PREFIX}/")) }),
        )
        .route(&format!("{PUBLIC_PREFIX}/"), get(index))
        .route(&format!("{PUBLIC_PREFIX}/index.json"), get(index))
        .route(&format!("{PUBLIC_PREFIX}/{{*path}}"), get(file))
        .with_state(Arc::new(state))
}

async fn index(State(state): State<Arc<ContractsState>>) -> Response {
    axum::Json(state.index.as_ref().clone()).into_response()
}

async fn file(
    State(state): State<Arc<ContractsState>>,
    AxumPath(path): AxumPath<String>,
) -> Response {
    let Ok(root) = state.root.canonicalize() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(canonical) = root.join(&path).canonicalize() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !canonical.starts_with(&root) || !canonical.is_file() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(bytes) = tokio::fs::read(&canonical).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        [
            (header::CONTENT_TYPE, content_type_of(&canonical)),
            (header::CACHE_CONTROL, "public, max-age=300"),
        ],
        bytes,
    )
        .into_response()
}

fn build_index(root: &Path) -> serde_json::Value {
    let mut files = Vec::new();
    collect(root, root, &mut files);
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let version = std::fs::read_to_string(root.join("VERSION"))
        .map(|value| value.trim().to_string())
        .unwrap_or_default();
    json!({
        "contract": CONTRACT_NAME,
        "version": version,
        "baseUrl": PUBLIC_PREFIX,
        "files": files
            .iter()
            .map(|(path, sha, size, group)| json!({
                "path": path,
                "sha256": sha,
                "size": size,
                "group": group,
            }))
            .collect::<Vec<_>>(),
    })
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<(String, String, u64, String)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(root, &path, out);
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        let sha = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        // 顶层文件算 `docs`，其余按一级目录分组（便于接入方按类别过滤）。
        let group = rel
            .split_once('/')
            .map(|(head, _)| head.to_string())
            .unwrap_or_else(|| "docs".to_string());
        out.push((rel, sha, bytes.len() as u64, group));
    }
}

fn content_type_of(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "md" => "text/markdown; charset=utf-8",
        "json" => "application/json",
        "yaml" | "yml" => "application/yaml",
        "txt" => "text/plain; charset=utf-8",
        "py" => "text/x-python; charset=utf-8",
        "sh" => "text/x-shellscript; charset=utf-8",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_index_lists_files_with_sha256() {
        let root = std::env::temp_dir().join(format!("contracts-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(root.join("schema")).expect("建目录");
        std::fs::write(root.join("VERSION"), "1.0.0\n").expect("写");
        std::fs::write(root.join("v1.md"), "# v1\n").expect("写");
        std::fs::write(root.join("schema/manifest.schema.json"), "{}\n").expect("写");

        let state = ContractsState::new(&root);
        let index = state.index.as_ref();
        assert_eq!(index["version"], "1.0.0");
        assert_eq!(index["baseUrl"], PUBLIC_PREFIX);
        let files = index["files"].as_array().expect("files");
        let paths: Vec<&str> = files
            .iter()
            .filter_map(|entry| entry["path"].as_str())
            .collect();
        assert_eq!(paths, vec!["VERSION", "schema/manifest.schema.json", "v1.md"]);
        assert!(
            files.iter().all(|entry| entry["sha256"]
                .as_str()
                .is_some_and(|value| value.len() == 64)),
            "每个文件都要有 64 字符的 sha256"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
