# CHANGELOG — external-module-integration

## 2026-12-09 租户 SSO 增加 SAML 2.0（SP-initiated）

平台作为 SAML SP 接入租户自己的 IdP（ADR-0002 D5 / 阶段 4）：

- 流程：**只支持 SP-initiated**（HTTP-Redirect AuthnRequest → HTTP-POST ACS）；
  IdP-initiated 与 SLO 不在本版（攻击面更大，需单独评审）。
- 配置：管理员在「SSO 设置」粘贴 IdP 的 **metadata XML**，另填 `spEntityId` 与 `acsUrl`。
- 端点：
  - `GET  /api/iam/sso/saml/authorize?tenant=<tid>&idpId=<id>` → 302 到 IdP
  - `POST /api/iam/sso/saml/acs`（ACS，接收 `SAMLResponse`）
- 安全基线：只信 metadata 里声明的签名证书；`InResponseTo` 必须匹配平台发出的
  AuthnRequest；断言重放由缓存拒绝；**不支持加密断言**（EncryptedAssertion）。
- 算法：`rsa-sha256` / `rsa-sha512`；**SHA1 默认拒绝**（老 IdP 需要时按租户评估）。
- 错误码：`SSO_SAML_FAILED`（元数据非法 / 验签失败 / 重放 / 时钟偏差）。



## 2026-12-09 审计：平台保留 action 前缀

外部事件与平台事件共用一张审计表（没有「来源模块」列），必须防止冒充：

- 定义**保留前缀**：`app.` / `audit.` / `config.` / `iam.` / `key.` / `login.` /
  `logout.` / `mfa.` / `notify.` / `oauth.` / `org.` / `rbac.` / `sso.` /
  `storage.` / `tenant.` / `user.`
- 外部事件使用保留前缀 → **422 `AUDIT_ACTION_RESERVED`**；
- 外部 action 规范：`<module>.<domain>.<verb>`（如 `aibridge.site.update`）；
- 平台把 `module` 落进 `after._module`，查询侧可区分来源。

⚠️ 已接入方若用了 `config.update` 这类保留动作，需改成 `<module>.…` 形式。

## 2026-12-09 审计接入：最小信封 + 自由载荷

原设计的 11 个必填字段把接入方的审计模型绑死在平台形状上（缺一个就 422，
AI-Bridge 踩过）。改为：

- **必填只留 5 个**：`eventId` / `occurredAt` / `module` / `tenantId` / `action`；
- `actor` / `resource` / `result` / `traceId` 变为**可选**，平台补安全默认值；
- 新增 **`payload`**（任意 JSON 对象）：业务细节的自由载荷，平台只存不解析，
  落库到 `after._payload`；
- `action` 命名规范明确为 `<domain>.<verb>`（小写点分），**不设白名单** ——
  平台不会因为不认识的业务动作拒绝事件。

兼容：旧客户端照旧传全字段，行为不变。


## 2026-12-09 契约版本真正可发布

此前版本是**硬编码 `v1`** —— 加 `v2.md` 不会出现在任何地方。现在改为目录驱动：

- 契约根下每个 `v<N>.md` 就是一个已发布版本；
- 可选的 `vN/` 目录在该版本视图中覆盖根目录同名文件；
- 根目录 `stable` 文件指定稳定版本（缺省取最高版本）；
- `GET /contracts/external-module/index.json` 是**版本说明的唯一固定入口**，
  列出全部版本（新的在前），每项带 `apiVersion` / `entry` / `description` /
  `index` / `baseUrl` / `releasedAt`；
- `/.well-known/external-module-contract` 308 到该固定入口（不再指向版本目录）；
- 未知版本 → 404 JSON（`CONTRACT_VERSION_UNKNOWN` + `availableVersions`）；
- 各版本索引隔离：`v1` 视图不会列出 `v2.md`。

⚠️ 当前在**启动时扫描**：加/改版本后需要重启平台。

## 2026-12-09 契约反馈 v4（收尾两项）

### OpenAPI 的 `revision` 类型

`platform-api.openapi.yaml` 的 `ConfigResponse.revision` 由 `string` 改为 **`integer`**，
并补上 `etag` 字段（与响应头同值）。按 OpenAPI 生成客户端的接入方此前会解析失败。

> 事件/审计信封里的 `revision` **仍是字符串**（不透明标识），两类不要互相转换。

### 版本发现端点

新增 `GET /contracts/external-module/index.json`：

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

未发布的版本路径（`/v2/`、`/latest/`）由 **404 JSON** 接管
（`CONTRACT_VERSION_UNKNOWN` + `availableVersions`），不再落到 SPA 返回 HTML 200。

## 2026-12-08 契约反馈处理（AI-Bridge 联调）

来源：`BA/contracts/external-module-integration/feedback-2026-12-08-aibridge.md`。

### P0-1 ETag 改为内容摘要

`etag` 原为 `W/"<revision>"`。revision 是**进程内**计数，平台重启后归零，
客户端带旧 ETag 会拿到 304 而读不到新配置（TTL 兜底随之失效）。

- 实现：`config_etag()` 对整个有效值的键/值/来源取哈希，同内容 → 同 ETag。
- 契约 §9.6 增加「变更判定：以事件为准，ETag 只省流量」：收到 `config.changed`
  必须无视 TTL/ETag 全量拉取；重启/重连后首次拉取不要带 `If-None-Match`。

### P0-2 / P0-3 审计接入字段

- §8.1 补全必需字段清单（`actor{type,userId}`、`traceId` 均必填），附录 B 给出
  422 的判定顺序与重试语义：`422` = 字段问题，修好后重发可成功，**不属于永久失败**。

### 契约内部不一致

- `revision` 类型：配置读响应是**整数**，审计/事件信封里的 `revision` 是**不透明字符串**。
  两者语义不同，已在 §8.1、§9.6、§9.10 明确标注，不要互相比较。
- `runtime.routes: null`：可选数组的显式 `null` 与缺失等价（§9.11「可选字段与 null」），
  服务端反序列化已容忍；`manifest.schema.json` 给 `routes` / `dependencies` / `errorCodes`
  加了 `"default": []`。
- 权限点 module 段（§6）：平台按 `<appId>:config:read|write` 判权，manifest 无需重复声明；
  若声明，前缀必须等于 `appId`。

## v1 注册应用生成草稿（2026-11-29）

消除「工作台注册应用」与「外部模块接入」之间的割裂。

### 形态：显式接入标识，不复用 app_id

工作台应用是**租户级**的（`app_<uuid>`，同一外部应用在每个租户各有一条），
外部模块的 manifest 是**平台级全局**的（`platform_app_manifest` 无 `tenant_id`）。
两者不能等同 —— 复用 `app_id` 会让每个租户各生成一份全局 manifest。

所以 `POST /api/apps` 增加可选字段 `moduleId`（`^[a-z][a-z0-9-]*$`），
填了才生成草稿：

```
注册应用（带 moduleId）→ 自动生成 0.1.0 草稿（manifest + config，无 runtime）
→ 补 runtime / config → activate → 自动登记内置权限点 → 可签服务令牌
```

### 代码

- `platform-app`：`CreateAppBody.moduleId`、`ManifestDraftSink` 接缝、注册后生成草稿
  （草稿失败不影响应用创建，响应头 `x-base-manifest-draft` 标记 `created` / `exists` / `failed`）
- `platform-external`：`manifest_http::activate` 在内存注册表找不到版本时**回查数据库并装载**
  —— 否则注册时写进库的草稿永远激活不了
- `platform-server`：`ExternalManifestDrafts`（最小合法 manifest）

### 持久化关联

- 迁移 `20261129000400`：`platform_app` 增加 `module_id`（可空 + 部分索引）
- `AppView` 以 `moduleId` 返回；空值不序列化 —— 纯工作台应用的响应完全不变
- 创建后不可修改（`PATCH` 不涉及该字段），要改只能重建

### 一致性约束

- **同一租户内 `moduleId` 唯一**（迁移 `20261129000500`，部分唯一索引）：
  否则工作台会出现两条指向同一外部模块的记录，导航与配置入口重复。
  跨租户允许重复。
- `moduleId` 与 manifest 的 `id` **不需要额外校验**：manifest 推送时路径 `appId`
  与 `bundle.appId`、`manifest.id` 三者已经强制相等，不存在"用另一个 id 推"
  的可能。真正会出现的偏差是「工作台指向的 `moduleId` 还没有已激活的 manifest」，
  这是**接入进度**问题而不是数据不一致，应在管理面显示状态。

### 接入状态可见

- `AppView` 增加 `manifestStatus`（`active` / `draft` / `rejected`），
  由一次聚合查询填充（`bool_or(status='active')` 优先于 `draft`）；
  未推过 manifest 时不序列化该字段
- 覆盖列表、详情、工作台（分组）、最近与常用五个视图，每个请求只查一次状态表
- 纯工作台应用的响应不变

### 已知限制

- 不带 `moduleId` 的注册不会产生任何 manifest

## v1 接入闭环（2026-11-29）

补上「新应用接入」流程的最后一块：**内置权限点登记**。

### 代码

- `platform-rbac`：新增 `RbacStore::upsert_permission` 与
  `registry::register_external_permissions`；启动双向对账**跳过 `source = external:*`** 的行
- `platform-external`：新增 `PermissionRegistrar` 接缝与 `app_config_permissions`
- `platform-server`：manifest 激活回调与启动装载时登记 `<appId>:config:read|write`

### 为什么必须做

外部应用的 manifest 不在 `manifest_root` 下，权限点没法用迁移预置。不登记的话，
管理员手上没有 `<appId>:config:write`，**签发服务令牌会一直 403** —— 接入卡在第一步。

登记之后不需要额外授权：RBAC 的内置管理员角色是「权限点注册表全集的动态视图」。

### 登记后的接入流程

```
激活 manifest → 自动登记 <app>:config:read|write → 管理员可签服务令牌 → 应用接入完成
```

### 仍存在的约束（接入方必须知道）

- **服务令牌不绑租户**：平台只校验令牌属于该应用，不校验它能读哪个租户。
  应用读配置时必须自己保证 `tenantId` 来自会话/路由等可信来源，不能取客户端参数。
- 工作台的「应用注册」（`POST /api/apps`）与外部模块接入**尚未联动**，
  接入以 manifest 激活为准。

## v1 对齐修正（2026-11-29）

按 `feature/external-module` 分支的实现做了一次契约 ↔ 代码核对，结果如下。

### 代码补齐（契约有要求、实现缺失）

- **单用户有效配置 64 KB 上限**（§9.6）：写入前在副本上合并并测量，超限整体失败（`CONFIG_VALUE_TOO_LARGE`），不留半写入。
- **TTL 区间 10–300 秒**（§16 P0-4i / §9.12）：`set_ttl` 越界截断，不再接受任意值。
- **`admin` 表单字段类型白名单**（§13.4）：未知 `type` 告警（不阻断），缺 `type` 也告警。

### 文档纠正（与 schema / 实现不一致）

- §9.4 descriptor 示例从「数组 + `key` 字段」改为「以完整 key 为键的对象」，与 `schema/config.schema.json` 的 `propertyNames` 一致。
- §9.5 支持类型补 `stringList`，统一为九种（schema 同步删除无定义、无实现的 `json`）。
- §13.3 标题「5 个组件」改为 6 个（表格本来就列了 6 个）。
- §9.4「翻译资源随应用注册（`i18n` 段）」改为「由应用自行提供，平台不托管文案」——schema 与实现都没有 `i18n` 段。
- §8.3 ingest 的「服务间签名 + mTLS」改为「服务令牌；mTLS v1 未强制」。
- §16 P0 状态表按实际实现重写（原表全部标「未实现」）。
- P0-4e 的路径笔误 `/internal/events?wait` 改为 `/api/apps/{appId}/events?wait`。

### 仍存在的差异（有意保留，接入方按实现写）

| 项 | 契约/实现 | 说明 |
|---|---|---|
| 能力缺依赖 | 契约「禁用能力、不阻断」；实现报 Error → 版本 `rejected` | 实现更严；接入方按实现处理（不解依赖就别声明） |
| `config.type` 写成 `text`/`textarea`/`date`/`datetime` | 不在九种之内 | 实现宽松接受（按字符串校验），manifest 校验会告警；正确写法是 `type: string` + `x-base.widget` |
| manifest 顶层 `schema` 段 | schema 有、实现不解析 | 属 REQ-012 元数据，不影响接入 |
| 对象配置深度/属性数上限（≤4 / ≤100） | 契约要求、实现未校验 | 待补 |
| `If-None-Match` + 304 | 已实现 | — |

## v1.0.0（draft，2026-11-28）

首版。定义平台与外部模块的进程边界。

### 边界

- 平台提供能力，应用选择接入；未声明能力不校验、不展示。
- 必选能力：`manifest`、`config`；其余可选（`admin-ui`、`events`、`audit.management`、`audit.business`、`identity`、`authorization`、`proxy.http`、`observability`）。
- 不做：WebSocket 代理、业务指标存储、强制业务事件入链。

### 配置

- 平台是配置的唯一持久化；模块只读，且必须实现本地快照（无快照且平台不可用 → 启动失败）。
- 四层解析：default → platform → tenant → user；对象深合并、数组整替换、`null` 清除。
- 查询接口：租户级 `/apps/{id}?scope=effective`、用户级 `/apps/{id}/users/{uid}`。
- 平台侧缓存 TTL 按应用可配，默认 120 秒，上限 300 秒，下限待压测确定；变更主动失效。
- 用户级配置禁止导出；JSON 导入仅管理员入口。

### 管理面

- `admin.pages[].placement`：`app`（管理员，platform/tenant）与 `profile`（用户，user）。
- 组件 v1：`section` / `tabs` / `form` / `table` / `stats` / `actions`；对象配置平铺，不做原始 JSON 编辑。
- 描述文件只允许白名单组件与受限 props，禁止 HTML/脚本/表达式。

### 事件

- 平台 → 模块：`config.changed` / `config.user.changed` / `app.disabled` / `key.rotated`。
- webhook 为主，长轮询为备；事件是加速，不是正确性保证（TTL 兜底）。
- 多副本：webhook 不广播，每副本独立轮询。

### 契约注册

- Pull（默认）/ Push（仅出站）/ 导入（迁移）。
- `version` + `contentHash` 幂等；`draft → active → deprecated`；校验失败不影响 `active`。

### 审计

- 管理事件进链；业务事件可选（建议采样）。
- 配置保存一次只产生一个事件，`changedKeys` 聚合 ≤200；敏感值不落。

### 分发

- 契约包：正文 + schema + OpenAPI + 契约测试 + Go 示例 + prompts + 校验和。
- Git tag 主渠道，制品库镜像，在线元数据 `GET /api/contracts`。
- `contract-verify` 校验 manifest/schema/测试/版本支持窗口。

### 测试

- 35 条，按能力分组；通用组必跑，其余仅在声明对应能力时跑。

### 平台侧前置

P0-1 网关 / P0-2 manifest 扩展 / P0-3 审计 ingest / P0-4 配置托管与缓存 / P0-5 密钥 / P0-6 PageRenderer / P0-7 契约测试 / P0-8 契约包发布。
