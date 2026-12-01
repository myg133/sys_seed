<!--
  租户管理（平台运维，REQ-023）。

  只有 `platform-ops` 租户的 super admin 能进来：后端 `/api/platform/*`
  要求「令牌租户 = platform-ops」+ `platform:tenant:read|write`，其它租户 404。
-->
<script lang="ts">
  import { i18nRuntime } from '../../lib/i18n';
  import { Button, Card, Empty, Icon, Notice, Table } from '@base/ui';
  import type { ApiClient } from '@base/sdk';
  import Modal from '../../components/Modal.svelte';
  import {
    createTenant,
    listTenants,
    setTenantStatus,
    tenantStatusTone,
    type TenantView,
  } from '../../lib/tenant-api';

  interface Props {
    readonly client: ApiClient;
    readonly canWrite: boolean;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  let tenants = $state<readonly TenantView[]>([]);
  let loading = $state(true);
  let failure = $state('');
  let notice = $state<{ tone: 'ok' | 'danger'; text: string } | null>(null);
  let createOpen = $state(false);
  let submitting = $state(false);
  let keyword = $state('');

  let tenantId = $state('');
  let name = $state('');
  let adminEmail = $state('');
  let adminPassword = $state('');

  const filtered = $derived.by(() => {
    const kw = keyword.trim().toLowerCase();
    if (kw === '') return tenants;
    return tenants.filter(
      (t) =>
        t.tenantId.toLowerCase().includes(kw) || t.name.toLowerCase().includes(kw),
    );
  });

  async function reload(): Promise<void> {
    loading = true;
    failure = '';
    try {
      tenants = await listTenants(props.client);
    } catch (error) {
      failure = error instanceof Error ? error.message : $i18n.t('tenants.loadFailed');
      tenants = [];
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void reload();
  });

  async function submitCreate(): Promise<void> {
    if (submitting) return;
    if (
      tenantId.trim() === '' ||
      name.trim() === '' ||
      adminEmail.trim() === '' ||
      adminPassword === ''
    ) {
      notice = { tone: 'danger', text: $i18n.t('tenants.formRequired') };
      return;
    }
    submitting = true;
    try {
      await createTenant(props.client, {
        tenantId: tenantId.trim(),
        name: name.trim(),
        adminEmail: adminEmail.trim(),
        adminPassword,
      });
      createOpen = false;
      tenantId = '';
      name = '';
      adminEmail = '';
      adminPassword = '';
      notice = { tone: 'ok', text: $i18n.t('tenants.created') };
      await reload();
    } catch (error) {
      notice = {
        tone: 'danger',
        text: error instanceof Error ? error.message : $i18n.t('tenants.createFailed'),
      };
    } finally {
      submitting = false;
    }
  }

  async function toggleStatus(tenant: TenantView): Promise<void> {
    const next = tenant.status === 'active' ? 'suspended' : 'active';
    try {
      await setTenantStatus(props.client, tenant.tenantId, next);
      notice = {
        tone: 'ok',
        text: next === 'suspended' ? $i18n.t('tenants.suspended') : $i18n.t('tenants.activated'),
      };
      await reload();
    } catch (error) {
      notice = {
        tone: 'danger',
        text: error instanceof Error ? error.message : $i18n.t('tenants.loadFailed'),
      };
    }
  }

  function day(iso: string): string {
    return iso.length >= 10 ? iso.slice(0, 10) : iso;
  }
</script>

<div class="pb-page-head">
  <div>
    <p class="pb-eyebrow">{$i18n.t('nav.groupGovernance')}</p>
    <h1>{$i18n.t('nav.tenants')}</h1>
    <p class="pb-page-sub">{$i18n.t('tenants.pageDesc')}</p>
  </div>
  <div class="pb-page-actions">
    <Button
      variant="primary"
      disabled={!props.canWrite}
      onclick={() => (createOpen = true)}
    >
      <Icon name="plus" size={16} />
      {$i18n.t('tenants.new')}
    </Button>
  </div>
</div>

{#if notice}
  <Notice tone={notice.tone} ondismiss={() => (notice = null)}>{notice.text}</Notice>
{/if}
{#if failure !== ''}
  <Notice tone="warn">{$i18n.t('tenants.unavailablePrefix')}{failure}</Notice>
{/if}

<Card>
  <div class="pb-toolbar">
    <div class="pb-toolbar-search" style="min-width:220px">
      <Icon name="search" size={15} />
      <input type="search" placeholder={$i18n.t('tenants.searchHint')} bind:value={keyword} />
    </div>
    <span class="pb-hint">{filtered.length} / {tenants.length}</span>
    <div class="pb-grow"></div>
    <Button size="sm" onclick={() => void reload()}>{$i18n.t('common.refresh')}</Button>
  </div>

  {#if loading}
    <div class="pb-empty">{$i18n.t('common.loading')}</div>
  {:else if filtered.length === 0}
    <Empty title={$i18n.t('tenants.empty')} icon="shield">{$i18n.t('tenants.emptyHint')}</Empty>
  {:else}
    <Table testid="platform-tenants">
      {#snippet head()}
        <tr>
          <th>{$i18n.t('tenants.tenantId')}</th>
          <th>{$i18n.t('tenants.name')}</th>
          <th>{$i18n.t('common.colStatus')}</th>
          <th>{$i18n.t('common.colCreated')}</th>
          <th>{$i18n.t('common.colActions')}</th>
        </tr>
      {/snippet}
      {#each filtered as tenant (tenant.tenantId)}
        <tr>
          <td class="pb-mono" style="font-size:12px">{tenant.tenantId}</td>
          <td>{tenant.name}</td>
          <td>
            <span class="pb-badge pb-badge--{tenantStatusTone(tenant.status)}">
              {tenant.status === 'active'
                ? $i18n.t('tenants.statusActive')
                : $i18n.t('tenants.statusSuspended')}
            </span>
          </td>
          <td class="pb-mono pb-hint" style="font-size:11px">{day(tenant.createdAt)}</td>
          <td>
            <Button
              size="sm"
              variant="ghost"
              disabled={!props.canWrite}
              onclick={() => void toggleStatus(tenant)}
            >
              {tenant.status === 'active'
                ? $i18n.t('tenants.suspend')
                : $i18n.t('tenants.activate')}
            </Button>
          </td>
        </tr>
      {/each}
    </Table>
  {/if}
</Card>

<Modal
  open={createOpen}
  title={$i18n.t('tenants.new')}
  width="520px"
  onClose={() => (createOpen = false)}
>
  <div class="pb-form-grid">
    <label class="pb-field">
      <span>{$i18n.t('tenants.tenantId')}</span>
      <input class="pb-input" type="text" bind:value={tenantId} placeholder="acme" />
    </label>
    <label class="pb-field">
      <span>{$i18n.t('tenants.name')}</span>
      <input class="pb-input" type="text" bind:value={name} placeholder="Acme Inc." />
    </label>
  </div>
  <label class="pb-field">
    <span>{$i18n.t('tenants.adminEmail')}</span>
    <input class="pb-input" type="email" bind:value={adminEmail} placeholder="admin@acme.com" />
  </label>
  <label class="pb-field">
    <span>{$i18n.t('tenants.adminPassword')}</span>
    <input class="pb-input" type="password" bind:value={adminPassword} />
    <span class="pb-hint">{$i18n.t('tenants.passwordHint')}</span>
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
