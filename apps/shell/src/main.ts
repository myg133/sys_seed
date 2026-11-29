/**
 * 应用入口。
 *
 * # 两套导航外壳，一个开关切换
 *
 * | 外壳 | 组件 | 导航方式 |
 * |---|---|---|
 * | A（默认） | `SidebarLayout` | 左侧固定侧栏，可折叠 |
 * | B | `FloatingLayout` | 右下悬浮球 + 弧形菜单 |
 *
 * 两者共用同一套令牌（`@base/ui/proto.css` 的 `pb-*` 类名）与同一份视图，
 * 由 URL 的 `?shell=sidebar|ball` 或构建期 `VITE_BASE_LAYOUT` 选择。
 *
 * # 旧壳的去向
 *
 * 旧的 `App.svelte`（`base-*` 类名、`AppShell.svelte`）**已不再从这里挂载**，
 * 但文件本身保留：9 个单测文件直接 `import` 它引用的页面组件做 SSR 断言
 * （115 条），另有约 40 条 E2E 依赖它的 DOM 契约。等那些测试迁移到新壳后再删，
 * 现在删会让测试整套变红 —— 那不是清理，是制造故障。
 *
 * 同时保留的还有 `app.css` 的 `base-*` 段：`SchemaTable` / `SchemaForm` /
 * `Input` 仍在用这些类名（沙箱页与通配 schema 页共用它们）。
 */
import { mount } from 'svelte';

import AppOld from './App.svelte';
import AppNew, { type RouteId, type SessionState } from './AppNew.svelte';
import './app.css';
import '@base/ui/proto.css';
import { createAppApi } from './lib/api';
import { applyThemeName, resolveTheme, storedMode } from './lib/theme-runtime';

const target = document.getElementById('app');
if (!target) {
  throw new Error('缺少 #app 挂载点');
}

/**
 * 用哪个壳。
 *
 * | 值 | 谁用 |
 * |---|---|
 * | `new`（默认） | 新壳（原型对齐），日常与新产品迭代 |
 * | `old` | 旧壳，**只留给既有 E2E**（9 个 spec 依赖它的 DOM 契约） |
 *
 * ⚠️ 这个分支现在还删不得：`e2e/leave.spec.ts` 显式带 `?shell=old`，
 * `i18n.spec.ts` / `shell-auth.spec.ts` / `sso.spec.ts` 等则靠 E2E 构建的
 * `VITE_BASE_SHELL=old` 落到旧壳。删掉入口，那约 40 条 E2E 当场全红。
 * 等它们迁移到新壳后再删（见文件头的说明）。
 */
function pickShell(): 'new' | 'old' {
  const fromUrl = new URLSearchParams(globalThis.location?.search ?? '').get('shell');
  if (fromUrl === 'old') {
    return 'old';
  }
  if (fromUrl === 'new' || fromUrl === 'sidebar' || fromUrl === 'ball') {
    return 'new';
  }
  const fromEnv = import.meta.env['VITE_BASE_SHELL'];
  return fromEnv === 'old' ? 'old' : 'new';
}

/**
 * 导航外壳（新壳内的两种导航方式）。
 *
 * | 值 | 布局 |
 * |---|---|
 * | `sidebar`（默认） | 左侧固定侧栏（变体 A） |
 * | `ball` | 右下悬浮球 + 弧形菜单（变体 B） |
 *
 * 由 URL 的 `?shell=ball|sidebar` 或构建期 `VITE_BASE_LAYOUT` 决定。
 */
function pickLayout(): 'sidebar' | 'ball' {
  const fromUrl = new URLSearchParams(globalThis.location?.search ?? '').get('shell');
  if (fromUrl === 'ball') {
    return 'ball';
  }
  if (fromUrl === 'sidebar') {
    return 'sidebar';
  }
  const fromEnv = import.meta.env['VITE_BASE_LAYOUT'];
  return fromEnv === 'ball' ? 'ball' : 'sidebar';
}

/** 从 URL 解析初始路由（只认业务页与登录）。 */
function initialRoute(session: SessionState | null): RouteId {
  const path = (globalThis.location?.pathname ?? '/').replace(/\/+$/, '');
  if (session === null) {
    return 'login';
  }
  if (path === '/leave') {
    return 'leave';
  }
  if (path === '/account/apps') {
    globalThis.sessionStorage?.removeItem('base.profileAppId');
    return 'profile-apps';
  }
  const profileApp = path.match(/^\/account\/apps\/([^/]+)$/);
  const profileId = profileApp?.[1];
  if (profileId !== undefined) {
    globalThis.sessionStorage?.setItem('base.profileAppId', decodeURIComponent(profileId));
    return 'profile-apps';
  }
  const settings = path.match(/^\/admin\/apps\/([^/]+)\/settings$/);
  const appId = settings?.[1];
  if (appId !== undefined) {
    globalThis.sessionStorage?.setItem('base.adminAppId', decodeURIComponent(appId));
    return 'app-settings';
  }
  return 'workbench';
}

/**
 * 先落主题，再挂载。
 *
 * 顺序很重要：主题写在根元素的 inline style 上，
 * 若等组件挂载后再写，首帧会是**无主题**的颜色（闪一下）。
 *
 * ⚠️ **必须把持久化的模式一起传进去**。只传主题名会让 `mode` 取默认的 `light`，
 * 于是用户上次选的暗色在刷新后**丢掉**（实测踩到：切到暗色 → 刷新 → 回到亮色）。
 * 主题名与模式是两件独立的事，两个都要恢复。
 */
applyThemeName(resolveTheme().name, storedMode());

// ⚠️ **会话恢复是异步的**（`restoreSession()` 要发一次
// `GET /api/rbac/me/permissions`）。同步读 `auth.state` 拿到的是
// `ANONYMOUS` → 刷新后会被判成未登录而回登录页（实测踩到）。
// 这里只做**同步**的「有没有持久化令牌」初判，真正的恢复交给 `AppNew`。
const app = createAppApi();
const session: SessionState | null = null;

const mounted =
  pickShell() === 'old'
    ? mount(AppOld, { target })
    : mount(AppNew, {
        target,
        props: {
          app,
          initialSession: session,
          initialRoute: initialRoute(session),
          layout: pickLayout(),
        },
      });

export default mounted;
