<!--
  请假审批（业务模块页面，与原型 `data-view="leave"` 对齐）。

  ⚠️ **只换呈现，不换契约**：
  - 接口封装仍用 `modules/leave/frontend/lib/leave-api.ts` 的 4 个端点；
  - 审批**只走** `decideLeaveRequest`（`POST …/{id}/decide`）——
    页面里没有任何「改 status」的路径（D356 红线）；
  - 字段仍是 camelCase（契约 C13）。
-->
<script lang="ts">
  import { Button, Badge, Card, Table, Notice, Empty, Stat, Icon } from '@base/ui';
  import type { BadgeTone } from '@base/ui';
  import type { ApiClient } from '@base/sdk';
  import { i18nRuntime } from '../../lib/i18n';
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
  } from '../../../../../modules/leave/frontend/lib/leave-api';

  interface Props {
    readonly client: ApiClient;
    readonly userId: string;
    readonly permissions: readonly string[];
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  const canWrite = $derived(props.permissions.includes(LEAVE_PERMISSION_WRITE));
  const canApprove = $derived(props.permissions.includes(LEAVE_PERMISSION_APPROVE));

  let rows = $state<LeaveRequest[]>([]);
  let loading = $state(true);
  let loadError = $state('');
  let notice = $state<{ tone: 'ok' | 'info' | 'danger'; text: string } | null>(null);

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
    pending: 'warn',
    approved: 'ok',
    rejected: 'danger',
  };

  /** 请假天数（含首尾）。解析失败 → null。 */
  function daysBetween(startISO: string, endISO: string): number | null {
    const a = Date.parse(`${startISO}T00:00:00Z`);
    const b = Date.parse(`${endISO}T00:00:00Z`);
    if (Number.isNaN(a) || Number.isNaN(b) || b < a) return null;
    return Math.round((b - a) / 86_400_000) + 1;
  }

  async function reload(): Promise<void> {
    loading = true;
    loadError = '';
    try {
      rows = await listLeaveRequests(props.client);
    } catch (error) {
      loadError = error instanceof Error ? error.message : $i18n.t('err.leaveLoad');
      rows = [];
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void reload();
  });

  /** 有审批权限看全部，否则只看自己的。 */
  const visible = $derived(
    canApprove ? rows : rows.filter((row) => row.applicantId === props.userId),
  );

  const counts = $derived.by(() => {
    const base: Record<string, number> = { all: visible.length };
    for (const s of LEAVE_STATUSES) base[s] = visible.filter((r) => r.status === s).length;
    return base;
  });

  /** 我的统计（3 个卡）。 */
  const stats = $derived.by(() => {
    const mine = rows.filter((r) => r.applicantId === props.userId);
    const pending = visible.filter((r) => r.status === 'pending').length;
    const approvedDays = mine
      .filter((r) => r.status === 'approved')
      .reduce((sum, r) => sum + (daysBetween(r.startsOn, r.endsOn) ?? 0), 0);
    return {
      pending,
      mine: mine.length,
      drafts: mine.filter((r) => r.status === 'draft').length,
      approvedDays,
    };
  });

  const filtered = $derived.by(() => {
    const kw = keyword.trim().toLowerCase();
    let list = visible;
    if (filter !== 'all') list = list.filter((r) => r.status === filter);
    if (kw !== '') {
      list = list.filter(
        (r) => r.applicantId.toLowerCase().includes(kw) || r.reason.toLowerCase().includes(kw),
      );
    }
    const order: Record<LeaveStatus, number> = { pending: 0, draft: 1, approved: 2, rejected: 3 };
    return [...list].sort((a, b) => {
      const byStatus = order[a.status] - order[b.status];
      return byStatus !== 0 ? byStatus : b.startsOn.localeCompare(a.startsOn);
    });
  });

  function canSubmit(row: LeaveRequest): boolean {
    return row.status === 'draft' && row.applicantId === props.userId && canWrite;
  }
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
      notice = { tone: 'ok', text: $i18n.t('leave.savedDraft') };
      await reload();
    } catch (error) {
      formError = error instanceof Error ? error.message : $i18n.t('leave.createFailed');
    }
  }

  async function onSubmit(row: LeaveRequest): Promise<void> {
    try {
      await submitLeaveRequest(props.client, row.id);
      notice = { tone: 'ok', text: `${row.id} ${$i18n.t('leave.submitted')}` };
      await reload();
    } catch (error) {
      notice = { tone: 'danger', text: error instanceof Error ? error.message : $i18n.t('leave.submitFailed') };
    }
  }

  async function onDecide(row: LeaveRequest, decision: 'approve' | 'reject'): Promise<void> {
    try {
      await decideLeaveRequest(props.client, row.id, decision);
      notice = {
        tone: 'ok',
        text: `${$i18n.t(decision === 'approve' ? 'leave.approved' : 'leave.rejected')}（${row.id}）`,
      };
      await reload();
    } catch (error) {
      notice = { tone: 'danger', text: error instanceof Error ? error.message : $i18n.t('leave.decideFailed') };
    }
  }
</script>

<div class="pb-page-head">
  <div>
    <p class="pb-eyebrow">{$i18n.t('nav.groupBusiness')} · {$i18n.t('leave.approveShort')}</p>
    <h1>{$i18n.t('leave.pageTitle')}</h1>
    <p class="pb-page-sub">
      {$i18n.t('leave.summaryPrefix')} {counts.all} {$i18n.t('leave.summaryMid')} {stats.pending}
      {$i18n.t('leave.summaryTail')}
    </p>
  </div>
  <div class="pb-page-actions">
    <Button disabled={true} title={$i18n.t('roles.exportUnavailable')}>
      <Icon name="download" size={16} />
      {$i18n.t('leave.export')}
    </Button>
    {#if canWrite}
      <Button variant="primary" testid="leave-new" onclick={() => (formOpen = !formOpen)}>
        <Icon name="plus" size={16} />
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

<!-- 3 个统计卡（与原型同构） -->
<div class="pb-grid pb-grid--3 pb-section">
  <Stat
    label={$i18n.t('leave.statPending')}
    value={String(stats.pending)}
    accent
    testid="leave-stat-pending"
  >
    {#snippet note()}
      {stats.pending > 0 ? $i18n.t('leave.statPendingNote') : $i18n.t('leave.statPendingClear')}
    {/snippet}
  </Stat>
  <Stat label={$i18n.t('leave.statMine')} value={String(stats.mine)}>
    {#snippet note()}{stats.drafts} {$i18n.t('leave.statMineNote')}{/snippet}
  </Stat>
  <Stat label={$i18n.t('leave.statApproved')} value={String(stats.approvedDays)}>
    {#snippet note()}{$i18n.t('leave.statApprovedUnit')}{/snippet}
  </Stat>
</div>

<!-- 新建表单（内联） -->
{#if formOpen}
  <div class="pb-card" style="margin-bottom:16px">
    <div class="pb-card-head">
      <h3>{$i18n.t('leave.apply')}</h3>
      <Button size="sm" variant="ghost" onclick={() => (formOpen = false)}>
        {$i18n.t('common.collapse')}
      </Button>
    </div>
    <div class="pb-card-body">
      <p class="pb-hint" style="margin-bottom:12px">{$i18n.t('leave.formNote')}</p>
      <div class="pb-grid pb-grid--2">
        <div class="pb-field">
          <label for="f-start">{$i18n.t('leave.startDate')}<span class="pb-required">*</span></label>
          <input
            id="f-start"
            class="pb-input"
            class:pb-is-invalid={formError !== ''}
            type="date"
            bind:value={draftStartsOn}
            data-testid="leave-starts-on"
          />
        </div>
        <div class="pb-field">
          <label for="f-end">{$i18n.t('leave.endDate')}<span class="pb-required">*</span></label>
          <input
            id="f-end"
            class="pb-input"
            class:pb-is-invalid={formError !== ''}
            type="date"
            bind:value={draftEndsOn}
            data-testid="leave-ends-on"
          />
        </div>
      </div>
      <div class="pb-field" style="margin-top:12px">
        <label for="f-reason">{$i18n.t('leave.reason')}<span class="pb-required">*</span></label>
        <textarea
          id="f-reason"
          class="pb-input"
          maxlength="200"
          placeholder={$i18n.t('leave.reasonHint')}
          bind:value={draftReason}
          data-testid="leave-reason"
        ></textarea>
        <span class="pb-hint">{draftReason.length}/200</span>
      </div>
      {#if formError !== ''}
        <div class="pb-ferr" style="margin-top:8px">{formError}</div>
      {/if}
    </div>
    <div class="pb-card-foot">
      <span class="pb-hint">
        {#if daysBetween(draftStartsOn, draftEndsOn) !== null}
          {$i18n.t('leave.daysHint')} {daysBetween(draftStartsOn, draftEndsOn)} {$i18n.t('leave.daysUnit')}
        {:else}
          {$i18n.t('leave.daysPlaceholder')}
        {/if}
      </span>
      <span class="pb-grow"></span>
      <Button onclick={() => (formOpen = false)}>{$i18n.t('common.cancel')}</Button>
      <Button variant="primary" testid="leave-create" onclick={() => void onCreate()}>
        {$i18n.t('leave.saveDraft')}
      </Button>
    </div>
  </div>
{/if}

<Card>
  <div class="pb-toolbar">
    <div class="pb-seg" data-testid="leave-status-filter">
      <button type="button" aria-pressed={filter === 'all'} onclick={() => (filter = 'all')}>
        {$i18n.t('leave.filterAll')} <span class="pb-count">{counts.all}</span>
      </button>
      {#each LEAVE_STATUSES as status (status)}
        <button type="button" aria-pressed={filter === status} onclick={() => (filter = status)}>
          {LEAVE_STATUS_LABELS[status]} <span class="pb-count">{counts[status]}</span>
        </button>
      {/each}
    </div>
    <div class="pb-grow"></div>
    <div class="pb-toolbar-search">
      <Icon name="search" size={15} />
      <input type="search" placeholder={$i18n.t('leave.searchReason')} bind:value={keyword} />
    </div>
  </div>

  {#if loading}
    <div class="pb-empty">{$i18n.t('common.loading')}</div>
  {:else if filtered.length === 0}
    <Empty
      title={$i18n.t(filter === 'all' && keyword === '' ? 'leave.emptyTitle' : 'leave.noMatchTitle')}
      icon="calendar"
      testid="leave-empty"
    >
      {$i18n.t(filter === 'all' && keyword === '' ? 'leave.emptyHint' : 'leave.noMatchHint')}
    </Empty>
  {:else}
    <Table testid="leave-table">
      {#snippet head()}
        <tr>
          <th>{$i18n.t('leave.colApplicant')}</th>
          <th>{$i18n.t('leave.colReason')}</th>
          <th>{$i18n.t('leave.colRange')}</th>
          <th style="text-align:right">{$i18n.t('leave.colDays')}</th>
          <th>{$i18n.t('leave.colStatus')}</th>
          <th style="text-align:right">{$i18n.t('leave.colActions')}</th>
        </tr>
      {/snippet}
      {#each filtered as row (row.id)}
        <tr data-testid="leave-row" data-id={row.id}>
          <td>
            <div class="pb-person">
              <span class="pb-avatar">{row.applicantId.replace('u-', '').slice(0, 1).toUpperCase()}</span>
              <div>
                <div class="pb-title" style="font-weight:600">
                  {row.applicantId === props.userId ? $i18n.t('leave.me') : row.applicantId}
                </div>
                <div class="pb-hint" style="font-size:11px">{row.id}</div>
              </div>
            </div>
          </td>
          <td>
            <div class="pb-ellipsis" title={row.reason}>{row.reason}</div>
          </td>
          <td class="pb-nowrap">
            {row.startsOn}<span class="pb-muted"> → </span>{row.endsOn}
          </td>
          <td class="pb-num" style="text-align:right">
            {daysBetween(row.startsOn, row.endsOn) ?? '—'}
          </td>
          <td>
            <Badge tone={TONES[row.status]} testid="leave-status">
              {LEAVE_STATUS_LABELS[row.status]}
            </Badge>
          </td>
          <td style="text-align:right">
            <span class="pb-row" style="gap:4px;justify-content:flex-end">
              {#if canSubmit(row)}
                <Button size="sm" variant="soft" testid="leave-submit" onclick={() => void onSubmit(row)}>
                  {$i18n.t('leave.submit')}
                </Button>
              {/if}
              {#if canDecide(row)}
                <Button size="sm" variant="primary" testid="leave-approve" onclick={() => void onDecide(row, 'approve')}>
                  {$i18n.t('leave.approve')}
                </Button>
                <Button size="sm" variant="danger" testid="leave-reject" onclick={() => void onDecide(row, 'reject')}>
                  {$i18n.t('leave.decline')}
                </Button>
              {/if}
              {#if !canSubmit(row) && !canDecide(row)}
                <span class="pb-muted">—</span>
              {/if}
            </span>
          </td>
        </tr>
      {/each}
    </Table>
  {/if}
</Card>
