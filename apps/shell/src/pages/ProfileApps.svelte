<!--
  个人应用偏好（`placement: profile`，契约 §13.8）。

  列出"当前用户可见、且声明了 profile 页"的应用；选中后渲染对应表单。
  数据：`GET /api/apps/workspace` + `GET /api/apps/{id}/admin`。
-->
<script lang="ts">
  import { Button, Card, Empty, Notice } from '@base/ui';
  import type { ApiClient } from '@base/sdk';

  import { i18nRuntime } from '../lib/i18n';
  import { loadAdmin, type AdminPage } from '../lib/admin-api';
  import { loadWorkspace } from '../lib/app-api';
  import AppSettings from './AppSettings.svelte';

  interface Props {
    readonly client: ApiClient;
    readonly userId: string;
    readonly appId?: string;
    readonly onSelect?: (appId: string) => void;
  }

  interface Entry {
    readonly appId: string;
    readonly name: string;
    readonly pages: readonly AdminPage[];
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  let entries = $state<readonly Entry[]>([]);
  let loading = $state(true);
  let failure = $state('');

  async function load(): Promise<void> {
    loading = true;
    failure = '';
    try {
      const workspace = await loadWorkspace(props.client);
      const apps = workspace.groups.flatMap((group) => group.apps);
      const found: Entry[] = [];
      for (const app of apps) {
        try {
          const spec = await loadAdmin(props.client, app.appId);
          const pages = spec.pages.filter((page) => page.placement === 'profile');
          if (pages.length > 0) {
            found.push({ appId: app.appId, name: app.displayName, pages });
          }
        } catch {
          // 没有声明 admin-ui 的应用不出现（契约 §3.1）。
        }
      }
      entries = found;
    } catch (cause) {
      failure = cause instanceof Error ? cause.message : $i18n.t('admin.loadFailed');
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void load();
  });
</script>

{#if props.appId}
  <AppSettings client={props.client}

    appId={props.appId}
    placement="profile"
    userId={props.userId}
    canWrite={true}
  />
{:else}
  <div class="base-ui-pagehead">
    <div>
      <h1>{$i18n.t('admin.profileTitle')}</h1>
      <p>{$i18n.t('admin.profileDesc')}</p>
    </div>
    <div class="base-ui-pagehead-actions">
      <Button onclick={() => void load()}>{$i18n.t('admin.refresh')}</Button>
    </div>
  </div>

  {#if loading}
    <p class="muted">{$i18n.t('admin.loading')}</p>
  {:else if failure !== ''}
    <Notice tone="danger">{failure}</Notice>
  {:else if entries.length === 0}
    <Empty title={$i18n.t('admin.profileEmpty')}>{$i18n.t('admin.profileEmptyHint')}</Empty>
  {:else}
    <div class="base-ui-grid">
      {#each entries as entry (entry.appId)}
        <Card title={entry.name}>
          <div class="base-ui-stack">
            {#each entry.pages as page (page.id)}
              <Button size="sm" onclick={() => props.onSelect?.(entry.appId)}>
                {page.title}
              </Button>
            {/each}
          </div>
        </Card>
      {/each}
    </div>
  {/if}
{/if}
