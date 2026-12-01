<!--
  OAuth 客户端（平台原生，与原型 `data-view="oauth"` 对齐）。

  数据：
  - 客户端     `GET /api/oauth/clients`（需 `oauth:client:read`）
  - 授权记录   `GET /api/oauth/grants`（需 `oauth:grant:read`）
  - 设备批准   `GET /api/oauth/device/verify`（需 user_code 参数，不适合列表 → 只用客户端+授权两个 Tab）

  ⚠️ 字段名是**实测**的（`clientId` / `clientType` / `allowedGrantTypes` / …），
  不是猜的 —— 后端没有单独的 ClientView struct，直接返回服务层类型。
-->
<script lang="ts">
  import { i18nRuntime } from '../../lib/i18n';
  import { Button, Card, Table, Notice, Empty, Icon } from '@base/ui';
  import type { ApiClient } from '@base/sdk';
  import Modal from '../../components/Modal.svelte';
  import { listOAuthGrants, revokeOAuthGrant, type OAuthGrant } from '../../lib/oauth-api';

  interface Props {
    readonly client: ApiClient;
    readonly canWrite: boolean;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  /** 一个 OAuth 客户端（字段名与后端响应逐字一致）。 */
  interface ClientRow {
    readonly clientId: string;
    readonly clientType: string;
    readonly name: string;
    readonly redirectUris: readonly string[];
    readonly allowedGrantTypes: readonly string[];
    readonly allowedScopes: readonly string[];
    readonly status: string;
    readonly createdAt: string;
  }

  let tab = $state<'clients' | 'grants'>('clients');
  let grants = $state<readonly OAuthGrant[]>([]);
  let loading = $state(true);
  let failure = $state('');
  let notice = $state<{ tone: 'ok' | 'danger'; text: string } | null>(null);
  let clients = $state<readonly ClientRow[]>([]);
  let createOpen = $state(false);
  let submitting = $state(false);
  let newName = $state('');
  let newType = $state('confidential');
  let newRedirects = $state('');
  let newGrants = $state('authorization_code');
  let newScopes = $state('openid');
  let created = $state<{ clientId: string; clientSecret: string } | null>(null);

  function splitList(raw: string): string[] {
    return raw
      .split(',')
      .map((part) => part.trim())
      .filter((part) => part !== '');
  }

  /** 注册 client：POST /api/oauth/clients（明文 secret 只出现一次）。 */
  async function submitCreate(): Promise<void> {
    if (submitting) {
      return;
    }
    if (newName.trim() === '') {
      notice = { tone: 'danger', text: $i18n.t('oauth.formRequired') };
      return;
    }
    submitting = true;
    try {
      const result = await props.client.request<{ clientId?: string; clientSecret?: string }>({
        path: '/api/oauth/clients',
        method: 'POST',
        body: {
          name: newName.trim(),
          clientType: newType,
          redirectUris: splitList(newRedirects),
          allowedGrantTypes: splitList(newGrants),
          allowedScopes: splitList(newScopes),
        },
      });
      createOpen = false;
      created = {
        clientId: result?.clientId ?? '',
        clientSecret: result?.clientSecret ?? '',
      };
      newName = '';
      newRedirects = '';
      notice = { tone: 'ok', text: $i18n.t('oauth.clientCreated') };
      await reload();
    } catch (error) {
      notice = {
        tone: 'danger',
        text: error instanceof Error ? error.message : $i18n.t('oauth.clientCreated'),
      };
    } finally {
      submitting = false;
    }
  }
  let busyId = $state('');

  function str(v: unknown): string {
    return typeof v === 'string' ? v : '';
  }

  function strList(v: unknown): readonly string[] {
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : [];
  }

  function toClient(raw: unknown): ClientRow {
    const r = (typeof raw === 'object' && raw !== null ? raw : {}) as Record<string, unknown>;
    return {
      clientId: str(r['clientId']),
      clientType: str(r['clientType']),
      name: str(r['name']),
      redirectUris: strList(r['redirectUris']),
      allowedGrantTypes: strList(r['allowedGrantTypes']),
      allowedScopes: strList(r['allowedScopes']),
      status: str(r['status']),
      createdAt: str(r['createdAt']),
    };
  }

  async function reload(): Promise<void> {
    loading = true;
    failure = '';
    try {
      const rawClients = await props.client.get<unknown>('/api/oauth/clients');
      clients = (Array.isArray(rawClients) ? rawClients : []).map(toClient);
      try {
        grants = await listOAuthGrants(props.client);
      } catch {
        grants = [];
      }
    } catch (error) {
      failure = error instanceof Error ? error.message : $i18n.t('err.oauthLoad');
      clients = [];
      grants = [];
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void reload();
  });

  async function revoke(clientId: string): Promise<void> {
    busyId = clientId;
    notice = null;
    try {
      await revokeOAuthGrant(props.client, clientId);
      notice = { tone: 'ok', text: `${clientId} ${$i18n.t('oauth.revoked')}` };
      await reload();
    } catch (error) {
      notice = {
        tone: 'danger',
        text: error instanceof Error ? error.message : $i18n.t('err.revokeFailed'),
      };
    } finally {
      busyId = '';
    }
  }
</script>

<div class="pb-page-head">
  <div>
    <p class="pb-eyebrow">{$i18n.t('nav.groupDev')}</p>
    <h1>{$i18n.t('nav.oauth')}</h1>
    <p class="pb-page-sub">
      {$i18n.t('oauth.pageDesc')}
    </p>
  </div>
  <div class="pb-page-actions">
    <Button
      variant="primary"
      disabled={!props.canWrite}
      title={props.canWrite ? '' : $i18n.t('oauth.needWritePerm')}
      onclick={() => (createOpen = true)}
    >
      <Icon name="plus" size={16} />
      {$i18n.t('oauth.newClient')}
    </Button>
  </div>
</div>

<Modal
  open={createOpen}
  title={$i18n.t('oauth.newClient')}
  width="560px"
  onClose={() => (createOpen = false)}
>
  <div class="pb-form-grid">
    <label class="pb-field">
      <span>{$i18n.t('common.name')}</span>
      <input class="pb-input" type="text" bind:value={newName} placeholder="My App" />
    </label>
    <label class="pb-field">
      <span>{$i18n.t('oauth.colType')}</span>
      <select class="pb-select" bind:value={newType}>
        <option value="confidential">confidential</option>
        <option value="public">public</option>
      </select>
    </label>
  </div>
  <label class="pb-field">
    <span>{$i18n.t('oauth.redirectUris')}</span>
    <input class="pb-input" type="text" bind:value={newRedirects} placeholder="https://app.example/callback" />
  </label>
  <label class="pb-field">
    <span>{$i18n.t('oauth.grantTypes')}</span>
    <input class="pb-input" type="text" bind:value={newGrants} placeholder="authorization_code" />
  </label>
  <label class="pb-field">
    <span>{$i18n.t('oauth.scopes')}</span>
    <input class="pb-input" type="text" bind:value={newScopes} placeholder="openid,profile" />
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

<Modal
  open={created !== null}
  title={$i18n.t('oauth.clientCreated')}
  width="560px"
  onClose={() => (created = null)}
>
  <p class="pb-hint" style="margin-bottom:12px">{$i18n.t('oauth.secretOnce')}</p>
  <label class="pb-field">
    <span>{$i18n.t('oauth.clientId')}</span>
    <input class="pb-input pb-mono" type="text" readonly value={created?.clientId ?? ''} />
  </label>
  {#if (created?.clientSecret ?? '') !== ''}
    <label class="pb-field">
      <span>{$i18n.t('oauth.clientSecret')}</span>
      <input class="pb-input pb-mono" type="text" readonly value={created?.clientSecret ?? ''} />
    </label>
  {/if}
  {#snippet footer()}
    <Button variant="primary" onclick={() => (created = null)}>{$i18n.t('common.close')}</Button>
  {/snippet}
</Modal>

{#if notice}
  <Notice tone={notice.tone} ondismiss={() => (notice = null)}>{notice.text}</Notice>
{/if}
{#if failure !== ''}
  <Notice tone="danger">{failure}</Notice>
{/if}

<Card>
  <div class="pb-tabs">
    <button class="pb-tab" class:pb-is-active={tab === 'clients'} type="button"
            onclick={() => (tab = 'clients')}>
      {$i18n.t('oauth.tabClients')} <span class="pb-count">{clients.length}</span>
    </button>
    <button class="pb-tab" class:pb-is-active={tab === 'grants'} type="button"
            onclick={() => (tab = 'grants')}>
      {$i18n.t('oauth.tabGrants')} <span class="pb-count">{grants.length}</span>
    </button>
  </div>

  <div class="pb-toolbar">
    <span class="pb-hint">
      {$i18n.t('oauth.discoveryPrefix')}<span class="pb-mono">/.well-known/oauth-authorization-server</span>
    </span>
    <div class="pb-grow"></div>
    <Button size="sm" onclick={() => void reload()}>{$i18n.t('common.refresh')}</Button>
  </div>

  {#if loading}
    <div class="pb-empty">{$i18n.t('common.loading')}</div>
  {:else if tab === 'clients'}
    {#if clients.length === 0}
      <Empty title={$i18n.t('oauth.emptyClients2')} icon="key" />
    {:else}
      <Table testid="oauth-clients">
        {#snippet head()}
          <tr>
            <th>{$i18n.t('oauth.tabClients')}</th>
            <th>{$i18n.t('common.colType')}</th>
            <th>{$i18n.t('oauth.colGrants')}</th>
            <th>{$i18n.t('oauth.colRedirect')}</th>
            <th>{$i18n.t('common.colStatus')}</th>
          </tr>
        {/snippet}
        {#each clients as c (c.clientId)}
          <tr>
            <td>
              <div class="pb-title" style="font-weight:600">{c.name === '' ? $i18n.t('oauth.unnamed') : c.name}</div>
              <div class="pb-hint pb-mono" style="font-size:11px">{c.clientId}</div>
            </td>
            <td>
              <span class="pb-badge" class:pb-badge--primary={c.clientType === 'confidential'}
                    class:pb-badge--neutral={c.clientType !== 'confidential'}>
                {c.clientType === '' ? '—' : c.clientType}
              </span>
            </td>
            <td class="pb-mono" style="font-size:11.5px">
              {c.allowedGrantTypes.length === 0 ? '—' : c.allowedGrantTypes.join(', ')}
            </td>
            <td class="pb-mono" style="font-size:11.5px">
              {c.redirectUris.length === 0 ? '—' : c.redirectUris[0]}
              {#if c.redirectUris.length > 1}
                <span class="pb-hint">+{c.redirectUris.length - 1}</span>
              {/if}
            </td>
            <td>
              <span class="pb-badge" class:pb-badge--ok={c.status === 'active'}
                    class:pb-badge--danger={c.status !== 'active'}>
                {c.status === '' ? '—' : c.status}
              </span>
            </td>
          </tr>
        {/each}
      </Table>
    {/if}
  {:else}
    {#if grants.length === 0}
      <Empty title={$i18n.t('oauth.emptyGrants')} icon="shield">
        {$i18n.t('oauth.grantsEmptyHint')}
      </Empty>
    {:else}
      <Table testid="oauth-grants">
        {#snippet head()}
          <tr>
            <th>{$i18n.t('oauth.tabClients')}</th>
            <th>{$i18n.t('oauth.colScopes')}</th>
            <th>{$i18n.t('oauth.colGrantedAt')}</th>
            <th>{$i18n.t('common.colStatus')}</th>
            <th class="pb-col-actions">{$i18n.t('common.colActions')}</th>
          </tr>
        {/snippet}
        {#each grants as g (g.clientId)}
          <tr>
            <td class="pb-mono" style="font-size:12px">{g.clientId}</td>
            <td class="pb-mono" style="font-size:11.5px">
              {Array.isArray(g.scopes) && g.scopes.length > 0 ? g.scopes.join(', ') : '—'}
            </td>
            <td class="pb-mono pb-hint" style="font-size:11px">
              {typeof g.grantedAt === 'string' ? g.grantedAt.slice(0, 19).replace('T', ' ') : '—'}
            </td>
            <td>
              <span class="pb-badge pb-badge--neutral">
                {g.status ?? 'active'}
              </span>
            </td>
            <td class="pb-col-actions">
              <Button
                size="sm"
                variant="danger"
                disabled={busyId === g.clientId}
                onclick={() => void revoke(g.clientId)}
              >
                {$i18n.t('oauth.revokeAction')}
              </Button>
            </td>
          </tr>
        {/each}
      </Table>
    {/if}
  {/if}
</Card>
