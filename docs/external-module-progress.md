# 外部模块接入契约 · 实现进度

> 分支：`feature/external-module`（worktree `feature-external-module/`）
> 契约正本：`BA/contracts/external-module-integration/v1.md`（draft）
> 最近提交：`a101b95`（server 挂载用户侧）、`e20a631`（越权修正）、`7da7a34`（授权策略）、`09dbdb9`（审计入链 + 事件）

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
| `http.rs` | 配置读写；`ConfigAuthorizer` 注入；写入成功发事件 |
| `pg_store.rs` | 三层读取、用户层写入/删除 |
| `examples/` | `assemble.rs`（可运行装配）、`pg_smoke.rs`、`pg_manifest_smoke.rs` |

测试：`cargo test -p platform-external --features http` → **105 passed**（82 + 4 + 19）。
迁移 `20261129000100_external_config`、`20261129000200_app_manifest` 已在 podman Postgres 16 上验证。
`pg_smoke` / `pg_manifest_smoke` 在真实库上跑通（含 `list_active`）。

### `crates/platform-server`（装配层）

`src/external.rs`：

- 启动时从 `platform_manifest` 表装载已激活 manifest，合并其 `config` 描述符构造 `AppConfigService`。
- 用户令牌中间件：`Authorization: Bearer` → `TokenVerifier` → `Caller` 注入请求扩展。
- `PlatformConfigAuthorizer`：`<appId>:config:read|write`；**user 层写本人配置免权限点**。
- 挂载 `/api/config/apps/{appId}`（GET/PUT）与 `/api/config/apps/{appId}/users/{userId}`（GET）。
- 装配级测试 `tests/external_config.rs` → 6 passed：401 / 403 / 读有效值 / 本人写 / 租户层拒绝。

`cargo test -p platform-server --lib` → 75 passed。

## 未完成

1. **服务令牌与密钥管理（阻塞服务侧全部端点）**：签名/验签已完成，但缺密钥的持久化、
   轮换调度与吊销接口。没有它就不该把 `manifest` / `audit/ingest` / `events` /
   `rbac/evaluate` 挂到公网 —— 当前**故意不挂**。
2. **manifest 出站拉取**：`POST /api/apps/{appId}/manifest/published` 尚未实现
   （需要 SSRF 受限的出站 HTTP 客户端）。
3. **descriptor 热更新**：配置描述符在启动时装载；manifest 重新激活后需重启生效。
   要改 `AppConfigService.descriptors` 为可替换（`RwLock`）并接 `manifest_registry`。
4. **配置变更进审计链**：`ConfigChange` 已产出，但用户配置写入还没调用 `AuditSink`。
5. **HTTP 黑盒 conformance**：目前是 crate 级单测 + Go 侧套件，缺平台侧反代/权限的端到端。
6. **限流与真实反代**：`gateway` 的策略与签名头就绪，`platform-server` 侧未接反代。
7. **多副本事件一致性**：事件总线是进程内的（提示性消息，可接受），但多副本下
   长轮询可能落在没有该事件的实例上 —— 上多副本前要换共享信道或改成短轮询。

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
