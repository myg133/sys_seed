<!--
  通知页（REQ-015 / 新壳版）。

  数据来自 `GET /api/notify/deliveries`。
  「重发」只在**失败**的投递上出现 —— 后端对非死信返回 409
  `NOTIFY_NOT_DEAD_LETTER`，所以前端先按状态收敛按钮，减少无效请求。
-->
<script lang="ts">
  import { Button, Badge, Table, Notice, Empty } from '@base/ui';
  import type { BadgeTone } from '@base/ui';
  import type { ApiClient } from '@base/sdk';
  import { i18nRuntime } from '../lib/i18n';
  import { NotifyApi, type DeliveryView } from '../lib/notify-api';

  interface Props {
    readonly client: ApiClient;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  // ApiClient 是不可变的（整个生命周期不换实例）→ 只构造一次正合适。
  // svelte-ignore state_referenced_locally
  const api = new NotifyApi(props.client);

  let rows = $state<readonly DeliveryView[]>([]);
  let loading = $state(true);
  let failure = $state('');
  let notice = $state<{ tone: 'info' | 'ok' | 'danger'; text: string } | null>(null);
  let busyId = $state('');

  /** 状态 → 徽章色调（未知状态用中性，不猜）。 */
  function toneOf(status: string): BadgeTone {
    if (status === 'delivered') return 'ok';
    if (status === 'failed') return 'danger';
    if (status === 'pending') return 'warn';
    return 'neutral';
  }

  async function reload(): Promise<void> {
    loading = true;
    failure = '';
    try {
      rows = await api.listDeliveries();
    } catch (error) {
      failure = error instanceof Error ? error.message : $i18n.t('notify.loadFailed');
      rows = [];
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void reload();
  });

  async function resend(deliveryId: string): Promise<void> {
    busyId = deliveryId;
    notice = null;
    try {
      await api.resendDelivery(deliveryId);
      notice = { tone: 'ok', text: `${deliveryId} ${$i18n.t('notify.resent')}` };
      await reload();
    } catch (error) {
      notice = { tone: 'danger', text: error instanceof Error ? error.message : $i18n.t('common.unexpectedError') };
    } finally {
      busyId = '';
    }
  }
</script>

<div class="base-ui-pagehead">
  <div>
    <h1>{$i18n.t('notify.pageTitle')}</h1>
    <p>{$i18n.t('notify.pageDesc')}</p>
  </div>
  <div class="base-ui-pagehead-actions">
    <Button onclick={() => void reload()}>{$i18n.t('common.refresh')}</Button>
  </div>
</div>

{#if notice}
  <Notice tone={notice.tone} ondismiss={() => (notice = null)}>{notice.text}</Notice>
{/if}
{#if failure !== ''}
  <Notice tone="danger">{failure}</Notice>
{/if}

{#if loading}
  <div class="base-ui-table-wrap"><div class="base-ui-empty">{$i18n.t('common.loading')}</div></div>
{:else if rows.length === 0}
  <div class="base-ui-table-wrap"><Empty title={$i18n.t('notify.empty')} /></div>
{:else}
  <Table testid="notify-table">
    {#snippet head()}
      <tr>
        <th>{$i18n.t('notify.colTemplate')}</th>
        <th>{$i18n.t('notify.colChannel')}</th>
        <th>{$i18n.t('notify.colRecipient')}</th>
        <th>{$i18n.t('notify.colStatus')}</th>
        <th>{$i18n.t('notify.colAttempts')}</th>
        <th>{$i18n.t('common.auditTime')}</th>
        <th class="base-ui-col-actions">{$i18n.t('leave.colActions')}</th>
      </tr>
    {/snippet}
    {#each rows as row (row.deliveryId)}
      <tr>
        <td>
          <span class="base-ui-tag">{row.templateCode}</span>
          <div class="base-ui-hint">{row.category} · {row.locale}</div>
        </td>
        <td><span class="base-ui-badge base-ui-badge--neutral">{row.channel}</span></td>
        <td class="base-ui-mono">{row.recipient === '' ? '—' : row.recipient}</td>
        <td>
          <Badge tone={toneOf(row.status)}>{row.status}</Badge>
          {#if row.lastError !== null && row.lastError !== ''}
            <div class="base-ui-hint" title={row.lastError}>{row.lastError.slice(0, 40)}</div>
          {/if}
        </td>
        <td class="base-ui-num">{row.attemptCount}</td>
        <td class="base-ui-mono base-ui-nowrap" style="color:var(--ui-fg-3);font-size:11px">
          {row.createdAt.slice(0, 19).replace('T', ' ')}
        </td>
        <td class="base-ui-col-actions">
          <span class="base-ui-row-actions">
            {#if row.status === 'failed'}
              <Button
                size="sm"
                disabled={busyId === row.deliveryId}
                onclick={() => void resend(row.deliveryId)}
              >
                {$i18n.t('notify.resend')}
              </Button>
            {:else}
              <span class="base-ui-muted">—</span>
            {/if}
          </span>
        </td>
      </tr>
    {/each}
  </Table>
{/if}
