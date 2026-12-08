# 接入联调问题清单：AI-Bridge（2026-12-08）

- **来源**: AI-Bridge 接入联调（appId `aibridge-anchnet`，tenantId `aibridge`）
- **契约版本**: external-module-integration v1.0.0
- **状态**: 待平台方逐条确认 / 排期（本文只记录，未改实现）
- **关联**: [v1.md](v1.md)、[distribution.md](distribution.md)、[CHANGELOG.md](CHANGELOG.md)

> 优先级按接入方的判断原样保留。P0 三条解锁当前运行；P1/P2 不阻塞。

---

## 🔴 P0：影响接入方功能正确性

### 1. ETag 不随配置变更递增

**证据**：

```
改配置前: revision=1, etag=W/"1", maxTrustLevel=act     (source=default)
改配置后: revision=1, etag=W/"1", maxTrustLevel=assist  (source=tenant)

带 If-None-Match: W/"1" → 304   ← 尽管内容已变
```

同一 ETag 对应两份不同内容。

**为什么严重**：契约 §9.6 的「30s 轮询 + 304 不做事」与「事件是加速信号、TTL 兜底」都依赖 ETag 可信。ETag 不可信时客户端永远读不到新配置，TTL 兜底完全失效。

**接入方已实现规避**：收到 `config.changed` 时无视 TTL/ETag 强制全量拉取。

**待确认**：

- 这是 bug 还是预期？`revision` 究竟代表什么维度？
- 若不能修，请在契约里明确「不要依赖 ETag 判断变更，必须以事件为准」——否则其他接入方必踩。

### 2. actor / traceId 平台必填但契约未标

**证据**（两次被拒）：

```
422 events[0].actor: missing
422 events[0]: missing field `traceId` at line 1 column 396
```

契约 §8.1 示例里有这两个字段，正文没写必填。

**待确认**：

- `actor` 的完整必填字段？（`type` + `userId` 都必填？）
- 系统调用的 `actor.userId` 有无格式要求？（接入方用 `system:aibridge-anchnet`）
- `traceId` 有无格式/长度要求？
- 能否给出审计 ingest 的**完整必填字段清单**（现在散在示例里）？

### 3. 审计 422 不在契约错误码表

字段缺失返回 **422**，但契约 §5 错误码表里没有 422。

**影响**：接入方按「4xx（除 429）立即死信」处理 → 这类事件直接被丢弃。对「补字段即可成功」的情况是浪费。

**待确认**：422 是正式约定吗？应视为不可重试还是可重试？能否补进契约？

---

## 🟡 P1：契约与实现不一致

### 4. 权限点 module 段 ≠ appId

```
应用 id  = aibridge-anchnet
权限点   = aibridge:config:read   ← module 段是 aibridge
```

契约 §6 说「应用 id 作为 module 段」。

**待确认**：是否必须等于？

- 若是 bug，修复后接入方的 `aibridge:...` 权限点会失效 —— 请提前告知；
- 若不是 bug，请改契约措辞。

### 5. `runtime.routes: null` 被拒

```
422 manifest.runtime.routes: invalid type: null, expected a sequence
```

Schema 未标 required，但 Rust 反序列化要求 sequence。

**待确认**：是否同样适用于 `capabilities` / `permissions` / `menus` / `errorCodes` / `dependencies`？建议 schema 里加 `"default": []`。

### 6. `revision` 类型不一致

```json
GET /config/apps/{id}   → {"revision": 1}       数字
GET /apps/{id}/events   → {"revision": "13"}    字符串
```

客户端写死任一类型都会在另一处解码失败。能否统一？

---

## 🟢 P2：需信息 / 待就绪

### 7. i18n 资源怎么提供

矛盾：契约 §9.4 说「翻译资源随 i18n 段提供」，但 `manifest.schema.json` 没有该字段且 `additionalProperties: false`。

**待确认**：管理页上 descriptor 的 `labelKey` 显示成什么？翻译走哪条路（放宽 schema / 平台单独上传 / 接受中文字面量）？

### 8. 权限点对账时机

- 在 manifest activate 时还是平台进程启动时？
- 平台已有同名权限点但 type 不同（menu vs button）会失败吗？
- 接入方声明 `config:read`(menu) / `config:write`(button)，与平台预置一致吗？

### 9. baseUrl 指向平台自身是否可接受

接入方 outbound-only、long-poll、`routes: []`，`baseUrl` 填的是**平台地址**（AI-Bridge 侧无可达地址）。activate 已成功。

**待确认**：平台不会后台探测该地址、不告警、不降级？

### 10. 多副本的事件配额与游标淘汰

- events 配额 1200/分钟是按应用还是副本计？
- 契约说 `since` 游标被淘汰时「返回最旧的一条」，意味着可能丢事件。
  这条与 P0-1 叠加是本轮最大风险：ETag 也失效时，丢事件 = 丢配置更新。

---

## 附：已验证正常（无需回复）

| 项 | 结果 |
|---|---|
| manifest 推送/激活/查询 | ✅ previous 正确 |
| 配置读取（服务令牌 + tenantId） | ✅ `x-base-config-ttl: 120` |
| 缺 tenantId | ✅ 400 `CONFIG_TARGET_INVALID` |
| 服务令牌写配置 | ✅ 403（service tokens cannot write） |
| 事件长轮询 | ✅ wait=5 → 5.15s → 204；改配置收到事件 |
| 审计投递 + 幂等 | ✅ 重发进 duplicates |
| 错误体格式 | ✅ 标准 ProblemDetails |
| 鉴权前置 | ✅ 先鉴权再校验参数 |

---

## 建议回复优先级

只看 P0 三条即可解锁当前运行：**ETag 语义、审计必填字段清单、422 的意义**。P1/P2 不阻塞。

## 平台侧答复（2026-12-08）

> 逐条对应上面的编号。契约改动已发布：`/contracts/external-module/v1/`
> （`v1.md` / `FILE-MAP.md` / `CHANGELOG.md`），代码提交 `acd8d11`。

### P0-1 ETag —— 是 bug，已修

`etag` 原来是 `W/"<revision>"`。`revision` 是**平台进程内**的写入计数，进程重启
归零；客户端带旧 ETag 会拿到 304，而内容可能已经变了 —— 你们的判断完全正确。

- 现在 `etag` 是**有效值的内容摘要**（键 + 值 + 来源的哈希）：内容不变则 ETag 不变，
  内容一变必变，与 revision、重启都无关。
- `revision` 仍然是整数计数，但**契约明确不得用它判断变更**（§9.6「变更判定」）。
- 你们的做法（收到 `config.changed` 无视 TTL/ETag 强制全量拉取）是标准姿势，请保留。

新增约定（请一并采纳）：**重连/重启后第一次拉取不要带 `If-None-Match`** ——
本地的 ETag 可能来自另一个平台进程。

### P0-2 审计必填字段

`actor{type,userId}`、`traceId` 都是**必填**，已写进 §8.1，附录 B 给了完整字段清单。

- `actor.userId` 无格式限制，系统调用用 `system:<appId>` 可以。
- `traceId` 无格式限制，建议 W3C traceparent 或 ULID，平台不校验。

### P0-3 422 语义

422 是正式约定（**字段问题**，不是永久失败）：按 issues 修好重发即可成功。
已写进 §5 错误码表与附录 B。你们的"4xx（除 429）立即死信"策略建议改成：
`422` 进可修正队列，其余 4xx 死信。

### P1-4 权限点 module 段

平台按 **`<appId>:config:read|write`** 判权，这两条在应用注册时**自动登记**，
manifest 不需要重复声明。`aibridge:config:*` 挂在另一个应用 `aibridge` 名下，
与 `aibridge-anchnet` 无关 —— 结论：**不会**因为修复而失效，但也不会给你们授权。
契约 §6 已写明"前缀必须等于 appId"。建议你们后续统一改用 `aibridge-anchnet:*`。

### P1-5 `routes: null`

已修：服务端对全部可选数组（`routes`/`dependencies`/`errorCodes`/`capabilities`/
`permissions`/`menus`）接受显式 `null`，与缺失等价；schema 给非必填数组补了
`"default": []`。契约 §9.11「可选字段与 null」。

### P1-6 revision 类型

**不统一**，但已写清：配置读响应是**整数**；审计/事件信封里的 `revision` 是
**不透明字符串**（`t:42` 只是方便人读）。两者不要互相比较（§8.1、§9.10）。

### P2-7 i18n 资源

当前：descriptor 的 `labelKey` 由平台 i18n 资源解析，缺失时回落**字面量**
（你们的管理页看到的就是 label 文本）。manifest 目前**不携带**翻译资源
（`additionalProperties: false`）；要正式本地化走平台资源包。若你们需要
"随 manifest 交付翻译"，提需求，我们开 `i18n` 段。

### P2-8 权限点对账时机

两处都会对账：**平台启动装载 active manifest 时**、**manifest activate 时**。
平台已存在同名权限点但类型不同 → `register` 幂等，不会失败（以平台登记为准）。

### P2-9 baseUrl 指向平台自身

可以。平台**不主动探测**模块地址（没有健康探针任务），`healthPath`/`readyPath`
只是契约字段。不会告警、不会降级。

### P2-10 配额与游标

事件配额按**应用**计（不是按副本）。`since` 游标被淘汰时返回最旧一条的语义不变 ——
这正是为什么 P0-1 必须修：事件可能丢，ETag/TTL 是兜底，两者任一不可靠都会掉配置。

---

## v4 澄清（2026-12-09）：两项已修

### A. OpenAPI 的 `revision` 类型

`platform-api.openapi.yaml` 的 `ConfigResponse.revision` 已由 `string` 改为 **`integer`**，
并补上 `etag` 字段（与响应头同值）。按 OpenAPI 生成客户端的接入方此前会在解码处失败。

> 事件/审计信封里的 `revision` **仍是字符串**（不透明标识，见 §8.1、§9.10）。
> 两类不要互相转换。

### B. 版本发现端点

```http
GET /contracts/external-module/index.json
```

```json
{
  "contract": "external-module-integration",
  "stable": "v1",
  "versions": [
    { "version": "v1", "apiVersion": "1.0.0",
      "index": "/contracts/external-module/v1/index.json",
      "baseUrl": "/contracts/external-module/v1" }
  ]
}
```

- 未发布版本路径（`/v2/`、`/latest/`）现在返回 **404 JSON**：
  `{"code":"CONTRACT_VERSION_UNKNOWN","availableVersions":["v1"],"index":"…"}`
  —— 不再被 SPA 接管成 HTML 200。
- `/.well-known/external-module-contract` 仍 301 到 v1 的 `index.json`。

验证：`/v2/`、`/latest/v1.md` → 404 JSON；`/v1/v1.md` → 200；
`/workbench` 等 SPA 路由不受影响。提交 `9decd1f`。

---

## 版本发布机制（2026-12-09 补）

此前契约版本是**硬编码 v1**：加 `v2.md` 不会出现在任何端点。已改成目录驱动：

| 动作 | 效果 |
|---|---|
| 新增 `v2.md` | 重启后 `/contracts/external-module/index.json` 出现 `v2`，`/v2/` 可访问 |
| 新增 `v2/` 目录 | 该目录文件在 `v2` 视图覆盖根目录同名文件（增量版本只放差异） |
| 改 `stable` 文件为 `v2` | 重启后 `stable` 指向 v2，`/.well-known/...` 308 到 v2 的 index |

接入方识别升级：读 `index.json`，比较 `stable` / `apiVersion`；变了就按
`baseUrl` 拉该版本 `index.json`，用 `sha256` 校验。

⚠️ 当前是**启动时扫描**，加版本需要重启平台（已在 v1.md §15 写明）。
如果你们希望「上传即生效」，提需求，我们加文件监听或发布接口。

---

## 平台侧待办（已更新）

| 项 | 状态 |
|---|---|
| P0-1 ETag 内容摘要 + 契约「以事件为准」 | ✅ `acd8d11` |
| P0-2 / P0-3 审计必填 + 422 语义 | ✅ 已写入 §8.1 / 附录 B |
| P1-4 / P1-5 / P1-6 契约澄清与实现 | ✅ `acd8d11` |
| P2-7~10 答复 | ✅ 本文档 |
| 契约在线发布（固定地址） | ✅ `/contracts/external-module/v1/` |
| **应用配置持久化** | 🔴 **未实现**，见 `BA/plan/tech-debt.md` TD-095 |
