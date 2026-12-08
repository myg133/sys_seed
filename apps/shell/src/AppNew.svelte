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

  import SidebarLayout, { type NavGroup } from './components/shell/SidebarLayout.svelte';
  import FloatingLayout from './components/shell/FloatingLayout.svelte';
  import CommandPalette from './components/shell/CommandPalette.svelte';
  import ThemeSwitcher from './components/ThemeSwitcher.svelte';
  import LoginPage from './pages/LoginPage.svelte';
  import WorkbenchView from './pages/native/WorkbenchView.svelte';
  import LeaveView from './pages/native/LeaveView.svelte';
  import ForbiddenPage from './pages/ForbiddenPage.svelte';
  import PlaceholderView from './pages/native/PlaceholderView.svelte';
  import AuditView from './pages/native/AuditView.svelte';
  import OrgView from './pages/native/OrgView.svelte';
  import RbacView from './pages/native/RbacView.svelte';
  import NotifyView from './pages/native/NotifyView.svelte';
  import AppsView from './pages/native/AppsView.svelte';
  import AppSettings from './pages/AppSettings.svelte';
  import ProfileApps from './pages/ProfileApps.svelte';
  import FilesView from './pages/native/FilesView.svelte';
  import TenantsView from './pages/native/TenantsView.svelte';
  import OAuthView from './pages/native/OAuthView.svelte';
  import ConfigView from './pages/native/ConfigView.svelte';
  import AccountView from './pages/native/AccountView.svelte';
  import InboxView from './pages/native/InboxView.svelte';
  import DesignView from './pages/native/DesignView.svelte';
  import SandboxView from './pages/native/SandboxView.svelte';

  import { applyBranding, fetchBranding } from './lib/branding';
  import type { AppApi } from './lib/api';
  import type { IconName } from '@base/ui';
  import { AUTH_CONTEXT_KEY } from './lib/auth-context';
  import { activeThemeName, applyThemeName, rememberThemeName, resolveTheme, storedMode } from './lib/theme-runtime';

  /** 路由 id。 */
  export type RouteId =
    | 'login'
    | 'workbench'
    | 'inbox'
    | 'leave'
    | 'sandbox'
    | 'org'
    | 'rbac'
    | 'apps'
    | 'app-settings'
    | 'profile-apps'
    | 'audit'
    | 'notify'
    | 'files'
    | 'tenants'
    | 'oauth'
    | 'config'
    | 'account'
    | 'design'
    | '403';

  /** 会话状态（与 `@base/auth` 的 `AuthState` 同形，这里只读子集）。 */
  export interface SessionState {
    readonly authenticated: boolean;
    readonly userId: string;
    readonly tenantId: string;
    readonly permissions: readonly string[];
    /** 全局角色（平台级，ADR-0002）；决定控制面菜单。 */
    readonly globalRoles?: readonly string[];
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
    /**
     * 用哪套导航外壳。
     *
     * | 值 | 布局 | 导航 |
     * |---|---|---|
     * | `sidebar`（默认） | 左侧固定侧栏 | 常驻可见 |
     * | `ball` | 无侧栏全宽 | 右下悬浮球 + 弧形菜单 |
     *
     * 由 `main.ts` 按 `?shell=sidebar\|ball` 决定（见那里的说明）。
     * 只影响**导航方式**，令牌与视图完全共用。
     */
    readonly layout?: 'sidebar' | 'ball';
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
  // svelte-ignore state_referenced_locally
  let adminAppId = $state(globalThis.sessionStorage?.getItem('base.adminAppId') ?? '');
  // svelte-ignore state_referenced_locally
  let profileAppId = $state(globalThis.sessionStorage?.getItem('base.profileAppId') ?? '');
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
  /** 侧栏折叠（原型 `.app.is-collapsed`）。 */
  let sidebarCollapsed = $state(false);
  /** 命令面板是否打开（⌘K）。 */
  let cmdkOpen = $state(false);
  /** 当前模式（light / dark）。初值读上次的选择，刷新不回退成亮色。 */
  let mode = $state<'light' | 'dark'>(storedMode());

  // `app` 是**不可变**的装配结果（客户端 + 会话存储），整个生命周期不换实例
  // → 只取一次正是想要的，不需要 `$derived`。
  // svelte-ignore state_referenced_locally
  const client = props.app.client;
  const i18n = i18nRuntime();

  /* ── 权限判定（单点，便于测试） ── */

  const has = (permission: string): boolean =>
    session !== null && session.permissions.includes(permission);

  /**
   * 当前用户是否持有某个**全局角色**（平台级，ADR-0002）。
   *
   * 控制面菜单（租户管理等）用它判断 —— 不看租户 ID：平台运维可以在
   * 自己的业务租户里工作，全局角色由 `platform_user_global_role` 授予。
   */
  const hasGlobalRole = (role: string): boolean =>
    session !== null && (session.globalRoles ?? []).includes(role);

  /** 路由 → 所需权限点（`null` = 登录即可）。 */
  /**
   * 路由 → 所需权限点（`null` = 登录即可）。
   *
   * 取值**逐字**对齐库里的 `platform_permission.code`（实测清单见
   * `BA` 的 REQ-020 度量报告），写错会变成「菜单看得见、点进去 403」。
   */
  const ROUTE_PERMISSION: Record<RouteId, string | null> = {
    login: null,
    workbench: null,
    inbox: 'leave:request:read',
    leave: 'leave:request:read',
    sandbox: 'sandbox:demo:read',
    org: 'org:org-node:read',
    rbac: 'rbac:role:read',
    apps: 'app:registry:read',
    'app-settings': 'app:registry:read',
    'profile-apps': null,
    audit: 'audit:events:read',
    notify: 'notify:template:read',
    files: 'storage:file:read',
    tenants: 'platform:tenant:read',
    oauth: 'oauth:client:read',
    config: 'config:platform:read',
    account: null,
    design: null,
    '403': null,
  };

  /**
   * 菜单定义（**未过滤**）。
   *
   * ⚠️ 这里只列本壳**真的实现了**的页面。
   * 原型里的审计/通知/组织/OAuth/设置页需要各自的数据层，
   * 未实现就先不放进菜单 —— 菜单里点进去空白比没有更糟。
   */
  /**
   * 菜单分组（**未过滤**，过滤在 `navGroups`）。
   *
   * 分组与顺序逐段对齐设计原型 `docs/ui-prototype/index.html` 的侧栏：
   * 总览 / 业务 / 组织与权限 / 平台治理 / 开发者 / 个人。
   */
  const MENU: readonly {
    titleKey: string;
    items: readonly {
      id: RouteId;
      labelKey: string;
      icon: IconName;
      permission: string | null;
      /**
       * 只对持有该**全局角色**的用户可见（平台运维级入口用，ADR-0002 D2）。
       *
       * ⚠️ 权限点不足以区分：内置 `platform-admin` 的权限是**注册表全集**，
       * 于是每个租户的管理员都有 `platform:tenant:read` —— 只看权限点会让
       * 所有租户都看到「租户管理」，点进去后端 404。
       */
      globalRole?: string;
    }[];
  }[] = [
    {
      titleKey: 'nav.groupOverview',
      items: [
        { id: 'workbench', labelKey: 'nav.workbench', icon: 'grid', permission: null },
        { id: 'inbox', labelKey: 'nav.inbox', icon: 'inbox', permission: 'leave:request:read' },
      ],
    },
    {
      titleKey: 'nav.groupBusiness',
      items: [
        { id: 'leave', labelKey: 'nav.leave', icon: 'calendar', permission: 'leave:request:read' },
        { id: 'sandbox', labelKey: 'nav.sandbox', icon: 'flask', permission: 'sandbox:demo:read' },
      ],
    },
    {
      titleKey: 'nav.groupOrg',
      items: [
        { id: 'org', labelKey: 'nav.org', icon: 'tree', permission: 'org:org-node:read' },
        { id: 'rbac', labelKey: 'nav.rbacPage', icon: 'shield', permission: 'rbac:role:read' },
      ],
    },
    {
      titleKey: 'nav.groupGovernance',
      items: [
        { id: 'apps', labelKey: 'nav.apps', icon: 'apps', permission: 'app:registry:read' },
        { id: 'audit', labelKey: 'nav.audit', icon: 'receipt', permission: 'audit:events:read' },
        { id: 'notify', labelKey: 'nav.notify', icon: 'bell', permission: 'notify:template:read' },
        { id: 'files', labelKey: 'nav.files', icon: 'folder', permission: 'storage:file:read' },
        { id: 'tenants', labelKey: 'nav.tenants', icon: 'shield', permission: 'platform:tenant:read', globalRole: 'platform-ops' },
      ],
    },
    {
      titleKey: 'nav.groupDev',
      items: [
        { id: 'oauth', labelKey: 'nav.oauth', icon: 'key', permission: 'oauth:client:read', globalRole: 'platform-ops' },
        { id: 'config', labelKey: 'nav.config', icon: 'sliders', permission: 'config:platform:read' },
      ],
    },
    {
      titleKey: 'nav.groupPersonal',
      items: [
        { id: 'account', labelKey: 'nav.account', icon: 'user', permission: null },
        { id: 'design', labelKey: 'nav.design', icon: 'layers', permission: null },
      ],
    },
  ];

  /** 按权限过滤后的菜单。 */
  const navGroups = $derived<NavGroup[]>(
    MENU.map((group) => ({
      title: $i18n.t(group.titleKey),
      items: group.items
        .filter(
          (item) =>
            (item.permission === null || has(item.permission)) &&
            (item.globalRole === undefined || hasGlobalRole(item.globalRole)),
        )
        .map((item) => ({
          id: item.id,
          label: $i18n.t(item.labelKey),
          icon: item.icon,
        })),
    })).filter((group) => group.items.length > 0),
  );


  /**
   * 命令面板的扁平项列表（与侧栏**同一份** `navGroups`）。
   *
   * 刻意从 `navGroups` 派生而不是另写一份：面板里能跳的页面必须与菜单
   * 完全一致（含权限过滤）。另写一份就会出现「菜单里没有、⌘K 能进」的越权口子。
   */
  const cmdkItems = $derived(
    navGroups.flatMap((group) =>
      group.items.map((item) => ({
        id: item.id,
        label: item.label,
        icon: item.icon,
        group: group.title,
      })),
    ),
  );

  /** 全局 ⌘K / Ctrl+K 开关（任意页面可用，与原型一致）。 */
  function onGlobalKeydown(event: KeyboardEvent): void {
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
      event.preventDefault();
      cmdkOpen = !cmdkOpen;
    }
  }

  $effect(() => {
    globalThis.addEventListener('keydown', onGlobalKeydown);
    return () => globalThis.removeEventListener('keydown', onGlobalKeydown);
  });

  /** 当前路由是否放行。 */
  const allowed = $derived.by(() => {
    if (route === 'login' || route === '403') {
      return true;
    }
    if (session === null) {
      return false;
    }
    // 平台运维入口按**租户**收口：权限点是注册表全集，区分不了租户。
    if (route === 'tenants' && !hasGlobalRole('platform-ops')) {
      return false;
    }
    // OAuth 客户端是控制面资源（ADR-0002 D4）。
    if (route === 'oauth' && !hasGlobalRole('platform-ops')) {
      return false;
    }
    const need = ROUTE_PERMISSION[route];
    return need === null || has(need);
  });

  /* ── 主题 ── */

  /** 应用主题（含模式）。 */
  function switchTheme(name: string): void {
    themeName = applyThemeName(name, mode).name;
    rememberThemeName(themeName);
  }

  /**
   * 主题按钮：亮 ↔ 暗。
   *
   * 与原型一致（原型是「亮 / 暗 / 跟随系统」三态循环，
   * 这里先做两态 —— 「跟随系统」需要 `matchMedia` 监听，另开一轮）。
   */
  function cycleTheme(): void {
    mode = mode === 'dark' ? 'light' : 'dark';
    themeName = applyThemeName(themeName, mode).name;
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
            globalRoles: restored.globalRoles ?? [],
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
        themeName = applyThemeName(resolved.name, mode).name;
      } catch {
        // 品牌取不到不影响可用性：用默认主题继续。
        themeName = applyThemeName(resolveTheme().name, mode).name;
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
    return Object.keys(ROUTE_PERMISSION).includes(id) ? (id as RouteId) : 'workbench';
  }

  /* ── 导航 ── */

  function navigate(id: RouteId): void {
    route = id;
    }

  function onLogin(done: SessionState): void {
    session = done;
    route = 'workbench';
  }



</script>

  <!--
    视图分发（**只写一次**，两个布局共用）。

    抽成 snippet 而不是复制两份：新增一个视图只需改这里一处，
    否则「侧栏壳加了页面、球壳忘了加」会变成一类很难发现的漂移。
  -->
  {#snippet viewContent()}
    {#if session === null}
      <!--
        理论到不了这里（外层 `{:else if session === null || route === 'login'}` 已拦）。
        snippet 定义在**顶层**，Svelte 不会跨 snippet 收窄 `session` 的可空性，
        所以这里显式判一次 —— 既让类型成立，也留下「到不了」的证据。
      -->
    {:else if !allowed}
      <ForbiddenPage required={ROUTE_PERMISSION[route] ?? ''} onback={() => navigate('workbench')} />
    {:else if route === 'workbench'}
      <WorkbenchView
        {client}
        userName={session.displayName}
        tenant={session.tenantId}
        canSeeApps={has('app:registry:read')}
        onNavigate={(id) => navigate(asRouteId(id))}
      />
    {:else if route === 'inbox'}
      <InboxView
        {client}
        userId={session.userId}
        permissions={session.permissions}
        onNavigate={(id) => navigate(asRouteId(id))}
      />
    {:else if route === 'design'}
      <DesignView themeName={themeName} {mode} onCycleTheme={cycleTheme} />
    {:else if route === 'audit'}
      <AuditView
        {client}
        canVerify={has('audit:verify:run')}
        canArchive={has('audit:archive:run')}
      />
    {:else if route === 'apps'}
      <AppsView
        {client}
        canWrite={has('app:registry:write')}
        tenant={session.tenantId}
        onConfigure={(appId) => {
          adminAppId = appId;
          globalThis.sessionStorage?.setItem('base.adminAppId', appId);
          navigate('app-settings');
        }}
      />
    {:else if route === 'app-settings'}
      {#if adminAppId === ''}
        <ForbiddenPage required="adminAppId" onback={() => navigate('apps')} />
      {:else}
        <AppSettings
          {client}
          appId={adminAppId}
          canWrite={has('app:registry:write')}
        />
      {/if}
    {:else if route === 'profile-apps'}
      <ProfileApps
        {client}
        userId={session.userId}
        appId={profileAppId === '' ? undefined : profileAppId}
        onSelect={(appId) => {
          profileAppId = appId;
          globalThis.sessionStorage?.setItem('base.profileAppId', appId);
        }}
      />
    {:else if route === 'notify'}
      <NotifyView {client} canWriteTemplate={has('notify:template:write')} />
    {:else if route === 'rbac'}
      <RbacView {client} canWrite={has('rbac:role:write')} />
    {:else if route === 'org'}
      <OrgView
        {client}
        canSync={has('org:scim-sync:run')}
        canWrite={has('org:org-node:write')}
      />
    {:else if route === 'leave'}
      <LeaveView {client} userId={session.userId} permissions={session.permissions} />
    {:else if route === 'sandbox'}
      <SandboxView {client} permissions={session.permissions} />
    {:else if route === 'files'}
      <FilesView {client} canWrite={has('storage:file:write')} />
    {:else if route === 'tenants'}
      <TenantsView {client} canWrite={has('platform:tenant:write')} />
    {:else if route === 'oauth'}
      <OAuthView {client} canWrite={has('oauth:client:write')} />
    {:else if route === 'config'}
      <ConfigView
        {client}
        canWriteTenant={has('config:entry:write')}
        canReadPlatform={has('config:platform:read')}
      />
    {:else if route === 'account'}
      <AccountView
        {client}
        userId={session.userId}
        tenantId={session.tenantId}
        permissions={session.permissions}
        onOpenProfileApps={() => {
          profileAppId = '';
          globalThis.sessionStorage?.removeItem('base.profileAppId');
          navigate('profile-apps');
        }}
        onLogoutAll={() => {
          void props.app.auth.logout().then(() => {
            session = null;
            route = 'login';
          });
        }}
      />
    {:else}
      <PlaceholderView route={route} onback={() => navigate('workbench')} />
    {/if}
  {/snippet}

{#if booting}
  <div class="auth-shell">
    <div class="auth-shell-brand">
      <span>{$i18n.t('common.booting')}</span>
    </div>
  </div>
{:else if session === null || route === 'login'}
  <!--
    ⚠️ 这里**不套 `.auth-shell`**：登录页是独立整页（自带品牌区与居中容器）。
    套一层会让品牌名出现两次、并多出一圈多余的居中留白。
    主题切换器放在页面右上角浮层，保证登录前也能切亮/暗。
  -->
  <LoginPage
    app={props.app}
    onlogin={onLogin}
    brand={brandTitle === '' ? $i18n.t('common.platformTitle') : brandTitle}
  />
  <div class="auth-theme-fab">
    <ThemeSwitcher current={themeName} onchange={switchTheme} />
  </div>
{:else if props.layout === 'ball'}
  <FloatingLayout
    brand={brandTitle === '' ? $i18n.t('common.platformTitle') : brandTitle}
    env="staging"
    tenant={session.tenantId}
    route={route}
    nav={navGroups}
    userName={session.displayName}
    unread={0}
    themeIcon={themeName === 'dark' || mode === 'dark' ? 'moon' : 'sun'}
    onNavigate={(id) => navigate(asRouteId(id))}
    onOpenSearch={() => (cmdkOpen = true)}
    onCycleTheme={cycleTheme}
    onLogout={() => {
      void props.app.auth.logout().then(() => {
        session = null;
        route = 'login';
      });
    }}
    onSwitchLayout={() => {
      const url = new URL(globalThis.location.href);
      url.searchParams.set('shell', 'sidebar');
      globalThis.location.assign(url.toString());
    }}
  >
    {@render viewContent()}
  </FloatingLayout>
{:else}
  <SidebarLayout
    brand={brandTitle === '' ? $i18n.t('common.platformTitle') : brandTitle}
    env="staging"
    tenant={session.tenantId}
    route={route}
    nav={navGroups}
    userName={session.displayName}
    unread={0}
    themeIcon={themeName === 'dark' || mode === 'dark' ? 'moon' : 'sun'}
    collapsed={sidebarCollapsed}
    onNavigate={(id) => navigate(asRouteId(id))}
    onOpenSearch={() => (cmdkOpen = true)}
    onCycleTheme={cycleTheme}
    onToggleSidebar={() => (sidebarCollapsed = !sidebarCollapsed)}
    onLogout={() => {
      void props.app.auth.logout().then(() => {
        session = null;
        route = 'login';
      });
    }}
    onSwitchLayout={() => {
      const url = new URL(globalThis.location.href);
      url.searchParams.set('shell', props.layout === 'ball' ? 'sidebar' : 'ball');
      globalThis.location.assign(url.toString());
    }}
  >
    {@render viewContent()}
  </SidebarLayout>
{/if}

<!--
  ⌘K 命令面板：挂在布局**之外**，两个外壳共用。
  放布局里面会让「换布局」顺带换掉面板，而它与导航方式无关。
-->
{#if session !== null && route !== 'login'}
  <CommandPalette
    open={cmdkOpen}
    items={cmdkItems}
    onClose={() => (cmdkOpen = false)}
    onPick={(id) => {
      navigate(asRouteId(id));
      cmdkOpen = false;
    }}
  />
{/if}
<style>
  /* 登录页右上角的主题切换浮层（登录前也要能切亮/暗） */
  .auth-theme-fab {
    position: fixed;
    top: 16px;
    right: 18px;
    z-index: 10;
  }

  .auth-shell {
    min-height: 100vh;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 18px;
    background: var(--ui-bg);
    color: var(--ui-ink);
    font-family: var(--ui-font);
  }

  .auth-shell-brand {
    display: flex;
    align-items: center;
    gap: 12px;
    font-weight: 600;
    font-size: 15px;
  }
</style>
