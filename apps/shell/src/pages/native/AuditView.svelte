<!--
  审计日志（平台原生，与原型 `data-view="audit"` 对齐）。

  数据：`GET /api/audit/events`（游标分页 + 服务端过滤）。
  「链校验」`GET /api/audit/verify` 需要 `audit:verify:run`，无权限时按钮禁用。
-->
<script lang="ts">
  import { i18nRuntime } from '../../lib/i18n';
  import { Button, Card, Table, Notice, Empty, Icon } from '@base/ui';
  import type { ApiClient } from '@base/sdk';
  import {
    formatAuditTimestamp,
    loadAuditEvents,
    newAuditCursorStack,
    popAuditCursor,
    pushAuditCursor,
    type AuditCursorStack,
    type AuditEvent,
  } from '../../lib/audit-api';

  interface Props {
    readonly client: ApiClient;
    /** 能否校验链（`audit:verify:run`）。 */
    readonly canVerify: boolean;
    /** 能否归档（`audit:archive:run`）。 */
    readonly canArchive: boolean;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  const PAGE_SIZE = 20;

  /** 事件分类（按 action 前缀归组，供 chips 过滤）。 */
  const CATEGORIES: readonly { key: string; labelKey: string; prefix: string | null }[] = [
    { key: 'all', labelKey: 'audit.catAll', prefix: null },
    { key: 'auth', labelKey: 'audit.catAuth', prefix: 'auth.' },
    { key: 'iam', labelKey: 'audit.catIam', prefix: 'iam.' },
    { key: 'rbac', labelKey: 'audit.catRbac', prefix: 'rbac.' },
    { key: 'org', labelKey: 'audit.catOrg', prefix: 'org.' },
    { key: 'leave', labelKey: 'audit.catLeave', prefix: 'leave.' },
  ];

  let items = $state<readonly AuditEvent[]>([]);
  let total = $state(0);
  let loading = $state(true);
  let failure = $state('');
  let stack = $state<AuditCursorStack>(newAuditCursorStack());
  let nextCursor = $state<string | null>(null);
  let category = $state('all');
  let keyword = $state('');
  let verifyNotice = $state<{ tone: 'ok' | 'danger'; text: string } | null>(null);

  async function fetchPage(cursorStack: AuditCursorStack): Promise<void> {
    loading = true;
    failure = '';
    try {
      const cursor =
        cursorStack.length > 0 ? (cursorStack[cursorStack.length - 1] ?? undefined) : undefined;
      const cat = CATEGORIES.find((c) => c.key === category);
      const kw = keyword.trim();
      const page = await loadAuditEvents(props.client, {
        limit: PAGE_SIZE,
        ...(cursor === undefined ? {} : { cursor }),
        filters: [
          ...(cat?.prefix == null
            ? []
            : [{ field: 'action' as const, op: 'contains' as const, value: cat.prefix }]),
          ...(kw === '' ? [] : [{ field: 'actorId' as const, op: 'eq' as const, value: kw }]),
        ],
      });
      items = page.items;
      total = page.total;
      nextCursor = page.nextCursor;
    } catch (error) {
      failure = error instanceof Error ? error.message : $i18n.t('err.auditLoad');
      items = [];
      total = 0;
      nextCursor = null;
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void fetchPage(stack);
  });

  function reset(): void {
    stack = newAuditCursorStack();
    void fetchPage(stack);
  }

  /** 链校验（`GET /api/audit/verify`）。 */
  /** 归档：POST /api/audit/archive。 */
  async function runArchive(): Promise<void> {
    verifyNotice = null;
    try {
      const result = await props.client.request<{ moved?: number }>({
        path: '/api/audit/archive',
        method: 'POST',
      });
      verifyNotice = {
        tone: 'ok',
        text: $i18n.t('audit.archivedCount', { count: result?.moved ?? 0 }),
      };
      reset();
    } catch (error) {
      verifyNotice = {
        tone: 'danger',
        text: error instanceof Error ? error.message : $i18n.t('audit.loadFailed'),
      };
    }
  }

  async function verifyChain(): Promise<void> {
    verifyNotice = null;
    try {
      const result = await props.client.get<{ ok?: boolean; checked?: number }>(
        '/api/audit/verify',
      );
      verifyNotice = {
        tone: result?.ok === false ? 'danger' : 'ok',
        text:
          result?.ok === false
            ? $i18n.t('audit.verifyBroken')
            : typeof result?.checked === 'number'
              ? `${$i18n.t('audit.verifyOk')} (${result.checked})`
              : $i18n.t('audit.verifyOk'),
      };
    } catch (error) {
      verifyNotice = {
        tone: 'danger',
        text: error instanceof Error ? error.message : $i18n.t('err.verifyFailed'),
      };
    }
  }
</script>

<div class="pb-page-head">
  <div>
    <p class="pb-eyebrow">{$i18n.t('nav.groupGovernance')}</p>
    <h1>{$i18n.t('nav.audit')}</h1>
    <p class="pb-page-sub">{$i18n.t('audit.pageDesc')}</p>
  </div>
  <div class="pb-page-actions">
    <Button
      disabled={!props.canArchive}
      title={props.canArchive ? '' : $i18n.t('audit.needArchivePerm')}
      onclick={() => void runArchive()}
    >
      <Icon name="folder" size={16} />
      {$i18n.t('audit.archive')}
    </Button>
    <Button
      variant="primary"
      disabled={!props.canVerify}
      title={props.canVerify ? '' : $i18n.t('audit.needVerifyPerm')}
      onclick={() => void verifyChain()}
    >
      <Icon name="shield" size={16} />
      {$i18n.t('audit.verifyNow')}
    </Button>
  </div>
</div>

{#if verifyNotice}
  <Notice tone={verifyNotice.tone} ondismiss={() => (verifyNotice = null)}>
    {verifyNotice.text}
  </Notice>
{/if}
{#if failure !== ''}
  <Notice tone="danger">{failure}</Notice>
{/if}

<!-- 链状态条 -->
<Card>
  <div class="pb-row" style="gap:14px;flex-wrap:wrap">
    <div class="pb-app-icon" style="background:var(--ui-ok-soft);color:var(--ui-ok)">
      <Icon name="shield" size={19} />
    </div>
    <div class="pb-grow">
      <div class="pb-row" style="gap:8px">
        <strong>{$i18n.t('audit.chainTitle')}</strong>
        <span class="pb-badge pb-badge--ok">{total} {$i18n.t('audit.eventCountSuffix')}</span>
      </div>
      <div class="pb-small pb-muted">
        {#if props.canVerify}
          {$i18n.t('audit.verifyHint')}
        {:else}
          {$i18n.t('audit.needVerifyHint')}
        {/if}
      </div>
    </div>
  </div>
</Card>

<Card>
  <div class="pb-toolbar">
    <div class="pb-chips">
      {#each CATEGORIES as cat (cat.key)}
        <button
          class="pb-chip"
          class:pb-is-active={category === cat.key}
          type="button"
          onclick={() => {
            category = cat.key;
            reset();
          }}
        >
          {$i18n.t(cat.labelKey)}
        </button>
      {/each}
    </div>
    <div class="pb-grow"></div>
    <div class="pb-toolbar-search">
      <Icon name="search" size={15} />
      <input
        type="search"
        placeholder={$i18n.t('audit.actorPlaceholder')}
        bind:value={keyword}
        onchange={reset}
      />
    </div>
    <span class="pb-hint">{$i18n.t('common.totalItems')} {total}</span>
  </div>

  {#if loading}
    <div class="pb-empty">{$i18n.t('common.loading')}</div>
  {:else if items.length === 0}
    <Empty title={$i18n.t('audit.noMatch')} icon="receipt">
      {$i18n.t('common.tryAnother')}
    </Empty>
  {:else}
    <Table testid="audit-table">
      {#snippet head()}
        <tr>
          <th>{$i18n.t('common.colTime')}</th>
          <th>{$i18n.t('audit.actions')}</th>
          <th>{$i18n.t('audit.colActor')}</th>
          <th>{$i18n.t('common.colObject')}</th>
          <th>{$i18n.t('common.colIp')}</th>
          <th>{$i18n.t('audit.hash')}</th>
        </tr>
      {/snippet}
      {#each items as event (event.id)}
        <tr>
          <td class="pb-num pb-nowrap" style="font-size:12.5px">
            {formatAuditTimestamp(event.createdAt, (v) => v)}
          </td>
          <td><span class="pb-tag">{event.action}</span></td>
          <td>
            <div class="pb-row" style="gap:7px">
              <span class="pb-avatar" style="width:24px;height:24px;font-size:11px">
                {event.actorId.replace('u-', '').slice(0, 1).toUpperCase() || '?'}
              </span>
              <span class="pb-mono" style="font-size:12px">
                {event.actorId === '' ? '—' : event.actorId}
              </span>
            </div>
          </td>
          <td>
            <span class="pb-mono" style="font-size:12px;color:var(--ui-ink-2)">
              {event.objectType}
            </span>
            {#if event.objectId !== ''}
              <div class="pb-hint pb-mono" style="font-size:11px">{event.objectId}</div>
            {/if}
          </td>
          <td class="pb-mono pb-hint" style="font-size:12px">
            {event.ip === '' ? '—' : event.ip}
          </td>
          <td class="pb-mono" style="font-size:11px;color:var(--ui-ink-3)">
            {event.hash.slice(0, 6)}…{event.hash.slice(-4)}
          </td>
        </tr>
      {/each}
    </Table>

    <div class="pb-pager">
      <span class="pb-hint">{$i18n.t('audit.pageLabel')} {stack.length + 1} {$i18n.t('audit.pageSuffix')}</span>
      <span class="pb-grow"></span>
      <Button
        size="sm"
        disabled={stack.length === 0}
        onclick={() => {
          stack = popAuditCursor(stack);
          void fetchPage(stack);
        }}
      >
        {$i18n.t('common.previousPage')}
      </Button>
      <Button
        size="sm"
        disabled={nextCursor === null}
        onclick={() => {
          if (nextCursor === null) return;
          stack = pushAuditCursor(stack, nextCursor);
          void fetchPage(stack);
        }}
      >
        {$i18n.t('common.nextPage')}
      </Button>
    </div>
  {/if}
</Card>
