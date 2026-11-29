# 外部模块接入契约 · 实现进度

> 分支：`feature/external-module`（worktree `feature-external-module/`）
> 契约正本：`BA/contracts/external-module-integration/v1.md`（draft）
> 最近提交：`30c04aa`（配置托管 + HTTP）、`b345ba7`（manifest/config 解析）

## 已完成

### 契约与文档

- 契约正文、接入流程、分发、准入检查表、4 个 prompt 已落在 `BA/contracts/`（`demand`，`c878a08`）。
- JSON Schema（manifest/admin/config/audit/problem）、两份 OpenAPI（平台侧/模块侧）、示例与零依赖校验脚本。
- `code/docs/contracts` 快照同步到 `api-conventions v3` / `extension-points v2`（工作区改动，未提交）。
- 前端：`PageRenderer`、`AppSettings`、`/admin/apps/:id/settings` 入口与路由、`admin.*` i18n；441 个 shell 测试通过。
- 契约归一：`BA/contracts/INDEX.md` 是唯一入口；临时分支与 `demand` 同一 commit。

### `crates/platform-external`（纯逻辑）

| 模块 | 内容 |
|---|---|
| `capability.rs` | 10 项能力、Display/FromStr、依赖表 |
| `config.rs` | descriptor、类型、四层 `merge_layers`（深合并/数组替换/null 清除） |
| `manifest.rs` | `ExternalManifest`、runtime/admin、`validate()` 与 `Issue` |
| `app_config.rs` | 四层解析、TTL 缓存（默认 120s）、写入校验、精确失效 |
| `http.rs`（feature `http`） | `GET /api/config/apps/{id}`、`GET .../users/{uid}`、`PUT ...` |
| `manifest_registry.rs` | publish/activate/rollback、contentHash 幂等、版本状态机 |
| `audit_ingest.rs` | 批次上限、字段校验、eventId 幂等窗口、敏感键拒绝、部分成功 |
| `signing.rs` | HMAC-SHA256 上下文签名/验签、±300s、nonce 重放、kid 轮换 |
| `gateway.rs` | Caller、路由规则、最长前缀授权、签名转发头 |
| `manifest_http.rs` | admin 描述、Pull、Push、activate |
| `audit_http.rs` | `POST /api/audit/ingest` |
| `pg_store.rs` | Postgres 三层读取、用户层写入/删除（需 DB） |
| `examples/assemble.rs` | 可运行装配：合并三组路由 + Caller 中间件 |
| `examples/pg_smoke.rs` | 真实 Postgres 冒烟：写用户配置 → 读回 → 删除 |

测试：`cargo test -p platform-external --features http` → **77 passed**。
装配示例已用 curl 验证：admin 描述、租户配置写入/读取、审计接收。
迁移 `20261129000100` 已在 podman Postgres 16 上应用；`platform_user_config` 的 RLS 已启用；
`pg_smoke` 在真实库上跑通写入/读取/删除。
静态检查：`cargo fmt --check`、`cargo clippy --all-targets --features http -- -D warnings` 均通过。

## 未完成（按契约 P0）

1. **P0-4 DB 持久化**：`app_config` 目前是进程内存储。需要：
   - 迁移 `platform_user_config`（tenant_id/user_id/app_id/key/value + RLS）；
   - 把 `AppConfigService` 的存储换成 `TenantDb` 实现（接口已隔离，替换点集中）；
   - 平台/租户层可复用 `platform_config` / `platform_tenant_config`。
2. **P0-4 审计接入**：`ConfigChange` 已产出，但还没接 `AuditSink`；需要转成 `config.update` / `user.config.update` 事件，批量聚合 `changedKeys`。
3. **P0-3 审计入链**：接收端点已完成；还缺把 accepted 事件交给 `platform-audit` 的调用。
4. **P0-2b manifest 持久化**：端点与状态机已完成；还缺 DB 持久化与 `contentHash` 计算（目前由调用方提供）。
5. **P0-1 网关挂载**：策略、签名头、Caller 已完成；还缺在 `platform-server` 中挂载、从 `RequestContext`/RBAC 构造 Caller、真实反代与限流。
6. **P0-5 签名密钥的装配**：签名/验签与多 kid 已完成；还缺密钥的存储、轮换调度与吊销接口。
7. **P0-7 契约测试**：HTTP 黑盒套件（目前是 crate 级单测）。
8. **P0-8 契约包**：`conformance/`、`examples/go-hello-module/`、`VERSION`/`SHA256SUMS`。
9. **P0-6 PageRenderer**：admin 描述的前端渲染（可复用刚完成的 UI 外壳）。

## 如何继续

```bash
cd feature-external-module

# 全量验证
cargo test -p platform-external --features http
cargo fmt --check -p platform-external
cargo clippy -p platform-external --all-targets --features http -- -D warnings
```

装配提示：

- 挂载 `platform_external::http::router(...)` 到 `platform-server`；
- 认证中间件负责验签/租户/权限，并把 `Caller { tenant_id, user_id }` 放进请求扩展；
- `AppConfigService` 的 descriptor 来自 manifest（`ExternalManifest.config`）；
- 不要修改 `crates/platform-core/`、`crates/platform-contracts/`（AGENTS.md 硬规则）。

## 已知偏差

- 存储是内存实现，重启丢失；HTTP 端点没有签名与权限（由装配层负责）。
- manifest 只有解析与校验，没有注册状态机。
- `admin` 的 section 用 `serde_json::Value` 存，校验时检查组件白名单；没有类型化每个组件的全部 props。
- 契约仍是 draft：字段名/范围可能调整，改动请同步 `v1.md` 与本 crate。

## 风险

- 契约 draft 与实现并行，字段漂移风险由 `validate()` 和示例测试挡住一部分，但需在 ratified 前做一次全量对账。
- 多副本下 TTL 缓存各自一份，靠失效事件/轮询收敛；`AppConfigService` 目前没有接入事件通道。
- `ConfigTarget` 的 tenant/user 是字符串；接 DB 时要补长度/字符校验，避免把非法 ID 带进查询。
