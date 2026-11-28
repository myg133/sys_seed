# 平台底座 UI/UX 原型

面向 `code/` 后端 API 的可交互界面原型与设计说明。

- 原型入口：`index.html`（纯静态，双击即可打开，无需构建、无外部依赖）
- 样式：`app.css`　交互：`app.js`
- API 来源：`crates/*/src/http.rs`、`modules/*/backend/src/http.rs`、`manifest.json`、
  `capabilities/permissions.json`、`BA/contracts/api-conventions/v1.md`
  （`openapi.json` 仅覆盖 1 个端点，TD-073，不作为依据）

---

## 一、后端 API 全貌

### 1.1 端点清单（按装配前缀）

**认证与账号** `/api/iam`

- `POST /login` `POST /register` `POST /refresh` `POST /logout` `POST /logout-all`
- `GET /sessions` `DELETE /sessions/{id}`
- `POST /password/forgot` `/password/reset` `/password/change`
- `POST /mfa/enroll` `/mfa/verify`
- `GET /.well-known/jwks.json`（根路径合并）
- `GET /sso/providers` `GET /sso/oidc/authorize` `GET /sso/oidc/callback`
  `POST /sso/ldap/login` `POST /sso/exchange`

**组织与人员** `/api/org`（权限点前缀 `org:*`）

- 组织树：`GET|POST /org-node`、`GET|DELETE /org-node/{id}`、`GET /org-node/{id}/subtree`、
  `POST /org-node/{id}/move`、`POST /org-node/{id}/rename`
- 成员关系：`GET|POST /user-org`、`DELETE /user-org/{id}`、`POST /user/{id}/manager`
- 岗位：`GET|POST /user-position`
- 同步：`GET /sync-state`、`GET /sync-conflict`、`POST /sync-conflict/{id}/resolve`、
  `POST /scim/full-sync`

**角色与权限** `/api/rbac`（`rbac:*`）

- `GET|POST /roles`、`GET|DELETE /roles/{id}`、`GET|POST /roles/{id}/permissions`、
  `DELETE /roles/{id}/permissions/{code}`
- `POST /roles/{id}/inherit`、`DELETE /roles/{id}/inherit/{parent_id}`
- `POST /users/{user_id}/roles`、`DELETE /users/{user_id}/roles/{role_id}`
- `GET /permissions`、`GET /me/permissions`、`GET /v2/me/permissions`

**应用接入与门户** `/api/apps`（`app:*`）

- `GET|POST /`、`GET|PATCH|DELETE /{app_id}`、`DELETE /{app_id}/launch-url`
- `GET /workspace` `GET /recent` `GET /frequent` `GET /navigation` `POST /{app_id}/access`

**审计** `/api/audit`（`audit:*`）

- `GET /events`、`GET /events/{id}`、`GET /verify`、`POST /archive`

**通知** `/api/notify`（`notify:*`）

- 模板：`GET|POST /templates`、`GET|PATCH|DELETE /templates/{id}`、`POST /templates/{id}/preview`
- 投递：`GET /deliveries`、`POST /deliveries/{id}/resend`
- 偏好：`GET|PUT /preferences`

**存储与任务** `/api/storage`（`storage:*`）

- 下载：`GET /download/{token}`
- 对象：`GET /objects`、`PUT|GET|DELETE /objects/{key}`、`POST /objects/{key}/presign`
- 分片上传：`POST /uploads`、`PUT /uploads/{id}/parts/{n}`、`POST /uploads/{id}/complete`、
  `DELETE /uploads/{id}`
- 导入导出：`POST /imports`、`POST /exports`、`GET /jobs`、`GET /jobs/{id}`、
  `GET /jobs/{id}/errors`

**出站 IdP / OAuth** `/api/oauth`（`oauth:*`）

- 授权：`POST /authorize/preview` `/authorize/confirm` `/authorize/deny`
- 客户端：`GET|POST /clients`、`GET|PATCH|DELETE /clients/{client_id}`
- 授权记录：`GET /grants`、`POST /grants/revoke`
- 协议面：`POST /token` `/device_authorization` `/introspect` `/revoke`、`POST /logout`、
  `GET /device/verify`、`POST /device/approve`、
  `GET /.well-known/oauth-authorization-server`

**配置与品牌** `/api/config`、`/api/feature-flags`（`config:*`）

- `GET|PUT /api/config/entries`（租户级）
- `GET|PUT /api/config/platform-entries`（平台级，读要 `config:platform:read`）
- `GET /api/feature-flags`、`GET|PUT /api/feature-flags/{flag}`
- `GET /api/config/branding`（公开，登录页也用）

**元数据与国际化**

- `GET /api/schema/{module_id}/{entity_key}`（schema 驱动表单/表格）
- `GET /api/i18n/context`、`GET /api/i18n/fx/convert`
- `GET /health/live`、`GET /health/ready`、`GET /api/observability/rate-limit/status`

**业务模块**

- 请假 `/api/leave`：`GET|POST /requests`、`POST /requests/{id}/submit`、
  `POST /requests/{id}/decide`；状态机 `draft → pending → approved|rejected`
- 沙箱 `/api/sandbox`：`/demo`、`/demo-items` CRUD、`/demo-notes` CRUD、
  `/scope-item` 列表/详情/审批/导出（含数据范围与字段级权限演示）

### 1.2 从契约读出的硬约束（直接决定 UI 形态）

- **多租户**：所有业务请求需要租户上下文（登录页由用户填写租户，D98）；请求头租户与令牌不一致返回 404。
  界面必须始终可见"当前租户"，并让切换/退出清晰。
- **权限驱动界面**：权限点编码 `module:resource:action`，前端 `can()` 与后端读同一份注册表。
  菜单、按钮、字段三级都要能收口；无权限的菜单不渲染（不是禁用）。
- **统一错误体**（RFC 9457）：`code` 是稳定机器码，`detail` 是英文、`params` 带插值，
  用户文案由前端 i18n 渲染。=> 错误提示组件必须按 `code + params` 出中文，并显示 `trace_id` 供排障。
- **分页**：游标分页（`cursor` + `limit`，默认 20、上限 200），需要页码时用 `page/page_size`。
  => 列表默认"加载更多/游标"，管理端表格才用页码。
- **越权口径**：资源越权 404、动作越权 403，且不泄露存在性。=> 前端对 404 不能提示"不存在"以外的信息。
- **审计全链路**：每个写操作都有审计事件与 trace_id。=> 详情页提供"查看相关审计"入口。
- **配置即能力**：`config` / `feature-flags` 控制应用上限、最近条数、限流、模板等。
  => 配置页要有"改动影响范围"提示与脏状态保存条。

### 1.3 分析中发现的缺口（原型已按"预留 + 标注"处理）

- **没有管理员用户目录端点**：IAM 只有注册/登录/会话，`/api/org` 只有成员关系。
  → 原型里"成员管理"从组织成员视角进入，新增成员标注为"待后端补 `GET /api/iam/users`"。
- **没有租户管理端点**：`/api/tenant` 在契约中预留但代码未落地。→ 原型不虚构租户后台，
  只做当前租户的徽章与切换提示。
- **工作流** `/api/workflow`（REQ-017）尚未装配。→ 审批流按请假模块的固定状态机设计，
  预留"流程定义"入口并标注未启用。
- **通知渠道**：后端有模板与投递，未见渠道配置端点。→ 偏好页只做可落地的三档开关。
- **`openapi.json` 未覆盖**（TD-073）：本文档的端点清单以路由源码为准。

---

## 二、设计目标与原则

1. **久看不累**：暖白底、低饱和主色、克制的分隔线，避免大面积纯白与高饱和强调色。
2. **操作符合业务顺序**：列表 → 详情抽屉 → 动作；审批类页面把"待我处理"放第一屏，
   动作按钮固定在详情底部，避免来回滚动。
3. **权限即界面**：无权限的入口不出现；字段级权限在表单/表格里直接隐藏（不是置灰）。
4. **多终端同构**：桌面侧栏 → 平板图标栏 → 手机底部 Tab + 抽屉；表格在窄屏自动转卡片。
5. **状态永远可见**：加载用骨架、空状态给下一步动作、错误给 `code + trace_id` 和重试。

---

## 三、信息架构

主导航（按业务心智分组，不按后端 crate 分组）：

- **总览**
  - 工作台 `/workbench` — `/api/apps/workspace|recent|frequent|navigation`
  - 我的待办 `/inbox` — 请假待审批 + 通知摘要（聚合视图，前端组合）
- **业务**
  - 请假审批 `/leave` — `leave:request:read|write|approve`
  - 沙箱示例 `/sandbox/demoItem` — `sandbox:*`（schema 驱动页）
- **组织与权限**
  - 组织架构 `/org` — `org:org-node:read`、`org:user-org:*`、`org:user-position:*`
  - 角色与权限 `/admin/roles` — `rbac:role:read|write`、`rbac:user-role:write`
- **平台治理**
  - 应用注册表 `/admin/apps` — `app:registry:read|write|delete`
  - 审计日志 `/audit` — `audit:events:read`、`audit:verify:run`、`audit:archive:run`
  - 通知中心 `/notify` — `notify:template:read|write`、`notify:delivery:read`
  - 文件与任务 `/files` — `storage:file:read|write`、`storage:job:read`
- **开发者**
  - OAuth 客户端 `/developer/oauth` — `oauth:client:read|write|delete`、`oauth:grant:read`
  - 系统配置 `/admin/config` — `config:entry:write`、`config:flag:write`、`config:platform:*`
- **个人**
  - 账号与安全 `/account` — `/api/iam/sessions`、`/mfa/*`、`/password/change`、`/api/oauth/grants`

顶部栏常驻：租户徽章、全局搜索（⌘K）、语言/时区、主题（亮/暗/跟随）、通知铃、头像菜单。
移动端：底部 Tab = 工作台 / 待办 / 应用 / 我的，其余进"更多"抽屉。

---

## 四、设计系统

### 4.1 色彩（护眼暖调，亮/暗双套，正文对比度 ≥ 7:1）

亮色：

- 背景 `#F6F4EF`（暖亚麻），卡片 `#FFFDF9`，次级面 `#EFECE4`
- 正文 `#2C312E`，次要 `#5D6660`，弱化 `#8B948D`
- 分隔线 `#E4DFD4`
- 主色 `#3F7A6B`（雾松绿），主色浅底 `#E7F0EC`，悬停 `#356859`
- 危险 `#B0524A`，警告 `#A2763A`，成功 `#4E7D5B`，信息 `#4B6E8C`

暗色（暖夜，非纯黑，降低光晕）：

- 背景 `#171A18`，卡片 `#1F2320`，次级面 `#272C28`
- 正文 `#E7E4DA`，次要 `#A8B0A8`，分隔线 `#343A35`
- 主色 `#8CBFAE`，主色浅底 `#24322C`
- 危险 `#D98880`，警告 `#D2AC72`，成功 `#8FBF9C`，信息 `#8FB0C8`

护眼依据：底色带暖黄相（约 40°）降低蓝光占比；主色饱和度控制在 30% 左右，避免高饱和色块造成
视觉后像；暗色不用 `#000` 以规避 OLED 边缘光晕；正文与背景对比度亮色 11.8:1、暗色 12.4:1。

### 4.2 字体与排版

- 字体栈：`system-ui, -apple-system, "PingFang SC", "Microsoft YaHei", "Noto Sans SC", sans-serif`
- 正文 15px / 1.65，表格 14px / 1.5，标题 20–28px / 1.3，辅助 12.5px
- 正文行宽上限 68ch；数字用 `font-variant-numeric: tabular-nums`
- 字重只用 400 / 500 / 600，避免细字在低 DPI 下发虚

### 4.3 形状与层次

- 圆角：卡片 14px、控件 10px、徽章 999px
- 阴影只有两级：`0 1px 2px rgba(44,49,46,.05)`、浮层 `0 12px 32px rgba(44,49,46,.12)`
- 以 1px 边框 + 色阶区分层次，不堆叠重阴影

### 4.4 间距与栅格

- 4px 基准：4 / 8 / 12 / 16 / 24 / 32 / 48
- 内容区最大宽 1440px，页边距桌面 32px、平板 24px、手机 16px
- 栅格：12 列，卡片间距 16px

### 4.5 动效

- 150–200ms，`cubic-bezier(.2,.8,.3,1)`；只做透明度/位移，不做缩放弹跳
- `prefers-reduced-motion: reduce` 时全部关停
- 焦点环 2px 主色 + 2px 偏移，键盘可见

---

## 五、关键交互模式

- **列表 → 详情抽屉**：点行打开右侧抽屉（桌面 480px，手机全屏），列表状态不丢失；
  Esc / 遮罩关闭；抽屉底部固定动作条（通过 / 驳回 / 提交）。
- **审批决策**：在抽屉内完成，通过/驳回前必须可填备注；驳回为危险色但非主按钮；
  终态单子动作区替换为"已由 X 于 Y 审批"。
- **建单**：模态表单，日期区间自动算天数，必填校验内联提示，提交后 Toast + 列表插入新行。
- **批量操作**：勾选后底部浮出操作条，显示条数与"清除选择"。
- **危险操作**：删除角色/客户端一律二次确认，确认文案写明影响面（"将解绑 12 名用户"）。
- **空/错/加载**：三态齐全；错误展示 `code`、中文文案、`trace_id` 与"重试"。
- **⌘K 命令面板**：跳页面、搜应用、执行常用动作（新建请假、校验审计链）。
- **配置页脏状态**：底部保存条出现时明确"未保存的 3 项改动"，离开前确认。
- **权限收口**：无权限的菜单项不渲染；字段权限（`sandbox:demo:secret`）列直接不出现。

---

## 六、多终端适配

- **≥1280px**：侧栏 248px + 内容区，表格 7–9 列，抽屉 480px
- **1024–1279px**：侧栏折叠为 72px 图标栏（悬停出标签），表格隐藏次要列
- **768–1023px**：侧栏变抽屉（顶部菜单按钮），双栏页面（组织树 + 成员）上下堆叠
- **<768px**：底部 Tab 导航，页面单列，表格转卡片列表，操作进"更多"菜单，抽屉全屏
- 触控目标 ≥ 44×44px；移动端不依赖 hover；输入框 `font-size: 16px` 防 iOS 缩放
- 安全区：底部 Tab 与抽屉用 `env(safe-area-inset-bottom)`

---

## 七、原型使用

```bash
# 直接打开
open docs/ui-prototype/index.html      # macOS
xdg-open docs/ui-prototype/index.html  # Linux

# 或起静态服务
python3 -m http.server -d docs/ui-prototype 8080
```

可交互点：

- 左侧导航切换 16 个视图（含登录页与错误页样例）；顶栏搜索 `⌘K / Ctrl+K`
- 主题按钮在 亮 → 暗 → 跟随系统 间循环，写入 `localStorage`
- 侧栏折叠、移动端抽屉与底部 Tab（缩小窗口即可看到）
- 请假：点行开抽屉、审批通过/驳回、新建表单、筛选 chips
- 组织：点树节点切换成员列表
- 角色：切换角色看权限矩阵勾选；导出/删除触发确认框
- 审计：展开行看详情、"立即校验"走 loading → 成功态
- 通知/文件/OAuth/配置：Tab 切换、开关、上传区、保存条
- 「设计规范」视图集中展示令牌、组件与三态

原型用假数据（与后端字段同名），所有文案走用户视角；标注 `缺口` 的位置对应第一节 1.3。

---

## 八、落地建议

- 令牌落到 `packages/theme`：现有 9 个变量保持不变，新增 `--surface`、`--line-soft`、
  `--primary-soft` 等语义色，暗色成组覆盖，避免组件里出现字面量。
- 组件落到 `packages/ui`：`AppShell / Sidebar / PageHead / DataTable / DetailDrawer /
  FormField / StatusBadge / EmptyState / ErrorState / ConfirmDialog / Toast`。
- 路由沿用现有 `router.ts`，新增 `/org`、`/inbox`、`/notify`、`/files`、`/admin/config`；
  菜单继续由 `/api/apps/navigation` 下发，前端只保留兜底。
- 权限：统一 `can(code, record?)`，与 `GET /api/rbac/v2/me/permissions` 同源；
  字段级权限在 schema 渲染层过滤（`SchemaProjector` 同口径）。
- 列表统一封装"游标 + 加载更多"，管理端表格如需页码再开 `page/page_size`。
- 错误统一走 `ProblemDetails` → i18n 键 + `params`，并始终展示 `trace_id`。

---

## 变体 B（实验）：悬浮导航球

`v2/index.html` 是另一套导航交互：去掉左侧菜单，改为**可拖动的悬浮球**，
点击展开弧形菜单（窄屏自动变竖向 dock），"全部导航"打开分组面板。
变体 A（本目录 `index.html`）保持原样，可并排对比。详见 `v2/README.md`。
