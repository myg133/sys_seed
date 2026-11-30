<!--
  外壳 A：顶栏 + 左侧固定侧栏（与设计原型 `variant A` 一致）。

  结构逐段对齐 `docs/ui-prototype/index.html`：
  - `.app`（grid：sidebar-w + 1fr，topbar-h + 1fr）
  - `.topbar`（品牌 / 租户 chip / 搜索 / 主题 / 通知 / 头像）
  - `.sidebar`（分组 → 菜单项，可折叠）
  - `.main`（`.view` 内容区）

  ⚠️ 本组件只负责**布局与导航**：菜单项由调用方按权限过滤后传入。
-->
<script lang="ts">
  import { Icon } from '@base/ui';
  import type { IconName } from '@base/ui';
  import type { Snippet } from 'svelte';

  /** 一个菜单项。 */
  export interface NavItem {
    readonly id: string;
    readonly label: string;
    readonly icon: IconName;
    /** 右侧计数（0 / undefined 不显示）。 */
    readonly count?: number;
  }

  /** 一个菜单分组。 */
  export interface NavGroup {
    readonly title: string;
    readonly items: readonly NavItem[];
  }

  interface Props {
    /** 品牌名。 */
    readonly brand: string;
    /** 环境标识（staging / prod…）。 */
    readonly env?: string;
    /** 当前租户显示名。 */
    readonly tenant: string;
    /** 当前路由 id。 */
    readonly route: string;
    /** 菜单分组（**已按权限过滤**）。 */
    readonly nav: readonly NavGroup[];
    /** 当前用户显示名（头像首字）。 */
    readonly userName: string;
    /** 顶部未读数（0 = 不显示徽标）。 */
    readonly unread?: number;
    /** 当前主题图标（sun / moon / monitor）。 */
    readonly themeIcon?: IconName;
    /** 侧栏是否折叠。 */
    readonly collapsed?: boolean;
    readonly onNavigate: (id: string) => void;
    readonly onOpenSearch: () => void;
    readonly onCycleTheme: () => void;
    readonly onToggleSidebar: () => void;
    /** 退出登录（顶栏头像之外的第二条快捷路径）。 */
    readonly onLogout: () => void;
    /** 切换到悬浮球导航。 */
    readonly onSwitchLayout: () => void;
    readonly children: Snippet;
  }

  import { i18nRuntime } from '../../lib/i18n';

  const props: Props = $props();
  const i18n = i18nRuntime();

  /** 顶栏日期（原型显示「2026 年 11 月 28 日 星期五」）。 */
  const today = $derived(
    new Intl.DateTimeFormat('zh-CN', {
      year: 'numeric',
      month: 'long',
      day: 'numeric',
      weekday: 'long',
    }).format(new Date()),
  );
</script>

<div class="pb-app" class:pb-is-collapsed={props.collapsed ?? false}>
  <header class="pb-topbar">
    <button
      class="pb-icon-btn"
      type="button"
      onclick={props.onToggleSidebar}
      title={$i18n.t('common.toggleNav')}
      aria-label={$i18n.t('common.toggleNav')}
      data-testid="sidebar-toggle"
    >
      <Icon name="menu" size={20} />
    </button>

    <a
      class="pb-brand"
      href="#workbench"
      aria-label={props.brand}
      onclick={(event) => {
        event.preventDefault();
        props.onNavigate('workbench');
      }}
    >
      <span class="pb-brand-mark">{props.brand.slice(0, 1)}</span>
      <span class="pb-brand-text" style="display:flex;gap:7px;align-items:center">
        <span class="pb-brand-name">{props.brand}</span>
        {#if props.env}
          <span class="pb-brand-env">{props.env}</span>
        {/if}
      </span>
    </a>

    <span class="pb-tenant-chip" title={$i18n.t('common.currentTenant')}>
      <Icon name="layers" size={14} />
      <span>{$i18n.t('common.tenant')}</span>
      <strong>{props.tenant}</strong>
      <span class="pb-dot"></span>
    </span>

    <div class="pb-topbar-spacer"></div>

    <button class="pb-search-trigger" type="button" onclick={props.onOpenSearch} aria-label={$i18n.t('common.openCmdk')}>
      <Icon name="search" size={16} />
      <span class="pb-label">{$i18n.t('common.searchPlaceholder')}</span>
      <span class="pb-kbd">⌘K</span>
    </button>

    <button class="pb-icon-btn" type="button" onclick={props.onCycleTheme} title={$i18n.t('common.switchThemeHint')}>
      <Icon name={props.themeIcon ?? 'sun'} size={19} />
    </button>

    <button
      class="pb-icon-btn"
      type="button"
      onclick={() => props.onNavigate('notify')}
      title={$i18n.t('nav.notify')}
    >
      <Icon name="bell" size={19} />
      {#if (props.unread ?? 0) > 0}
        <span class="pb-badge-dot">{props.unread}</span>
      {/if}
    </button>

    <button
      class="pb-avatar"
      type="button"
      onclick={() => props.onNavigate('account')}
      title={props.userName}
    >
      {props.userName.slice(0, 1)}
    </button>
  </header>

  <aside class="pb-sidebar" aria-label={$i18n.t('common.mainNav')}>
    <nav>
      {#each props.nav as group (group.title)}
        <div class="pb-nav-group">
          <div class="pb-nav-group-title">{group.title}</div>
          {#each group.items as item (item.id)}
            <a
              class="pb-nav-item"
              class:pb-is-active={props.route === item.id}
              href={`#${item.id}`}
              data-view={item.id}
              onclick={(event) => {
                event.preventDefault();
                props.onNavigate(item.id);
              }}
            >
              <Icon name={item.icon} size={18} />
              <span class="pb-nav-label">{item.label}</span>
              {#if item.count !== undefined && item.count > 0}
                <span class="pb-nav-count">{item.count}</span>
              {/if}
            </a>
          {/each}
        </div>
      {/each}
    </nav>

    <div class="pb-sidebar-foot">
      <button
        class="pb-btn pb-btn--ghost pb-btn--sm"
        type="button"
        onclick={props.onSwitchLayout}
        aria-label={$i18n.t('common.switchLayout')}
        title={$i18n.t('common.switchLayout')}
      >
        <Icon name="layers" size={15} />
        {#if !props.collapsed}
          {$i18n.t('common.switchLayout')}
        {/if}
      </button>
      <button
        class="pb-btn pb-btn--ghost pb-btn--sm"
        type="button"
        onclick={props.onLogout}
        aria-label={$i18n.t('common.logout')}
        title={$i18n.t('common.logout')}
      >
        <Icon name="logout" size={15} />
        {#if !props.collapsed}
          {$i18n.t('common.logout')}
        {/if}
      </button>
      <button
        class="pb-btn pb-btn--ghost pb-btn--sm"
        type="button"
        onclick={props.onToggleSidebar}
        aria-label={$i18n.t(props.collapsed ? 'common.expandSidebar' : 'common.collapseSidebar')}
      >
        <Icon name={props.collapsed ? 'chevron' : 'arrow-left'} size={15} />
        <!--
          ⚠️ 折叠后**不显示文字**（侧栏只剩 76px，文字会挤成竖条），
          但 `aria-label` 仍然给出「展开 / 收起」—— 无障碍不能跟着视觉一起消失。
        -->
        {#if !props.collapsed}
          {$i18n.t('common.collapseSidebar')}
        {/if}
      </button>
    </div>
  </aside>

  <main class="pb-main" id="main">
    <section class="pb-view pb-is-active">
      <p class="pb-eyebrow">{today}</p>
      {@render props.children()}
    </section>
  </main>
</div>
