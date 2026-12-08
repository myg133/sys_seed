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

## 待办（平台侧，未开始）

1. P0-1：确认 `revision`/ETag 的语义并修复（或改契约写明「不依赖 ETag」）；
2. P0-2：把审计 ingest 的必填字段清单写进契约 §8.1（含 `actor` 结构）；
3. P0-3：契约 §5 补 422 的语义与可重试性；
4. P1-4：确认权限点 module 段规则（并决定是否修实现）；
5. P1-5/6：schema 补 `default: []`；统一 `revision` 类型；
6. P2-7~10：逐条回复并更新契约；
7. **契约发布**：提供固定的在线契约地址（随平台发布），见 `distribution.md` 的发布形态。
