<!--
  我的待办（平台原生，与原型 `data-view="inbox"` 对齐）。

  # 数据来源（两个真实接口）
  - 待审批的请假单 → `GET /api/leave/requests`（筛 `pending`）
  - 未读通知       → 平台**没有未读计数/未读列表接口** → 该栏如实说明

  ⚠️ 不做「SLA 剩余时间」那种倒计时：后端没有 SLA 字段，编不出来。
-->
<script lang="ts">
  import { Button, Badge, Card, Notice, Empty, Icon } from '@base/ui';
  import type { ApiClient } from '@base/sdk';
  import { i18nRuntime } from '../../lib/i18n';
  import {
    decideLeaveRequest,
    listLeaveRequests,
    LEAVE_PERMISSION_APPROVE,
    type LeaveRequest,
  } from '../../../../../modules/leave/frontend/lib/leave-api';

  interface Props {
    readonly client: ApiClient;
    readonly userId: string;
    readonly permissions: readonly string[];
    readonly onNavigate: (id: string) => void;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  const canApprove = $derived(props.permissions.includes(LEAVE_PERMISSION_APPROVE));

  let pending = $state<readonly LeaveRequest[]>([]);
  let loading = $state(true);
  let failure = $state('');
  let notice = $state<{ tone: 'ok' | 'danger'; text: string } | null>(null);
  let filter = $state<'all' | 'approval'>('all');

  async function reload(): Promise<void> {
    loading = true;
    failure = '';
    try {
      const all = await listLeaveRequests(props.client);
      pending = all.filter((r) => r.status === 'pending');
    } catch (error) {
      failure = error instanceof Error ? error.message : $i18n.t('err.leaveLoad');
      pending = [];
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void reload();
  });

  async function approve(row: LeaveRequest): Promise<void> {
    try {
      await decideLeaveRequest(props.client, row.id, 'approve');
      notice = { tone: 'ok', text: `${row.id} ${$i18n.t('leave.approved')}` };
      await reload();
    } catch (error) {
      notice = { tone: 'danger', text: error instanceof Error ? error.message : $i18n.t('leave.decideFailed') };
    }
  }

  /** 天数（含首尾）。 */
  function days(r: LeaveRequest): number | null {
    const a = Date.parse(`${r.startsOn}T00:00:00Z`);
    const b = Date.parse(`${r.endsOn}T00:00:00Z`);
    if (Number.isNaN(a) || Number.isNaN(b) || b < a) return null;
    return Math.round((b - a) / 86_400_000) + 1;
  }
</script>

<div class="pb-page-head">
  <div>
    <p class="pb-eyebrow">{$i18n.t('nav.groupOverview')}</p>
    <h1>{$i18n.t('nav.inbox')}</h1>
    <p class="pb-page-sub">{$i18n.t('inbox.pageDesc')}</p>
  </div>
  <div class="pb-page-actions">
    <div class="pb-seg">
      <button type="button" aria-pressed={filter === 'all'} onclick={() => (filter = 'all')}>
        {$i18n.t('notify.chAll')} <span class="pb-count">{pending.length}</span>
      </button>
      <button type="button" aria-pressed={filter === 'approval'} onclick={() => (filter = 'approval')}>
        {$i18n.t('inbox.tabApproval')} <span class="pb-count">{pending.length}</span>
      </button>
    </div>
  </div>
</div>

{#if notice}
  <Notice tone={notice.tone} ondismiss={() => (notice = null)}>{notice.text}</Notice>
{/if}
{#if failure !== ''}
  <Notice tone="danger">{failure}</Notice>
{/if}

<!-- 审批请求 -->
<Card title={$i18n.t('inbox.approvalTitle')}>
  {#snippet actions()}
    <span class="pb-small pb-muted">
      {canApprove ? $i18n.t('inbox.approvalHint') : $i18n.t('inbox.noApprovePerm')}
    </span>
  {/snippet}

  {#if loading}
    <div class="pb-empty">{$i18n.t('common.loading')}</div>
  {:else if pending.length === 0}
    <Empty title={$i18n.t('inbox.emptyApproval')} icon="inbox">
      {$i18n.t('inbox.emptyApprovalHint')}
    </Empty>
  {:else}
    <div class="pb-list">
      {#each pending as row (row.id)}
        <div class="pb-list-row" style="padding:14px 8px" data-testid="inbox-row">
          <span class="pb-avatar">{row.applicantId.replace('u-', '').slice(0, 1).toUpperCase()}</span>
          <div class="pb-grow">
            <div class="pb-title" style="font-weight:600">
              {row.applicantId} · {$i18n.t('inbox.leaveDays')} {days(row) ?? '—'} {$i18n.t('leave.daysShort')}
              <Badge tone="warn">{$i18n.t('inbox.pending')}</Badge>
            </div>
            <div class="pb-sub">
              {row.startsOn} → {row.endsOn} · 「{row.reason}」
            </div>
          </div>
          <Button size="sm" onclick={() => props.onNavigate('leave')}>
            {$i18n.t('workbench.view')}
          </Button>
          {#if canApprove}
            <Button size="sm" variant="primary" onclick={() => void approve(row)}>
              {$i18n.t('leave.approve')}
            </Button>
          {/if}
        </div>
      {/each}
    </div>
  {/if}
</Card>

<!-- 通知（无接口，如实说明） -->
<Card title={$i18n.t('inbox.notifyTitle')}>
  {#snippet actions()}
    <Icon name="bell" size={15} />
  {/snippet}
  <Empty testid="inbox-notify-unavailable" title={$i18n.t('inbox.noNotifyApi')} icon="bell">
    {$i18n.t('inbox.noNotifyApiHint')}
  </Empty>
</Card>
