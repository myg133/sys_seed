<!--
  应用外壳：顶栏 + 侧栏 + 主区。

  ⚠️ **外壳不管权限**：菜单项由调用方按权限过滤后传入，
  这里只负责「长什么样 + 点哪个」。权限判定在 `App.svelte`（单点，便于测试）。
-->
<script lang="ts">
  import { Icon } from '@base/ui';
  import type { IconName } from '@base/ui';
  import type { Snippet } from 'svelte';
  import { i18nRuntime } from '../lib/i18n';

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

  interface ShellProps {
    /** 品牌标题。 */
    readonly brand: string;
    /** 当前租户（显示用）。 */
    readonly tenant: string;
    /** 当前路由 id。 */
    readonly route: string;
    /** 菜单分组（**已按权限过滤**）。 */
    readonly nav: readonly NavGroup[];
    /** 菜单过滤关键词。 */
    readonly navFilter: string;
    /** 当前身份显示名。 */
    readonly userName: string;
    /** 当前身份角色显示名。 */
    readonly userRole: string;
    /** 顶部通知是否有未读数。 */
    readonly hasAlerts: boolean;
    /** 「可访问 N / M 个模块」里的 M（总模块数）。 */
    readonly totalModules: number;
    readonly onNavigate: (id: string) => void;
    readonly onNavFilter: (value: string) => void;
    readonly onSwitchUser: () => void;
    readonly children: Snippet;
  }

  const props: ShellProps = $props();
  const i18n = i18nRuntime();

  const accessibleCount = $derived(
    props.nav.reduce((sum, group) => sum + group.items.length, 0),
  );

  /** 过滤后的分组（空组不渲染）。 */
  const visibleGroups = $derived.by(() => {
    const kw = props.navFilter.trim().toLowerCase();
    if (kw === '') {
      return props.nav;
    }
    return props.nav
      .map((group) => ({
        title: group.title,
        items: group.items.filter((item) => item.label.toLowerCase().includes(kw)),
      }))
      .filter((group) => group.items.length > 0);
  });
</script>

<div class="base-ui-shell">
  <header class="base-ui-topbar">
    <div class="base-ui-logo" aria-hidden="true">{props.brand.slice(0, 1)}</div>
    <span class="base-ui-brand">{props.brand}</span>
    <span class="base-ui-tenant">
      <span class="base-ui-tenant-dot"></span>
      {props.tenant}
    </span>
    <div class="base-ui-topbar-right">
      {#if props.hasAlerts}
        <span class="base-ui-iconbtn" aria-hidden="true">
          <Icon name="bell" size={15} />
          <span class="base-ui-iconbtn-dot"></span>
        </span>
      {/if}
      <button class="base-ui-userbtn" type="button" onclick={props.onSwitchUser} title={$i18n.t('common.switchIdentity')}>
        <span class="base-ui-avatar">{props.userName.slice(0, 1)}</span>
        <span class="base-ui-user-meta">
          <span class="base-ui-user-name">{props.userName}</span>
          <span class="base-ui-user-role">{props.userRole}</span>
        </span>
        <Icon name="chevron-down" size={11} />
      </button>
    </div>
  </header>

  <div class="base-ui-body">
    <nav class="base-ui-side">
      <div class="base-ui-navsearch">
        <span class="base-ui-navsearch-icon"><Icon name="search" size={12} /></span>
        <input
          type="search"
          placeholder={$i18n.t('common.filterNav')}
          value={props.navFilter}
          oninput={(event) => props.onNavFilter(event.currentTarget.value)}
          data-testid="nav-filter"
        />
      </div>

      {#each visibleGroups as group (group.title)}
        <div class="base-ui-navgroup">{group.title}</div>
        {#each group.items as item (item.id)}
          <button
            class="base-ui-navitem"
            type="button"
            data-route={item.id}
            aria-current={props.route === item.id ? 'page' : undefined}
            onclick={() => props.onNavigate(item.id)}
          >
            <span class="base-ui-navitem-icon"><Icon name={item.icon} /></span>
            <span class="base-ui-navitem-label">{item.label}</span>
            {#if item.count !== undefined && item.count > 0}
              <span class="base-ui-navitem-count">{item.count}</span>
            {/if}
          </button>
        {/each}
      {/each}

      <div class="base-ui-sidefoot">
        {$i18n.t('common.navFooter')} <strong>{accessibleCount}</strong> /
        {props.totalModules} {$i18n.t('common.navFooterSuffix')}
      </div>
    </nav>

    <main class="base-ui-main">
      <div class="base-ui-page">
        {@render props.children()}
      </div>
    </main>
  </div>
</div>
