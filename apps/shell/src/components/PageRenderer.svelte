<!--
  管理面渲染器（契约 §13）。

  只认描述里的组件名：form / table / stats / actions / tabs / section。
  v1 只实现 form；table/stats/actions 显示"由应用提供数据源"的占位，
  避免在没有 proxy 端点时白屏。

  覆盖状态：每个字段显示来源层（默认/平台/租户/我的）与"重置"。
-->
<script lang="ts">
  import { Badge } from '@base/ui';

  import { i18nRuntime } from '../lib/i18n';
  import type { AdminField, AdminSection, AdminSourceLevel } from '../lib/admin-api';

  interface Props {
    readonly sections: readonly AdminSection[];
    readonly values: Record<string, unknown>;
    readonly sources: Record<string, AdminSourceLevel>;
    readonly disabled?: boolean;
    readonly onchange?: (key: string, value: unknown) => void;
    readonly onreset?: (key: string) => void;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();
  const disabled = $derived(props.disabled === true);

  function sourceLabel(level: AdminSourceLevel): string {
    return $i18n.t(`admin.source.${level}`);
  }

  function setValue(key: string, value: unknown): void {
    props.onchange?.(key, value);
  }

  function asString(value: unknown): string {
    return typeof value === 'string' ? value : value === undefined || value === null ? '' : String(value);
  }

  function asList(value: unknown): string {
    return Array.isArray(value) ? value.join(', ') : asString(value);
  }

  function fieldDisabled(field: AdminField): boolean {
    return disabled || field.type === 'secretRef';
  }
</script>

{#snippet renderSection(section: AdminSection)}
  {#if section.component === 'form'}
    <section class="pb-panel" style="margin-bottom:16px">
      {#if section.title}
        <h3 style="font-size:15px;margin-bottom:4px">{section.title}</h3>
      {/if}
      {#if section.description}
        <p class="small muted" style="margin-bottom:12px">{section.description}</p>
      {/if}

      {#each section.fields ?? [] as field (field.key)}
        <div class="pb-field">
          <label class="pb-field-label" for={`field-${field.key}`}>
            {field.label}
            {#if field.required}<span class="pb-req">*</span>{/if}
            {#if props.sources[field.key] && props.sources[field.key] !== 'default'}
              {@const level = props.sources[field.key] as AdminSourceLevel}
              <Badge tone="info">{sourceLabel(level)}</Badge>
              <button
                class="pb-btn pb-btn--ghost"
                style="padding:0 6px;min-height:22px;font-size:12px"
                type="button"
                onclick={() => props.onreset?.(field.key)}
              >{$i18n.t('admin.reset')}</button>
            {/if}
          </label>

          {#if field.type === 'boolean'}
            <input
              id={`field-${field.key}`}
              type="checkbox"
              checked={props.values[field.key] === true}
              disabled={fieldDisabled(field)}
              onchange={(event) => setValue(field.key, event.currentTarget.checked)}
            />
          {:else if field.type === 'select'}
            <select
              id={`field-${field.key}`}
              class="pb-select"
              value={asString(props.values[field.key])}
              disabled={fieldDisabled(field)}
              onchange={(event) => setValue(field.key, event.currentTarget.value)}
            >
              <option value="">{$i18n.t('admin.selectPlaceholder')}</option>
              {#each field.options ?? [] as option}
                <option value={option}>{option}</option>
              {/each}
            </select>
          {:else if field.type === 'textarea'}
            <textarea
              id={`field-${field.key}`}
              class="pb-textarea"
              value={asString(props.values[field.key])}
              disabled={fieldDisabled(field)}
              oninput={(event) => setValue(field.key, event.currentTarget.value)}
            ></textarea>
          {:else if field.type === 'number' || field.type === 'integer'}
            <input
              id={`field-${field.key}`}
              class="pb-input"
              type="number"
              value={asString(props.values[field.key])}
              disabled={fieldDisabled(field)}
              oninput={(event) => {
                const raw = event.currentTarget.value;
                setValue(field.key, raw === '' ? null : Number(raw));
              }}
            />
          {:else if field.type === 'stringList'}
            <input
              id={`field-${field.key}`}
              class="pb-input"
              value={asList(props.values[field.key])}
              disabled={fieldDisabled(field)}
              placeholder={$i18n.t('admin.listHint')}
              oninput={(event) =>
                setValue(
                  field.key,
                  event.currentTarget.value
                    .split(',')
                    .map((item) => item.trim())
                    .filter((item) => item !== ''),
                )}
            />
          {:else if field.type === 'secretRef'}
            <div class="pb-input" style="background:var(--ui-surface-2)">
              {props.values[field.key] ? $i18n.t('admin.secretConfigured') : $i18n.t('admin.secretUnconfigured')}
            </div>
          {:else if field.type === 'object' || field.type === 'array'}
            <textarea
              id={`field-${field.key}`}
              class="pb-textarea"
              readonly
              value={JSON.stringify(props.values[field.key] ?? (field.type === 'array' ? [] : {}), null, 2)}
            ></textarea>
            <span class="pb-field-hint">{$i18n.t('admin.objectReadonly')}</span>
          {:else}
            <input
              id={`field-${field.key}`}
              class="pb-input"
              type={field.type === 'date' ? 'date' : field.type === 'datetime' ? 'datetime-local' : 'text'}
              value={asString(props.values[field.key])}
              disabled={fieldDisabled(field)}
              oninput={(event) => setValue(field.key, event.currentTarget.value)}
            />
          {/if}

          {#if field.unit}
            <span class="pb-field-hint">{field.unit}</span>
          {/if}
        </div>
      {/each}
    </section>
  {:else if section.component === 'tabs'}
    {#each section.sections ?? [] as child (child.title ?? child.component)}
      {@render renderSection(child)}
    {/each}
  {:else}
    <section class="pb-panel" style="margin-bottom:16px">
      <h3 style="font-size:15px;margin-bottom:4px">{section.title ?? section.component}</h3>
      <p class="small muted">
        {section.component === 'table' || section.component === 'stats'
          ? $i18n.t('admin.proxyHint')
          : $i18n.t('admin.actionHint')}
      </p>
    </section>
  {/if}
{/snippet}

{#each props.sections as section (section.title ?? section.component)}
  {@render renderSection(section)}
{/each}
