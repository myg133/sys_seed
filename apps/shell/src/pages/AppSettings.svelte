<!--
  应用配置页（`placement: app`，契约 §13.8）。

  数据：
  - `GET /api/apps/{id}/admin`  当前 active 的管理面描述
  - `GET /api/config/apps/{id}` 租户级有效值
  - `PUT /api/config/apps/{id}` 保存（scope 取 section.source.scope，默认 tenant）
-->
<script lang="ts">
  import { Button, Empty, Notice } from '@base/ui';
  import type { ApiClient } from '@base/sdk';

  import { i18nRuntime } from '../lib/i18n';

  import PageRenderer from '../components/PageRenderer.svelte';
  import {
    loadAdmin,
    loadEffective,
    saveEntries,
    sourcesOf,
    valuesOf,
    type AdminPage,
    type AdminSection,
  } from '../lib/admin-api';

  interface Props {
    readonly client: ApiClient;
    readonly appId: string;
    readonly canWrite?: boolean;
    /** `app`（管理员）或 `profile`（个人）。 */
    readonly placement?: 'app' | 'profile';
    /** profile 页必填。 */
    readonly userId?: string;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  let page = $state<AdminPage | null>(null);
  let values = $state<Record<string, unknown>>({});
  let sources = $state<Record<string, 'default' | 'platform' | 'tenant' | 'user'>>({});
  let loading = $state(true);
  let error = $state('');
  let notice = $state('');
  let saving = $state(false);
  let dirty = $state(false);

  async function load(): Promise<void> {
    loading = true;
    error = '';
    notice = '';
    try {
      const spec = await loadAdmin(props.client, props.appId);
      page =
        spec.pages.find((candidate) => candidate.placement === (props.placement ?? 'app')) ?? null;
      if (page === null) {
        error = $i18n.t('admin.noAdminPage');
        return;
      }
      const config = await loadEffective(
        props.client,
        props.appId,
        props.placement === 'profile' ? props.userId : undefined,
      );
      values = valuesOf(config);
      sources = sourcesOf(config);
      dirty = false;
    } catch (cause) {
      error = cause instanceof Error ? cause.message : $i18n.t('admin.loadFailed');
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void load();
  });

  function fieldsOf(sections: readonly AdminSection[]): { key: string; scope: string }[] {
    const out: { key: string; scope: string }[] = [];
    for (const section of sections) {
      if (section.component === 'form') {
        const scope = section.source?.scope ?? 'tenant';
        for (const field of section.fields ?? []) {
          out.push({ key: field.key, scope });
        }
      } else if (section.component === 'tabs') {
        out.push(...fieldsOf(section.sections ?? []));
      }
    }
    return out;
  }

  async function save(): Promise<void> {
    if (page === null) return;
    saving = true;
    error = '';
    notice = '';
    try {
      const fields = fieldsOf(page.sections);
      const byScope = new Map<string, { key: string; value: unknown }[]>();
      for (const field of fields) {
        const list = byScope.get(field.scope) ?? [];
        list.push({ key: field.key, value: values[field.key] ?? null });
        byScope.set(field.scope, list);
      }
      for (const [scope, entries] of byScope) {
        await saveEntries(
          props.client,
          props.appId,
          scope as 'platform' | 'tenant' | 'user',
          entries,
        );
      }
      notice = $i18n.t('admin.saved');
      dirty = false;
      const config = await loadEffective(
        props.client,
        props.appId,
        props.placement === 'profile' ? props.userId : undefined,
      );
      values = valuesOf(config);
      sources = sourcesOf(config);
    } catch (cause) {
      error = cause instanceof Error ? cause.message : $i18n.t('admin.saveFailed');
    } finally {
      saving = false;
    }
  }

  function onchange(key: string, value: unknown): void {
    values = { ...values, [key]: value };
    dirty = true;
  }

  function onreset(key: string): void {
    values = { ...values, [key]: null };
    dirty = true;
  }
</script>

<div class="base-ui-pagehead">
  <div>
    <h1>{page?.title ?? $i18n.t('admin.pageTitle')}</h1>
    <p>{props.appId}</p>
  </div>
  <div class="base-ui-pagehead-actions">
    <Button onclick={() => void load()} disabled={loading}>{$i18n.t('admin.refresh')}</Button>
    <Button
      variant="primary"
      onclick={() => void save()}
      disabled={saving || dirty === false || props.canWrite === false}
    >{saving ? $i18n.t('admin.saving') : $i18n.t('admin.save')}</Button>
  </div>
</div>

{#if loading}
  <p class="muted">{$i18n.t('admin.loading')}</p>
{:else if error}
  <Notice tone="danger">{error}</Notice>
{:else if page === null}
  <Empty title={$i18n.t('admin.empty')}>{$i18n.t('admin.emptyHint')}</Empty>
{:else}
  {#if notice}
    <Notice tone="ok">{notice}</Notice>
  {/if}
  <PageRenderer
    sections={page.sections}
    {values}
    {sources}
    disabled={props.canWrite === false || saving}
    {onchange}
    {onreset}
  />
  {#if dirty}
    <p class="small muted">{$i18n.t('admin.dirty')}</p>
  {/if}
{/if}
