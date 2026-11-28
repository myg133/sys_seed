/**
 * 应用入口。
 *
 * # 两套外壳共存，一个开关切换
 *
 * | 外壳 | 文件 | 样式来源 | 谁在用 |
 * |---|---|---|---|
 * | 旧壳 | `App.svelte` | `app.css`（`base-*` 类名） | 422 条既有测试 + 既有 E2E |
 * | 新壳 | `AppNew.svelte` | `@base/ui` 的 `tokens.css`（`base-ui-*` 类名） | REQ-020 的 UI 重构 |
 *
 * 开关是 `BASE_SHELL` 环境变量（构建期）或 URL 上的 `?shell=new|old`（运行期，
 * 便于同一个服务上对比两套）。默认走新壳 —— 旧壳的回归由测试保证，
 * 需要肉眼看老界面时加 `?shell=old`。
 *
 * # 为什么不在旧壳上原地改
 *
 * 旧壳的类名（`base-button` / `base-table` / `base-login` …）是 422 条测试与
 * 多个 E2E 的断言靶子。原地改词法会连环破，且故障面覆盖整个前端。
 * 并存 + 开关回滚成本最低。
 */
import { mount } from 'svelte';

import AppOld from './App.svelte';
import AppNew, { type RouteId, type SessionState } from './AppNew.svelte';
import './app.css';
import '@base/ui/tokens.css';
import { createAppApi } from './lib/api';
import { applyThemeName, resolveTheme } from './lib/theme-runtime';

const target = document.getElementById('app');
if (!target) {
  throw new Error('缺少 #app 挂载点');
}

/** 用哪个壳。 */
type ShellChoice = 'new' | 'old';

/** 解析要用的壳：URL 参数优先，其次环境变量，默认新壳。 */
function pickShell(): ShellChoice {
  const fromUrl = new URLSearchParams(globalThis.location?.search ?? '').get('shell');
  if (fromUrl === 'old' || fromUrl === 'new') {
    return fromUrl;
  }
  const fromEnv = import.meta.env['VITE_BASE_SHELL'];
  return fromEnv === 'old' ? 'old' : 'new';
}

/** 从 URL 解析初始路由（新壳只认两个业务页 + 登录）。 */
function initialRoute(session: SessionState | null): RouteId {
  const path = (globalThis.location?.pathname ?? '/').replace(/\/+$/, '');
  if (session === null) {
    return 'login';
  }
  if (path === '/leave') {
    return 'leave';
  }
  return 'workbench';
}

/**
 * 先落主题，再挂载。
 *
 * 顺序很重要：主题写在根元素的 inline style 上，
 * 若等组件挂载后再写，首帧会是**无主题**的颜色（闪一下）。
 */
applyThemeName(resolveTheme().name);

const shell = pickShell();

const mounted =
  shell === 'old'
    ? mount(AppOld, { target })
    : (() => {
        // 会话恢复是**异步**的：先渲染登录页占位，恢复成功后由 `AppNew` 自己接管。
        // 这里只做「有没有令牌」的快速判断，真正的权限点由 `AppNew` 拉。
        const app = createAppApi();
        let restored = null;
        try {
          restored = app.auth.state;
        } catch {
          restored = null;
        }

        const session: SessionState | null =
          restored !== null && restored.authenticated
            ? {
                authenticated: true,
                userId: restored.userId ?? '',
                tenantId: restored.tenantId ?? '',
                permissions: restored.permissions,
                displayName: restored.userId ?? '',
              }
            : null;

        return mount(AppNew, {
          target,
          props: { app, initialSession: session, initialRoute: initialRoute(session) },
        });
      })();

export default mounted;
