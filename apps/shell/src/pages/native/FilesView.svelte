<!--
  文件与任务（平台原生，与原型 `data-view="files"` 对齐）。

  数据：
  - 文件 `GET /api/storage/objects`（需 `storage:file:read`）
  - 任务 `GET /api/storage/jobs`（需 `storage:job:read`）

  ⚠️ 本环境**未配置存储后端**（缺 `BASE_STORAGE_ROOT` 等三项）→
  服务端不挂 `/api/storage/*`，请求会 404。页面如实说明，不假装有数据。
-->
<script lang="ts">
  import { i18nRuntime } from '../../lib/i18n';
  import { Button, Card, Table, Notice, Empty, Icon } from '@base/ui';
  import type { ApiClient } from '@base/sdk';
  import Modal from '../../components/Modal.svelte';
  import {
    jobProgressPercent,
    isJobActive,
    parseJobs,
    parseObjects,
    type StorageJobView,
    type StorageObjectView,
  } from '../../lib/storage-api';

  interface Props {
    readonly client: ApiClient;
    readonly canWrite: boolean;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  let tab = $state<'objects' | 'jobs'>('objects');
  let objects = $state<readonly StorageObjectView[]>([]);
  let jobs = $state<readonly StorageJobView[]>([]);
  let loading = $state(true);
  let failure = $state('');
  let notice = $state<{ tone: 'ok' | 'danger'; text: string } | null>(null);
  let exportOpen = $state(false);
  let importOpen = $state(false);
  let submitting = $state(false);
  let entity = $state('');
  let sourceKey = $state('');

  /** 建导出 / 导入任务（202，异步跑，列表自动刷新）。 */
  async function createJob(kind: 'exports' | 'imports'): Promise<void> {
    if (submitting) {
      return;
    }
    if (entity.trim() === '') {
      notice = { tone: 'danger', text: $i18n.t('files.formRequired') };
      return;
    }
    if (kind === 'imports' && sourceKey === '') {
      notice = { tone: 'danger', text: $i18n.t('files.sourceRequired') };
      return;
    }
    submitting = true;
    try {
      await props.client.request({
        path: `/api/storage/${kind}`,
        method: 'POST',
        body: {
          entity: entity.trim(),
          ...(kind === 'imports' ? { objectKey: sourceKey } : {}),
        },
      });
      exportOpen = false;
      importOpen = false;
      entity = '';
      notice = { tone: 'ok', text: $i18n.t('files.jobCreated') };
      await reload();
    } catch (error) {
      notice = {
        tone: 'danger',
        text: error instanceof Error ? error.message : $i18n.t('files.loadFailed'),
      };
    } finally {
      submitting = false;
    }
  }

  async function reload(): Promise<void> {
    loading = true;
    failure = '';
    try {
      const [rawObjects, rawJobs] = await Promise.all([
        props.client.get<unknown>('/api/storage/objects'),
        props.client.get<unknown>('/api/storage/jobs'),
      ]);
      objects = parseObjects(rawObjects);
      jobs = parseJobs(rawJobs);
    } catch (error) {
      // 未配置存储后端时后端根本不挂这个路由 → 404；如实上报。
      failure = error instanceof Error ? error.message : $i18n.t('err.storageUnavailable');
      objects = [];
      jobs = [];
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void reload();
  });

  /** 字节数 → 可读大小。 */
  function humanSize(bytes: number): string {
    if (!Number.isFinite(bytes) || bytes < 0) return '—';
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  }
</script>

<div class="pb-page-head">
  <div>
    <p class="pb-eyebrow">{$i18n.t('nav.groupGovernance')}</p>
    <h1>{$i18n.t('nav.files')}</h1>
    <p class="pb-page-sub">{$i18n.t('files.pageDesc')}</p>
  </div>
  <div class="pb-page-actions">
    <Button disabled={!props.canWrite} onclick={() => (exportOpen = true)}>
      <Icon name="download" size={16} />
      {$i18n.t('files.exportNew')}
    </Button>
    <Button variant="primary" disabled={!props.canWrite} onclick={() => (importOpen = true)}>
      <Icon name="upload" size={16} />
      {$i18n.t('files.importNew')}
    </Button>
  </div>
</div>

{#if notice}
  <Notice tone={notice.tone} ondismiss={() => (notice = null)}>{notice.text}</Notice>
{/if}

<Modal open={exportOpen} title={$i18n.t('files.exportNew')} width="480px" onClose={() => (exportOpen = false)}>
  <label class="pb-field">
    <span>{$i18n.t('files.entity')}</span>
    <input class="pb-input" type="text" bind:value={entity} placeholder="probe_row" />
  </label>
  {#snippet footer()}
    <Button disabled={submitting} onclick={() => (exportOpen = false)}>{$i18n.t('common.cancel')}</Button>
    <Button variant="primary" disabled={submitting} onclick={() => void createJob('exports')}>
      {$i18n.t('common.save')}
    </Button>
  {/snippet}
</Modal>

<Modal open={importOpen} title={$i18n.t('files.importNew')} width="480px" onClose={() => (importOpen = false)}>
  <label class="pb-field">
    <span>{$i18n.t('files.entity')}</span>
    <input class="pb-input" type="text" bind:value={entity} placeholder="probe_row" />
  </label>
  <label class="pb-field">
    <span>{$i18n.t('files.sourceObject')}</span>
    <select class="pb-select" bind:value={sourceKey}>
      <option value="">—</option>
      {#each objects as obj (obj.objectKey)}
        <option value={obj.objectKey}>{obj.objectKey}</option>
      {/each}
    </select>
  </label>
  {#snippet footer()}
    <Button disabled={submitting} onclick={() => (importOpen = false)}>{$i18n.t('common.cancel')}</Button>
    <Button variant="primary" disabled={submitting} onclick={() => void createJob('imports')}>
      {$i18n.t('common.save')}
    </Button>
  {/snippet}
</Modal>

{#if failure !== ''}
  <Notice tone="warn">
    {$i18n.t('files.unavailablePrefix')}{failure}
    <br />
    <span class="pb-small">{$i18n.t('files.storageHint')}</span>
  </Notice>
{/if}

<Card>
  <div class="pb-tabs">
    <button class="pb-tab" class:pb-is-active={tab === 'objects'} type="button"
            onclick={() => (tab = 'objects')}>
      {$i18n.t('files.tabObjects')} <span class="pb-count">{objects.length}</span>
    </button>
    <button class="pb-tab" class:pb-is-active={tab === 'jobs'} type="button"
            onclick={() => (tab = 'jobs')}>
      {$i18n.t('files.tabJobs')} <span class="pb-count">{jobs.length}</span>
    </button>
  </div>

  <div class="pb-toolbar">
    <span class="pb-hint">
      {tab === 'objects' ? `${objects.length} ${$i18n.t('files.objectCount')}` : `${jobs.filter(isJobActive).length} ${$i18n.t('files.activeCount')}`}
    </span>
    <div class="pb-grow"></div>
    <Button size="sm" onclick={() => void reload()}>{$i18n.t('common.refresh')}</Button>
  </div>

  {#if loading}
    <div class="pb-empty">{$i18n.t('common.loading')}</div>
  {:else if tab === 'objects'}
    {#if objects.length === 0}
      <Empty title={$i18n.t('files.emptyObjects')} icon="folder">{$i18n.t('files.emptyObjectsHint')}</Empty>
    {:else}
      <Table testid="storage-objects">
        {#snippet head()}
          <tr>
            <th>{$i18n.t('common.colObject')}</th>
            <th>{$i18n.t('files.colSize')}</th>
            <th>{$i18n.t('common.colType')}</th>
            <th>{$i18n.t('files.colScan')}</th>
            <th>{$i18n.t('common.colCreated')}</th>
          </tr>
        {/snippet}
        {#each objects as obj (obj.objectKey)}
          <tr>
            <td>
              <div class="pb-person">
                <div class="pb-app-icon" style="width:32px;height:32px">
                  <Icon name="folder" size={15} />
                </div>
                <div>
                  <div class="pb-title" style="font-weight:600">{obj.objectKey}</div>
                  <div class="pb-hint pb-mono" style="font-size:11px">
                    {obj.sha256.slice(0, 12)}…
                  </div>
                </div>
              </div>
            </td>
            <td class="pb-num pb-nowrap">{humanSize(obj.sizeBytes)}</td>
            <td class="pb-mono" style="font-size:12px">{obj.contentType}</td>
            <td>
              <span class="pb-badge" class:pb-badge--ok={obj.scanVerdict === 'clean'}
                    class:pb-badge--danger={obj.scanVerdict === 'infected'}>
                {obj.scanVerdict === '' ? '—' : obj.scanVerdict}
              </span>
            </td>
            <td class="pb-mono pb-hint" style="font-size:11px">
              {obj.createdAt.slice(0, 19).replace('T', ' ')}
            </td>
          </tr>
        {/each}
      </Table>
    {/if}
  {:else}
    {#if jobs.length === 0}
      <Empty title={$i18n.t('files.emptyJobs')} icon="refresh">{$i18n.t('files.emptyJobsHint')}</Empty>
    {:else}
      <Table testid="storage-jobs">
        {#snippet head()}
          <tr>
            <th>{$i18n.t('files.tabJobs')}</th>
            <th>{$i18n.t('common.colType')}</th>
            <th>{$i18n.t('common.colStatus')}</th>
            <th>{$i18n.t('files.colProgress')}</th>
            <th>{$i18n.t('files.colFailed')}</th>
            <th>{$i18n.t('common.colCreated')}</th>
          </tr>
        {/snippet}
        {#each jobs as job (job.jobId)}
          <tr>
            <td>
              <div class="pb-title pb-mono" style="font-size:12px">{job.jobId.slice(0, 8)}…</div>
              <div class="pb-hint">{job.entity}</div>
            </td>
            <td><span class="pb-badge pb-badge--neutral">{job.kind}</span></td>
            <td>
              <span class="pb-badge" class:pb-badge--ok={job.status === 'succeeded'}
                    class:pb-badge--danger={job.status === 'failed'}
                    class:pb-badge--warn={isJobActive(job)}>
                {job.status}
              </span>
            </td>
            <td class="pb-num pb-nowrap">
              {job.processedRows} / {job.totalRows}（{jobProgressPercent(job)}%）
            </td>
            <td class="pb-num">
              {#if job.failedRows > 0}
                <span style="color:var(--ui-danger)">{job.failedRows}</span>
              {:else}
                0
              {/if}
            </td>
            <td class="pb-mono pb-hint" style="font-size:11px">
              {job.createdAt.slice(0, 19).replace('T', ' ')}
            </td>
          </tr>
        {/each}
      </Table>
    {/if}
  {/if}
</Card>
