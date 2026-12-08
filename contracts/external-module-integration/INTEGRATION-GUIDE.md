# 应用接入指南（通用）

> **读这一份就够。** 适用于任何要接入本平台的独立应用或服务，不限语言与部署形态。
>
> 本文只描述**平台侧已经实现**的行为。契约正文见 [v1.md](v1.md)，实现细节以
> `code/crates/platform-external` 为准；两者不一致时以代码为准并回来修文档。
>
> 每节标题后的 `✅ 已实现` / `⏳ 未实现` 是硬标记，别对着未实现的接口写代码。

---

## 1. 三十秒模型

接入方有自己的后端、自己的 UI、自己的数据库。平台不接管它们，只托管四件事：

| 平台提供 | 接入方得到 | 接入方不用再做 |
|---|---|---|
| 配置托管 | 四层配置（默认 / 平台 / 租户 / 用户）的读写与分发 | 配置表、配置页面、配置缓存 |
| 审计接收 | 统一的审计链与查询界面 | 审计表与查询接口 |
| 事件通知 | 配置变更等事件的长轮询 | 轮询数据库或定时比对 |
| 权限判定 | 「某租户的某用户有没有这个权限点」 | 与平台权限体系对齐 |

**边界**：平台只对接应用的**管理面**。应用的业务面（业务接口、实时通道）不经过平台，
平台也不代理业务流量。

---

## 2. 两套凭据，别混用

| 凭据 | 谁持有 | 怎么用 | 覆盖的端点 |
|---|---|---|---|
| **用户令牌**（平台登录 JWT） | 浏览器里的登录用户 | `Authorization: Bearer <JWT>` | 写配置 `PUT /api/config/apps/*`、`/api/apps/{appId}/admin`、`/api/apps/{appId}/tokens*` |
| **服务令牌**（`sat.…`） | 应用后端 | `Authorization: Bearer sat.<appId>.<tokenId>.<secret>` | 读配置 `GET /api/config/apps/*`、manifest（推/拉/激活）、events、audit/ingest、rbac/evaluate |

两条铁律：

1. 服务令牌**只能操作它自己那个应用**。用 `aibridge` 的令牌打 `/api/apps/other/...` 一律 `403`。
2. 审计上报的事件里 `module` **必须等于**令牌所属的应用，否则 `403`。

服务令牌不要下发到浏览器，也不要写进前端构建产物。

### 2.1 部署时要配什么、租户 ID 从哪来

应用后端一般只需要三个部署项：

```env
BASE_PLATFORM_URL=https://platform.example   # 平台地址
BASE_APP_ID=aibridge                         # 应用标识 = manifest 的 id，不能含 "."
BASE_SERVICE_TOKEN=sat.aibridge.xxxx.yyyy    # 服务令牌
```

**租户 ID 不一定进环境变量**，取决于部署形态：

| 形态 | 租户来源 | 说明 |
|---|---|---|
| 一个实例只服务一个租户（私有化 / 大客户独享） | 环境变量当默认值 | 如 `BASE_DEFAULT_TENANT_ID=qingchuan` |
| 一个实例服务多个租户 | 应用自己的会话或路由上下文 | **不能用**进程级常量，同一进程要服务不同租户 |

⚠️ **服务令牌不绑租户**：平台只校验「令牌属于这个应用」，不校验「这个应用能不能读这个租户」。

```bash
# 用 A 的令牌读租户 B 的配置 —— 平台会放行
GET /api/config/apps/aibridge?tenantId=B&scope=effective
Authorization: Bearer sat.aibridge.xxx
```

这是契约的设计（令牌是应用级、不是租户级），但它意味着 **`tenantId` 必须来自可信来源**：
从登录会话、路由参数或已校验的上下文里取，**绝不能**直接用 query / body / 前端 header 里客户端传来的值，
否则改个参数就能读到别的租户的配置。

---

## 3. 五个步骤（按顺序）

### 步骤 1：确定 appId 与能力

`appId` 是应用的全局标识，**不含 `.`**，之后出现在所有路径和配置键前缀里，定了就别改。

能力清单（manifest 的 `capabilities`）：

| 能力 | 是否必选 | 说明 |
|---|---|---|
| `manifest` | **必选** | 提供 manifest |
| `config` | **必选** | 使用配置托管 |
| `admin-ui` | 可选 | 使用平台渲染的管理页；依赖 `config` |
| `events` | 可选 | 接收平台事件；依赖 `config` |
| `authorization` | 可选 | 调用权限判定；依赖 `identity` |
| `proxy.http` | 可选 | 平台反代到应用；依赖 `identity` |
| `audit.management` / `audit.business` / `identity` / `observability` | 可选 | 见 v1.md §3.1 |

**按需接，不要为了"完整"全接。** 声明了却用不好，比不声明更糟。

> **在工作台注册应用时可以顺带填「接入标识」**（`moduleId`），平台会自动生成一份
> `0.1.0` 的 manifest 草稿（状态 `draft`）。草稿只含必需的 `manifest` + `config`，
> **没有 `runtime`** —— 补完 `runtime` 和 `config` 再 `activate` 才生效。
>
> `moduleId` 与工作台的 `app_id` 不是一回事：工作台应用是**租户级**的（`app_<uuid>`），
> manifest 是**平台级全局**的。格式 `^[a-z][a-z0-9-]*$`，会进配置键前缀与权限点编码。
>
> 填了 `moduleId` 会持久化到工作台应用记录里，查询应用时以 `moduleId` 字段返回；
> **创建后不可修改**（`PATCH` 不涉及该字段），且**同一租户内唯一**
> （重复会返回 `409 APP_DUPLICATED`，`params.field = moduleId`）。
> 跨租户可以重复 —— 同一个外部应用在每个租户各有一条工作台记录，这是预期形态。
>
> 查询工作台应用时，带 `moduleId` 的记录还会返回 `manifestStatus`
> （`active` / `draft` / `rejected`）；该接入标识从未推过 manifest 时不出现此字段。
> 管理端据此能看出「已声明但还没接入」。列表、详情、工作台、最近/常用都带这个字段。

### 步骤 2：拿一个服务令牌 ✅ 已实现

> 内置权限点**不需要手工创建**：manifest 激活时平台自动登记
> `<appId>:config:read` 与 `<appId>:config:write`，内置管理员角色自动拥有。
> 如果签令牌返回 403，先确认 manifest 已经 `activate`（见步骤 4）。

用**有该应用管理权限的用户令牌**签发（权限点 `<appId>:config:write`）：

```http
POST /api/apps/{appId}/tokens
Authorization: Bearer <用户 JWT>
Content-Type: application/json

{"label": "prod-2026-11"}
```

```json
{"token": "sat.aibridge.k3Xq9A.7f2c...", "tokenId": "k3Xq9A", "appId": "aibridge"}
```

`token` **只在这里出现一次**，平台只存摘要，丢了只能吊销重发。

管理已有令牌：

```http
GET    /api/apps/{appId}/tokens              → {"tokens":[{"tokenId","label","status"}]}
DELETE /api/apps/{appId}/tokens/{tokenId}    → 204（已吊销则为 404）
```

轮换做法：先签发新令牌 → 应用切到新令牌 → 观察一段时间 → 吊销旧令牌。不要反过来。

### 步骤 3：写 manifest 并推送 ✅ 已实现

`PUT /api/apps/{appId}/manifest`，body 是 **ManifestBundle**：

```json
{
  "appId": "aibridge",
  "version": "1.0.0",
  "contract": "1.0",
  "contentHash": "<你在本地算的 sha256>",
  "manifest": { "...见下..." }
}
```

`manifest` 的最小形态：

```json
{
  "id": "aibridge",
  "name": "AI Bridge",
  "version": "1.0.0",
  "capabilities": ["manifest", "config", "events"],
  "permissions": [
    {"code": "aibridge:site:read", "name": "查看站点", "type": "menu"}
  ],
  "menus": [],
  "config": {
    "app.aibridge.mode": {
      "type": "string",
      "scopes": ["platform", "tenant", "user"],
      "userEditable": true,
      "labelKey": "aibridge.mode",
      "default": "assist"
    }
  },
  "runtime": {
    "kind": "remote",
    "baseUrl": "https://aibridge.example.com",
    "contract": "1.0",
    "reachability": "bidirectional"
  }
}
```

**会被判为错误（Error）的写法**——这些会让版本进入 `rejected`，不能激活：

- `id` / `name` / `version` 为空；`version` 不是 `x.y.z`
- 配置键没用 `app.<appId>.` 前缀
- `admin-ui` 或 `events` 声明了但没声明 `config`
- 权限点不是三段（`a:b:c`）
- `runtime.kind` 为空；`kind=remote` 却没有合法 `baseUrl`（必须 `http(s)://`）
- `runtime.contract` 不是 `x.y`
- `runtime.routes[].path` 不以 `/api/` 开头
- `admin` 里用了白名单外的组件
- `profile` 页引用了非 `userEditable` 的配置字段
- 配置类型是 `enum` 却没给 `options`

`config` 是**以完整 key 为键的对象**，不是数组：

```json
"config": { "app.aibridge.mode": { "type": "string", "scopes": ["tenant"], ... } }
```

`type` 只认这九种：`object` / `array` / `string` / `number` / `integer` / `boolean` /
`enum` / `stringList` / `secretRef`。UI 控件用 `x-base.widget` 表达，不要写进 `type`。

**只是警告（Warning）**：未知能力、`runtime` 缺失等 —— 会记录但不阻断。

`contentHash` 的作用是**幂等键**：同一 `appId` 下相同 hash 视为同一内容，重复提交返回原版本；
同 `version` 不同 hash 直接 `409 MANIFEST_VERSION_CONFLICT`。平台不校验 hash 是否算对，
但建议按规范化 JSON（键排序、无多余空白）算 SHA-256，否则改了内容却复用旧 hash 会被当成同一版。

响应：

```json
{"version": "1.0.0", "action": "app.manifest.publish", "revision": 7, "issues": []}
```

⚠️ **注意**：推送**不会**因为 manifest 有问题而返回 4xx。有错误时返回 `200` +
`action: "app.manifest.reject"` + `issues`（`"路径: 说明"` 的数组）。**必须读 `action`**。

### 步骤 4：激活版本 ✅ 已实现

```http
POST /api/apps/{appId}/manifest/activate
Authorization: Bearer sat.…
Content-Type: application/json

{"version": "1.0.0"}
```

响应：

```json
{"appId": "aibridge", "version": "1.0.0", "action": "app.manifest.activate",
 "revision": 8, "previous": null}
```

激活的作用：

- 配置描述符**立即生效**（不用重启平台）；此后该应用的配置键才可读写
- `GET /api/apps/{appId}/admin` 开始返回管理面描述
- 被 `rejected` 的版本不能激活

确认当前生效版本（服务令牌）：

```http
GET /api/apps/{appId}/manifest   → {"appId","version","contract","contentHash","manifest","status"}
```

读取管理面描述（**用户令牌** + `<appId>:config:read`）：

```http
GET /api/apps/{appId}/admin      → admin 对象；未声明返回 404 ADMIN_UI_NOT_DECLARED
```

`admin` 是给**前端渲染管理页**用的，所以走用户令牌；模块不要去调它。

### 步骤 5：接上运行时（见下三节，按需）

---

## 4. 配置托管 ✅ 已实现

### 4.1 四层与合并规则

```
default（manifest 里的 default）
  → platform（平台管理员）
    → tenant（租户管理员）
      → user（用户本人）
```

- 对象**深合并**，数组**整体替换**，`null` **清除该键**
- 读接口返回每一项的来源（`source`），便于排查"为什么这个值不对"

### 4.2 读（**服务令牌**，这是模块后端的主要用法）

```http
GET /api/config/apps/{appId}?scope=effective&tenantId=<tid>
Authorization: Bearer sat.…
```

```json
{"revision": 12, "items": [
  {"key": "app.aibridge.mode", "value": "assist", "source": "tenant"}
]}
```

- 返回**租户级**有效值（`default → platform → tenant` 合并，不含用户层）
- 服务令牌**必须**带 `tenantId`；缺了返回 `400 CONFIG_TARGET_INVALID`
- 响应头带 `x-base-config-ttl`（秒，默认 120，平台侧限定 10–300），应用据此决定本地缓存多久
- 响应头带 `ETag: W/"<revision>"`；下次带上 `If-None-Match: <etag>`，未变更返回
  **`304`（无 body）** —— 这是契约 §9.6 的 30 秒轮询用法：304 什么都不做

读某个用户的四层有效值：

```http
GET /api/config/apps/{appId}/users/{userId}?tenantId=<tid>
Authorization: Bearer sat.…
```

返回 `default → platform → tenant → user` 合并后的值。
单用户有效配置上限 **64 KB**，超了写入直接失败（`CONFIG_VALUE_TOO_LARGE`），不会写入一半。

> **同一路径也接受用户令牌**（平台自己的管理页要用）：此时 `tenantId` 被忽略，
> 租户取自令牌；读别人的用户级配置需要 `<appId>:config:read`，读自己不需要。
> 模块不要去用这条路径兜身份 —— 你们没有用户 JWT 是正常的。

### 4.3 写

```http
PUT /api/config/apps/{appId}
Authorization: Bearer <用户 JWT>
Content-Type: application/json

{
  "scope": "user",
  "userId": "u_123",
  "entries": [{"key": "app.aibridge.mode", "value": "manual"}]
}
```

```json
{"revision": 13, "scope": "user", "changedKeys": ["app.aibridge.mode"]}
```

写入**只接受用户令牌**：服务令牌写配置返回 `403`（契约 §9.7：写入只经平台 UI / 管理 API）。

权限规则：

| 谁 | 能写什么 |
|---|---|
| 用户本人 | 自己的 `scope=user`（不需要额外权限点） |
| 有 `<appId>:config:write` 的人 | `platform` / `tenant` / 任意用户的 `user` 层 |
| 其他人 | `403 INSUFFICIENT_PERMISSION` |

`tenantId` 可以省略（默认取令牌里的租户）；写了就必须与令牌一致，否则 `403`。

### 4.4 写失败的情形

| 现象 | code | 原因 |
|---|---|---|
| 400 | `CONFIG_KEY_NOT_REGISTERED` | 键没在 manifest 的 `config` 里声明，或 manifest 还没激活 |
| 400 | `CONFIG_TYPE_MISMATCH` | 值类型与 descriptor 的 `type` 不符 |
| 400 | `CONFIG_SCOPE_NOT_ALLOWED` | 该键的 `scopes` 不含这个层级 |
| 400 | `CONFIG_TARGET_INVALID` | `scope=user` 但没给 `userId` 也无法从令牌推断 |

---

## 5. 审计上报 ✅ 已实现

```http
POST /api/audit/ingest
Authorization: Bearer sat.…
Content-Type: application/json

{"events": [
  {
    "eventId": "aibridge-2026-11-29-0001",
    "occurredAt": "2026-11-29T03:15:00Z",
    "module": "aibridge",
    "tenantId": "qingchuan",
    "actor": {"type": "user", "userId": "u_123"},
    "action": "site.update",
    "resource": {"type": "site", "id": "s_9"},
    "result": "success",
    "traceId": "01J8Y7...",
    "changedKeys": ["name", "endpoint"]
  }
]}
```

规则：

- **批量上限 100 条**，超过整批 `400 AUDIT_BATCH_TOO_LARGE`
- `eventId` 必填且全局唯一；重复的进 `duplicates`，不会重复入链
- `module` 必须等于服务令牌所属应用，否则整批 `403`
- `result` 只允许 `success` / `failure`；`failure` 必须带 `errorCode`
- `changedKeys` 最多 200 个
- `before` / `after` 里**不能出现敏感键**（见下），否则该条进 `rejected`
- 敏感键按**子串**匹配（大小写不敏感）：`token`、`password`、`secret`、`authorization`、
  `cookie`、`accesskey`、`privatekey`、`credential`。`userToken`、`apiSecret` 同样会被拒

响应（部分成功也是 200）：

```json
{
  "accepted": ["aibridge-2026-11-29-0001"],
  "duplicates": [],
  "rejected": [{"eventId": "x", "code": "AUDIT_SENSITIVE_PAYLOAD_REJECTED", "message": "..."}]
}
```

⚠️ **写链失败返回 `500 AUDIT_SINK_UNAVAILABLE`**。此时这些事件**没有入链**，客户端应当重试
（重试是安全的：已入链的部分会被判重复）。不要吞掉这个 500。

---

## 6. 事件 ✅ 已实现（长轮询）

```http
GET /api/apps/{appId}/events?wait=25&since=<上次的事件 ID>
Authorization: Bearer sat.…
```

- `wait`：1–30 秒，默认 25，越界按边界截断（不报错）
- 有事件 → `200` + 事件对象；超时 → `204`（无 body）

```json
{
  "id": "aibridge-42",
  "type": "config.changed",
  "scope": "tenant",
  "occurredAt": "2026-11-29T03:20:11Z",
  "appId": "aibridge",
  "tenantId": "qingchuan",
  "revision": "13",
  "changedKeys": ["app.aibridge.mode"]
}
```

`since` 语义：

- 传**上次收到的事件 id** → 返回它之后的第一条；游标已被淘汰时返回最旧的一条（避免永久卡住）
- 不传 → 只等新事件，**不回放历史**

**事件是提示，不是事实来源。** 收到 `config.changed` 应该重新拉配置，而不是把事件里的
`changedKeys` 当成完整变更集。

当前平台实际会产生的事件：

| 类型 | 触发 |
|---|---|
| `config.changed` | 平台 / 租户层配置写入 |
| `config.user.changed` | 用户层配置写入 |

`app.disabled` / `app.enabled` / `key.rotated` / `user.disabled` / `permission.changed`
已经在契约里定义，但平台暂时没有触发点 —— 别为它们写处理逻辑，也别假设它们会来。

多副本提示：事件总线目前是进程内的，多实例部署下轮询可能落在没有该事件的实例上。
收到事件只是"尽快刷新"，不保证不漏；关键数据仍应靠配置的 TTL 回源收敛。

---

## 7. 权限判定 ✅ 已实现

```http
POST /api/rbac/evaluate
Authorization: Bearer sat.…
Content-Type: application/json

{"tenantId": "qingchuan", "userId": "u_123", "permission": "aibridge:site:read"}
```

```json
{"allow": true, "scope": "self", "condition": "status = ?"}
```

- `allow=false` 时不会带 `scope` / `condition`
- `scope` 是数据范围的语义标签：`all` / `org` / `self` / `custom` / `custom-or`
- `condition` 只是**诊断提示**（SQL 片段，占位符没有绑定值），不要当成可执行过滤条件

---

## 8. 限流 ✅ 已实现

| 操作 | 配额（每分钟 / 每应用） |
|---|---|
| `audit.ingest` | 600 |
| `events` | 1200 |
| `manifest`（推 / 激活 / 拉） | 60 |
| `rbac.evaluate` | 600 |

超限返回 `429 RATE_LIMITED`。限流器自身故障时**放行**（fail open）——
所以偶发的配额失效不等于配额被取消，别据此放宽重试策略。

---

## 9. 错误码

| code | HTTP | 什么时候 |
|---|---|---|
| `UNAUTHENTICATED` | 401 | 缺令牌 / 令牌无效 / 类型不对（用户令牌打服务端点） |
| `INSUFFICIENT_PERMISSION` | 403 | 权限点不足；令牌与应用不匹配；审计 `module` 与令牌不符 |
| `RATE_LIMITED` | 429 | 配额用尽 |
| `RESOURCE_NOT_FOUND` | 404 | 令牌不存在或已吊销 |
| `MANIFEST_APP_ID_MISMATCH` | 400 | 路径 `appId` 与 body 不一致 |
| `MANIFEST_VERSION_CONFLICT` | 409 | 同 `version` 不同 `contentHash` |
| `MANIFEST_CONTRACT_UNSUPPORTED` | 409 | `contract` 不是 `x.y` 或平台不支持 |
| `MANIFEST_VERSION_NOT_FOUND` | 400 | 激活的版本不存在 |
| `MANIFEST_INVALID` | 400 | 试图激活一个 `rejected` 版本 |
| `MANIFEST_NOT_ACTIVE` | 404 | 还没有激活版本 |
| `ADMIN_UI_NOT_DECLARED` | 404 | manifest 没声明 `admin` |
| `CONFIG_KEY_NOT_REGISTERED` | 400 | 配置键未声明 |
| `CONFIG_TYPE_MISMATCH` | 400 | 值类型不符 |
| `CONFIG_SCOPE_NOT_ALLOWED` | 400 | 该键不允许这个层级 |
| `CONFIG_TARGET_INVALID` | 400 | 服务令牌读配置缺 `tenantId`；或用户层缺少目标用户 |
| `CONFIG_VALUE_TOO_LARGE` | 400 | 单用户有效配置超过 64 KB |
| `INVALID_SCOPE` | 400 | 读配置时 `scope` 只支持 `effective` |
| `AUDIT_BATCH_TOO_LARGE` | 400 | 批量 > 100 |
| `AUDIT_EVENT_ID_INVALID` | 400（逐条） | `eventId` 为空 |
| `AUDIT_EVENT_FIELD_MISSING` | 400（逐条） | 必填字段为空 |
| `AUDIT_RESULT_INVALID` | 400（逐条） | `result` 不是 `success`/`failure` |
| `AUDIT_ERROR_CODE_MISSING` | 400（逐条） | `failure` 没带 `errorCode` |
| `AUDIT_SENSITIVE_PAYLOAD_REJECTED` | 400（逐条） | `before`/`after` 含敏感键 |
| `AUDIT_CHANGED_KEYS_TOO_LARGE` | 400（逐条） | `changedKeys` > 200 |
| `AUDIT_SINK_UNAVAILABLE` | 500 | 审计链写不进去，**需要重试** |
| `TOKEN_ISSUE_FAILED` | 400 | 签发参数不合法（如含 `.` 的 appId） |
| `INTERNAL_ERROR` | 500 | 存储层故障 |

错误体统一是 Problem Details：

```json
{"type": "...", "title": "CODE", "status": 403, "detail": "...",
 "instance": "", "code": "INSUFFICIENT_PERMISSION", "trace_id": "..."}
```

---

## 10. 上线自检清单

按顺序做，每步都要有可复现的证据：

- [ ] `PUT /manifest` 返回 `action = app.manifest.publish`，`issues` 里没有 Error
- [ ] `POST /manifest/activate` 成功
- [ ] 激活后管理员能用用户令牌签发服务令牌（权限点已自动登记；403 说明没激活）
- [ ] `GET /manifest` 返回的 `version` 与激活的一致
- [ ] 服务令牌 `GET /api/config/apps/{appId}?tenantId=<tid>` 能看到 `source=default` 的项
- [ ] 服务令牌 `GET .../users/{userId}?tenantId=<tid>` 能读到该用户的合并值
- [ ] 服务令牌 `PUT` 配置返回 403（写入只能用用户令牌）
- [ ] 写一条 `scope=user`（本人）成功；写别人的 `userId` 返回 403
- [ ] `POST /api/audit/ingest` 返回 `accepted` 里有你的 `eventId`；再来一次进 `duplicates`
- [ ] 改一条租户配置后，`GET /events` 能在 `wait` 内收到 `config.changed`
- [ ] `POST /api/rbac/evaluate` 对有/无权限的两个用户分别返回 `true` / `false`
- [ ] 吊销一个测试令牌后，用它的请求返回 401
- [ ] 用 A 应用的令牌打 B 应用的路径返回 403

---

## 11. 常见失败

| 症状 | 多半是 |
|---|---|
| 服务端点一直 401 | 用了用户 JWT；或令牌已吊销；或少了 `Bearer ` 前缀 |
| `403 service token does not belong to this app` | 路径里的 `appId` 与令牌不匹配 |
| 推送 manifest 返回 200 但配置写不进去 | 版本是 `rejected` 或还没 `activate` |
| 配置写入 `CONFIG_KEY_NOT_REGISTERED` | 键没声明 / 拼错前缀 / manifest 未激活 |
| 审计整批 403 | 事件里的 `module` 与令牌所属应用不一致 |
| 审计 500 `AUDIT_SINK_UNAVAILABLE` | 审计链故障；**重试**，不要当成功 |
| 事件轮询一直 204 | 没有变更；或另一副本收到了变更（多副本下常见） |
| 用户改配置 403 | 请求里的 `userId` 不是本人，且没有 `<appId>:config:write` |

---

## 12. 未实现，不要依赖

以下在契约里存在，但平台侧**尚未实现**：

- `POST /api/apps/{appId}/manifest/published`（通知平台去拉取）—— 目前只能由应用推送
- 平台 → 应用的 HMAC 上下文签名（`X-Base-Signature` 等头）—— 目前没有反代链路
- 服务令牌的自动轮换与到期提醒 —— 手动签发 / 吊销
- `proxy.http`、`identity` 等能力只有声明与校验，没有运行时
- 工作台「应用注册」只**部分**联动：注册时带了 `moduleId` 才会生成草稿，
  且草稿仍需补 `runtime` / `config` 并 `activate` 才算接入；
  不带 `moduleId` 的注册不会产生任何 manifest

需要这些的时候先找平台方确认，不要照 v1.md 的实现假设写。
