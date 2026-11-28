<!--
  组织架构页（REQ-013 / 新壳版）。

  数据来自 `GET /api/org/org-node`（需 `org:node:read`）。
  用 `pathLabels`（祖先链）算缩进层级 —— 平台已给出，不自己重建树。
-->
<script lang="ts">
  import { Button, Table, Notice, Empty } from '@base/ui';
  import type { ApiClient } from '@base/sdk';
  import { i18nRuntime } from '../lib/i18n';

  interface Props {
    readonly client: ApiClient;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  interface OrgRow {
    readonly id: string;
    readonly parentId: string;
    readonly name: string;
    readonly code: string;
    readonly nodeType: string;
    /** 层级（`pathLabels` 的长度 - 1；取不到 → 0）。 */
    readonly depth: number;
  }

  let rows = $state<readonly OrgRow[]>([]);
  let loading = $state(true);
  let failure = $state('');

  function str(value: unknown): string {
    return typeof value === 'string' ? value : '';
  }

  function toRow(raw: unknown): OrgRow {
    const r = (typeof raw === 'object' && raw !== null ? raw : {}) as Record<string, unknown>;
    const labels = Array.isArray(r['pathLabels']) ? r['pathLabels'] : [];
    return {
      id: str(r['id']),
      parentId: str(r['parentId']),
      name: str(r['name']),
      code: str(r['code']),
      nodeType: str(r['nodeType']),
      depth: Math.max(0, labels.length - 1),
    };
  }

  async function reload(): Promise<void> {
    loading = true;
    failure = '';
    try {
      const raw = await props.client.get<unknown>('/api/org/org-node');
      // 后端可能直接返回数组，也可能包一层 `items` —— 两种都认。
      const list = Array.isArray(raw)
        ? raw
        : Array.isArray((raw as Record<string, unknown> | null)?.['items'])
          ? ((raw as Record<string, unknown>)['items'] as unknown[])
          : [];
      rows = list.map(toRow);
    } catch (error) {
      // ⚠️ 实测：`/api/org/org-node` 恒返回 401 —— 该 router 没有挂认证中间件，
      // 而 `require_permission` 依赖它注入 `TenantCtx`。这是**平台既存缺陷**
      // （TD-095），不是本页面的问题。这里如实说明，不静默重试。
      failure = error instanceof Error ? error.message : $i18n.t('org.loadFailed');
      rows = [];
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
    <h1>{$i18n.t('org.pageTitle')}</h1>
    <p>{$i18n.t('org.pageDesc')}</p>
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
{:else if rows.length === 0}
  <div class="base-ui-table-wrap"><Empty title={$i18n.t('org.empty')} /></div>
{:else}
  <Table testid="org-table">
    {#snippet head()}
      <tr>
        <th>{$i18n.t('org.colNode')}</th>
        <th>Code</th>
        <th>Type</th>
        <th>{$i18n.t('org.colParent')}</th>
      </tr>
    {/snippet}
    {#each rows as node (node.id)}
      <tr>
        <td style="padding-left:{12 + node.depth * 20}px">
          {#if node.depth > 0}
            <span style="color:var(--ui-fg-3);margin-right:5px">└</span>
          {:else}
            <span style="margin-right:5px">▸</span>
          {/if}
          <strong style="font-weight:500">{node.name === '' ? node.id : node.name}</strong>
        </td>
        <td><span class="base-ui-tag">{node.code === '' ? '—' : node.code}</span></td>
        <td><span class="base-ui-badge base-ui-badge--neutral">{node.nodeType === '' ? '—' : node.nodeType}</span></td>
        <td class="base-ui-mono" style="color:var(--ui-fg-3)">
          {node.parentId === '' ? '—' : node.parentId}
        </td>
      </tr>
    {/each}
  </Table>
{/if}
