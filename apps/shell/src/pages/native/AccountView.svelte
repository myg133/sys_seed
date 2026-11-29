<!--
  账号与安全（平台原生，与原型 `data-view="account"` 对齐）。

  数据来源（全部真实端点）：
  - 当前用户与权限 → 来自会话（`AppNew` 传入）
  - 会话列表       → `GET /api/iam/sessions`
  - 吊销会话       → `DELETE /api/iam/sessions/{id}`
  - 退出全部       → `POST /api/iam/logout-all`

  ⚠️ 「修改密码」「MFA 注册」需要交互式流程（验证码/二维码），
  本页只做**入口与说明**，不假装能一键完成。
-->
<script lang="ts">
  import { i18nRuntime } from '../../lib/i18n';
  import { Button, Card, Table, Notice, Empty, Icon } from '@base/ui';
  import type { ApiClient } from '@base/sdk';

  interface Props {
    readonly client: ApiClient;
    readonly userId: string;
    readonly tenantId: string;
    readonly permissions: readonly string[];
    readonly onLogoutAll: () => void;
    /** 打开个人应用偏好（由壳层注入）。 */
    readonly onOpenProfileApps?: () => void;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  /** 一个会话。 */
  interface SessionRow {
    readonly id: string;
    readonly deviceLabel: string;
    readonly ip: string;
    readonly createdAt: string;
    readonly lastSeenAt: string;
    readonly current: boolean;
  }

  let sessions = $state<readonly SessionRow[]>([]);
  let loading = $state(true);
  let failure = $state('');
  let notice = $state<{ tone: 'ok' | 'danger'; text: string } | null>(null);
  let busyId = $state('');

  function str(v: unknown): string {
    return typeof v === 'string' ? v : '';
  }

  function toSession(raw: unknown): SessionRow {
    const r = (typeof raw === 'object' && raw !== null ? raw : {}) as Record<string, unknown>;
    return {
      id: str(r['id']),
      deviceLabel: str(r['deviceLabel']),
      ip: str(r['ip']),
      createdAt: str(r['createdAt']),
      lastSeenAt: str(r['lastSeenAt']),
      current: r['current'] === true,
    };
  }

  async function reload(): Promise<void> {
    loading = true;
    failure = '';
    try {
      const raw = await props.client.get<unknown>('/api/iam/sessions');
      const list = Array.isArray(raw)
        ? raw
        : Array.isArray((raw as Record<string, unknown> | null)?.['items'])
          ? ((raw as Record<string, unknown>)['items'] as unknown[])
          : [];
      sessions = list.map(toSession);
    } catch (error) {
      // ⚠️ 测试库里该账号的会话可能已被吊销（`platform_iam_session.revoked_at`），
      // 此时 `GET /sessions` 返回 401 `TOKEN_REVOKED` —— 这是**真实状态**，
      // 页面如实显示，不假装「没有会话」。
      const message = error instanceof Error ? error.message : $i18n.t('err.sessionsLoad');
      failure = message.includes('TOKEN_REVOKED')
        ? $i18n.t('err.sessionsRevoked')
        : message;
      sessions = [];
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void reload();
  });

  async function revoke(id: string): Promise<void> {
    busyId = id;
    notice = null;
    try {
      await props.client.request({ path: `/api/iam/sessions/${encodeURIComponent(id)}`, method: 'DELETE' });
      notice = { tone: 'ok', text: $i18n.t('account.revoke') };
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

  /** 权限点按前缀分组（给「我的权限」用）。 */
  const permGroups = $derived.by(() => {
    const map = new Map<string, string[]>();
    for (const perm of props.permissions) {
      const prefix = perm.split(':')[0] ?? 'other';
      const list = map.get(prefix) ?? [];
      list.push(perm);
      map.set(prefix, list);
    }
    return [...map.entries()].sort((a, b) => a[0].localeCompare(b[0]));
  });
</script>

<div class="pb-page-head">
  <div>
    <p class="pb-eyebrow">{$i18n.t('nav.groupPersonal')}</p>
    <h1>{$i18n.t('nav.account')}</h1>
    <p class="pb-page-sub">{$i18n.t('account.pageDesc')}</p>
  </div>
  <div class="pb-page-actions">
    {#if props.onOpenProfileApps}
      <Button onclick={props.onOpenProfileApps}>{$i18n.t('admin.profileTitle')}</Button>
    {/if}
    <Button variant="danger" onclick={props.onLogoutAll}>{$i18n.t('account.logoutAll')}</Button>
  </div>
</div>

{#if notice}
  <Notice tone={notice.tone} ondismiss={() => (notice = null)}>{notice.text}</Notice>
{/if}
{#if failure !== ''}
  <Notice tone="danger">{failure}</Notice>
{/if}

<div class="pb-grid pb-grid--2">
  <!-- 个人信息 -->
  <Card>
    <div class="pb-row" style="gap:14px">
      <span class="pb-avatar" style="width:56px;height:56px;font-size:20px">
        {props.userId.slice(0, 1).toUpperCase()}
      </span>
      <div class="pb-grow">
        <div style="font-size:18px;font-weight:600">{props.userId}</div>
        <div class="pb-small pb-muted">{$i18n.t('common.tenantPrefix')} {props.tenantId}</div>
        <div class="pb-row" style="gap:6px;margin-top:8px;flex-wrap:wrap">
          <span class="pb-badge pb-badge--primary">{$i18n.t('account.permCount')}</span>
          <span class="pb-badge pb-badge--neutral">{$i18n.t('account.inSession')}</span>
        </div>
      </div>
    </div>
  </Card>

  <!-- 我的权限 -->
  <Card title={$i18n.t('account.myPerms')}>
    {#snippet actions()}
      <span class="pb-small pb-muted pb-mono">GET /api/rbac/me/permissions</span>
    {/snippet}
    {#if permGroups.length === 0}
      <Empty title={$i18n.t('account.noPerms')} icon="shield">
        {$i18n.t('account.noPermsHint')}
      </Empty>
    {:else}
      {#each permGroups as [prefix, list] (prefix)}
        <div style="margin-bottom:10px">
          <div class="pb-hint" style="margin-bottom:4px">{prefix}</div>
          <div class="pb-row" style="gap:5px;flex-wrap:wrap">
            {#each list as perm (perm)}
              <span class="pb-tag">{perm}</span>
            {/each}
          </div>
        </div>
      {/each}
    {/if}
  </Card>
</div>

<!-- 会话 -->
<Card title={$i18n.t('account.activeSessions')}>
  {#snippet actions()}
    <Button size="sm" onclick={() => void reload()}>{$i18n.t('common.refresh')}</Button>
  {/snippet}

  {#if loading}
    <div class="pb-empty">{$i18n.t('common.loading')}</div>
  {:else if sessions.length === 0}
    <Empty title={$i18n.t('account.noSessions2')} icon="user" />
  {:else}
    <Table testid="sessions-table">
      {#snippet head()}
        <tr>
          <th>{$i18n.t('common.colDevice')}</th>
          <th>{$i18n.t('common.colIp')}</th>
          <th>{$i18n.t('account.signedInAt')}</th>
          <th class="pb-col-actions">{$i18n.t('common.colActions')}</th>
        </tr>
      {/snippet}
      {#each sessions as s (s.id)}
        <tr>
          <td>
            <div class="pb-person">
              <span class="pb-avatar" style="width:26px;height:26px;font-size:11px">
                <Icon name="monitor" size={14} />
              </span>
              <span>{s.deviceLabel === '' ? 'account.unknownDevice' : s.deviceLabel}</span>
              {#if s.current}
                <span class="pb-badge pb-badge--ok">{$i18n.t('account.currentSession')}</span>
              {/if}
            </div>
          </td>
          <td class="pb-mono pb-hint" style="font-size:12px">{s.ip === '' ? '—' : s.ip}</td>
          <td class="pb-mono pb-hint" style="font-size:11.5px">
            {s.createdAt === '' ? '—' : s.createdAt.slice(0, 19).replace('T', ' ')}
          </td>
          <td class="pb-col-actions">
            {#if s.current}
              <span class="pb-muted">—</span>
            {:else}
              <Button
                size="sm"
                variant="danger"
                disabled={busyId === s.id}
                onclick={() => void revoke(s.id)}
              >
                {$i18n.t('account.revokeAction')}
              </Button>
            {/if}
          </td>
        </tr>
      {/each}
    </Table>
  {/if}
</Card>

<!-- 安全能力（入口 + 真实状态说明） -->
<Card title={$i18n.t('account.securityTitle')}>
  <div class="pb-list">
    <div class="pb-list-row">
      <div class="pb-grow">
        <div class="pb-title">{$i18n.t('account.changePassword')}</div>
        <div class="pb-sub pb-mono">POST /api/iam/password/change</div>
      </div>
      <span class="pb-badge pb-badge--ok">{$i18n.t('account.available')}</span>
    </div>
    <div class="pb-list-row">
      <div class="pb-grow">
        <div class="pb-title">{$i18n.t('account.mfa')}</div>
        <div class="pb-sub pb-mono">POST /api/iam/mfa/enroll · /mfa/verify</div>
      </div>
      <span class="pb-badge pb-badge--neutral">{$i18n.t('account.needsInteractive')}</span>
    </div>
    <div class="pb-list-row">
      <div class="pb-grow">
        <div class="pb-title">{$i18n.t('account.sso')}</div>
        <div class="pb-sub pb-mono">GET /api/iam/sso/providers</div>
      </div>
      <span class="pb-badge pb-badge--ok">{$i18n.t('account.available')}</span>
    </div>
    <div class="pb-list-row">
      <div class="pb-grow">
        <div class="pb-title">{$i18n.t('account.grants')}</div>
        <div class="pb-sub pb-mono">GET /api/oauth/grants</div>
      </div>
      <span class="pb-badge pb-badge--ok">{$i18n.t('account.available')}</span>
    </div>
  </div>
</Card>
