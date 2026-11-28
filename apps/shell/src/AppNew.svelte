<!--
  应用外壳（UI 重构版，REQ-020）。

  # 与旧壳的关系

  **并存、不替换**：旧壳 `App.svelte` 仍被 422 条既有测试与多个 E2E 依赖
  （类名 `base-button` / `base-table` 等是它们的断言靶子）。
  本文件是新壳，用 `main.ts` 的一个开关切过去 —— 回滚只需改一行。

  # 关键不变量（与旧壳逐条对齐）

  - 会话跨整页重载存活（`sessionStorage`，D99）；
  - 未登录 → 登录页；已登录无权限 → 403 页；
  - **守卫放行后**才加载受保护页数据 → 403 落点时目标接口请求计数为 0；
  - 主题：`--base-*`（9 个契约令牌）由 `@base/theme` 管，
    `--ui-*`（主题层）由 `theme-runtime` 管，两者互不覆盖。
-->
<script lang="ts">
  import { onMount, setContext } from 'svelte';
  import { i18nRuntime } from './lib/i18n';

  import AppShell, { type NavGroup } from './components/AppShell.svelte';
  import ThemeSwitcher from './components/ThemeSwitcher.svelte';
  import LoginPage from './pages/LoginPage.svelte';
  import Dashboard from './pages/Dashboard.svelte';
  import LeavePageNew from './pages/LeavePageNew.svelte';
  import ForbiddenPage from './pages/ForbiddenPage.svelte';

  import { applyBranding, fetchBranding } from './lib/branding';
  import type { AppApi } from './lib/api';
  import { AUTH_CONTEXT_KEY } from './lib/auth-context';
  import { activeThemeName, applyThemeName, rememberThemeName, resolveTheme } from './lib/theme-runtime';

  /** 路由 id。 */
  export type RouteId = 'login' | 'workbench' | 'leave' | '403';

  /** 会话状态（与 `@base/auth` 的 `AuthState` 同形，这里只读子集）。 */
  export interface SessionState {
    readonly authenticated: boolean;
    readonly userId: string;
    readonly tenantId: string;
    readonly permissions: readonly string[];
    readonly displayName: string;
  }

  interface Props {
    /**
     * API 装配（**由 `main.ts` 传入**）。
     *
     * ⚠️ 必须与 `main.ts` 读初始会话时用的是**同一个实例**：
     * `createAppApi()` 每次调用都新建一份内存会话，
     * 建两个 → 登录写 A、请求走 B → 全部 401（实测踩过）。
     */
    readonly app: AppApi;
    /** 初始会话（由 `main.ts` 从 sessionStorage 恢复后传入）。 */
    readonly initialSession: SessionState | null;
    /** 初始路由 id。 */
    readonly initialRoute: RouteId;
  }

  const props: Props = $props();

  // ⚠️ 这里**有意**只取 props 的初始值：它们来自 `main.ts` 的一次性恢复
  // （sessionStorage → 会话 / URL → 路由），之后由本组件自己持有并变更。
  // 用 `$derived` 会让「用户点菜单改 route」立刻被 props 覆盖回去。
  // svelte-check 的 "only captures the initial value" 警告在此是预期行为。
  // svelte-ignore state_referenced_locally
  let session = $state<SessionState | null>(props.initialSession);
  // svelte-ignore state_referenced_locally
  let route = $state<RouteId>(props.initialRoute);
  let navFilter = $state('');
  let themeName = $state(activeThemeName());
  let brandTitle = $state('');
  /**
   * 是否还在恢复会话。
   *
   * ⚠️ 必须区分「未登录」与「还没恢复完」：`restoreSession()` 要发一次
   * `GET /api/rbac/me/permissions`，期间 `session` 还是 `null`。
   * 不区分就会在恢复完成前先闪一下登录页（实测踩到 —— 刷新后停在登录页）。
   */
  let booting = $state(true);

  // `app` 是**不可变**的装配结果（客户端 + 会话存储），整个生命周期不换实例
  // → 只取一次正是想要的，不需要 `$derived`。
  // svelte-ignore state_referenced_locally
  const client = props.app.client;
  const i18n = i18nRuntime();

  /* ── 权限判定（单点，便于测试） ── */

  const has = (permission: string): boolean =>
    session !== null && session.permissions.includes(permission);

  /** 路由 → 所需权限点（`null` = 登录即可）。 */
  const ROUTE_PERMISSION: Record<RouteId, string | null> = {
    login: null,
    workbench: null,
    leave: 'leave:request:read',
    '403': null,
  };

  /**
   * 菜单定义（**未过滤**）。
   *
   * ⚠️ 这里只列本壳**真的实现了**的页面。
   * 原型里的审计/通知/组织/OAuth/设置页需要各自的数据层，
   * 未实现就先不放进菜单 —— 菜单里点进去空白比没有更糟。
   */
  const MENU: readonly { titleKey: string; items: readonly { id: RouteId; labelKey: string; icon: 'grid' | 'calendar'; permission: string | null }[] }[] = [
    {
      titleKey: 'common.workGroup',
      items: [
        { id: 'workbench', labelKey: 'nav.workbench', icon: 'grid', permission: null },
        { id: 'leave', labelKey: 'leave.pageTitle', icon: 'calendar', permission: 'leave:request:read' },
      ],
    },
  ];

  /** 按权限过滤后的菜单。 */
  const navGroups = $derived<NavGroup[]>(
    MENU.map((group) => ({
      title: $i18n.t(group.titleKey),
      items: group.items
        .filter((item) => item.permission === null || has(item.permission))
        .map((item) => ({ id: item.id, label: $i18n.t(item.labelKey), icon: item.icon })),
    })).filter((group) => group.items.length > 0),
  );

  const totalModules = $derived(MENU.reduce((sum, group) => sum + group.items.length, 0));

  /** 当前路由是否放行。 */
  const allowed = $derived.by(() => {
    if (route === 'login' || route === '403') {
      return true;
    }
    if (session === null) {
      return false;
    }
    const need = ROUTE_PERMISSION[route];
    return need === null || has(need);
  });

  /* ── 主题 ── */

  function switchTheme(name: string): void {
    themeName = applyThemeName(name).name;
    rememberThemeName(themeName);
  }

  /* ── 品牌与主题初始化 ── */

  onMount(() => {
    // ── 会话恢复（与品牌并行）──
    void (async () => {
      try {
        const restored = await props.app.restoreSession();
        if (restored.authenticated) {
          session = {
            authenticated: true,
            userId: restored.userId ?? '',
            tenantId: restored.tenantId ?? '',
            permissions: restored.permissions,
            displayName: restored.userId ?? '',
          };
          // 恢复成功后**必须**离开登录页：
          // 刷新时 URL 往往是 `/`（或深链），`initialRoute` 因为「当时还没有会话」
          // 返回了 `'login'` —— 不纠正就会一直停在登录页（实测踩到）。
          if (route === 'login') {
            route = 'workbench';
          }
          // 恢复出来的会话若无权访问当前路由 → 落回工作台（不留在 403/空白）。
          const need = ROUTE_PERMISSION[route];
          if (need !== null && !restored.permissions.includes(need)) {
            route = 'workbench';
          }
        }
      } catch {
        // 恢复失败 = 未登录，留在登录页。
        session = null;
      } finally {
        booting = false;
      }
    })();

    void (async () => {
      try {
        const branding = await fetchBranding();
        applyBranding(branding);
        const title = branding['title'];
        if (typeof title === 'string' && title !== '') {
          brandTitle = title;
        }
        // 品牌可以指定主题名（用户显式选过的优先，`resolveTheme` 里已处理）。
        const brandingTheme = branding['theme.name'];
        const resolved = resolveTheme(
          typeof brandingTheme === 'string' ? brandingTheme : undefined,
        );
        themeName = applyThemeName(resolved.name).name;
      } catch {
        // 品牌取不到不影响可用性：用默认主题继续。
        themeName = applyThemeName(resolveTheme().name).name;
      }
    })();
  });

  setContext(AUTH_CONTEXT_KEY, {
    getState: () => ({
      status: session === null ? 'anonymous' : 'authenticated',
      authenticated: session !== null,
      userId: session?.userId,
      tenantId: session?.tenantId,
      permissions: session?.permissions ?? [],
    }),
  });

  /** 把菜单传回的字符串收窄成 `RouteId`（未知值 → 工作台，不静默乱跳）。 */
  function asRouteId(id: string): RouteId {
    return id === 'leave' || id === 'workbench' ? id : 'workbench';
  }

  /* ── 导航 ── */

  function navigate(id: RouteId): void {
    route = id;
    navFilter = '';
  }

  function onLogin(done: SessionState): void {
    session = done;
    route = 'workbench';
  }

  function onLogout(): void {
    session = null;
    route = 'login';
  }

  /**
   * 「切换身份」按钮：生产环境这里是**账号菜单**（退出 / 个人设置）。
   *
   * ⚠️ 原型阶段的四身份切换**已移除** —— 它靠一组硬编码的假会话，
   * 放进生产代码会让人误以为平台支持「免登录切身份」。
   * 要看权限差异，用真实账号登录（夹具账号见 `scripts/seed-e2e.sh`）。
   */
  function switchUser(): void {
    // 暂无账号菜单；保留接线点，避免外壳改动时丢入口。
  }

</script>

{#if booting}
  <div class="auth-shell">
    <div class="auth-shell-brand">
      <span>{$i18n.t('common.booting')}</span>
    </div>
  </div>
{:else if session === null || route === 'login'}
  <div class="auth-shell">
    <div class="auth-shell-brand">
      <span>{brandTitle === '' ? $i18n.t('common.platformTitle') : brandTitle}</span>
      <ThemeSwitcher current={themeName} onchange={switchTheme} />
    </div>
    <LoginPage app={props.app} onlogin={onLogin} />
  </div>
{:else}
  <AppShell
    brand={brandTitle === '' ? $i18n.t('common.platformTitle') : brandTitle}
    tenant={session.tenantId}
    route={route}
    nav={navGroups}
    navFilter={navFilter}
    userName={session.displayName}
    userRole={session.userId}
    hasAlerts={false}
    {totalModules}
    onNavigate={(id) => navigate(asRouteId(id))}
    onNavFilter={(value) => (navFilter = value)}
    onSwitchUser={switchUser}
  >
    <div class="shell-toolbar-extra">
      <ThemeSwitcher current={themeName} onchange={switchTheme} />
      <button class="base-ui-btn base-ui-btn--ghost base-ui-btn--sm" type="button" onclick={onLogout}>
        {$i18n.t('common.logout')}
      </button>
    </div>

    {#if !allowed}
      <ForbiddenPage required={ROUTE_PERMISSION[route] ?? ''} onback={() => navigate('workbench')} />
    {:else if route === 'workbench'}
      <Dashboard
        {client}
        userName={session.displayName}
        canSeeApps={false}
        onOpenApps={() => navigate('workbench')}
      />
    {:else if route === 'leave'}
      <LeavePageNew
        {client}
        userId={session.userId}
        permissions={session.permissions}
      />
    {:else}
      <ForbiddenPage required="" onback={() => navigate('workbench')} />
    {/if}
  </AppShell>
{/if}

<style>
  .auth-shell {
    min-height: 100vh;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 18px;
    background: var(--ui-bg);
    color: var(--ui-fg);
    font-family: var(--base-font-family);
  }

  .auth-shell-brand {
    display: flex;
    align-items: center;
    gap: 12px;
    font-weight: 600;
    font-size: 15px;
  }

  .shell-toolbar-extra {
    display: flex;
    align-items: center;
    gap: 6px;
    justify-content: flex-end;
    margin-bottom: 4px;
  }
</style>
