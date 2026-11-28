<!--
  请假审批页（REQ-020 · D356）—— UI 重构版。

  ⚠️ **只换呈现，不换契约**：
  - 接口封装仍用 `modules/leave/frontend/lib/leave-api.ts`（4 个端点，一行没改）；
  - 审批**只走** `decideLeaveRequest`（`POST …/{id}/decide`），
    页面里没有任何「改 status」的路径（D356 红线）；
  - 字段仍是 camelCase（契约 C13）。

  与旧版的差别只在视觉与信息组织：状态过滤、搜索、天数计算、内联表单。
-->
<script lang="ts">
  import { Button } from '@base/ui';
  import { Badge } from '@base/ui';
  import { Table } from '@base/ui';
  import { Notice } from '@base/ui';
  import { Empty } from '@base/ui';
  import type { BadgeTone } from '@base/ui';
  import type { ApiClient } from '@base/sdk';
  import { i18nRuntime } from '../lib/i18n';
  import {
    createLeaveRequest,
    decideLeaveRequest,
    listLeaveRequests,
    submitLeaveRequest,
    validateNewLeave,
    LEAVE_PERMISSION_APPROVE,
    LEAVE_PERMISSION_WRITE,
    LEAVE_STATUSES,
    LEAVE_STATUS_LABELS,
    type LeaveRequest,
    type LeaveStatus,
  } from '../../../../modules/leave/frontend/lib/leave-api';

  interface Props {
    readonly client: ApiClient;
    /** 当前用户 id（判断「是不是我的草稿」）。 */
    readonly userId: string;
    /** 当前用户持有的权限点。 */
    readonly permissions: readonly string[];
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  const canWrite = $derived(props.permissions.includes(LEAVE_PERMISSION_WRITE));
  const canApprove = $derived(props.permissions.includes(LEAVE_PERMISSION_APPROVE));

  let rows = $state<LeaveRequest[]>([]);
  let loading = $state(true);
  let loadError = $state('');
  let notice = $state<{ tone: 'info' | 'success' | 'danger'; text: string } | null>(null);

  let filter = $state<'all' | LeaveStatus>('all');
  let keyword = $state('');

  let formOpen = $state(false);
  let draftStartsOn = $state('');
  let draftEndsOn = $state('');
  let draftReason = $state('');
  let formError = $state('');

  /** 状态 → 徽章色调。 */
  const TONES: Record<LeaveStatus, BadgeTone> = {
    draft: 'neutral',
    pending: 'info',
    approved: 'success',
    rejected: 'danger',
  };

  /** 请假天数（含首尾）。解析失败 → null（不显示假数字）。 */
  function daysBetween(startISO: string, endISO: string): number | null {
    const a = Date.parse(`${startISO}T00:00:00Z`);
    const b = Date.parse(`${endISO}T00:00:00Z`);
    if (Number.isNaN(a) || Number.isNaN(b) || b < a) {
      return null;
    }
    return Math.round((b - a) / 86_400_000) + 1;
  }

  async function reload(): Promise<void> {
    loading = true;
    loadError = '';
    try {
      rows = await listLeaveRequests(props.client);
    } catch (error) {
      loadError = error instanceof Error ? error.message : $i18n.t('common.leaveLoadFailed');
      rows = [];
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void reload();
  });

  /** 我能看到的行：有审批权限 → 全部；否则只看自己的。 */
  const visible = $derived(
    canApprove ? rows : rows.filter((row) => row.applicantId === props.userId),
  );

  const counts = $derived.by(() => {
    const base: Record<string, number> = { all: visible.length };
    for (const status of LEAVE_STATUSES) {
      base[status] = visible.filter((row) => row.status === status).length;
    }
    return base;
  });

  const filtered = $derived.by(() => {
    const kw = keyword.trim().toLowerCase();
    let list = visible;
    if (filter !== 'all') {
      list = list.filter((row) => row.status === filter);
    }
    if (kw !== '') {
      list = list.filter(
        (row) =>
          row.applicantId.toLowerCase().includes(kw) || row.reason.toLowerCase().includes(kw),
      );
    }
    // 待审批在前，再按创建时间倒序（approve/reject 是终态，沉底）。
    const order: Record<LeaveStatus, number> = { pending: 0, draft: 1, approved: 2, rejected: 3 };
    return [...list].sort((a, b) => {
      const byStatus = order[a.status] - order[b.status];
      return byStatus !== 0 ? byStatus : b.startsOn.localeCompare(a.startsOn);
    });
  });

  /** 这一行能否「提交」（草稿 + 是我的 + 有写权限）。 */
  function canSubmit(row: LeaveRequest): boolean {
    return row.status === 'draft' && row.applicantId === props.userId && canWrite;
  }

  /** 这一行能否「审批」（待审批 + 有审批权限）。 */
  function canDecide(row: LeaveRequest): boolean {
    return row.status === 'pending' && canApprove;
  }

  async function onCreate(): Promise<void> {
    formError = '';
    const input = { startsOn: draftStartsOn, endsOn: draftEndsOn, reason: draftReason };
    const problem = validateNewLeave(input);
    if (problem !== '') {
      formError = problem;
      return;
    }
    try {
      await createLeaveRequest(props.client, input);
      formOpen = false;
      draftStartsOn = '';
      draftEndsOn = '';
      draftReason = '';
      notice = { tone: 'success', text: $i18n.t('leave.savedDraft') };
      await reload();
    } catch (error) {
      formError = error instanceof Error ? error.message : $i18n.t('leave.createFailed');
    }
  }

  async function onSubmit(row: LeaveRequest): Promise<void> {
    try {
      await submitLeaveRequest(props.client, row.id);
      notice = { tone: 'success', text: `${row.id} ${$i18n.t('leave.submitted')}` };
      await reload();
    } catch (error) {
      notice = { tone: 'danger', text: error instanceof Error ? error.message : $i18n.t('leave.submitFailed') };
    }
  }

  async function onDecide(row: LeaveRequest, decision: 'approve' | 'reject'): Promise<void> {
    try {
      await decideLeaveRequest(props.client, row.id, decision);
      notice = {
        tone: 'success',
        text: `${$i18n.t(decision === 'approve' ? 'leave.approved' : 'leave.rejected')}（${row.id}）`,
      };
      await reload();
    } catch (error) {
      notice = { tone: 'danger', text: error instanceof Error ? error.message : $i18n.t('leave.decideFailed') };
    }
  }
</script>

<div class="base-ui-pagehead">
  <div>
    <h1>{$i18n.t('leave.pageTitle')}</h1>
    <p>{$i18n.t(canApprove ? 'leave.approveDesc' : 'leave.applyDesc')}</p>
  </div>
  <div class="base-ui-pagehead-actions">
    <Button onclick={() => void reload()}>{$i18n.t('leave.pageTitle')}</Button>
    {#if canWrite}
      <Button variant="primary" testid="leave-new" onclick={() => (formOpen = !formOpen)}>
        {$i18n.t('leave.apply')}
      </Button>
    {/if}
  </div>
</div>

{#if notice}
  <Notice tone={notice.tone} ondismiss={() => (notice = null)}>{notice.text}</Notice>
{/if}
{#if loadError !== ''}
  <Notice tone="danger">{loadError}</Notice>
{/if}

{#if formOpen}
  <div class="base-ui-panel">
    <div class="base-ui-panel-head">
      <span class="base-ui-panel-title">{$i18n.t('leave.apply')}</span>
      <span class="base-ui-hint">{$i18n.t('leave.formNote')}</span>
      <span class="base-ui-panel-close">
        <Button size="sm" variant="ghost" onclick={() => (formOpen = false)}>{$i18n.t('common.collapse')}</Button>
      </span>
    </div>
    <div class="base-ui-panel-body">
      <div class="base-ui-form-grid">
        <div class="base-ui-field">
          <label for="f-start">{$i18n.t('leave.startDate')}<span class="base-ui-required">*</span></label>
          <input
            id="f-start"
            class="base-ui-input"
            class:base-ui-input--error={formError !== ''}
            type="date"
            bind:value={draftStartsOn}
            data-testid="leave-starts-on"
          />
        </div>
        <div class="base-ui-field">
          <label for="f-end">{$i18n.t('leave.endDate')}<span class="base-ui-required">*</span></label>
          <input
            id="f-end"
            class="base-ui-input"
            class:base-ui-input--error={formError !== ''}
            type="date"
            bind:value={draftEndsOn}
            data-testid="leave-ends-on"
          />
        </div>
        <div class="base-ui-field base-ui-field--full">
          <label for="f-reason">{$i18n.t('leave.reason')}<span class="base-ui-required">*</span></label>
          <textarea
            id="f-reason"
            class="base-ui-input"
            maxlength="200"
            placeholder={$i18n.t('leave.reasonHint')}
            bind:value={draftReason}
            data-testid="leave-reason"
          ></textarea>
          <span class="base-ui-hint">{draftReason.length}/200</span>
        </div>
      </div>
      {#if formError !== ''}
        <div class="base-ui-ferr" style="margin-top:8px">{formError}</div>
      {/if}
    </div>
    <div class="base-ui-panel-foot">
      <span class="base-ui-hint">
        {#if daysBetween(draftStartsOn, draftEndsOn) !== null}
          {$i18n.t('leave.daysHint')} {daysBetween(draftStartsOn, draftEndsOn)} {$i18n.t('leave.daysUnit')}
        {:else}
          {$i18n.t('leave.daysPlaceholder')}
        {/if}
      </span>
      <div class="base-ui-panel-foot-right">
        <Button onclick={() => (formOpen = false)}>{$i18n.t('common.cancel')}</Button>
        <Button variant="primary" testid="leave-create" onclick={() => void onCreate()}>
          {$i18n.t('leave.saveDraft')}
        </Button>
      </div>
    </div>
  </div>
{/if}

<div class="base-ui-toolbar">
  <div class="base-ui-seg" data-testid="leave-status-filter">
    <button type="button" aria-pressed={filter === 'all'} onclick={() => (filter = 'all')}>
      {$i18n.t('leave.filterAll')} <span class="base-ui-seg-count">({counts.all})</span>
    </button>
    {#each LEAVE_STATUSES as status (status)}
      <button type="button" aria-pressed={filter === status} onclick={() => (filter = status)}>
        {LEAVE_STATUS_LABELS[status]} <span class="base-ui-seg-count">({counts[status]})</span>
      </button>
    {/each}
  </div>
  <div class="base-ui-search">
    <span class="base-ui-search-icon">
      <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor"
           stroke-width="2"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/></svg>
    </span>
    <input type="search" placeholder={$i18n.t('leave.searchReason')} bind:value={keyword} />
  </div>
</div>

{#if loading}
  <div class="base-ui-table-wrap">
    <div class="base-ui-empty">{$i18n.t('common.loading')}</div>
  </div>
{:else if filtered.length === 0}
  <div class="base-ui-table-wrap">
    <Empty
      title={$i18n.t(filter === 'all' && keyword === '' ? 'leave.emptyTitle' : 'leave.noMatchTitle')}
      testid="leave-empty"
    >
      {$i18n.t(filter === 'all' && keyword === '' ? 'leave.emptyHint' : 'leave.noMatchHint')}
    </Empty>
  </div>
{:else}
  <Table testid="leave-table">
    {#snippet head()}
      <tr>
        <th>{$i18n.t('leave.colApplicant')}</th>
        <th>{$i18n.t('leave.colRange')}</th>
        <th>{$i18n.t('leave.colDays')}</th>
        <th>{$i18n.t('leave.colReason')}</th>
        <th>{$i18n.t('leave.colStatus')}</th>
        <th class="base-ui-col-actions">{$i18n.t('leave.colActions')}</th>
      </tr>
    {/snippet}
    {#each filtered as row (row.id)}
      <tr data-testid="leave-row" data-id={row.id}>
        <td class="base-ui-person">
          <span class="base-ui-avatar">{row.applicantId.replace('u-', '').slice(0, 1).toUpperCase()}</span>
          <span class="base-ui-mono">{row.applicantId}</span>
        </td>
        <td class="base-ui-num base-ui-nowrap">
          {row.startsOn}<span class="base-ui-muted"> → </span>{row.endsOn}
        </td>
        <td class="base-ui-num base-ui-nowrap">
          {daysBetween(row.startsOn, row.endsOn) ?? '—'}{#if daysBetween(row.startsOn, row.endsOn) !== null} {$i18n.t('leave.daysShort')}{/if}
        </td>
        <td><div class="base-ui-ellipsis" title={row.reason}>{row.reason}</div></td>
        <td>
          <Badge tone={TONES[row.status]} testid="leave-status">
            {LEAVE_STATUS_LABELS[row.status]}
          </Badge>
        </td>
        <td class="base-ui-col-actions">
          <span class="base-ui-row-actions">
            {#if canSubmit(row)}
              <Button size="sm" testid="leave-submit" onclick={() => void onSubmit(row)}>
                {$i18n.t('leave.submit')}
              </Button>
            {/if}
            {#if canDecide(row)}
              <Button
                size="sm"
                testid="leave-approve"
                onclick={() => void onDecide(row, 'approve')}
              >
                {$i18n.t('leave.approve')}
              </Button>
              <Button
                size="sm"
                variant="danger"
                testid="leave-reject"
                onclick={() => void onDecide(row, 'reject')}
              >
                {$i18n.t('leave.decline')}
              </Button>
            {/if}
            {#if !canSubmit(row) && !canDecide(row)}
              <span class="base-ui-muted">—</span>
            {/if}
          </span>
        </td>
      </tr>
    {/each}
  </Table>
{/if}
