# 契约文件地图（external-module-integration v1.0.0）

> 本文件回答三个问题：**每个文件是什么、在线地址怎么拼、版本怎么演进**。
> 在线入口：`GET /contracts/external-module/v1/`（索引 + 文件都在同一个路径下）。

## 1. 版本规则

| 概念 | 值 | 说明 |
|---|---|---|
| 契约名 | `external-module-integration` | 固定 |
| 当前版本 | `1.0.0`（见 [`VERSION`](VERSION)） | 语义化版本 |
| 主版本目录 | `v1` | 在线路径 `/contracts/external-module/v1/`；**v1 内向后兼容** |
| 变更记录 | [`CHANGELOG.md`](CHANGELOG.md) | 每次发布追加一条；破坏性变更升主版本并开 `v2` 目录 |

**兼容性承诺**：`v1` 路径下的契约只做**向后兼容**的增补（新增可选字段、新增端点）。
破坏性变更（删除字段、改语义、改必填）一律升主版本，旧路径继续保留。

## 2. 文件清单

### 根目录（先读这几份）

| 文件 | 作用 | 在线路径（相对 `v1/`） |
|---|---|---|
| `v1.md` | **契约正文**：端点、字段、错误码、配置语义、事件 | `v1.md` |
| `INTEGRATION-GUIDE.md` | **接入指南**：从零到跑通的完整步骤（含 Go 示例） | `INTEGRATION-GUIDE.md` |
| `onboarding.md` | 接入流程（谁做什么、需要哪些凭据） | `onboarding.md` |
| `checklist.md` | 准入检查表（上线前逐条勾） | `checklist.md` |
| `distribution.md` | 契约分发形态（bundle 结构、打包、校验） | `distribution.md` |
| `CHANGELOG.md` | 版本变更记录 | `CHANGELOG.md` |
| `VERSION` | 当前版本号（纯文本） | `VERSION` |
| `FILE-MAP.md` | 本文件 | `FILE-MAP.md` |

### `schema/` — JSON Schema（机器校验）

| 文件 | 校验对象 | 在线路径 |
|---|---|---|
| `manifest.schema.json` | manifest（`runtime` / `permissions` / `config` / `admin` / `errorCodes`） | `schema/manifest.schema.json` |
| `admin.schema.json` | 管理面描述（`admin.pages`） | `schema/admin.schema.json` |
| `config.schema.json` | 配置 descriptor + 对象 schema 子集 | `schema/config.schema.json` |
| `audit-event.schema.json` | 审计事件（**必填字段以它为准**） | `schema/audit-event.schema.json` |
| `problem.schema.json` | ProblemDetails 错误体 | `schema/problem.schema.json` |

### `openapi/` — OpenAPI 描述

| 文件 | 方向 | 在线路径 |
|---|---|---|
| `platform-api.openapi.yaml` | 应用 → 平台（manifest / 配置 / 事件 / 审计） | `openapi/platform-api.openapi.yaml` |
| `module-api.openapi.yaml` | 平台 → 模块（健康检查 / 事件 / manifest） | `openapi/module-api.openapi.yaml` |

### `examples/` — 可直接跑的示例

| 文件 | 说明 |
|---|---|
| `manifest.aibridge.json` | 完整 manifest 示例（AI-Bridge） |
| `audit-event.json` | 审计事件示例 |
| `problem.json` | 错误体示例 |
| `go-hello-module/` | Go 最小接入示例（`main.go` + `manifest.json` + 测试） |

### `prompts/` — 给接入方 agent 的提示词

`01-design-review.md` → `02-implement.md` → `03-self-check.md` → `04-troubleshoot.md`（顺序使用），`README.md` 是索引。

### `scripts/` — 零依赖工具

| 文件 | 作用 |
|---|---|
| `check-examples.py` | 用 `schema/` 校验 `examples/`（无第三方依赖） |
| `package.sh` | 把本目录打成自包含 bundle（含 `SHA256SUMS`） |

### `conformance/` — 一致性测试

`run.sh` + `README.md`：对一个真实模块跑契约符合性检查。

## 3. 在线地址怎么拼

```text
索引：      GET /contracts/external-module/v1/
显式索引：  GET /contracts/external-module/v1/index.json      （脚本用；含每个文件的 sha256）
文件：      GET /contracts/external-module/v1/<上表的在线路径>
```

`index.json` 的 `files[]` 每项包含 `path` / `sha256` / `size` / `group`，可用来校验下载内容。

## 4. 升级时会发生什么

- **补丁 / 次版本**（`1.0.x` / `1.x.0`）：新增可选字段、说明修正；同一 `v1/` 路径下文件内容更新，`index.json` 的 sha256 变化。
- **主版本**（`2.0.0`）：开 `/contracts/external-module/v2/`，`v1/` 冻结保留（至少一个大版本周期）。
