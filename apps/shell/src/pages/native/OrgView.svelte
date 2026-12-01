<!--
  组织架构（平台原生，与原型 `data-view="org"` 对齐）。

  # 数据来源
  - 部门树：`GET /api/org/org-node`（需 `org:org-node:read`）
  - 组织树用 `pathLabels`（祖先链）算层级 —— 平台已给出，不自己重建

  # ⚠️ 成员表是**空**的，原因不是偷懒
  平台**没有「列出用户」接口**（实测 17 个 `/api/iam/*` 端点里没有 `GET /users`）。
  原型那一栏因此显示为空态并说明原因，不编造假成员。
-->
<script lang="ts">
  import { i18nRuntime } from '../../lib/i18n';
  import { Button, Card, Notice, Empty, Icon } from '@base/ui';
  import type { ApiClient } from '@base/sdk';
  import Modal from '../../components/Modal.svelte';

  interface Props {
    readonly client: ApiClient;
    readonly canSync: boolean;
    readonly canWrite: boolean;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  interface OrgNode {
    readonly id: string;
    readonly parentId: string;
    readonly name: string;
    readonly code: string;
    readonly nodeType: string;
    readonly depth: number;
    readonly pathLabels: readonly string[];
  }

  let nodes = $state<readonly OrgNode[]>([]);
  let loading = $state(true);
  let failure = $state('');
  let selected = $state<string>('');
  let keyword = $state('');
  let deptOpen = $state(false);
  let memberOpen = $state(false);
  let submitting = $state(false);
  let syncing = $state(false);
  let notice = $state('');
  let deptParent = $state('');
  let deptCode = $state('');
  let deptName = $state('');
  let memberUserId = $state('');
  let memberNodeId = $state('');
  let memberPrimary = $state(false);

  /** 全量同步：POST /api/org/scim/full-sync。 */
  async function runSync(): Promise<void> {
    if (syncing) {
      return;
    }
    syncing = true;
    try {
      // 端点用 Json 提取器（要求 content-type）→ 必须带一个空对象 body。
      await props.client.request({ path: '/api/org/scim/full-sync', method: 'POST', body: {} });
      notice = $i18n.t('org.syncStarted');
      await reload();
    } catch (error) {
      failure = error instanceof Error ? error.message : $i18n.t('org.loadFailed');
    } finally {
      syncing = false;
    }
  }

  /** 新建部门：POST /api/org/org-node。 */
  async function submitDept(): Promise<void> {
    if (submitting || deptCode.trim() === '' || deptName.trim() === '') {
      return;
    }
    submitting = true;
    try {
      await props.client.request({
        path: '/api/org/org-node',
        method: 'POST',
        body: {
          parentId: deptParent === '' ? null : deptParent,
          nodeType: 'dept',
          code: deptCode.trim(),
          name: deptName.trim(),
        },
      });
      deptOpen = false;
      deptCode = '';
      deptName = '';
      notice = $i18n.t('org.nodeCreated');
      await reload();
    } catch (error) {
      failure = error instanceof Error ? error.message : $i18n.t('org.loadFailed');
    } finally {
      submitting = false;
    }
  }

  /** 新建成员：POST /api/org/user-org。 */
  async function submitMember(): Promise<void> {
    if (submitting || memberUserId.trim() === '' || memberNodeId === '') {
      return;
    }
    submitting = true;
    try {
      await props.client.request({
        path: '/api/org/user-org',
        method: 'POST',
        body: {
          userId: memberUserId.trim(),
          orgNodeId: memberNodeId,
          isPrimary: memberPrimary,
        },
      });
      memberOpen = false;
      memberUserId = '';
      memberPrimary = false;
      notice = $i18n.t('org.memberAdded');
      await reload();
    } catch (error) {
      failure = error instanceof Error ? error.message : $i18n.t('org.loadFailed');
    } finally {
      submitting = false;
    }
  }

  function str(v: unknown): string {
    return typeof v === 'string' ? v : '';
  }

  function toNode(raw: unknown): OrgNode {
    const r = (typeof raw === 'object' && raw !== null ? raw : {}) as Record<string, unknown>;
    const labels = Array.isArray(r['pathLabels'])
      ? (r['pathLabels'] as unknown[]).filter((x): x is string => typeof x === 'string')
      : [];
    return {
      id: str(r['id']),
      parentId: str(r['parentId']),
      name: str(r['name']),
      code: str(r['code']),
      nodeType: str(r['nodeType']),
      depth: Math.max(0, labels.length - 1),
      pathLabels: labels,
    };
  }

  async function reload(): Promise<void> {
    loading = true;
    failure = '';
    try {
      const raw = await props.client.get<unknown>('/api/org/org-node');
      const list = Array.isArray(raw)
        ? raw
        : Array.isArray((raw as Record<string, unknown> | null)?.['items'])
          ? ((raw as Record<string, unknown>)['items'] as unknown[])
          : [];
      nodes = list.map(toNode);
      if (selected === '' && nodes.length > 0) {
        selected = nodes[0]?.id ?? '';
      }
    } catch (error) {
      // ⚠️ 实测：该端点恒 401 —— org router 未挂认证中间件（TD-095，平台既存缺陷）。
      failure = error instanceof Error ? error.message : $i18n.t('err.orgLoad');
      nodes = [];
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void reload();
  });

  const selectedNode = $derived(nodes.find((n) => n.id === selected) ?? null);

  const filtered = $derived.by(() => {
    const kw = keyword.trim().toLowerCase();
    if (kw === '') return nodes;
    return nodes.filter(
      (n) => n.name.toLowerCase().includes(kw) || n.code.toLowerCase().includes(kw),
    );
  });

  /** 某个节点的直接子节点数（用于树上的计数）。 */
  function childCount(id: string): number {
    return nodes.filter((n) => n.parentId === id).length;
  }
</script>

<div class="pb-page-head">
  <div>
    <p class="pb-eyebrow">{$i18n.t('nav.groupOrg')}</p>
    <h1>{$i18n.t('nav.org')}</h1>
    <p class="pb-page-sub">{$i18n.t('org.pageDesc')}</p>
  </div>
  <div class="pb-page-actions">
    <Button
      disabled={!props.canSync || syncing}
      title={props.canSync ? '' : $i18n.t('org.needSyncPerm')}
      onclick={() => void runSync()}
    >
      <Icon name="refresh" size={16} />
      {$i18n.t('org.scimSync')}
    </Button>
    <Button
      variant="primary"
      disabled={!props.canWrite}
      title={props.canWrite ? '' : $i18n.t('org.needWriteNodePerm')}
      onclick={() => {
        memberNodeId = selected;
        memberOpen = true;
      }}
    >
      <Icon name="plus" size={16} />
      {$i18n.t('org.addMember')}
    </Button>
  </div>
</div>

{#if notice !== ''}
  <Notice tone="ok" ondismiss={() => (notice = '')}>{notice}</Notice>
{/if}

<Modal
  open={deptOpen}
  title={$i18n.t('org.addDept')}
  width="520px"
  onClose={() => (deptOpen = false)}
>
    <div class="pb-form-grid">
      <label class="pb-field">
        <span>{$i18n.t('org.selectNode')}</span>
        <select class="pb-select" bind:value={deptParent}>
          <option value="">{$i18n.t('org.nodeFallback')}</option>
          {#each nodes as node (node.id)}
            <option value={node.id}>{node.name}</option>
          {/each}
        </select>
      </label>
      <label class="pb-field">
        <span>{$i18n.t('org.nodeCode')}</span>
        <input class="pb-input" type="text" bind:value={deptCode} placeholder="rd-team" />
      </label>
      <label class="pb-field">
        <span>{$i18n.t('org.nodeName')}</span>
        <input class="pb-input" type="text" bind:value={deptName} placeholder="R&D team" />
      </label>
    </div>
  {#snippet footer()}
    <Button disabled={submitting} onclick={() => (deptOpen = false)}>
      {$i18n.t('common.cancel')}
    </Button>
    <Button variant="primary" disabled={submitting} onclick={() => void submitDept()}>
      {$i18n.t('common.save')}
    </Button>
  {/snippet}
</Modal>

<Modal
  open={memberOpen}
  title={$i18n.t('org.addMember')}
  width="520px"
  onClose={() => (memberOpen = false)}
>
    <div class="pb-form-grid">
      <label class="pb-field">
        <span>{$i18n.t('org.userId')}</span>
        <input class="pb-input" type="text" bind:value={memberUserId} placeholder="u_123" />
      </label>
      <label class="pb-field">
        <span>{$i18n.t('org.selectNode')}</span>
        <select class="pb-select" bind:value={memberNodeId}>
          <option value="">—</option>
          {#each nodes as node (node.id)}
            <option value={node.id}>{node.name}</option>
          {/each}
        </select>
      </label>
      <label class="pb-field">
        <span>{$i18n.t('org.primary')}</span>
        <input type="checkbox" bind:checked={memberPrimary} />
      </label>
    </div>
  {#snippet footer()}
    <Button disabled={submitting} onclick={() => (memberOpen = false)}>
      {$i18n.t('common.cancel')}
    </Button>
    <Button variant="primary" disabled={submitting} onclick={() => void submitMember()}>
      {$i18n.t('common.save')}
    </Button>
  {/snippet}
</Modal>

{#if failure !== ''}
  <Notice tone="warn">
    {$i18n.t('org.unavailablePrefix')}{failure}
    <br />
    <span class="pb-small">{$i18n.t('org.td095Hint')}</span>
  </Notice>
{/if}

<div class="pb-grid pb-grid--split">
  <!-- 左：部门树 -->
  <Card title={$i18n.t('org.dept')}>
    {#snippet actions()}
      <button
        class="pb-icon-btn"
        type="button"
        disabled={!props.canWrite}
        title={$i18n.t('org.addDept')}
        onclick={() => {
          deptParent = selected;
          deptOpen = true;
        }}
      >
        <Icon name="plus" size={16} />
      </button>
    {/snippet}

    {#if loading}
      <div class="pb-empty">{$i18n.t('common.loading')}</div>
    {:else if filtered.length === 0}
      <Empty title={$i18n.t('org.empty')} icon="tree">{$i18n.t('org.emptyHint')}</Empty>
    {:else}
      <ul class="pb-tree">
        {#each filtered as node (node.id)}
          <li>
            <div
              class="pb-node"
              class:pb-is-active={selected === node.id}
              style={`padding-left:${8 + node.depth * 14}px`}
              role="button"
              tabindex="0"
              onclick={() => (selected = node.id)}
              onkeydown={(e) => {
                if (e.key === 'Enter' || e.key === ' ') selected = node.id;
              }}
            >
              <Icon name={childCount(node.id) > 0 ? 'layers' : 'tree'} size={15} />
              <span class="pb-grow">{node.name === '' ? node.id : node.name}</span>
              {#if childCount(node.id) > 0}
                <span class="pb-count">{childCount(node.id)}</span>
              {/if}
            </div>
          </li>
        {/each}
      </ul>
    {/if}
  </Card>

  <!-- 右：详情 / 成员 -->
  <Card>
    {#snippet actions()}
      <div class="pb-toolbar-search" style="min-width:180px">
        <Icon name="search" size={15} />
        <input type="search" placeholder={$i18n.t('org.searchHint')} bind:value={keyword} />
      </div>
    {/snippet}

    {#if selectedNode === null}
      <Empty title={$i18n.t('org.selectDept')} icon="tree">{$i18n.t('org.clickLeftHint')}</Empty>
    {:else}
      <h3 style="font-size:14.5px;margin-bottom:2px">
        {selectedNode.name === '' ? selectedNode.id : selectedNode.name}
      </h3>
      <div class="pb-small pb-muted" style="margin-bottom:14px">
        {selectedNode.nodeType === '' ? $i18n.t('org.nodeFallback') : selectedNode.nodeType} ·
        {selectedNode.code === '' ? $i18n.t('org.noCode') : selectedNode.code} ·
        {$i18n.t('org.parentLabel')}{selectedNode.parentId === '' ? $i18n.t('org.rootNode') : selectedNode.parentId}
      </div>

      {#if selectedNode.pathLabels.length > 0}
        <div class="pb-small pb-muted" style="margin-bottom:14px">
          {$i18n.t('org.pathLabel')}{selectedNode.pathLabels.join(' / ')}
        </div>
      {/if}

      <!-- ⚠️ 成员表：平台没有「列出用户」接口 → 如实空态 -->
      <Empty testid="org-members-empty" title={$i18n.t('org.members')} icon="user">
        {$i18n.t('org.noUserListApi')}
      </Empty>
    {/if}
  </Card>
</div>
