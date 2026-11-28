<!--
  角色与权限页（REQ-009 / 新壳版）。

  数据来自两个真实端点：
  - `GET /api/rbac/roles`（需 `rbac:role:read`）
  - `GET /api/rbac/permissions`（**REQ-009 明文豁免**：任何已认证用户可读）

  ⚠️ 响应字段是 camelCase（契约 C13），这里做**形状校验**再渲染：
  形状不对就显示「—」，不把 `undefined` 渲染成假数据。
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

  /** 角色（只取页面要用的字段）。 */
  interface RoleRow {
    readonly id: string;
    readonly code: string;
    readonly name: string;
    readonly dataScope: string;
    readonly builtin: boolean;
    readonly permissions: number;
    readonly effective: number;
  }

  /** 权限点。 */
  interface PermRow {
    readonly code: string;
    readonly name: string;
    readonly kind: string;
    readonly condition: string | null;
  }

  let roles = $state<readonly RoleRow[]>([]);
  let perms = $state<readonly PermRow[]>([]);
  let loading = $state(true);
  let failure = $state('');
  let roleQuery = $state('');

  /** 取字符串（缺键 → 空串）。 */
  function str(value: unknown): string {
    return typeof value === 'string' ? value : '';
  }

  /** 取数组长度（非数组 → 0）。 */
  function len(value: unknown): number {
    return Array.isArray(value) ? value.length : 0;
  }

  function toRole(raw: unknown): RoleRow {
    const r = (typeof raw === 'object' && raw !== null ? raw : {}) as Record<string, unknown>;
    return {
      id: str(r['id']),
      code: str(r['code']),
      name: str(r['name']),
      dataScope: str(r['dataScope']),
      builtin: r['builtin'] === true,
      permissions: len(r['permissions']),
      effective: len(r['effectivePermissions']),
    };
  }

  function toPerm(raw: unknown): PermRow {
    const p = (typeof raw === 'object' && raw !== null ? raw : {}) as Record<string, unknown>;
    return {
      code: str(p['code']),
      name: str(p['name']),
      kind: str(p['kind']),
      condition: typeof p['condition'] === 'string' ? p['condition'] : null,
    };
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
    } catch (error) {
      failure = error instanceof Error ? error.message : $i18n.t('roles.loadFailed');
      roles = [];
      perms = [];
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void reload();
  });

  const filtered = $derived.by(() => {
    const kw = roleQuery.trim().toLowerCase();
    if (kw === '') {
      return roles;
    }
    return roles.filter(
      (role) => role.name.toLowerCase().includes(kw) || role.code.toLowerCase().includes(kw),
    );
  });

  /** 数据范围 → 可读文案（未知值原样显示，不猜）。 */
  const SCOPE_LABEL: Record<string, string> = {
    ALL: 'roles.scopeAll',
    SUB_TREE: 'roles.scopeSubTree',
    SELF: 'roles.scopeSelf',
    CUSTOM: 'roles.scopeCustom',
  };
</script>

<div class="base-ui-pagehead">
  <div>
    <h1>{$i18n.t('roles.pageTitle')}</h1>
    <p>{$i18n.t('roles.pageDesc')}</p>
  </div>
  <div class="base-ui-pagehead-actions">
    <Button onclick={() => void reload()}>{$i18n.t('common.refresh')}</Button>
  </div>
</div>

{#if failure !== ''}
  <Notice tone="danger">{failure}</Notice>
{/if}

<div class="base-ui-toolbar">
  <span class="base-ui-hint">
    {roles.length} roles · {perms.length} permissions
  </span>
  <div class="base-ui-search">
    <span class="base-ui-search-icon">
      <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor"
           stroke-width="2"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/></svg>
    </span>
    <input type="search" placeholder={$i18n.t('roles.colRole')} bind:value={roleQuery} />
  </div>
</div>

{#if loading}
  <div class="base-ui-table-wrap"><div class="base-ui-empty">{$i18n.t('common.loading')}</div></div>
{:else if filtered.length === 0}
  <div class="base-ui-table-wrap"><Empty title={$i18n.t('roles.empty')} /></div>
{:else}
  <Table testid="roles-table">
    {#snippet head()}
      <tr>
        <th>{$i18n.t('roles.colRole')}</th>
        <th>{$i18n.t('roles.colScope')}</th>
        <th>{$i18n.t('roles.colPerms')}</th>
        <th>Effective</th>
      </tr>
    {/snippet}
    {#each filtered as role (role.id)}
      <tr>
        <td>
          <strong style="font-weight:500">{role.name}</strong>
          {#if role.builtin}
            <span class="base-ui-badge base-ui-badge--outline" style="margin-left:6px">
              {$i18n.t('roles.builtin')}
            </span>
          {/if}
          <div class="base-ui-hint base-ui-mono">{role.code}</div>
        </td>
        <td>
          <span class="base-ui-badge base-ui-badge--warning">
            {SCOPE_LABEL[role.dataScope] ?? role.dataScope}
          </span>
        </td>
        <td class="base-ui-num">{role.permissions}</td>
        <td class="base-ui-num">{role.effective}</td>
      </tr>
    {/each}
  </Table>
{/if}

{#if perms.length > 0}
  <div class="base-ui-toolbar" style="margin-top:22px;padding-bottom:6px">
    <span class="base-ui-section-title">{$i18n.t('roles.permRegistry')}</span>
    <span class="base-ui-hint" style="margin-left:6px">{perms.length}</span>
  </div>
  <Table testid="perms-table">
    {#snippet head()}
      <tr><th>Code</th><th>{$i18n.t('common.name')}</th><th>Kind</th></tr>
    {/snippet}
    {#each perms as perm (perm.code)}
      <tr>
        <td><span class="base-ui-tag">{perm.code}</span></td>
        <td>{perm.name === '' ? '—' : perm.name}</td>
        <td><span class="base-ui-badge base-ui-badge--neutral">{perm.kind === '' ? '—' : perm.kind}</span></td>
      </tr>
    {/each}
  </Table>
{/if}
