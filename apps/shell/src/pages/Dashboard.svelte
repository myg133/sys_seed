<!--
  工作台（首页）。

  数据来自**三个**真实接口（不是一个）：
  - `GET /api/apps/workspace`  → 按分类分组的应用
  - `GET /api/apps/recent`     → 最近访问
  - `GET /api/apps/frequent`   → 常用

  三个请求各自独立：任一失败只影响它自己那一块，**不整页白屏**。
-->
<script lang="ts">
  import { Card } from '@base/ui';
  import { Table } from '@base/ui';
  import { Notice } from '@base/ui';
  import type { ApiClient } from '@base/sdk';
  import { i18nRuntime } from '../lib/i18n';
  import {
    loadFrequentApps,
    loadRecentApps,
    loadWorkspace,
    type AppView,
    type AppWorkspace,
  } from '../lib/app-api';

  interface Props {
    readonly client: ApiClient;
    readonly userName: string;
    readonly canSeeApps: boolean;
    readonly onOpenApps: () => void;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  let workspace = $state<AppWorkspace | null>(null);
  let recent = $state<readonly AppView[]>([]);
  let frequent = $state<readonly AppView[]>([]);
  let failed = $state('');

  $effect(() => {
    void (async () => {
      try {
        workspace = await loadWorkspace(props.client);
      } catch (error) {
        failed = error instanceof Error ? error.message : $i18n.t('common.dashboardLoadFailed');
      }
    })();
    void (async () => {
      try {
        recent = await loadRecentApps(props.client);
      } catch {
        // 最近访问失败不该挡住整个工作台。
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

  const groupCount = $derived(workspace?.groups.length ?? 0);
  const appCount = $derived(
    (workspace?.groups ?? []).reduce((sum, group) => sum + group.apps.length, 0),
  );
</script>

<div class="base-ui-pagehead">
  <div>
    <h1>{$i18n.t('nav.workbench')}</h1>
    <p>{$i18n.t('dashboard.greeting')}，{props.userName}。{$i18n.t('dashboard.greetingTail')}</p>
  </div>
</div>

{#if failed !== ''}
  <Notice tone="danger">{failed}</Notice>
{/if}

<div class="base-ui-cards">
  <Card label={$i18n.t('dashboard.availableApps')} value={workspace === null ? '—' : String(appCount)}>
    {#snippet sub()}{groupCount} {$i18n.t('dashboard.categories')}{/snippet}
  </Card>
  <Card label={$i18n.t('dashboard.recent')} value={String(recent.length)}>
    {#snippet sub()}{$i18n.t('dashboard.byRecent')}{/snippet}
  </Card>
  <Card label={$i18n.t('dashboard.colApp')} value={String(frequent.length)}>
    {#snippet sub()}{$i18n.t('dashboard.byRecent')}{/snippet}
  </Card>
  <Card label={$i18n.t('common.username')} value={props.userName}>
    {#snippet sub()}{$i18n.t('nav.workbench')}{/snippet}
  </Card>
</div>

{#if props.canSeeApps}
  <div class="base-ui-toolbar" style="margin-top:22px;padding-bottom:8px">
    <span class="base-ui-section-title">{$i18n.t('dashboard.recent')}</span>
  </div>

  {#if recent.length === 0}
    <div class="base-ui-table-wrap">
      <div class="base-ui-empty">
        <div class="base-ui-empty-title">{$i18n.t('dashboard.emptyRecent')}</div>
        <div>{$i18n.t('dashboard.emptyRecentHint')}</div>
      </div>
    </div>
  {:else}
    <Table testid="recent-apps">
      {#snippet head()}
        <tr>
          <th></th>
          <th>{$i18n.t('dashboard.colApp')}</th>
          <th>{$i18n.t('dashboard.colCategory')}</th>
          <th class="base-ui-col-actions">{$i18n.t('leave.colActions')}</th>
        </tr>
      {/snippet}
      {#each recent as app (app.appId)}
        <tr>
          <td style="width:1%">
            <span class="base-ui-avatar" style="border-radius:4px">{app.displayName.slice(0, 1)}</span>
          </td>
          <td>
            <strong style="font-weight:500">{app.displayName}</strong>
            <div class="base-ui-hint base-ui-mono">{app.launchUrl ?? '—'}</div>
          </td>
          <td><span class="base-ui-badge base-ui-badge--neutral">{app.category}</span></td>
          <td class="base-ui-col-actions">
            <button class="base-ui-btn base-ui-btn--secondary base-ui-btn--sm" type="button"
                    onclick={props.onOpenApps}>{$i18n.t('app.open')}</button>
          </td>
        </tr>
      {/each}
    </Table>
  {/if}
{/if}
