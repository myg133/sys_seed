<!--
  系统配置（平台原生，与原型 `data-view="config"` 对齐）。

  数据：
  - 品牌   `GET /api/config/branding`（**公开**）
  - 租户配置 `GET /api/config/entries`（需 `config:entry:write` 才能改）
  - 平台配置 `GET /api/config/platform-entries`（需 `config:platform:read`）
  - 功能开关 `GET /api/feature-flags`

  ⚠️ 读接口的响应形状没有 TS 类型定义 → 这里做**形状校验**再渲染，
  形状不对就显示原始键值，不把 `undefined` 当值。
-->
<script lang="ts">
  import { i18nRuntime } from '../../lib/i18n';
  import { Button, Card, Notice, Empty } from '@base/ui';
  import type { ApiClient } from '@base/sdk';
  import { applyBranding, fetchBranding } from '../../lib/branding';

  interface Props {
    readonly client: ApiClient;
    readonly canWriteTenant: boolean;
    readonly canReadPlatform: boolean;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  /** 一条配置（键 + 值 + 作用域）。 */
  interface ConfigRow {
    readonly key: string;
    readonly value: string;
    readonly scope: string;
  }

  let branding = $state<Record<string, unknown>>({});
  let tenantEntries = $state<readonly ConfigRow[]>([]);
  let platformEntries = $state<readonly ConfigRow[]>([]);
  let flags = $state<readonly ConfigRow[]>([]);
  let loading = $state(true);
  let failure = $state('');

  /** 把任意「键 → 值」形状摊平成行（值不是基本类型就 JSON 化）。 */
  function toRows(raw: unknown, scope: string): ConfigRow[] {
    if (raw === null || typeof raw !== 'object') {
      return [];
    }
    // 兼容两种形状：扁平 map，或 `{ entries: [...] }`
    const source = Array.isArray((raw as Record<string, unknown>)['entries'])
      ? ((raw as Record<string, unknown>)['entries'] as unknown[])
      : null;
    if (source !== null) {
      return source
        .map((item) => {
          const o = (typeof item === 'object' && item !== null ? item : {}) as Record<string, unknown>;
          const key = typeof o['key'] === 'string' ? o['key'] : '';
          const val = o['value'];
          return {
            key,
            value: typeof val === 'string' ? val : JSON.stringify(val ?? null),
            scope,
          };
        })
        .filter((row) => row.key !== '');
    }
    return Object.entries(raw as Record<string, unknown>).map(([key, val]) => ({
      key,
      value: typeof val === 'string' ? val : JSON.stringify(val ?? null),
      scope,
    }));
  }

  async function reload(): Promise<void> {
    loading = true;
    failure = '';
    try {
      branding = await fetchBranding();
      applyBranding(branding);
    } catch {
      branding = {};
    }
    try {
      tenantEntries = toRows(await props.client.get<unknown>('/api/config/entries'), 'tenant');
    } catch {
      tenantEntries = [];
    }
    if (props.canReadPlatform) {
      try {
        platformEntries = toRows(
          await props.client.get<unknown>('/api/config/platform-entries'),
          'platform',
        );
      } catch {
        platformEntries = [];
      }
    }
    try {
      flags = toRows(await props.client.get<unknown>('/api/feature-flags'), 'flag');
    } catch {
      flags = [];
    }
    if (tenantEntries.length === 0 && platformEntries.length === 0 && flags.length === 0) {
      failure = $i18n.t('err.configEmpty');
    }
    loading = false;
  }

  $effect(() => {
    void reload();
  });

  /** `theme.*` 这类点分键，取出来单列。 */
  const themeRows = $derived.by(() =>
    Object.entries(branding)
      .filter(([k]) => k.startsWith('theme.'))
      .map(([key, value]) => ({
        key,
        value: typeof value === 'string' ? value : JSON.stringify(value),
      })),
  );
</script>

<div class="pb-page-head">
  <div>
    <p class="pb-eyebrow">{$i18n.t('nav.groupDev')}</p>
    <h1>{$i18n.t('nav.config')}</h1>
    <p class="pb-page-sub">{$i18n.t('config.pageDesc')}</p>
  </div>
  <div class="pb-page-actions">
    <span class="pb-badge pb-badge--neutral">
      {$i18n.t('common.writePerm')}<span class="pb-mono">config:entry:write</span>
    </span>
  </div>
</div>

{#if failure !== ''}
  <Notice tone="warn">{failure}</Notice>
{/if}

<div class="pb-grid pb-grid--2">
  <!-- 品牌 -->
  <Card title={$i18n.t('config.branding')}>
    {#snippet actions()}
      <span class="pb-small pb-muted pb-mono">GET /api/config/branding</span>
    {/snippet}
    {#if Object.keys(branding).length === 0}
      <Empty title={$i18n.t('config.noBranding')} icon="sliders" />
    {:else}
      <div class="pb-kv">
        <div>{$i18n.t('config.labelTitle')} title</div><div>{String(branding['title'] ?? '—')}</div>
        <div>{$i18n.t('config.labelPrimary')} primaryColor</div>
        <div class="pb-row" style="gap:8px">
          <span
            style={`display:inline-block;width:14px;height:14px;border-radius:3px;border:1px solid var(--ui-line-strong);background:${String(branding['primaryColor'] ?? 'transparent')}`}
          ></span>
          <span class="pb-mono">{String(branding['primaryColor'] ?? '—')}</span>
        </div>
        <div>{$i18n.t('config.labelFooter')} footer</div><div>{String(branding['footer'] ?? '—')}</div>
        <div>Logo</div><div class="pb-mono">{String(branding['logo'] ?? '—')}</div>
        {#each themeRows as row (row.key)}
          <div>{row.key}</div><div class="pb-mono">{row.value}</div>
        {/each}
      </div>
    {/if}
  </Card>

  <!-- 功能开关 -->
  <Card title={$i18n.t('config.flagsTitle')}>
    {#snippet actions()}
      <span class="pb-small pb-muted pb-mono">GET /api/feature-flags</span>
    {/snippet}
    {#if flags.length === 0}
      <Empty title={$i18n.t('config.emptyFlags')} icon="sliders" />
    {:else}
      <div class="pb-list">
        {#each flags as flag (flag.key)}
          <div class="pb-list-row">
            <div class="pb-grow">
              <div class="pb-title pb-mono" style="font-size:12px">{flag.key}</div>
              <div class="pb-sub">{flag.value}</div>
            </div>
            <span class="pb-badge" class:pb-badge--ok={flag.value === 'true'}
                  class:pb-badge--neutral={flag.value !== 'true'}>
              {flag.value === 'true' ? 'config.enabled' : 'config.disabled'}
            </span>
          </div>
        {/each}
      </div>
    {/if}
  </Card>
</div>

<Card title={$i18n.t('config.tenantEntries')}>
  {#snippet actions()}
    <span class="pb-small pb-muted pb-mono">GET /api/config/entries</span>
    <Button size="sm" disabled={!props.canWriteTenant} title={props.canWriteTenant ? '' : $i18n.t('config.needWritePerm')}>
      {$i18n.t('config.edit2')}
    </Button>
  {/snippet}

  {#if loading}
    <div class="pb-empty">{$i18n.t('common.loading')}</div>
  {:else if tenantEntries.length === 0}
    <Empty title={$i18n.t('config.tenantEmpty')} icon="sliders">
      {$i18n.t('config.noEntriesHint')}
    </Empty>
  {:else}
    <div class="pb-kv">
      {#each tenantEntries as row (row.key)}
        <div class="pb-mono" style="font-size:12px">{row.key}</div>
        <div class="pb-mono" style="font-size:12px">{row.value}</div>
      {/each}
    </div>
  {/if}
</Card>

{#if props.canReadPlatform}
  <Card title={$i18n.t('config.platformEntries')}>
    {#snippet actions()}
      <span class="pb-small pb-muted pb-mono">GET /api/config/platform-entries</span>
    {/snippet}
    {#if platformEntries.length === 0}
      <Empty title={$i18n.t('config.platformEmpty')} icon="sliders" />
    {:else}
      <div class="pb-kv">
        {#each platformEntries as row (row.key)}
          <div class="pb-mono" style="font-size:12px">{row.key}</div>
          <div class="pb-mono" style="font-size:12px">{row.value}</div>
        {/each}
      </div>
    {/if}
  </Card>
{/if}
