<!--
  SSO 设置页（`/admin/sso`，需要 `iam:sso:read`；写需要 `iam:sso:write`）。

  租户管理员在这里配置租户自己的 IdP（OIDC / LDAP，ADR-0002 D3 阶段 1）。
  登录页的 SSO 按钮来自同一批记录（`GET /api/iam/sso/providers`）。

  # 为什么页面自己取数

  列表是**可写**的（新建/停用/删除后必须立刻反映），交给路由 `load` 会在
  写操作后变成陈旧数据。守卫仍然按权限点生效 —— 没权限时页面根本不渲染。
-->
<script lang="ts">
  import { onMount } from 'svelte';

  import type { ApiClient } from '@base/sdk';

  import { i18nRuntime } from '../lib/i18n';
  import {
    createIdp,
    deleteIdp,
    listIdps,
    updateIdp,
    type IdpInput,
    type IdpProtocol,
    type IdpView,
  } from '../lib/sso-idps-api';

  interface SsoSettingsProps {
    /** SDK 客户端（宿主注入）。 */
    readonly client: ApiClient;
  }

  const props: SsoSettingsProps = $props();
  const i18n = i18nRuntime();

  let rows = $state<IdpView[]>([]);
  let loading = $state(true);
  let busy = $state(false);
  let error = $state('');

  let protocol = $state<IdpProtocol>('oidc');
  let id = $state('');
  let name = $state('');
  let issuer = $state('');
  let clientId = $state('');
  let redirectUri = $state('');
  let ldapUrl = $state('');
  let baseDn = $state('');
  let userSearchFilter = $state('(uid={username})');
  // SAML（阶段 4）：管理员粘贴 IdP metadata；SP 的 entityId / ACS 由平台侧填。
  let metadataXml = $state('');
  let spEntityId = $state('');
  let acsUrl = $state('');
  let authorizationEndpoint = $state('');
  let tokenEndpoint = $state('');
  let userinfoEndpoint = $state('');
  let domains = $state('');

  async function reload(): Promise<void> {
    loading = true;
    error = '';
    try {
      rows = await listIdps(props.client);
    } catch (failure) {
      error = String((failure as { message?: string }).message ?? failure);
    } finally {
      loading = false;
    }
  }

  onMount(() => {
    void reload();
  });

  function resetForm(): void {
    id = '';
    name = '';
    issuer = '';
    clientId = '';
    redirectUri = '';
    ldapUrl = '';
    baseDn = '';
    userSearchFilter = '(uid={username})';
    authorizationEndpoint = '';
    metadataXml = '';
    spEntityId = '';
    acsUrl = '';
    tokenEndpoint = '';
    userinfoEndpoint = '';
    domains = '';
  }

  function buildConfig(): Record<string, unknown> {
    if (protocol === 'oidc') {
      return {
        issuer: issuer.trim(),
        clientId: clientId.trim(),
        redirectUri: redirectUri.trim(),
      };
    }
    if (protocol === 'saml') {
      return {
        metadataXml: metadataXml.trim(),
        spEntityId: spEntityId.trim(),
        acsUrl: acsUrl.trim(),
      };
    }
    if (protocol === 'oauth2') {
      // 纯 OAuth2 没有 discovery 文档 → 三个端点都要显式填。
      return {
        authorizationEndpoint: authorizationEndpoint.trim(),
        tokenEndpoint: tokenEndpoint.trim(),
        userinfoEndpoint: userinfoEndpoint.trim(),
        clientId: clientId.trim(),
        redirectUri: redirectUri.trim(),
      };
    }
    return {
      url: ldapUrl.trim(),
      baseDn: baseDn.trim(),
      userSearchFilter: userSearchFilter.trim(),
    };
  }

  function buildBody(): IdpInput {
    return {
      id: id.trim(),
      protocol,
      name: name.trim(),
      enabled: true,
      config: buildConfig(),
      domains: domains
        .split(',')
        .map((value) => value.trim())
        .filter((value) => value !== ''),
    };
  }

  async function create(): Promise<void> {
    busy = true;
    error = '';
    try {
      await createIdp(props.client, buildBody());
      resetForm();
      await reload();
    } catch (failure) {
      error = String((failure as { message?: string }).message ?? failure);
    } finally {
      busy = false;
    }
  }

  async function toggle(row: IdpView): Promise<void> {
    busy = true;
    error = '';
    try {
      await updateIdp(props.client, row.id, {
        protocol:
          row.protocol === 'ldap'
            ? 'ldap'
            : row.protocol === 'oauth2'
              ? 'oauth2'
              : row.protocol === 'saml'
                ? 'saml'
                : 'oidc',
        name: row.name,
        enabled: !row.enabled,
        config: row.config,
        domains: row.domains,
        priority: row.priority,
      });
      await reload();
    } catch (failure) {
      error = String((failure as { message?: string }).message ?? failure);
    } finally {
      busy = false;
    }
  }

  async function remove(row: IdpView): Promise<void> {
    busy = true;
    error = '';
    try {
      await deleteIdp(props.client, row.id);
      await reload();
    } catch (failure) {
      error = String((failure as { message?: string }).message ?? failure);
    } finally {
      busy = false;
    }
  }
</script>

<section class="base-sso-settings">
  <h2>{$i18n.t('sso.settings.title')}</h2>

  {#if error}
    <p class="base-form-error" role="alert">{error}</p>
  {/if}

  {#if loading}
    <p>{$i18n.t('common.loading')}</p>
  {:else if rows.length === 0}
    <p class="base-empty">{$i18n.t('sso.settings.empty')}</p>
  {:else}
    <ul class="base-idp-list">
      {#each rows as row (row.id)}
        <li class:base-disabled={!row.enabled}>
          <strong>{row.name}</strong>
          <code>{row.id}</code>
          <span class="base-protocol">{row.protocol.toUpperCase()}</span>
          {#if row.domains.length > 0}
            <span class="base-domains">{row.domains.join(', ')}</span>
          {/if}
          <button type="button" disabled={busy} onclick={() => void toggle(row)}>
            {row.enabled ? $i18n.t('sso.settings.disable') : $i18n.t('sso.settings.enable')}
          </button>
          <button type="button" disabled={busy} onclick={() => void remove(row)}>
            {$i18n.t('common.delete')}
          </button>
        </li>
      {/each}
    </ul>
  {/if}

  <h3>{$i18n.t('sso.settings.create')}</h3>
  <form
    onsubmit={(event) => {
      event.preventDefault();
      void create();
    }}
  >
    <label>
      {$i18n.t('sso.settings.protocol')}
      <select bind:value={protocol}>
        <option value="oidc">OIDC</option>
        <option value="oauth2">OAuth2</option>
        <option value="saml">SAML</option>
        <option value="ldap">LDAP</option>
      </select>
    </label>
    <label>
      ID
      <input bind:value={id} placeholder="corp-oidc" required />
    </label>
    <label>
      {$i18n.t('common.name')}
      <input bind:value={name} required />
    </label>
    {#if protocol === 'oidc'}
      <label>
        Issuer
        <input bind:value={issuer} placeholder="https://idp.example.com" required />
      </label>
      <label>
        Client ID
        <input bind:value={clientId} required />
      </label>
      <label>
        Redirect URI
        <input bind:value={redirectUri} placeholder="https://…/api/iam/sso/oidc/callback" required />
      </label>
    {:else if protocol === 'saml'}
      <label>
        IdP metadata (XML)
        <textarea bind:value={metadataXml} rows="6" placeholder="<EntityDescriptor …>" required></textarea>
      </label>
      <label>
        SP entity ID
        <input bind:value={spEntityId} placeholder="https://…/saml/metadata" required />
      </label>
      <label>
        ACS URL
        <input bind:value={acsUrl} placeholder="https://…/api/iam/sso/saml/acs" required />
      </label>
    {:else if protocol === 'oauth2'}
      <label>
        Authorization endpoint
        <input bind:value={authorizationEndpoint} placeholder="https://provider/oauth/authorize" required />
      </label>
      <label>
        Token endpoint
        <input bind:value={tokenEndpoint} placeholder="https://provider/oauth/token" required />
      </label>
      <label>
        Userinfo endpoint
        <input bind:value={userinfoEndpoint} placeholder="https://provider/oauth/userinfo" required />
      </label>
      <label>
        Client ID
        <input bind:value={clientId} required />
      </label>
      <label>
        Redirect URI
        <input bind:value={redirectUri} placeholder="https://…/api/iam/sso/oauth2/callback" required />
      </label>
    {:else}
      <label>
        URL
        <input bind:value={ldapUrl} placeholder="ldap://ldap.example.com:389" required />
      </label>
      <label>
        Base DN
        <input bind:value={baseDn} placeholder="dc=example,dc=com" required />
      </label>
      <label>
        User filter
        <input bind:value={userSearchFilter} required />
      </label>
    {/if}
    <label>
      {$i18n.t('sso.settings.domains')}
      <input bind:value={domains} placeholder="example.com, corp.example.com" />
    </label>
    <button type="submit" disabled={busy}>{$i18n.t('common.save')}</button>
  </form>
</section>

<style>
  .base-sso-settings {
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  .base-idp-list {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    list-style: none;
    padding: 0;
  }

  .base-idp-list li {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    flex-wrap: wrap;
  }

  .base-disabled {
    opacity: 0.55;
  }

  .base-protocol {
    font-size: 0.8rem;
    font-weight: 600;
  }

  .base-domains {
    color: var(--base-color-muted, #666);
    font-size: 0.85rem;
  }

  .base-form-error {
    color: var(--base-color-danger, #b00020);
  }

  form {
    display: grid;
    gap: 0.75rem;
    max-width: 32rem;
  }

  label {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }
</style>
