# 外部模块接入契约 · 实现进度

> 分支：`feature/external-module`（worktree `feature-external-module/`）
> 契约正本：`BA/contracts/external-module-integration/v1.md`（draft）
> 最近提交：描述符热更新 + 服务端点限流

## 已完成

### 契约与文档

- 契约正文、接入流程、分发、准入检查表、4 个 prompt 在 `BA/contracts/external-module-integration/`（`demand`）。
- JSON Schema（manifest/admin/config/audit/problem）、两份 OpenAPI（平台侧/模块侧）、示例与零依赖校验脚本。
- `conformance/`（Go 套件）、`examples/go-hello-module/`、`VERSION`、`scripts/package.sh`。
- 契约归一：`BA/contracts/INDEX.md` 是唯一入口。

### `crates/platform-external`（逻辑层）

| 模块 | 内容 |
|---|---|
| `capability.rs` | 10 项能力、依赖表；未知能力告警而非失败 |
| `config.rs` | descriptor、四层 `merge_layers`（深合并/数组替换/null 清除） |
| `manifest.rs` | `ExternalManifest`、runtime/admin、`validate()` |
| `app_config.rs` | 四层解析、TTL 缓存（默认 120s）、写入校验、精确失效 |
| `manifest_registry.rs` | publish/activate/rollback、版本状态机 |
| `manifest_store.rs` | Postgres 持久化；`list()` 按应用、`list_active()` 全量激活 |
| `audit_ingest.rs` | 批次上限、字段校验、eventId 幂等窗口、`forget()` 回退 |
| `audit_bridge.rs` | 接收事件 → core 审计事件（失败加 `.failed`，traceId/errorCode 进 `after`） |
| `audit_http.rs` | `POST /api/audit/ingest`；注入 sink 后逐条入链，失败 500 并释放窗口 |
| `signing.rs` | HMAC-SHA256 上下文签名、±300s、nonce 重放、kid 轮换 |
| `gateway.rs` | Caller、最长前缀授权、`authorize_with`（接权限器，不展开权限列表） |
| `events.rs` | 进程内事件总线（按 app 分信道 + 有界历史 + `since` 游标） |
| `events_http.rs` | `GET /api/apps/{appId}/events` 长轮询（wait 1..=30，超时 204） |
| `rbac_http.rs` | `POST /api/rbac/evaluate`（allow / scope / condition） |
| `app_token.rs` | 服务令牌：格式 `sat.<app>.<kid>.<secret>`、**只存 SHA-256 摘要**、常数时间比对 |
| `app_token_store.rs` | 令牌的 Postgres 存储（签发 / 查 / 吊销 / 列表） |
| `token_http.rs` | `GET/POST /api/apps/{appId}/tokens`、`DELETE .../{tokenId}`（明文只返回一次） |
| `service_limit.rs` | 服务端点限流接缝（trait + 操作名映射），实现由装配层注入 |
| `http.rs` | 配置读写；`ConfigAuthorizer` 注入；写入成功发事件 |
| `pg_store.rs` | 三层读取、用户层写入/删除 |
| `examples/` | `assemble.rs`（可运行装配）、`pg_smoke.rs`、`pg_manifest_smoke.rs` |

测试：`cargo test -p platform-external --features http` → **105 passed**（82 + 4 + 19）。
迁移 `20261129000100_external_config`、`20261129000200_app_manifest` 已在 podman Postgres 16 上验证。
`pg_smoke` / `pg_manifest_smoke` 在真实库上跑通（含 `list_active`）。

### `crates/platform-server`（装配层）

`src/external.rs`，**两套凭据互不混用**：

| 方向 | 凭据 | 端点 |
|---|---|---|
| 浏览器用户 | 用户令牌（JWT） | `/api/config/apps/*`、`/api/apps/{appId}/tokens*` |
| 模块服务端 | 服务令牌（`sat.…`） | manifest / events / audit / rbac evaluate |

- 启动时从 `platform_manifest` 装载已激活 manifest：构造 descriptor 与 `ManifestRegistry`。
- 用户令牌中间件：`Bearer` → `TokenVerifier` → `Caller`。
- 服务令牌中间件：`Bearer` → 令牌服务认证 → `AppPrincipal`；**再把路径里的 `{appId}` 与令牌绑定的应用比对**，不匹配 403。
- `/api/audit/ingest` 路径里没有 appId，改由 `require_module_match` 比对事件里的 `module`。
- `PlatformConfigAuthorizer`：`<appId>:config:read|write`；user 层写本人配置免权限点。
- `PlatformAppAdmin`：能写该应用配置 = 能签发/吊销它的令牌。
- **描述符热更新**：`manifest_http` 激活成功后回调 `ManifestListener` →
  `AppConfigService::replace_descriptors`（清缓存、递增 revision），**不用重启**。
- **服务端点限流**：认证后、进 handler 前限流；配额 `audit.ingest 600/min`、
  `events 1200/min`、`manifest 60/min`、`rbac.evaluate 600/min`；**fail open**
  （限流器故障时放行 —— 这是审计链路，多放一次比拒一次合法写入更安全）。

测试：`cargo test -p platform-server --lib` → 77 passed；`--test external_config` → 10 passed
（含「服务令牌只能碰自己的 app」「用户令牌打服务端点 401」）。

## 未完成

1. **平台 → 模块的 HMAC 密钥**：`signing.rs` 能签能验，但「平台持有 secret 去签」这一侧
   需要**可逆加密**存储（与服务令牌的摘要存储不同）。这张表还没建。
2. **manifest 出站拉取**：`POST /api/apps/{appId}/manifest/published` 未实现
   （要 SSRF 受限的出站客户端）。
3. **密钥轮换调度**：签发/吊销是手动的，没有自动轮换任务与到期提醒。
4. **HTTP 黑盒 conformance**：crate 级单测 + Go 套件已有，缺平台侧端到端（真库 + 真令牌）。
5. **限流配额可配置**：当前配额硬编码在 `PlatformRateLimiter::service_limit`，
   要挪到部署配置（`DeployConfig`）。
6. **多副本事件一致性**：事件总线是进程内的，多副本下长轮询可能落在没有该事件的实例。
7. **`rbac/evaluate` 的跨租户查询**：服务令牌不绑租户，因此可以查任意租户的权限；
   上线前要么给令牌加租户白名单，要么依赖限流 + 审计发现异常。

## 如何继续

```bash
cd feature-external-module

# 逻辑层
cargo test -p platform-external --features http
cargo fmt --check -p platform-external
cargo clippy -p platform-external --all-targets --features http -- -D warnings

# 装配层
cargo test -p platform-server --lib --test external_config
cargo clippy -p platform-server --lib --no-deps -- -D warnings
```

⚠️ `cargo clippy -p platform-server --all-targets` 会连带检查依赖 crate，而
`platform-observability` 有 65 个**既有** clippy 错误 —— 与本特性无关，用 `--no-deps` 限定。

真实库：

```bash
podman start base-postgres   # 127.0.0.1:5433，base/base，库 base_dev
DATABASE_URL=postgres://base:base@127.0.0.1:5433/base_dev \
  cargo run -q -p platform-external --example pg_manifest_smoke --features http
```

## 已知偏差

- 契约仍是 draft：字段名/范围可能调整，改动要同步 `v1.md` 与本 crate。
- `admin` 的 section 用 `serde_json::Value` 存，只校验组件白名单，没有类型化全部 props。
- 配置描述符随启动装载（见"未完成 3"）。

## 风险

- 服务令牌落地前，服务侧端点不能上线；先上线只会变成"用用户令牌调服务接口"的安全债。
- 多副本下 TTL 缓存各自一份，靠事件/轮询收敛；事件总线本身也是进程内的。
- `ConfigTarget` 的 tenant/user 是字符串，接 DB 时已由 `TenantQuery` 绑定，但仍缺长度/字符校验。
