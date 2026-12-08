//! 外部模块契约的**在线发布**（固定地址，供接入方 / agent 直接访问）。
//!
//! # 版本从哪来
//!
//! **目录即版本**：契约根下每个 `v<N>.md` 就是一个已发布版本（`v1.md` → `v1`）。
//!
//! - 版本专属文件可以放在同名目录（`v2/`）里，访问时**覆盖**根目录的同名文件；
//! - `stable` 文件（内容如 `v2`）指定当前稳定版本；没有就取**最高版本**；
//! - 每个版本可用 `vN/VERSION` 覆盖根 `VERSION`（API 版本号）。
//!
//! 加一个 `v2.md`（可选再建 `v2/`）→ 重启后 `/contracts/external-module/index.json`
//! 自动多出 `v2`，路径 `/contracts/external-module/v2/` 立即可用。**不需要改代码。**
//!
//! # 端点
//!
//! | 端点 | 内容 |
//! |---|---|
//! | `GET /contracts/external-module/index.json` | 版本发现：`stable` + `versions[]` |
//! | `GET /contracts/external-module/{version}/` | 该版本索引（文件清单 + sha256） |
//! | `GET /contracts/external-module/{version}/index.json` | 同上（显式文件名） |
//! | `GET /contracts/external-module/{version}/<path>` | 该版本的文件 |
//! | `GET /.well-known/external-module-contract` | 308 → **固定地址** `index.json` |
//!
//! 未发布的版本（`/v9/`、`/latest/`）返回 **404 JSON**（`CONTRACT_VERSION_UNKNOWN`
//! + `availableVersions`），**不会**落到前端 SPA 的 HTML。
//!
//! # 安全
//!
//! 只允许读 `<root>` 之内的普通文件：`..` / 绝对路径 / 符号链接逃逸一律 404。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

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
/// 版本发现的父路径。
const DISCOVERY_PREFIX: &str = "/contracts/external-module";
/// 指定稳定版本的文件名（内容如 `v2`）。
const STABLE_FILE: &str = "stable";
/// API 版本号的文件名（内容如 `1.0.0`）。
const VERSION_FILE: &str = "VERSION";

/// 一个已发布的契约版本。
#[derive(Debug, Clone)]
pub struct ContractVersion {
    /// 版本标识（`v1` / `v2`）。
    pub version: String,
    /// API 版本号（`1.0.0`）。
    pub api_version: String,
    /// 版本入口文件（`v1.md`）。
    pub entry: String,
    /// 版本描述（入口文件的首行标题，去掉 `#`）；空则省略。
    pub description: Option<String>,
    /// 发布时间（入口文件的 mtime，RFC 3339）。
    pub released_at: Option<String>,
    /// 版本专属目录（存在时覆盖根目录同名文件）。
    pub overlay: Option<PathBuf>,
    /// 预计算的该版本索引。
    index: serde_json::Value,
}

impl ContractVersion {
    /// 该版本的访问前缀（`/contracts/external-module/v2`）。
    pub fn base_url(&self) -> String {
        format!("{DISCOVERY_PREFIX}/{}", self.version)
    }
}

/// 契约发布状态。
#[derive(Clone)]
pub struct ContractsState {
    root: Arc<PathBuf>,
    /// 全部版本，**新的在前**。
    versions: Arc<Vec<ContractVersion>>,
    /// 当前稳定版本（`v1`）。
    stable: Arc<String>,
}

impl ContractsState {
    /// 从环境变量构造（默认 `./contracts/external-module-integration`）。
    pub fn from_env() -> Self {
        Self::new(
            std::env::var(CONTRACT_ROOT_ENV).unwrap_or_else(|_| DEFAULT_ROOT.to_string()),
        )
    }

    /// 用指定根目录构造（启动时扫描版本并计算 sha256）。
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root: PathBuf = root.into();
        let versions = scan_versions(&root);
        let stable = read_stable(&root, &versions);
        Self {
            root: Arc::new(root),
            versions: Arc::new(versions),
            stable: Arc::new(stable),
        }
    }

    fn version(&self, version: &str) -> Option<&ContractVersion> {
        self.versions.iter().find(|v| v.version == version)
    }

    fn stable_version(&self) -> Option<&ContractVersion> {
        self.version(&self.stable)
            .or_else(|| self.versions.first())
    }
}

/// 构造路由（由装配层 merge 到根）。
pub fn router(state: ContractsState) -> Router {
    let state = Arc::new(state);
    Router::new()
        // 旧地址只做重定向：契约内容**只在一个路径**下（不分裂成两处）。
        .route(
            "/.well-known/external-module-contract",
            // 版本说明**只有一份**，固定在 `{DISCOVERY_PREFIX}/index.json` ——
            // 不能重定向到某个版本的目录里（否则「版本说明」又跟着版本走了）。
            get(|| async {
                axum::response::Redirect::permanent(&format!("{DISCOVERY_PREFIX}/index.json"))
            }),
        )
        // 版本发现。
        .route(DISCOVERY_PREFIX, get(discovery))
        .route(&format!("{DISCOVERY_PREFIX}/"), get(discovery))
        .route(&format!("{DISCOVERY_PREFIX}/index.json"), get(discovery))
        // 具体版本：不带尾斜杠 → 重定向到目录形式。
        .route(&format!("{DISCOVERY_PREFIX}/{{version}}"), get(version_redirect))
        // 带尾斜杠：`{*path}` 不匹配空剩余，必须单独注册。
        .route(&format!("{DISCOVERY_PREFIX}/{{version}}/"), get(version_index))
        .route(
            &format!("{DISCOVERY_PREFIX}/{{version}}/{{*path}}"),
            get(version_file),
        )
        .with_state(state)
}

/// 版本发现：稳定版本 + 全部版本入口。
async fn discovery(State(state): State<Arc<ContractsState>>) -> Response {
    let versions: Vec<serde_json::Value> = state
        .versions
        .iter()
        .map(|version| {
            json!({
                "version": version.version,
                "apiVersion": version.api_version,
                "entry": version.entry,
                "description": version.description,
                "index": format!("{}/index.json", version.base_url()),
                "baseUrl": version.base_url(),
                "releasedAt": version.released_at,
            })
        })
        .collect();
    axum::Json(json!({
        "contract": CONTRACT_NAME,
        "stable": state.stable.as_str(),
        "versions": versions,
    }))
    .into_response()
}

async fn version_redirect(AxumPath(version): AxumPath<String>) -> Response {
    axum::response::Redirect::permanent(&format!("{DISCOVERY_PREFIX}/{version}/")).into_response()
}

async fn version_index(
    State(state): State<Arc<ContractsState>>,
    AxumPath(version): AxumPath<String>,
) -> Response {
    match state.version(&version) {
        Some(version) => axum::Json(version.index.clone()).into_response(),
        None => unknown_version_response(&state, &version),
    }
}

async fn version_file(
    State(state): State<Arc<ContractsState>>,
    AxumPath((version, path)): AxumPath<(String, String)>,
) -> Response {
    let Some(published) = state.version(&version) else {
        return unknown_version_response(&state, &version);
    };
    // `/{version}/index.json` 是索引本身。
    if path == "index.json" {
        return axum::Json(published.index.clone()).into_response();
    }
    // 版本专属目录优先（覆盖根目录同名文件）。
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(overlay) = &published.overlay {
        candidates.push(overlay.join(&path));
    }
    candidates.push(state.root.join(&path));

    let Ok(root) = state.root.canonicalize() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    for candidate in candidates {
        let Ok(canonical) = candidate.canonicalize() else {
            continue;
        };
        if !canonical.starts_with(&root) || !canonical.is_file() {
            continue;
        }
        let Ok(bytes) = tokio::fs::read(&canonical).await else {
            continue;
        };
        return (
            [
                (header::CONTENT_TYPE, content_type_of(&canonical)),
                (header::CACHE_CONTROL, "public, max-age=300"),
            ],
            bytes,
        )
            .into_response();
    }
    // 版本存在但文件不存在：也返回 JSON（不要落到 SPA）。
    (
        StatusCode::NOT_FOUND,
        axum::Json(json!({
            "code": "CONTRACT_FILE_NOT_FOUND",
            "detail": format!("`{path}` is not published in contract version `{version}`"),
            "index": format!("{DISCOVERY_PREFIX}/{version}/index.json"),
        })),
    )
        .into_response()
}

fn unknown_version_response(state: &ContractsState, version: &str) -> Response {
    let available: Vec<&str> = state
        .versions
        .iter()
        .map(|published| published.version.as_str())
        .collect();
    (
        StatusCode::NOT_FOUND,
        axum::Json(json!({
            "code": "CONTRACT_VERSION_UNKNOWN",
            "detail": format!(
                "contract version `{version}` is not published; \
                 see {DISCOVERY_PREFIX}/index.json for the available versions"
            ),
            "availableVersions": available,
            "index": format!("{DISCOVERY_PREFIX}/index.json"),
        })),
    )
        .into_response()
}

// ---------------------------------------------------------------------------
// 扫描与索引
// ---------------------------------------------------------------------------

/// `v2.md` → `(2, "v2")`。
fn parse_version_entry(name: &str) -> Option<(u64, String)> {
    let number = name.strip_prefix('v')?.strip_suffix(".md")?;
    if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((number.parse().ok()?, format!("v{number}")))
}

/// 入口文件首行的 `# 标题`（去掉井号与空白）。
fn read_entry_description(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    text.lines()
        .next()
        .map(str::trim)
        .and_then(|line| line.strip_prefix('#'))
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(str::to_string)
}

fn read_trimmed(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn format_mtime(time: SystemTime) -> Option<String> {
    let moment = time::OffsetDateTime::from(time);
    moment
        .format(&time::format_description::well_known::Rfc3339)
        .ok()
}

/// 扫描根目录下的全部 `vN.md`，按版本号**降序**（新的在前）。
fn scan_versions(root: &Path) -> Vec<ContractVersion> {
    let global_api = read_trimmed(&root.join(VERSION_FILE)).unwrap_or_default();
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut scanned: Vec<(u64, String, String, PathBuf, Option<String>)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some((number, version)) = parse_version_entry(&name) else {
            continue;
        };
        let overlay_path = root.join(&version);
        let released_at = std::fs::metadata(entry.path())
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(format_mtime);
        scanned.push((number, version, name, overlay_path, released_at));
    }
    scanned.sort_by(|a, b| b.0.cmp(&a.0));

    let all_versions: Vec<String> = scanned.iter().map(|(_, v, _, _, _)| v.clone()).collect();
    scanned
        .into_iter()
        .map(|(_, version, entry, overlay_path, released_at)| {
            let has_overlay = overlay_path.is_dir();
            let api_version = if has_overlay {
                read_trimmed(&overlay_path.join(VERSION_FILE))
            } else {
                None
            }
            .unwrap_or_else(|| global_api.clone());
            let index = build_version_index(
                root,
                &version,
                &entry,
                &api_version,
                has_overlay.then_some(overlay_path.as_path()),
                &all_versions,
            );
            let description = read_entry_description(&root.join(&entry));
            ContractVersion {
                version,
                api_version,
                entry,
                description,
                released_at,
                overlay: has_overlay.then_some(overlay_path),
                index,
            }
        })
        .collect()
}

/// `stable` 文件指定稳定版本；缺失或指向不存在的版本时取最高版本。
fn read_stable(root: &Path, versions: &[ContractVersion]) -> String {
    let declared = read_trimmed(&root.join(STABLE_FILE));
    if let Some(declared) = declared {
        if versions.iter().any(|v| v.version == declared) {
            return declared;
        }
    }
    versions
        .first()
        .map(|v| v.version.clone())
        .unwrap_or_default()
}

/// 某个版本视角的文件清单：根目录文件（跳过其它版本）+ 版本专属目录覆盖。
fn build_version_index(
    root: &Path,
    version: &str,
    entry: &str,
    api_version: &str,
    overlay: Option<&Path>,
    all_versions: &[String],
) -> serde_json::Value {
    let mut raw = Vec::new();
    collect(root, root, &mut raw);

    let mut files: BTreeMap<String, (String, u64, String)> = BTreeMap::new();
    for (path, sha, size, group) in raw {
        if belongs_to_other_version(&path, version, entry, all_versions) {
            continue;
        }
        // 发布元数据不是契约内容，不进文件清单。
        if path == STABLE_FILE || path == VERSION_FILE {
            continue;
        }
        files.insert(path, (sha, size, group));
    }
    if let Some(overlay) = overlay {
        let mut overlaid = Vec::new();
        collect(overlay, overlay, &mut overlaid);
        for (path, sha, size, group) in overlaid {
            files.insert(path, (sha, size, group));
        }
    }

    json!({
        "contract": CONTRACT_NAME,
        "version": version,
        "apiVersion": api_version,
        "entry": entry,
        "baseUrl": format!("{DISCOVERY_PREFIX}/{version}"),
        "files": files
            .into_iter()
            .map(|(path, (sha, size, group))| json!({
                "path": path,
                "sha256": sha,
                "size": size,
                "group": group,
            }))
            .collect::<Vec<_>>(),
    })
}

/// 该路径是否属于**别的**版本（其它版本的入口文件或版本目录）。
fn belongs_to_other_version(
    path: &str,
    current: &str,
    current_entry: &str,
    all_versions: &[String],
) -> bool {
    if path == current_entry {
        return false;
    }
    let head = path.split('/').next().unwrap_or(path);
    if let Some((_, version)) = parse_version_entry(head) {
        return version != current;
    }
    all_versions
        .iter()
        .any(|version| head == version && version != current)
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

    fn fixture() -> PathBuf {
        let root = std::env::temp_dir().join(format!("contracts-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(root.join("schema")).expect("建目录");
        std::fs::write(root.join("VERSION"), "1.0.0\n").expect("写");
        std::fs::write(root.join("v1.md"), "# v1\n").expect("写");
        std::fs::write(root.join("schema/manifest.schema.json"), "{}\n").expect("写");
        root
    }

    async fn get(app: Router, uri: &str) -> (StatusCode, String) {
        use tower::ServiceExt;
        let response = app
            .oneshot(
                axum::http::Request::builder()
                    .uri(uri)
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .unwrap();
        (status, String::from_utf8_lossy(&bytes).to_string())
    }

    #[test]
    fn the_index_lists_files_with_sha256() {
        let root = fixture();
        let state = ContractsState::new(&root);
        let index = state
            .stable_version()
            .expect("至少有一个版本")
            .index
            .clone();
        assert_eq!(index["version"], "v1");
        assert_eq!(index["apiVersion"], "1.0.0");
        let files = index["files"].as_array().expect("files");
        let paths: Vec<&str> = files
            .iter()
            .filter_map(|entry| entry["path"].as_str())
            .collect();
        assert_eq!(paths, vec!["schema/manifest.schema.json", "v1.md"]);
        assert!(
            files.iter().all(|entry| entry["sha256"]
                .as_str()
                .is_some_and(|value| value.len() == 64)),
            "每个文件都要有 64 字符的 sha256"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn discovery_reports_every_published_version() {
        let root = fixture();
        // 只加文件、不改代码 → 新版本自动出现。
        std::fs::write(root.join("v2.md"), "# v2\n").expect("写");
        std::fs::create_dir_all(root.join("v2")).expect("建目录");
        std::fs::write(root.join("v2/VERSION"), "2.0.0\n").expect("写");
        std::fs::write(root.join("stable"), "v2\n").expect("写");

        let app = router(ContractsState::new(&root));
        let (status, body) = get(app.clone(), "/contracts/external-module/index.json").await;
        assert_eq!(status, StatusCode::OK);
        let value: serde_json::Value = serde_json::from_str(&body).expect("必须是 JSON");
        assert_eq!(value["stable"], "v2");
        let versions: Vec<&str> = value["versions"]
            .as_array()
            .expect("versions")
            .iter()
            .filter_map(|item| item["version"].as_str())
            .collect();
        assert_eq!(versions, vec!["v2", "v1"], "新的在前：{body}");
        // 版本说明里要有描述（入口文件首行标题）与 path。
        assert_eq!(value["versions"][0]["description"], "v2", "{body}");
        assert_eq!(value["versions"][0]["entry"], "v2.md", "{body}");

        // 固定地址的旧别名必须指向**版本发现**，不能指进某个版本目录。
        let (status, _) = get(app.clone(), "/.well-known/external-module-contract").await;
        assert_eq!(status, StatusCode::PERMANENT_REDIRECT);

        // v1 的清单里不能出现 v2 的正文。
        let (status, body) = get(app.clone(), "/contracts/external-module/v1/index.json").await;
        assert_eq!(status, StatusCode::OK);
        let index: serde_json::Value = serde_json::from_str(&body).unwrap();
        let paths: Vec<&str> = index["files"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item["path"].as_str())
            .collect();
        assert!(paths.contains(&"v1.md"), "{paths:?}");
        assert!(!paths.contains(&"v2.md"), "v1 视图不能列出 v2 的正文：{paths:?}");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn version_overlay_overrides_shared_files() {
        let root = fixture();
        std::fs::write(root.join("v2.md"), "# v2\n").expect("写");
        std::fs::create_dir_all(root.join("v2/schema")).expect("建目录");
        std::fs::write(root.join("v2/schema/manifest.schema.json"), "{\"v\":2}\n").expect("写");

        let app = router(ContractsState::new(&root));
        let (status, body) =
            get(app, "/contracts/external-module/v2/schema/manifest.schema.json").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "{\"v\":2}\n", "版本目录必须覆盖根目录同名文件");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn unknown_versions_are_404_json_not_spa_html() {
        let root = fixture();
        let app = router(ContractsState::new(&root));
        for uri in [
            "/contracts/external-module/v9/",
            "/contracts/external-module/v9/v1.md",
            "/contracts/external-module/latest/",
        ] {
            let (status, body) = get(app.clone(), uri).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{uri} 必须是 404");
            let value: serde_json::Value =
                serde_json::from_str(&body).unwrap_or_else(|_| panic!("{uri} 必须返回 JSON：{body}"));
            assert_eq!(value["code"], "CONTRACT_VERSION_UNKNOWN", "{uri}: {body}");
            assert_eq!(value["availableVersions"][0], "v1");
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
