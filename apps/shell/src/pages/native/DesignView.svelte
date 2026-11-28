<!--
  设计规范（平台原生，与原型 `data-view="design"` 对齐）。

  # 这一页是「活文档」
  它不是截图或 PDF，而是**直接消费当前主题的 CSS 变量**渲染 ——
  换主题 / 切暗色，这一页跟着变，等于实时验证令牌是否齐全。

  ⚠️ 色块用 `style="background:var(--ui-xxx)"` 而不是类名：
  目的是**展示变量本身**，让读者看到变量名与取值的对应。
-->
<script lang="ts">
  import { Button, Badge, Card, Icon, Notice } from '@base/ui';
  import type { IconName } from '@base/ui';
  import { ICON_PATHS } from '@base/ui';
  import { i18nRuntime } from '../../lib/i18n';
  import type { ThemeMode } from '@base/theme';

  interface Props {
    /** 当前主题名。 */
    readonly themeName: string;
    /** 当前模式。 */
    readonly mode: ThemeMode;
    readonly onCycleTheme: () => void;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  /** 语义色令牌（原型展示的 8 个）。 */
  const COLOR_TOKENS: readonly { token: string; labelKey: string }[] = [
    { token: '--ui-primary', labelKey: 'design.primary' },
    { token: '--ui-primary-soft', labelKey: 'design.primarySoft' },
    { token: '--ui-ok', labelKey: 'design.ok' },
    { token: '--ui-warn', labelKey: 'design.warn' },
    { token: '--ui-danger', labelKey: 'design.danger' },
    { token: '--ui-info', labelKey: 'design.info' },
    { token: '--ui-surface', labelKey: 'design.surface' },
    { token: '--ui-bg', labelKey: 'design.pageBg' },
  ];

  /** 形状与文字令牌。 */
  const SHAPE_TOKENS: readonly string[] = [
    '--ui-radius',
    '--ui-radius-sm',
    '--ui-radius-xs',
    '--ui-font',
    '--ui-mono',
    '--ui-shadow-1',
    '--ui-shadow-2',
  ];

  /** 全部图标（来自 `ICON_PATHS`，即原型 `<symbol>` 的 38 个）。 */
  const ICONS = Object.keys(ICON_PATHS) as IconName[];
</script>

<div class="pb-page-head">
  <div>
    <p class="pb-eyebrow">{$i18n.t('nav.design')}</p>
    <h1>{$i18n.t('nav.design')}</h1>
    <p class="pb-page-sub">{$i18n.t('design.pageDesc')}</p>
  </div>
  <div class="pb-page-actions">
    <Button onclick={props.onCycleTheme}>
      <Icon name={props.mode === 'dark' ? 'sun' : 'moon'} size={16} />
      {$i18n.t('design.cycleTheme')}
    </Button>
  </div>
</div>

<Notice tone="info">
  {$i18n.t('design.liveDocPrefix')}
  <span class="pb-mono">{props.themeName}</span> / <span class="pb-mono">{props.mode}</span>
  {$i18n.t('design.liveDocTail')}
</Notice>

<!-- 色彩 -->
<Card title={$i18n.t('design.colors')}>
  {#snippet actions()}
    <span class="pb-small pb-muted">{$i18n.t('design.colorHint')}</span>
  {/snippet}
  <div class="pb-grid pb-grid--4" style="gap:10px">
    {#each COLOR_TOKENS as item (item.token)}
      <div>
        <div
          style={`height:46px;border-radius:10px;border:1px solid var(--ui-line);background:var(${item.token})`}
        ></div>
        <div class="pb-small" style="margin-top:5px">
          {$i18n.t(item.labelKey)}
          <span class="pb-mono pb-muted" style="font-size:11px">{item.token}</span>
        </div>
      </div>
    {/each}
  </div>
</Card>

<div class="pb-grid pb-grid--2">
  <!-- 形状与层次 -->
  <Card title={$i18n.t('design.shape')}>
    <div class="pb-kv">
      {#each SHAPE_TOKENS as token (token)}
        <div class="pb-mono" style="font-size:12px">{token}</div>
        <div class="pb-mono" style="font-size:12px">
          {#if token === '--ui-shadow-1' || token === '--ui-shadow-2'}
            <span style={`display:inline-block;width:100%;height:20px;border-radius:6px;box-shadow:var(${token});background:var(--ui-surface)`}></span>
          {:else if token === '--ui-font' || token === '--ui-mono'}
            <span style={`font-family:var(${token})`}>{$i18n.t('design.fontSample')}</span>
          {:else}
            <span style={`display:inline-block;width:22px;height:22px;border:1px solid var(--ui-line-strong);border-radius:var(${token});background:var(--ui-surface-2)`}></span>
            <span style="margin-left:8px">var({token})</span>
          {/if}
        </div>
      {/each}
    </div>
  </Card>

  <!-- 按钮 -->
  <Card title={$i18n.t('design.buttons')}>
    <div class="pb-row" style="gap:8px;flex-wrap:wrap">
      <Button variant="primary">{$i18n.t('design.btnPrimary')}</Button>
      <Button>{$i18n.t('design.btnSecondary')}</Button>
      <Button variant="soft">{$i18n.t('design.btnSoft')}</Button>
      <Button variant="ghost">{$i18n.t('design.btnGhost')}</Button>
      <Button variant="danger">{$i18n.t('design.btnDanger')}</Button>
      <Button variant="primary" disabled={true}>{$i18n.t('design.btnDisabled')}</Button>
    </div>
    <div class="pb-row" style="gap:8px;margin-top:12px">
      <Button size="sm">{$i18n.t('design.btnSmall')}</Button>
      <Button size="sm" variant="primary">{$i18n.t('design.btnSmall')}</Button>
    </div>
  </Card>
</div>

<!-- 徽章 -->
<Card title={$i18n.t('design.badges')}>
  <div class="pb-row" style="gap:8px;flex-wrap:wrap">
    <Badge tone="neutral">{$i18n.t('design.badgeNeutral')}</Badge>
    <Badge tone="primary">{$i18n.t('design.badgePrimary')}</Badge>
    <Badge tone="ok">{$i18n.t('design.badgeOk')}</Badge>
    <Badge tone="warn">{$i18n.t('design.badgeWarn')}</Badge>
    <Badge tone="danger">{$i18n.t('design.badgeDanger')}</Badge>
    <Badge tone="info">{$i18n.t('design.badgeInfo')}</Badge>
  </div>
</Card>

<!-- 图标 -->
<Card title={$i18n.t('design.icons')}>
  {#snippet actions()}
    <span class="pb-small pb-muted">{ICONS.length} {$i18n.t('design.iconCount')}</span>
  {/snippet}
  <div class="pb-grid pb-grid--4" style="gap:8px">
    {#each ICONS as name (name)}
      <div
        class="pb-row"
        style="gap:8px;padding:8px 10px;border:1px solid var(--ui-line);border-radius:var(--ui-radius-sm)"
      >
        <Icon {name} size={17} />
        <span class="pb-mono pb-muted" style="font-size:11px">{name}</span>
      </div>
    {/each}
  </div>
</Card>

<!-- 原则（不是装饰，是本仓真实约束） -->
<Card title={$i18n.t('design.rules')}>
  <div class="pb-list">
    <div class="pb-list-row">
      <div class="pb-grow">
        <div class="pb-title">{$i18n.t('design.rule1Title')}</div>
        <div class="pb-sub pb-mono">packages/theme/src/themes.ts</div>
      </div>
      <span class="pb-badge pb-badge--ok">{$i18n.t('design.enforced')}</span>
    </div>
    <div class="pb-list-row">
      <div class="pb-grow">
        <div class="pb-title">{$i18n.t('design.rule2Title')}</div>
        <div class="pb-sub pb-mono">packages/ui/src/proto.css</div>
      </div>
      <span class="pb-badge pb-badge--ok">{$i18n.t('design.enforced')}</span>
    </div>
    <div class="pb-list-row">
      <div class="pb-grow">
        <div class="pb-title">{$i18n.t('design.rule3Title')}</div>
        <div class="pb-sub pb-mono">apps/shell/test/i18n-text.test.ts</div>
      </div>
      <span class="pb-badge pb-badge--ok">{$i18n.t('design.enforced')}</span>
    </div>
  </div>
</Card>
