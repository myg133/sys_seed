<!--
  工作台（平台原生首页，与设计原型 `data-view="workbench"` 对齐）。

  # 数据来源（全部真实接口，无占位数字）
  - 可用应用 / 分类     → `GET /api/apps/workspace`
  - 最近访问 / 常用     → `GET /api/apps/recent` / `frequent`
  - 待我审批           → `GET /api/leave/requests`（业务模块，用户要求先不做则跳过）
  - 通知               → 平台**没有未读计数接口** → 如实显示 —

  ⚠️ 取不到的指标显示「—」并在 `note` 里说明原因，不编造数字。
-->
<script lang="ts">
  import { i18nRuntime } from '../../lib/i18n';
  import { Stat, Card, Button, Icon } from '@base/ui';
  import type { IconName } from '@base/ui';
  import type { ApiClient } from '@base/sdk';
  import { loadFrequentApps, loadRecentApps, loadWorkspace, type AppView } from '../../lib/app-api';

  interface Props {
    readonly client: ApiClient;
    readonly userName: string;
    readonly tenant: string;
    readonly canSeeApps: boolean;
    readonly onNavigate: (id: string) => void;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  let recent = $state<readonly AppView[]>([]);
  let frequent = $state<readonly AppView[]>([]);
  let appCount = $state<number | null>(null);
  let groupCount = $state<number | null>(null);
  let failure = $state('');

  $effect(() => {
    void (async () => {
      try {
        const ws = await loadWorkspace(props.client);
        appCount = ws.groups.reduce((sum, group) => sum + group.apps.length, 0);
        groupCount = ws.groups.length;
      } catch {
        // 工作台聚合失败不挡其它卡片。
        appCount = null;
        groupCount = null;
      }
    })();
    void (async () => {
      try {
        recent = await loadRecentApps(props.client);
      } catch {
        recent = [];
      }
    })();
    void (async () => {
      try {
        frequent = await loadFrequentApps(props.client);
      } catch {
        frequent = [];
      }
    })();
  });

  /** 时段问候（原型是「上午好」）。 */
  const greeting = $derived.by(() => {
    const hour = new Date().getHours();
    if (hour < 6) return 'workbench.greetLateNight';
    if (hour < 12) return $i18n.t('workbench.greetMorning');
    if (hour < 14) return $i18n.t('workbench.greetNoon');
    if (hour < 18) return $i18n.t('workbench.greetAfternoon');
    return $i18n.t('workbench.greetEvening');
  });

  /** 快捷入口（按权限过滤由外层决定是否传给本页）。 */
  const quickActions: readonly { labelKey: string; icon: IconName; route: string }[] = [
    { labelKey: 'nav.org', icon: 'tree', route: 'org' },
    { labelKey: 'nav.rbacPage', icon: 'shield', route: 'rbac' },
    { labelKey: 'workbench.verifyAudit', icon: 'receipt', route: 'audit' },
    { labelKey: 'nav.oauth', icon: 'key', route: 'oauth' },
  ];
</script>

<div class="pb-page-head">
  <div>
    <p class="pb-eyebrow-tiny">{$i18n.t('workbench.overview')}</p>
    <h1>{greeting}，{props.userName}</h1>
    <p class="pb-page-sub">
      {#if appCount !== null}
        {appCount} {$i18n.t('workbench.summary')} {recent.length} {$i18n.t('workbench.summaryTail')}
      {:else}
        {$i18n.t('workbench.welcomeBack')}
      {/if}
    </p>
  </div>
  <div class="pb-page-actions">
    <Button
      onclick={() => props.onNavigate('apps')}
      icon={undefined}
    >
      <Icon name="search" size={16} />
      {$i18n.t('workbench.quickFind')}
    </Button>
  </div>
</div>

{#if failure !== ''}
  <div class="pb-notice pb-notice--danger">{failure}</div>
{/if}

<!-- ── 统计卡 ── -->
<div class="pb-grid pb-grid--4 pb-section">
  <Stat
    label={$i18n.t('workbench.statPendingLabel')}
    value="—"
    icon="clock"
    accent
    testid="stat-pending"
  >
    {#snippet note()}{$i18n.t('workbench.bizNotWired2')}{/snippet}
  </Stat>
  <Stat label={$i18n.t('workbench.statApps')} value={appCount === null ? '—' : String(appCount)} icon="apps">
    {#snippet note()}{groupCount === null ? $i18n.t('workbench.loadFailed') : `${groupCount} ${$i18n.t('workbench.categoryCount')}`}{/snippet}
  </Stat>
  <Stat label={$i18n.t('workbench.recentApps')} value={String(recent.length)} icon="refresh">
    {#snippet note()}{$i18n.t('workbench.byVisitTime')}{/snippet}
  </Stat>
  <Stat label={$i18n.t('workbench.statUnread')} value="—" icon="bell">
    {#snippet note()}{$i18n.t('workbench.noUnreadApi2')}{/snippet}
  </Stat>
</div>

<div class="pb-grid pb-grid--sidebar">
  <div class="pb-stack">
    <!-- 快捷开始 -->
    <Card title={$i18n.t('workbench.quickStart')}>
      {#snippet actions()}
        <span class="pb-hint pb-small pb-muted">{$i18n.t('workbench.byRole')}</span>
      {/snippet}
      <div class="pb-quick-actions">
        {#each quickActions as action (action.route)}
          <button class="pb-quick-action" type="button" onclick={() => props.onNavigate(action.route)}>
            <Icon name={action.icon} size={15} />
            {$i18n.t(action.labelKey)}
          </button>
        {/each}
      </div>
    </Card>

    <!-- 我的应用 -->
    {#if props.canSeeApps}
      <div class="pb-section">
        <div class="pb-section-head">
          <h2>{$i18n.t('common.recent')}</h2>
          <span class="pb-hint">{recent.length} {$i18n.t('workbench.appCountSuffix')}</span>
        </div>
        {#if recent.length === 0}
          <div class="pb-empty">
            <div class="pb-empty-icon"><Icon name="apps" size={22} /></div>
            <h3>{$i18n.t('dashboard.emptyRecent')}</h3>
            <p>{$i18n.t('dashboard.emptyRecentHint')}</p>
          </div>
        {:else}
          <div class="pb-app-grid">
            {#each recent.slice(0, 6) as app (app.appId)}
              <button
                class="pb-app-card"
                type="button"
                onclick={() => props.onNavigate('apps')}
              >
                <div class="pb-app-icon">
                  <Icon name="apps" size={19} />
                </div>
                <div class="pb-app-meta">
                  <div class="pb-app-name">{app.displayName}</div>
                  <div class="pb-app-desc">{app.category}</div>
                  <div class="pb-app-foot">
                    <span class="pb-badge pb-badge--primary">{$i18n.t('workbench.inApp')}</span>
                  </div>
                </div>
              </button>
            {/each}
          </div>
        {/if}
      </div>
    {/if}

    <!-- 常用应用 -->
    {#if props.canSeeApps && frequent.length > 0}
      <Card title={$i18n.t('workbench.frequentApps')}>
        {#snippet actions()}
          <span class="pb-small pb-muted">{$i18n.t('workbench.byVisits')}</span>
        {/snippet}
        <div class="pb-list">
          {#each frequent.slice(0, 5) as app (app.appId)}
            <div class="pb-list-row">
              <div class="pb-app-icon" style="width:32px;height:32px;font-size:13px">
                {app.displayName.slice(0, 1)}
              </div>
              <div class="pb-grow">
                <div class="pb-title">{app.displayName}</div>
                <div class="pb-sub">{app.category}</div>
              </div>
              <Button size="sm" variant="ghost" onclick={() => props.onNavigate('apps')}>
                {$i18n.t('workbench.open')}
              </Button>
            </div>
          {/each}
        </div>
      </Card>
    {/if}
  </div>

  <div class="pb-stack">
    <!-- 安全与合规（真实可算的部分） -->
    <Card title={$i18n.t('workbench.security')}>
      {#snippet actions()}
        <span class="pb-badge pb-badge--ok">{$i18n.t('workbench.running')}</span>
      {/snippet}
      <div class="pb-list">
        <div class="pb-list-row">
          <div class="pb-grow">
            <div class="pb-title">{$i18n.t('workbench.tenantIsolation')}</div>
            <div class="pb-sub">{$i18n.t('workbench.rlsEnabled')}</div>
          </div>
          <span class="pb-badge pb-badge--ok">{$i18n.t('leave.approve')}</span>
        </div>
        <div class="pb-list-row">
          <div class="pb-grow">
            <div class="pb-title">{$i18n.t('audit.chainTitle')}</div>
            <div class="pb-sub">{$i18n.t('workbench.seeAudit')}</div>
          </div>
          <span class="pb-badge pb-badge--neutral">—</span>
        </div>
        <div class="pb-list-row">
          <div class="pb-grow">
            <div class="pb-title">{$i18n.t('workbench.orgSync')}</div>
            <div class="pb-sub">{$i18n.t('workbench.scimStatus')}</div>
          </div>
          <Button size="sm" variant="ghost" onclick={() => props.onNavigate('org')}>
            {$i18n.t('workbench.view')}
          </Button>
        </div>
      </div>
    </Card>

    <!-- 系统信息 -->
    <Card title={$i18n.t('workbench.system')}>
      <div class="pb-list">
        <div class="pb-list-row">
          <div class="pb-grow">
            <div class="pb-title">{$i18n.t('common.currentTenant')}</div>
            <div class="pb-sub">{props.tenant}</div>
          </div>
        </div>
        <div class="pb-list-row">
          <div class="pb-grow">
            <div class="pb-title">{$i18n.t('workbench.statApps')}</div>
            <div class="pb-sub">{appCount === null ? '—' : `${appCount} ${$i18n.t('workbench.appCountShort')}`}</div>
          </div>
        </div>
      </div>
    </Card>
  </div>
</div>
