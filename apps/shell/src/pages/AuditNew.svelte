<!--
  审计日志页（REQ-014 / 新壳版）。

  数据来自 `GET /api/audit/events`（游标分页，服务端过滤）。
  ⚠️ 过滤是**服务端**做的：每次改过滤条件都重新发请求，
  不在前端筛已拉到的那一页 —— 否则用户会以为「没有数据」。
-->
<script lang="ts">
  import { Button, Table, Notice, Empty } from '@base/ui';
  import type { ApiClient } from '@base/sdk';
  import { i18nRuntime } from '../lib/i18n';
  import {
    formatAuditTimestamp,
    loadAuditEvents,
    newAuditCursorStack,
    popAuditCursor,
    pushAuditCursor,
    type AuditCursorStack,
    type AuditEvent,
  } from '../lib/audit-api';

  interface Props {
    readonly client: ApiClient;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  const PAGE_SIZE = 20;

  let items = $state<readonly AuditEvent[]>([]);
  let total = $state(0);
  let loading = $state(true);
  let failure = $state('');
  let stack = $state<AuditCursorStack>(newAuditCursorStack());
  let nextCursor = $state<string | null>(null);

  let actorId = $state('');
  let action = $state('');

  async function fetchPage(cursorStack: AuditCursorStack): Promise<void> {
    loading = true;
    failure = '';
    try {
      const cursor = cursorStack.length > 0 ? (cursorStack[cursorStack.length - 1] ?? undefined) : undefined;
      const page = await loadAuditEvents(props.client, {
        limit: PAGE_SIZE,
        // ⚠️ `AuditQuery.cursor` 是 `string | undefined`（不是 null），
        // 传 null 会类型报错。
        ...(cursor === undefined ? {} : { cursor }),
        filters: [
          ...(actorId.trim() === ''
            ? []
            : [{ field: 'actorId' as const, op: 'eq' as const, value: actorId.trim() }]),
          ...(action.trim() === ''
            ? []
            : [{ field: 'action' as const, op: 'eq' as const, value: action.trim() }]),
        ],
      });
      items = page.items;
      total = page.total;
      nextCursor = page.nextCursor;
    } catch (error) {
      failure = error instanceof Error ? error.message : $i18n.t('audit.loadFailed');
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

  function applyFilter(): void {
    stack = newAuditCursorStack();
    void fetchPage(stack);
  }

  function next(): void {
    if (nextCursor === null) {
      return;
    }
    stack = pushAuditCursor(stack, nextCursor);
    void fetchPage(stack);
  }

  function prev(): void {
    if (stack.length === 0) {
      return;
    }
    stack = popAuditCursor(stack);
    void fetchPage(stack);
  }
</script>

<div class="base-ui-pagehead">
  <div>
    <h1>{$i18n.t('audit.pageTitle')}</h1>
    <p>{$i18n.t('audit.pageDesc')}</p>
  </div>
  <div class="base-ui-pagehead-actions">
    <Button onclick={() => void fetchPage(stack)}>{$i18n.t('common.refresh')}</Button>
  </div>
</div>

{#if failure !== ''}
  <Notice tone="danger">{failure}</Notice>
{/if}

<div class="base-ui-toolbar">
  <div class="base-ui-field" style="flex-direction:row;align-items:center;gap:6px">
    <label for="f-actor" class="base-ui-hint">{$i18n.t('common.auditActor')}</label>
    <input id="f-actor" class="base-ui-input" style="width:150px" bind:value={actorId}
           placeholder="u-lina" />
  </div>
  <div class="base-ui-field" style="flex-direction:row;align-items:center;gap:6px">
    <label for="f-action" class="base-ui-hint">{$i18n.t('common.auditAction')}</label>
    <input id="f-action" class="base-ui-input" style="width:210px" bind:value={action}
           placeholder="leave.request.approved" />
  </div>
  <Button size="sm" variant="primary" onclick={applyFilter}>{$i18n.t('common.auditApplyFilter')}</Button>
  <Button size="sm" variant="ghost" onclick={() => { actorId = ''; action = ''; applyFilter(); }}>
    {$i18n.t('common.auditResetFilter')}
  </Button>
  <span class="base-ui-hint" style="margin-left:auto">
    {$i18n.t('common.auditTotal')} {total}
  </span>
</div>

{#if loading}
  <div class="base-ui-table-wrap"><div class="base-ui-empty">{$i18n.t('common.loading')}</div></div>
{:else if items.length === 0}
  <div class="base-ui-table-wrap">
    <Empty title={$i18n.t('common.auditEmpty')} />
  </div>
{:else}
  <Table testid="audit-table">
    {#snippet head()}
      <tr>
        <th>{$i18n.t('common.auditTime')}</th>
        <th>{$i18n.t('common.auditAction')}</th>
        <th>{$i18n.t('common.auditActor')}</th>
        <th>{$i18n.t('common.auditObject')}</th>
        <th>{$i18n.t('common.auditIp')}</th>
        <th>Hash</th>
      </tr>
    {/snippet}
    {#each items as event (event.id)}
      <tr>
        <td class="base-ui-num base-ui-nowrap">
          {formatAuditTimestamp(event.createdAt, (value) => value)}
        </td>
        <td><span class="base-ui-tag">{event.action}</span></td>
        <td class="base-ui-person">
          <span class="base-ui-avatar">{event.actorId.replace('u-', '').slice(0, 1).toUpperCase() || '?'}</span>
          <span class="base-ui-mono">{event.actorId === '' ? '—' : event.actorId}</span>
        </td>
        <td>
          <span class="base-ui-mono" style="color:var(--ui-fg-2)">{event.objectType}</span>
          {#if event.objectId !== ''}
            <span class="base-ui-hint base-ui-mono"> / {event.objectId}</span>
          {/if}
        </td>
        <td class="base-ui-mono" style="color:var(--ui-fg-3)">{event.ip === '' ? '—' : event.ip}</td>
        <td class="base-ui-mono" style="color:var(--ui-fg-3);font-size:11px">
          {event.hash.slice(0, 6)}…{event.hash.slice(-4)}
        </td>
      </tr>
    {/each}
  </Table>

  <div class="base-ui-pager">
    <span>{$i18n.t('common.auditPageIndicator')} {stack.length + 1}</span>
    <span class="base-ui-pager-spacer"></span>
    <Button size="sm" disabled={stack.length === 0} onclick={prev}>
      {$i18n.t('common.previousPage')}
    </Button>
    <Button size="sm" disabled={nextCursor === null} onclick={next}>
      {$i18n.t('common.nextPage')}
    </Button>
  </div>
{/if}
