<!--
  应用注册表（平台原生，与原型 `data-view="apps"` 对齐）。

  数据：`GET /api/apps`（需 `app:registry:read`）。
  外部应用（有 `launchUrl`）整页跳转；站内应用没有入口地址 → 只显示名称。
-->
<script lang="ts">
  import { i18nRuntime } from '../../lib/i18n';
  import { Button, Card, Table, Notice, Empty, Icon } from '@base/ui';
  import type { ApiClient } from '@base/sdk';
  import Modal from '../../components/Modal.svelte';
  import { clearAppLaunchUrl, createApp, listApps, type AppView } from '../../lib/app-api';

  interface Props {
    readonly client: ApiClient;
    readonly canWrite: boolean;
    /** 当前租户（接入配置里要写进 `PLATFORM_TENANT_ID`）。 */
    readonly tenant: string;
    /** 打开应用配置页（由壳层注入）。 */
    readonly onConfigure?: (appId: string) => void;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  let apps = $state<readonly AppView[]>([]);
  let loading = $state(true);
  let failure = $state('');
  let notice = $state<{ tone: 'ok' | 'danger'; text: string } | null>(null);
  let filter = $state<'all' | 'internal' | 'external'>('all');
  let keyword = $state('');
  let busyId = $state('');

  let registerOpen = $state(false);
  let provisionOpen = $state(false);
  let provisionText = $state('');
  let provisionCopied = $state(false);
  let provisioning = $state(false);
  let registering = $state(false);
  let newAppId = $state('');
  let newClientId = $state('');
  let newDisplayName = $state('');
  let newModuleId = $state('');
  let newLaunchUrl = $state('');
  let newSortOrder = $state('0');

  /** 提交注册：POST /api/apps（带 moduleId 时平台会生成 manifest 草稿）。 */
  async function submitRegister(): Promise<void> {
    if (registering) {
      return;
    }
    if (newDisplayName.trim() === '') {
      notice = { tone: 'danger', text: $i18n.t('apps.registerRequired') };
      return;
    }
    registering = true;
    try {
      // ⚠️ clientId 留空 → **先自动建一个 OAuth 客户端**再注册应用。
      //
      // 契约里 `clientId` 是必填且必须指向已存在的客户端；新租户没有任何客户端，
      // 让用户「先去别处建客户端再回来填 ID」是死路（他根本不知道该填什么）。
      let clientId = newClientId.trim();
      if (clientId === '') {
        const created = (await props.client.post('/api/oauth/clients', {
          name: newDisplayName.trim(),
          clientType: 'confidential',
          redirectUris: ['https://app.local/callback'],
          allowedGrantTypes: ['authorization_code'],
          allowedScopes: ['openid'],
        })) as { clientId?: string };
        clientId = created?.clientId ?? '';
        if (clientId === '') {
          throw new Error($i18n.t('apps.clientCreateFailed'));
        }
      }
      const app = await createApp(props.client, {
        appId: newAppId.trim() || undefined,
        clientId,
        displayName: newDisplayName.trim(),
        moduleId: newModuleId.trim() || undefined,
        launchUrl: newLaunchUrl.trim() || undefined,
        sortOrder: Number(newSortOrder) || 0,
      });
      registerOpen = false;
      newAppId = '';
      newClientId = '';
      newDisplayName = '';
      newModuleId = '';
      newLaunchUrl = '';
      newSortOrder = '0';
      notice = { tone: 'ok', text: $i18n.t('apps.registered') };
      await reload();
      // 注册完直接把接入配置弹出来（否则用户还得自己找 token）。
      await openProvision(app);
    } catch (error) {
      notice = {
        tone: 'danger',
        text: error instanceof Error ? error.message : $i18n.t('apps.registerFailed'),
      };
    } finally {
      registering = false;
    }
  }

  /**
   * 生成「接入配置」：签发一个服务令牌，拼成应用端可直接粘贴的环境变量。
   *
   * ⚠️ 服务令牌的明文**只在这里出现一次**（平台只存 SHA-256 摘要），
   * 所以弹窗必须提示「关闭后无法再查看，只能重新生成」。
   */
  async function openProvision(app: AppView): Promise<void> {
    if (provisioning) return;
    provisioning = true;
    try {
      const created = (await props.client.post(
        `/api/apps/${encodeURIComponent(app.appId)}/tokens`,
        { label: 'console' },
      )) as { token?: string };
      const token = created?.token ?? '';
      if (token === '') {
        throw new Error($i18n.t('apps.provisionFailed'));
      }
      const base = window.location.origin;
      provisionText = [
        `PLATFORM_BASE_URL=${base}`,
        `PLATFORM_TENANT_ID=${props.tenant}`,
        `PLATFORM_APP_ID=${app.appId}`,
        `PLATFORM_SERVICE_TOKEN=${token}`,
      ].join('\n');
      provisionCopied = false;
      provisionOpen = true;
    } catch (error) {
      notice = {
        tone: 'danger',
        text: error instanceof Error ? error.message : $i18n.t('apps.provisionFailed'),
      };
    } finally {
      provisioning = false;
    }
  }

  /** 复制接入配置（局域网 http 下没有 Clipboard API → 退化为 execCommand）。 */
  async function copyProvision(): Promise<void> {
    try {
      await navigator.clipboard.writeText(provisionText);
      provisionCopied = true;
      return;
    } catch {
      // 继续走兜底
    }
    const area = document.createElement('textarea');
    area.value = provisionText;
    area.style.position = 'fixed';
    area.style.opacity = '0';
    document.body.appendChild(area);
    area.select();
    provisionCopied = document.execCommand('copy');
    document.body.removeChild(area);
  }

  async function reload(): Promise<void> {
    loading = true;
    failure = '';
    try {
      apps = await listApps(props.client);
    } catch (error) {
      failure = error instanceof Error ? error.message : $i18n.t('err.appsLoad');
      apps = [];
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void reload();
  });

  /** 有 `launchUrl` = 第三方/外部；没有 = 站内。 */
  const isExternal = (app: AppView): boolean =>
    app.launchUrl !== null && app.launchUrl !== '';

  const counts = $derived.by(() => ({
    all: apps.length,
    internal: apps.filter((a) => !isExternal(a)).length,
    external: apps.filter((a) => isExternal(a)).length,
  }));

  const filtered = $derived.by(() => {
    const kw = keyword.trim().toLowerCase();
    return apps.filter((app) => {
      if (filter === 'internal' && isExternal(app)) return false;
      if (filter === 'external' && !isExternal(app)) return false;
      if (kw === '') return true;
      return (
        app.displayName.toLowerCase().includes(kw) || app.category.toLowerCase().includes(kw)
      );
    });
  });

  /** 清除入口地址（`DELETE /api/apps/{id}/launch-url`）。 */
  async function clearLaunch(app: AppView): Promise<void> {
    busyId = app.appId;
    notice = null;
    try {
      await clearAppLaunchUrl(props.client, app.appId);
      notice = { tone: 'ok', text: `${app.displayName} ${$i18n.t('apps.cleared')}` };
      await reload();
    } catch (error) {
      notice = {
        tone: 'danger',
        text: error instanceof Error ? error.message : $i18n.t('err.clearFailed'),
      };
    } finally {
      busyId = '';
    }
  }
</script>

<div class="pb-page-head">
  <div>
    <p class="pb-eyebrow">{$i18n.t('nav.groupGovernance')}</p>
    <h1>{$i18n.t('nav.apps')}</h1>
    <p class="pb-page-sub">{$i18n.t('apps.pageDesc')}</p>
  </div>
  <div class="pb-page-actions">
    <Button onclick={() => void reload()}>{$i18n.t('common.refresh')}</Button>
    <Button
      variant="primary"
      disabled={!props.canWrite}
      title={props.canWrite ? '' : $i18n.t('apps.needWritePerm')}
      onclick={() => (registerOpen = true)}
    >
      <Icon name="plus" size={16} />
      {$i18n.t('apps.register')}
    </Button>
  </div>
</div>

<Modal
  open={registerOpen}
  title={$i18n.t('apps.register')}
  width="560px"
  onClose={() => (registerOpen = false)}
>
    <div class="pb-form-grid">
      <label class="pb-field">
        <span>{$i18n.t('apps.appIdLabel')}</span>
        <input class="pb-input" type="text" bind:value={newAppId} placeholder="aibridge-anchnet" />
        <small class="pb-hint">{$i18n.t('apps.appIdHint')}</small>
      </label>
      <label class="pb-field">
        <span>clientId</span>
        <input class="pb-input" type="text" bind:value={newClientId} placeholder={$i18n.t('apps.clientIdOptional')} />
        <small class="pb-hint">{$i18n.t('apps.clientIdHint')}</small>
      </label>
      <label class="pb-field">
        <span>{$i18n.t('common.colApp')}</span>
        <input class="pb-input" type="text" bind:value={newDisplayName} placeholder={$i18n.t('apps.displayNameHint')} />
      </label>
      <label class="pb-field">
        <span>moduleId</span>
        <input class="pb-input" type="text" bind:value={newModuleId} placeholder="aibridge" />
        <small class="pb-hint">{$i18n.t('apps.moduleHint')}</small>
      </label>
      <label class="pb-field">
        <span>{$i18n.t('apps.colLaunchUrl')}</span>
        <input class="pb-input" type="text" bind:value={newLaunchUrl} placeholder="https://example.com/" />
      </label>
    </div>
  {#snippet footer()}
    <Button disabled={registering} onclick={() => (registerOpen = false)}>
      {$i18n.t('common.cancel')}
    </Button>
    <Button variant="primary" disabled={registering} onclick={() => void submitRegister()}>
      {$i18n.t('common.save')}
    </Button>
  {/snippet}
</Modal>

<Modal
  open={provisionOpen}
  title={$i18n.t('apps.provisionTitle')}
  width="680px"
  onClose={() => (provisionOpen = false)}
>
  <p class="pb-hint">{$i18n.t('apps.provisionHint')}</p>
  <pre
    class="pb-mono"
    data-testid="provision-text"
    style="white-space:pre-wrap;word-break:break-all;background:var(--ui-surface-2);border:1px solid var(--ui-line);border-radius:10px;padding:12px;font-size:12px;line-height:1.7;margin-top:8px"
  >{provisionText}</pre>
  {#snippet footer()}
    <Button onclick={() => (provisionOpen = false)}>{$i18n.t('common.close')}</Button>
    <Button variant="primary" onclick={() => void copyProvision()}>
      {provisionCopied ? $i18n.t('apps.copied') : $i18n.t('apps.copy')}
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
  <div class="pb-toolbar">
    <div class="pb-seg">
      <button type="button" aria-pressed={filter === 'all'} onclick={() => (filter = 'all')}>
        {$i18n.t('notify.chAll')} <span class="pb-count">{counts.all}</span>
      </button>
      <button type="button" aria-pressed={filter === 'internal'} onclick={() => (filter = 'internal')}>
        {$i18n.t('apps.internal')} <span class="pb-count">{counts.internal}</span>
      </button>
      <button type="button" aria-pressed={filter === 'external'} onclick={() => (filter = 'external')}>
        {$i18n.t('oauth.clientTypeThird')} <span class="pb-count">{counts.external}</span>
      </button>
    </div>
    <div class="pb-grow"></div>
    <div class="pb-toolbar-search">
      <Icon name="search" size={15} />
      <input type="search" placeholder={$i18n.t('apps.searchHint')} bind:value={keyword} />
    </div>
  </div>

  {#if loading}
    <div class="pb-empty">{$i18n.t('common.loading')}</div>
  {:else if filtered.length === 0}
    <Empty title={$i18n.t('apps.empty')} icon="apps" />
  {:else}
    <Table testid="apps-table">
      {#snippet head()}
        <tr>
          <th>{$i18n.t('common.colApp')}</th>
          <th>{$i18n.t('common.colType')}</th>
          <th>{$i18n.t('apps.colLaunchUrl')}</th>
          <th>{$i18n.t('common.colCategory')}</th>
          <th>{$i18n.t('apps.colIntegration')}</th>
          <th class="pb-col-actions">{$i18n.t('common.colActions')}</th>
        </tr>
      {/snippet}
      {#each filtered as app (app.appId)}
        <tr>
          <td>
            <div class="pb-person">
              <div class="pb-app-icon" style="width:32px;height:32px">
                <Icon name="apps" size={15} />
              </div>
              <div>
                <div class="pb-title" style="font-weight:600">{app.displayName}</div>
                <div class="pb-hint pb-mono" style="font-size:11px">{app.appId}</div>
              </div>
            </div>
          </td>
          <td>
            <span class="pb-badge" class:pb-badge--primary={!isExternal(app)}
                  class:pb-badge--neutral={isExternal(app)}>
              {isExternal(app) ? $i18n.t('apps.thirdParty') : $i18n.t('apps.internal2')}
            </span>
          </td>
          <td class="pb-mono" style="font-size:12px">
            {#if isExternal(app)}
              {app.launchUrl}
            {:else}
              <span class="pb-muted">{$i18n.t('common.notConfigured')}</span>
            {/if}
          </td>
          <td><span class="pb-badge pb-badge--neutral">{app.category}</span></td>
          <td>
            {#if app.moduleId}
              <div class="pb-mono" style="font-size:11px">{app.moduleId}</div>
              <span
                class="pb-badge"
                class:pb-badge--primary={app.manifestStatus === 'active'}
                class:pb-badge--neutral={app.manifestStatus !== 'active'}
              >
                {app.manifestStatus ?? $i18n.t('apps.manifestNone')}
              </span>
            {:else}
              <span class="pb-muted">—</span>
            {/if}
          </td>
          <td class="pb-col-actions">
            <span class="pb-row" style="gap:4px;justify-content:flex-end">
              <Button size="sm" disabled={provisioning} onclick={() => void openProvision(app)}>
                {$i18n.t('apps.provision')}
              </Button>
              {#if props.onConfigure}
                <Button size="sm" onclick={() => props.onConfigure?.(app.appId)}>
                  {$i18n.t('admin.configure')}
                </Button>
              {/if}
              {#if isExternal(app)}
                <a class="pb-btn pb-btn--sm" href={app.launchUrl ?? '#'} target="_blank" rel="noreferrer">
                  {$i18n.t('workbench.open')}
                </a>
                {#if props.canWrite}
                  <Button
                    size="sm"
                    variant="danger"
                    disabled={busyId === app.appId}
                    onclick={() => void clearLaunch(app)}
                  >
                    {$i18n.t('apps.clearLaunch')}
                  </Button>
                {/if}
              {:else}
                <span class="pb-muted">—</span>
              {/if}
            </span>
          </td>
        </tr>
      {/each}
    </Table>
  {/if}
</Card>
