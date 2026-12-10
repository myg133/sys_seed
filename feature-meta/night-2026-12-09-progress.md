# 夜间任务进度（2026-12-09）

> 用户睡前指示：按顺序做 P0-4c → P0-4d → TD-092 → SAML；TD-098 同意「按需不做」。
> 本文件记录实际完成情况与续做入口。

## 已完成（均已提交并推送 `feature/external-module`）

| 项 | 提交 | 验证 |
|---|---|---|
| P0-4c 配置变更历史与回滚 | `4f97346` | 写两次 → 历史两条（before/after 正确）→ 回滚到 id=2 值回退、回滚到 id=1 删覆盖 |
| P0-4c 配置导出/导入 | `43dbb13` | 导入 → 导出条目一致；`scope=user` 导出 400 |
| P0-4d 事件 outbox 队列 | `c687ed7` | 表 + 入队/claim/退避/死信；默认关闭（`BASE_EVENT_OUTBOX=1` 才开） |
| P0-4d 事件投递 worker | `b705f39` | 单测：真实 POST 读状态码；`https` 明确拒绝。端到端 webhook 未在部署环境验证 |
| TD-094 请假禁止自批 | `32bca7b` | 纯函数 + 3 条断言；`leave` 12 单测全绿 |

**回归**：`platform-external` 115、`platform-server` 18 套件、`platform-iam` 14 套件、`platform-app` 51、`leave` 12 —— 全绿。

## 未完成（按优先级）

1. **P0-4d 端到端**：起 mock webhook + 改一个应用的 manifest `baseUrl` + `BASE_EVENT_OUTBOX=1`
   实测一次投递（代码与单测已就绪）。
2. **TD-092 业务写库与审计非原子**：审计故障时已生效的写入返回 500。需要把审计写并入
   业务事务（跨 crate，改动面较大，未开始）。
3. **SAML（SSO 阶段 4）**：未开始。前置条件（ADR-0002 D5）：
   - 依赖决策：`samael` 或 xmlsec 绑定（**需用户/安全评审拍板**）；
   - 实现必须含 C14N 规范化 + 防 XSW（签名引用校验、拒绝多断言）；
   - 交付前过安全评审。
4. **TD-093**：审计测试夹具 `reset_audit()` 全表 DELETE（P2 测试卫生，未动）。

## 关键位置

- 历史/回滚：`crates/platform-external/src/http.rs`（`list_history` / `rollback`）、
  `app_config_store.rs`（`upsert_with_history` / `list_history` / `get_history`）
- 导出导入：同上（`export_config` / `import_config`）
- outbox：`crates/platform-external/src/event_outbox.rs`、`crates/platform-server/src/event_delivery.rs`
- 迁移：`20261209000200_app_config_history`、`20261209000300_app_event_outbox`（本地已应用）

## 服务/环境状态

- 平台服务 8090 在跑（新二进制），8091 已停。
- 本地库 `base_test`（5433）已应用上述两个迁移。
- 测试数据已清理（aibridge 应用配置回默认）。


---

## 更新（2026-12-09 白天）：端到端验证补齐

- **SAML 端到端**（`e04f8fa`）：用真实 RSA 签名断言跑通 start → IdP 签发 →
  ACS 验签 → NameID；含「未签名拒绝」「签名后篡改拒绝」（XSW 类回归）。
- **事件投递端到端**（`3fc7610`）：mock webhook 收到 `config.changed`，
  outbox `delivered_at` 置位；顺带修了 worker 两处 SQL 错误
  （列名 `manifest`、排序用 `published_at`）。
- 测试环境已恢复：aibridge-demo 的 baseUrl 回到 `https://demo.example.com`，
  测试配置与 outbox 行已清，平台按默认（`BASE_EVENT_OUTBOX` 未设）运行。


---

## 对外契约已补齐（2026-12-09）

契约在线地址（HTTP，固定）：`/contracts/external-module/index.json`（版本发现）
与 `/contracts/external-module/v1/`（v1 正文与文件）。

本轮新增到契约的对外内容：

- §9.7 配置历史与回滚端点（`GET …/history`、`POST …/rollback`）
- §9.9 导出/导入端点（`GET …/export`、`POST …/import`）
- §9.10 事件投递的实现状态、body 形状、重试语义、**签名未实现**的明确告警
- （更早）§8.1 最小信封 + `payload` + 平台保留 action 前缀

给 AI-Bridge 的直接影响：
1. **事件投递**：他们需要实现 `POST /internal/events` 并配置 `runtime.baseUrl`；
   注意 v1 **没有签名头**，用网络层隔离。
2. **审计上报**：必填降到 5 个；`action` 不得用平台保留前缀
   （`iam.` / `config.` / `app.` …），请用 `<module>.<domain>.<verb>`。
3. **配置历史/导出导入**：平台侧新能力，他们无需实现，但可用导出做环境迁移。

---

## 2026-12-10：移除请假 / 沙箱业务模块

用户裁定「暂时不需要这两个功能模块」，已整体移除（提交 `cdc9dc5`）：

- 后端：`modules/leave`、`modules/sandbox` 删除；装配臂与依赖同步移除；
  权限点迁移 `20261210000100` 移除 9 条（否则启动对账 fail-fast）。
- 前端：LeaveView / SandboxView / InboxView、路由、导航项、E2E 与单测删除。
- capabilities 重新生成；CI 移除 sandbox 测试。
- **业务表保留**（`leave_request` / `sandbox_*`）：数据未删，恢复模块可直接用。

验证：导航仅剩 审计 / 工作台 / 授权管理 / 文件 / 组织架构 / 通知；
`/api/leave/*`、`/api/sandbox/*` → 404；platform-server 17 套件、前端 431 测试全绿。

恢复方法：从 git 历史取回模块目录与 manifest，权限点由 manifest 对账重新登记。
