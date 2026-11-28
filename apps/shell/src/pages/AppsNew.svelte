<!--
  应用注册表页（REQ-016 / 新壳版）。

  数据来自 `GET /api/apps`（列表，需要 `app:registry:read`）。
  外部应用**整页跳转**（`launchUrl`），不做 SPA 内嵌 —— 本仓没有跨源方案。
-->
<script lang="ts">
  import { Button, Table, Notice, Empty } from '@base/ui';
  import type { ApiClient } from '@base/sdk';
  import { i18nRuntime } from '../lib/i18n';
  import { listApps, type AppView } from '../lib/app-api';

  interface Props {
    readonly client: ApiClient;
    /** 能否管理（写权限）。 */
    readonly canWrite: boolean;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  let apps = $state<readonly AppView[]>([]);
  let loading = $state(true);
  let failure = $state('');

  async function reload(): Promise<void> {
    loading = true;
    failure = '';
    try {
      apps = await listApps(props.client);
    } catch (error) {
      failure = error instanceof Error ? error.message : $i18n.t('app.loadFailed');
      apps = [];
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void reload();
  });
</script>

<div class="base-ui-pagehead">
  <div>
    <h1>{$i18n.t('app.pageTitle')}</h1>
    <p>{$i18n.t('app.pageDesc')}</p>
  </div>
  <div class="base-ui-pagehead-actions">
    <Button onclick={() => void reload()}>{$i18n.t('common.refresh')}</Button>
  </div>
</div>

{#if failure !== ''}
  <Notice tone="danger">{failure}</Notice>
{/if}

{#if loading}
  <div class="base-ui-table-wrap"><div class="base-ui-empty">{$i18n.t('common.loading')}</div></div>
{:else if apps.length === 0}
  <div class="base-ui-table-wrap"><Empty title={$i18n.t('app.registryEmpty')} /></div>
{:else}
  <Table testid="apps-table">
    {#snippet head()}
      <tr>
        <th></th>
        <th>{$i18n.t('app.colName')}</th>
        <th>{$i18n.t('app.colCategory')}</th>
        <th>{$i18n.t('app.registryColStatus')}</th>
        <th class="base-ui-col-actions">{$i18n.t('leave.colActions')}</th>
      </tr>
    {/snippet}
    {#each apps as app (app.appId)}
      <tr>
        <td style="width:1%">
          <span class="base-ui-avatar" style="border-radius:4px">{app.displayName.slice(0, 1)}</span>
        </td>
        <td>
          <strong style="font-weight:500">{app.displayName}</strong>
          <div class="base-ui-hint base-ui-mono">
            {app.launchUrl ?? $i18n.t('app.noLaunchUrl')}
          </div>
        </td>
        <td><span class="base-ui-badge base-ui-badge--neutral">{app.category}</span></td>
        <td>
          <span class="base-ui-badge base-ui-badge--success">
            {$i18n.t('app.registryStatusActive')}
          </span>
        </td>
        <td class="base-ui-col-actions">
          <span class="base-ui-row-actions">
            {#if app.launchUrl !== null}
              <a class="base-ui-btn base-ui-btn--secondary base-ui-btn--sm" href={app.launchUrl}>
                {$i18n.t('app.open')}
              </a>
            {:else}
              <span class="base-ui-muted">—</span>
            {/if}
          </span>
        </td>
      </tr>
    {/each}
  </Table>
{/if}
