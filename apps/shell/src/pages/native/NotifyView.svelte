<!--
  通知中心（平台原生，与原型 `data-view="notify"` 对齐）。

  # 三个 Tab（对应三组接口）
  - 模板     `GET /api/notify/templates`
  - 投递记录 `GET /api/notify/deliveries`（失败可重发）
  - 我的偏好 `GET /api/notify/preferences`
-->
<script lang="ts">
  import { i18nRuntime } from '../../lib/i18n';
  import { Button, Card, Table, Notice, Empty, Icon } from '@base/ui';
  import type { ApiClient } from '@base/sdk';
  import Modal from '../../components/Modal.svelte';
  import { NotifyApi, type DeliveryView, type PreferenceView, type TemplateView } from '../../lib/notify-api';

  interface Props {
    readonly client: ApiClient;
    readonly canWriteTemplate: boolean;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();
  // `client` 是不可变装配（整个生命周期不换实例）→ 只构造一次正合适。
  // svelte-ignore state_referenced_locally
  const api = new NotifyApi(props.client);

  type Tab = 'templates' | 'deliveries' | 'prefs';
  let tab = $state<Tab>('templates');

  let templates = $state<readonly TemplateView[]>([]);
  let deliveries = $state<readonly DeliveryView[]>([]);
  let prefs = $state<readonly PreferenceView[]>([]);
  let loading = $state(true);
  let failure = $state('');
  let notice = $state<{ tone: 'ok' | 'danger'; text: string } | null>(null);
  let createOpen = $state(false);
  let submitting = $state(false);
  let newCode = $state('');
  let newChannel = $state('email');
  let newLocale = $state('zh-CN');
  let newCategory = $state('');
  let newTitle = $state('');
  let newBody = $state('');

  /** 建模板：POST /api/notify/templates。 */
  async function submitCreate(): Promise<void> {
    if (submitting) {
      return;
    }
    if (newCode.trim() === '' || newTitle.trim() === '' || newBody.trim() === '') {
      notice = { tone: 'danger', text: $i18n.t('notify.formRequired') };
      return;
    }
    submitting = true;
    try {
      await props.client.request({
        path: '/api/notify/templates',
        method: 'POST',
        body: {
          templateCode: newCode.trim(),
          channel: newChannel,
          locale: newLocale.trim(),
          category: newCategory.trim(),
          titleTemplate: newTitle,
          bodyTemplate: newBody,
        },
      });
      createOpen = false;
      newCode = '';
      newCategory = '';
      newTitle = '';
      newBody = '';
      notice = { tone: 'ok', text: $i18n.t('notify.created') };
      await reload();
    } catch (error) {
      notice = {
        tone: 'danger',
        text: error instanceof Error ? error.message : $i18n.t('notify.loadFailed'),
      };
    } finally {
      submitting = false;
    }
  }
  let channel = $state('all');
  let keyword = $state('');
  let busyId = $state('');

  /** 渠道过滤项（对象数组，避免解构出 undefined）。 */
  const CHANNELS: readonly { key: string; labelKey: string }[] = [
    { key: 'all', labelKey: 'notify.chAll' },
    { key: 'in_app', labelKey: 'notify.chInApp' },
    { key: 'email', labelKey: 'notify.chEmail' },
    { key: 'webhook', labelKey: 'notify.chWebhook' },
  ];

  async function reload(): Promise<void> {
    loading = true;
    failure = '';
    try {
      const [t, d, p] = await Promise.all([
        api.listTemplates().catch(() => [] as TemplateView[]),
        api.listDeliveries().catch(() => [] as DeliveryView[]),
        api.listPreferences().catch(() => [] as PreferenceView[]),
      ]);
      templates = t;
      deliveries = d;
      prefs = p;
      // 三个都空且都失败 → 才算整体失败
      if (t.length === 0 && d.length === 0 && p.length === 0) {
        try {
          await api.listTemplates();
        } catch (error) {
          failure = error instanceof Error ? error.message : $i18n.t('err.notifyLoad');
        }
      }
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void reload();
  });

  const filteredTemplates = $derived.by(() => {
    const kw = keyword.trim().toLowerCase();
    return templates.filter((t) => {
      if (channel !== 'all' && t.channel !== channel) return false;
      if (kw === '') return true;
      return (
        t.templateCode.toLowerCase().includes(kw) || t.titleTemplate.toLowerCase().includes(kw)
      );
    });
  });

  const filteredDeliveries = $derived.by(() => {
    const kw = keyword.trim().toLowerCase();
    return deliveries.filter((d) => {
      if (channel !== 'all' && d.channel !== channel) return false;
      if (kw === '') return true;
      return (
        d.templateCode.toLowerCase().includes(kw) || d.recipient.toLowerCase().includes(kw)
      );
    });
  });

  async function resend(deliveryId: string): Promise<void> {
    busyId = deliveryId;
    notice = null;
    try {
      await api.resendDelivery(deliveryId);
      notice = { tone: 'ok', text: `${deliveryId} ${$i18n.t('notify.requeued')}` };
      await reload();
    } catch (error) {
      notice = {
        tone: 'danger',
        text: error instanceof Error ? error.message : $i18n.t('err.resendFailed'),
      };
    } finally {
      busyId = '';
    }
  }
</script>

<div class="pb-page-head">
  <div>
    <p class="pb-eyebrow">{$i18n.t('nav.groupGovernance')}</p>
    <h1>{$i18n.t('nav.notify')}</h1>
    <p class="pb-page-sub">{$i18n.t('notify.pageDesc')}</p>
  </div>
  <div class="pb-page-actions">
    <Button
      variant="primary"
      disabled={!props.canWriteTemplate}
      title={props.canWriteTemplate ? '' : $i18n.t('notify.needWritePerm')}
      onclick={() => (createOpen = true)}
    >
      <Icon name="plus" size={16} />
      {$i18n.t('notify.newTemplate')}
    </Button>
  </div>
</div>

<Modal
  open={createOpen}
  title={$i18n.t('notify.newTemplate')}
  width="600px"
  onClose={() => (createOpen = false)}
>
  <div class="pb-form-grid">
    <label class="pb-field">
      <span>{$i18n.t('notify.templateCode')}</span>
      <input class="pb-input" type="text" bind:value={newCode} placeholder="user.welcome" />
    </label>
    <label class="pb-field">
      <span>{$i18n.t('notify.colChannel')}</span>
      <select class="pb-select" bind:value={newChannel}>
        <option value="email">email</option>
        <option value="in_app">in_app</option>
        <option value="webhook">webhook</option>
        <option value="sms">sms</option>
      </select>
    </label>
    <label class="pb-field">
      <span>{$i18n.t('notify.colLocale')}</span>
      <input class="pb-input" type="text" bind:value={newLocale} placeholder="zh-CN" />
    </label>
    <label class="pb-field">
      <span>{$i18n.t('notify.colCategory')}</span>
      <input class="pb-input" type="text" bind:value={newCategory} placeholder="system" />
    </label>
  </div>
  <label class="pb-field">
    <span>{$i18n.t('notify.titleTemplate')}</span>
    <input class="pb-input" type="text" bind:value={newTitle} placeholder="Welcome {name}" />
  </label>
  <label class="pb-field">
    <span>{$i18n.t('notify.bodyTemplate')}</span>
    <textarea class="pb-input" rows="4" bind:value={newBody} placeholder="Hello {name}, ..."></textarea>
  </label>
  {#snippet footer()}
    <Button disabled={submitting} onclick={() => (createOpen = false)}>
      {$i18n.t('common.cancel')}
    </Button>
    <Button variant="primary" disabled={submitting} onclick={() => void submitCreate()}>
      {$i18n.t('common.save')}
    </Button>
  {/snippet}
</Modal>

{#if notice}
  <Notice tone={notice.tone} ondismiss={() => (notice = null)}>{notice.text}</Notice>
{/if}
{#if failure !== ''}
  <Notice tone="danger">{failure}</Notice>
{/if}

<Card>
  <!-- Tab 头 -->
  <div class="pb-tabs">
    <button
      class="pb-tab"
      class:pb-is-active={tab === 'templates'}
      type="button"
      onclick={() => {
        tab = 'templates';
        keyword = '';
      }}
    >
      {$i18n.t('notify.tabTemplates')} <span class="pb-count">{templates.length}</span>
    </button>
    <button
      class="pb-tab"
      class:pb-is-active={tab === 'deliveries'}
      type="button"
      onclick={() => {
        tab = 'deliveries';
        keyword = '';
      }}
    >
      {$i18n.t('notify.tabDeliveries')} <span class="pb-count">{deliveries.length}</span>
    </button>
    <button
      class="pb-tab"
      class:pb-is-active={tab === 'prefs'}
      type="button"
      onclick={() => {
        tab = 'prefs';
        keyword = '';
      }}
    >
      {$i18n.t('notify.tabPrefs')} <span class="pb-count">{prefs.length}</span>
    </button>
  </div>

  <!-- 工具条 -->
  <div class="pb-toolbar">
    {#if tab !== 'prefs'}
      <div class="pb-chips">
        {#each CHANNELS as opt (opt.key)}
          <button
            class="pb-chip"
            class:pb-is-active={channel === opt.key}
            type="button"
            onclick={() => (channel = opt.key)}
          >
            {$i18n.t(opt.labelKey)}
          </button>
        {/each}
      </div>
    {/if}
    <div class="pb-grow"></div>
    {#if tab !== 'prefs'}
      <div class="pb-toolbar-search">
        <Icon name="search" size={15} />
        <input type="search" placeholder={$i18n.t('notify.searchHint')} bind:value={keyword} />
      </div>
    {/if}
  </div>

  {#if loading}
    <div class="pb-empty">{$i18n.t('common.loading')}</div>
  {:else if tab === 'templates'}
    {#if filteredTemplates.length === 0}
      <Empty title={$i18n.t('notify.emptyTemplates')} icon="bell">
        {$i18n.t('notify.emptyTemplatesHint')}
      </Empty>
    {:else}
      <Table testid="notify-templates">
        {#snippet head()}
          <tr>
            <th>{$i18n.t('notify.colTitle')}</th>
            <th>{$i18n.t('common.colChannel')}</th>
            <th>{$i18n.t('notify.colLocale')}</th>
            <th>{$i18n.t('common.colCategory')}</th>
            <th>{$i18n.t('notify.colUpdated')}</th>
          </tr>
        {/snippet}
        {#each filteredTemplates as tpl (tpl.templateId)}
          <tr>
            <td>
              <div class="pb-title" style="font-weight:600">{tpl.titleTemplate}</div>
              <div class="pb-hint pb-mono" style="font-size:11px">{tpl.templateCode}</div>
            </td>
            <td><span class="pb-badge pb-badge--neutral">{tpl.channel}</span></td>
            <td class="pb-mono" style="font-size:12px">{tpl.locale}</td>
            <td><span class="pb-badge pb-badge--primary">{tpl.category}</span></td>
            <td class="pb-mono pb-hint" style="font-size:11px">
              {tpl.updatedAt.slice(0, 19).replace('T', ' ')}
            </td>
          </tr>
        {/each}
      </Table>
    {/if}
  {:else if tab === 'deliveries'}
    {#if filteredDeliveries.length === 0}
      <Empty title={$i18n.t('notify.empty')} icon="bell" />
    {:else}
      <Table testid="notify-deliveries">
        {#snippet head()}
          <tr>
            <th>{$i18n.t('notify.colTitle')}</th>
            <th>{$i18n.t('common.colChannel')}</th>
            <th>{$i18n.t('common.colRecipient')}</th>
            <th>{$i18n.t('common.colStatus')}</th>
            <th>{$i18n.t('notify.colAttempts')}</th>
            <th>{$i18n.t('common.colTime')}</th>
            <th class="pb-col-actions">{$i18n.t('common.colActions')}</th>
          </tr>
        {/snippet}
        {#each filteredDeliveries as row (row.deliveryId)}
          <tr>
            <td>
              <span class="pb-tag">{row.templateCode}</span>
              <div class="pb-hint">{row.category} · {row.locale}</div>
            </td>
            <td><span class="pb-badge pb-badge--neutral">{row.channel}</span></td>
            <td class="pb-mono" style="font-size:12px">
              {row.recipient === '' ? '—' : row.recipient}
            </td>
            <td>
              <span class="pb-badge" class:pb-badge--ok={row.status === 'delivered'}
                    class:pb-badge--danger={row.status === 'failed'}
                    class:pb-badge--warn={row.status === 'pending'}>
                {row.status}
              </span>
              {#if row.lastError !== null && row.lastError !== ''}
                <div class="pb-hint" title={row.lastError} style="font-size:11px">
                  {row.lastError.slice(0, 36)}
                </div>
              {/if}
            </td>
            <td class="pb-num">{row.attemptCount}</td>
            <td class="pb-mono pb-hint" style="font-size:11px">
              {row.createdAt.slice(0, 19).replace('T', ' ')}
            </td>
            <td class="pb-col-actions">
              {#if row.status === 'failed'}
                <Button
                  size="sm"
                  disabled={busyId === row.deliveryId}
                  onclick={() => void resend(row.deliveryId)}
                >
                  {$i18n.t('notify.resend2')}
                </Button>
              {:else}
                <span class="pb-muted">—</span>
              {/if}
            </td>
          </tr>
        {/each}
      </Table>
    {/if}
  {:else if tab === 'prefs'}
    {#if prefs.length === 0}
      <Empty title={$i18n.t('notify.tabPrefs')} icon="sliders">
        {$i18n.t('notify.prefEmptyHint')}
      </Empty>
    {:else}
      <Table testid="notify-prefs">
        {#snippet head()}
          <tr><th>{$i18n.t('common.colCategory')}</th><th>{$i18n.t('common.colStatus')}</th><th>{$i18n.t('notify.colUpdated')}</th></tr>
        {/snippet}
        {#each prefs as pref (pref.category)}
          <tr>
            <td><span class="pb-badge pb-badge--primary">{pref.category}</span></td>
            <td>
              <span class="pb-badge" class:pb-badge--ok={!pref.optedOut}
                    class:pb-badge--danger={pref.optedOut}>
                {pref.optedOut ? $i18n.t('notify.optedOutLabel') : $i18n.t('notify.optedIn')}
              </span>
            </td>
            <td class="pb-mono pb-hint" style="font-size:11px">
              {pref.updatedAt.slice(0, 19).replace('T', ' ')}
            </td>
          </tr>
        {/each}
      </Table>
    {/if}
  {/if}
</Card>
