<!--
  角色与权限（平台原生，与原型 `data-view="rbac"` 对齐）。

  数据：
  - `GET /api/rbac/roles`（需 `rbac:role:read`）
  - `GET /api/rbac/permissions`（**REQ-009 明文豁免**，任何已认证用户可读）

  ⚠️ 角色项里的 `permissions` 是**已展开的权限点编码数组** ——
  这些展开值就是权限矩阵的数据来源，不需要额外接口。
-->
<script lang="ts">
  import { i18nRuntime } from '../../lib/i18n';
  import { Button, Card, Notice, Empty, Icon } from '@base/ui';
  import type { ApiClient } from '@base/sdk';
  import Modal from '../../components/Modal.svelte';

  interface Props {
    readonly client: ApiClient;
    readonly canWrite: boolean;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  /** 角色（只取页面要用的字段）。 */
  interface RoleRow {
    readonly id: string;
    readonly code: string;
    readonly name: string;
    readonly dataScope: string;
    readonly builtin: boolean;
    readonly permissions: readonly string[];
    readonly effective: readonly string[];
  }

  /** 权限点。 */
  interface PermRow {
    readonly code: string;
    readonly name: string;
    readonly kind: string;
  }

  let roles = $state<readonly RoleRow[]>([]);
  let perms = $state<readonly PermRow[]>([]);
  let loading = $state(true);
  let failure = $state('');
  let selectedId = $state('');
  let roleQuery = $state('');
  let createOpen = $state(false);
  let submitting = $state(false);
  let notice = $state('');
  let newCode = $state('');
  let newName = $state('');
  let newScope = $state('SELF');

  function str(v: unknown): string {
    return typeof v === 'string' ? v : '';
  }

  function strList(v: unknown): readonly string[] {
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : [];
  }

  function toRole(raw: unknown): RoleRow {
    const r = (typeof raw === 'object' && raw !== null ? raw : {}) as Record<string, unknown>;
    return {
      id: str(r['id']),
      code: str(r['code']),
      name: str(r['name']),
      dataScope: str(r['dataScope']),
      builtin: r['builtin'] === true,
      permissions: strList(r['permissions']),
      effective: strList(r['effectivePermissions']),
    };
  }

  function toPerm(raw: unknown): PermRow {
    const p = (typeof raw === 'object' && raw !== null ? raw : {}) as Record<string, unknown>;
    return { code: str(p['code']), name: str(p['name']), kind: str(p['kind']) };
  }

  /** 导出角色 × 权限矩阵（CSV，纯前端生成）。 */
  function exportMatrix(): void {
    const rows: string[][] = [['role', 'permission']];
    for (const role of roles) {
      for (const code of role.permissions) {
        rows.push([role.code, code]);
      }
    }
    const csv = rows.map((row) => row.join(',')).join('\n');
    const blob = new Blob([csv], { type: 'text/csv;charset=utf-8' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = 'role-matrix.csv';
    a.click();
    URL.revokeObjectURL(url);
    notice = $i18n.t('roles.exported');
  }

  /** 新建角色：POST /api/rbac/roles。 */
  async function submitCreate(): Promise<void> {
    if (submitting) {
      return;
    }
    if (newCode.trim() === '' || newName.trim() === '') {
      failure = $i18n.t('roles.loadFailed');
      return;
    }
    submitting = true;
    try {
      await props.client.request({
        path: '/api/rbac/roles',
        method: 'POST',
        body: {
          code: newCode.trim(),
          name: newName.trim(),
          dataScope: newScope,
        },
      });
      createOpen = false;
      newCode = '';
      newName = '';
      newScope = 'SELF';
      notice = $i18n.t('roles.created');
      await reload();
    } catch (error) {
      failure = error instanceof Error ? error.message : $i18n.t('roles.loadFailed');
    } finally {
      submitting = false;
    }
  }

  async function reload(): Promise<void> {
    loading = true;
    failure = '';
    try {
      const [rawRoles, rawPerms] = await Promise.all([
        props.client.get<unknown>('/api/rbac/roles'),
        props.client.get<unknown>('/api/rbac/permissions'),
      ]);
      roles = (Array.isArray(rawRoles) ? rawRoles : []).map(toRole);
      perms = (Array.isArray(rawPerms) ? rawPerms : []).map(toPerm);
      if (selectedId === '' && roles.length > 0) {
        selectedId = roles[0]?.id ?? '';
      }
    } catch (error) {
      failure = error instanceof Error ? error.message : $i18n.t('err.rbacLoad');
      roles = [];
      perms = [];
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void reload();
  });

  const selected = $derived(roles.find((r) => r.id === selectedId) ?? null);

  /** 过滤后的角色列表（角色多时靠搜索收敛）。 */
  const filteredRoles = $derived.by(() => {
    const kw = roleQuery.trim().toLowerCase();
    if (kw === '') return roles;
    return roles.filter(
      (r) => r.name.toLowerCase().includes(kw) || r.code.toLowerCase().includes(kw),
    );
  });

  /** 数据范围 → 可读文案（未知值原样显示，不猜）。 */
  const SCOPE_LABEL: Record<string, string> = {
    ALL: 'roles.scopeAll',
    SUB_TREE: 'roles.scopeSubTree',
    SELF: 'roles.scopeSelf',
    CUSTOM: 'roles.scopeCustom',
  };

  /** 矩阵列（与原型同序）。 */
  const ACTION_KEYS = ['roles.colView', 'roles.colCreate', 'roles.colEdit', 'roles.colDelete', 'roles.colApprove'] as const;

  /** 列名 → 权限点动词（`rbac:role:read` 这种编码的第 3 段）。 */
  /** 列键 → 权限点动词（`rbac:role:read` 这种编码的第 3 段）。 */
  function actionKey(actionKey: string): string {
    if (actionKey === 'roles.colView') return 'read';
    if (actionKey === 'roles.colCreate') return 'write';
    if (actionKey === 'roles.colEdit') return 'write';
    if (actionKey === 'roles.colDelete') return 'delete';
    return 'approve';
  }

  /** 权限点按前缀分组（用于矩阵分节）。 */
  const groupedPerms = $derived.by(() => {
    const map = new Map<string, PermRow[]>();
    for (const perm of perms) {
      const prefix = perm.code.split(':')[0] ?? 'other';
      const list = map.get(prefix) ?? [];
      list.push(perm);
      map.set(prefix, list);
    }
    return [...map.entries()].sort((a, b) => a[0].localeCompare(b[0]));
  });

  /** 选中角色是否持有某权限点。 */
  function has(code: string): boolean {
    return selected?.effective.includes(code) ?? false;
  }
</script>

<div class="pb-page-head">
  <div>
    <p class="pb-eyebrow">{$i18n.t('nav.groupOrg')}</p>
    <h1>{$i18n.t('nav.rbacPage')}</h1>
    <p class="pb-page-sub">
      {$i18n.t('rbac.pageDesc')}
    </p>
  </div>
  <div class="pb-page-actions">
    <Button onclick={exportMatrix}>
      <Icon name="download" size={16} />
      {$i18n.t('roles.exportMatrix')}
    </Button>
    <Button
      variant="primary"
      disabled={!props.canWrite}
      title={props.canWrite ? '' : $i18n.t('roles.needWritePerm')}
      onclick={() => (createOpen = true)}
    >
      <Icon name="plus" size={16} />
      {$i18n.t('roles.create')}
    </Button>
  </div>
</div>

{#if notice !== ''}
  <Notice tone="ok" ondismiss={() => (notice = '')}>{notice}</Notice>
{/if}
{#if failure !== ''}
  <Notice tone="danger">{failure}</Notice>
{/if}

<Modal
  open={createOpen}
  title={$i18n.t('roles.create')}
  width="520px"
  onClose={() => (createOpen = false)}
>
    <div class="pb-form-grid">
      <label class="pb-field">
        <span>{$i18n.t('roles.code')}</span>
        <input class="pb-input" type="text" bind:value={newCode} placeholder="finance-admin" />
      </label>
      <label class="pb-field">
        <span>{$i18n.t('roles.name')}</span>
        <input class="pb-input" type="text" bind:value={newName} placeholder="Finance admin" />
      </label>
      <label class="pb-field">
        <span>{$i18n.t('roles.dataScopeLabel')}</span>
        <select class="pb-select" bind:value={newScope}>
          <option value="ALL">ALL</option>
          <option value="OWN_ORG">OWN_ORG</option>
          <option value="OWN_ORG_AND_BELOW">OWN_ORG_AND_BELOW</option>
          <option value="SELF">SELF</option>
        </select>
      </label>
    </div>
  {#snippet footer()}
    <Button disabled={submitting} onclick={() => (createOpen = false)}>
      {$i18n.t('common.cancel')}
    </Button>
    <Button variant="primary" disabled={submitting} onclick={() => void submitCreate()}>
      {$i18n.t('common.save')}
    </Button>
  {/snippet}
</Modal>

<div class="pb-grid pb-grid--roles">
  <!-- 左：角色列表 -->
  <Card title={$i18n.t('roles.colRole')}>
    {#snippet actions()}
      <span class="pb-small pb-muted">{filteredRoles.length} / {roles.length}</span>
    {/snippet}

    <div class="pb-toolbar-search" style="margin-bottom:10px">
      <Icon name="search" size={15} />
      <input type="search" placeholder={$i18n.t('roles.searchHint')} bind:value={roleQuery} />
    </div>

    {#if loading}
      <div class="pb-empty">{$i18n.t('common.loading')}</div>
    {:else if filteredRoles.length === 0}
      <Empty title={$i18n.t('roles.empty')} icon="shield" />
    {:else}
      <ul class="pb-list" style="max-height:60vh;overflow-y:auto">
        {#each filteredRoles as role (role.id)}
          <li>
            <button
              class="pb-list-row"
              type="button"
              style={`width:100%;text-align:left;border:0;background:${selectedId === role.id ? 'var(--ui-primary-soft)' : 'transparent'};border-radius:var(--ui-radius-sm);padding:11px 10px;cursor:pointer`}
              onclick={() => (selectedId = role.id)}
            >
              <div class="pb-grow">
                <div class="pb-title" style="font-weight:600">
                  {role.name === '' ? role.code : role.name}
                  {#if role.builtin}
                    <span class="pb-badge pb-badge--primary" style="margin-left:6px">{$i18n.t('roles.builtinLabel')}</span>
                  {/if}
                </div>
                <div class="pb-sub">
                  {role.permissions.length} {$i18n.t('roles.permCountLabel')} · {$i18n.t(SCOPE_LABEL[role.dataScope] ?? 'roles.scopeCustom')}
                </div>
              </div>
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </Card>

  <!-- 右：角色详情 + 权限矩阵 -->
  <div class="pb-stack">
    {#if selected === null}
      <Card><Empty title={$i18n.t('roles.selectRole')} icon="shield">{$i18n.t('roles.clickLeft')}</Empty></Card>
    {:else}
      <Card>
        {#snippet actions()}
          <div class="pb-row" style="gap:6px">
            <Button size="sm" disabled={true} title={$i18n.t('common.notImplemented')}>{$i18n.t('roles.rename')}</Button>
            <Button size="sm" variant="danger" disabled={true} title={$i18n.t('common.notImplemented')}>
              {$i18n.t('roles.deleteAction')}
            </Button>
          </div>
        {/snippet}

        <h3 style="font-size:14.5px;margin-bottom:2px">
          {selected.name === '' ? selected.code : selected.name}
        </h3>
        <div class="pb-small pb-muted">
          {selected.permissions.length} {$i18n.t('roles.permCountLabel')} · {$i18n.t('roles.dataScopeLabel')}{$i18n.t(SCOPE_LABEL[selected.dataScope] ?? 'roles.scopeCustom')}{#if selected.builtin} · {$i18n.t('roles.builtinNoDelete')}{/if}
        </div>
      </Card>

      <!-- 权限矩阵（与原型同构：模块分组行 + 复选框网格） -->
      <Card title={$i18n.t('roles.matrix')}>
        {#snippet actions()}
          <span class="pb-small pb-muted">{$i18n.t('roles.matrixSource')}</span>
        {/snippet}

        {#if groupedPerms.length === 0}
          <Empty title={$i18n.t('roles.permRegistry')} icon="shield" />
        {:else}
          <div class="pb-table-wrap" style="border:0">
            <table class="pb-matrix" data-testid="perm-matrix">
              <thead>
                <tr>
                  <th>{$i18n.t('roles.permPoint')}</th>
                  {#each ACTION_KEYS as key (key)}<th>{$i18n.t(key)}</th>{/each}
                </tr>
              </thead>
              <tbody>
                {#each groupedPerms as [prefix, list] (prefix)}
                  <tr class="pb-module-row">
                    <td colspan={ACTION_KEYS.length + 1}>{prefix}</td>
                  </tr>
                  {#each list as perm (perm.code)}
                    <tr>
                      <td>
                        <span class="pb-mono" style="font-size:12px">{perm.code}</span>
                        {#if perm.name !== ''}
                          <div class="pb-hint" style="font-size:11px">{perm.name}</div>
                        {/if}
                      </td>
                      {#each ACTION_KEYS as key (key)}
                        {@const verb = actionKey(key)}
                        {@const exact = `${prefix}:${verb}`}
                        <td>
                          {#if perm.code === exact}
                            <input type="checkbox" checked={has(perm.code)} disabled />
                          {:else}
                            <input type="checkbox" disabled />
                          {/if}
                        </td>
                      {/each}
                    </tr>
                  {/each}
                {/each}
              </tbody>
            </table>
          </div>
        {/if}
      </Card>
    {/if}
  </div>
</div>
