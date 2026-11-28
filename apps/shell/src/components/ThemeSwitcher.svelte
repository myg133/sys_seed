<!--
  主题切换器。

  放在顶栏是因为「换肤」是全局行为，且换完要立刻看到效果。
  选中项写回 localStorage（`theme-runtime.ts`），刷新后保持。
-->
<script lang="ts">
  import { THEMES, type ThemeDefinition } from '@base/theme';
  import { i18nRuntime } from '../lib/i18n';

  interface Props {
    /** 当前生效的主题名。 */
    readonly current: string;
    readonly onchange: (name: string) => void;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();
  let open = $state(false);

  /** 当前主题（保证有值：找不到就落第一个，避免 undefined 传染到模板）。 */
  const currentTheme = $derived<ThemeDefinition>(
    THEMES.find((item) => item.name === props.current) ?? (THEMES[0] as ThemeDefinition),
  );

  function pick(theme: ThemeDefinition): void {
    open = false;
    props.onchange(theme.name);
  }
</script>

<div class="theme-switch">
  <button
    class="base-ui-iconbtn"
    type="button"
    title={$i18n.t('common.switchTheme')}
    onclick={() => (open = !open)}
    data-testid="theme-toggle"
  >
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor"
         stroke-width="1.8" stroke-linecap="round">
      <circle cx="12" cy="12" r="9" />
      <path d="M12 3a9 9 0 0 1 0 18z" fill="currentColor" stroke="none" />
    </svg>
  </button>

  {#if open}
    <div class="theme-menu" role="menu">
      {#each THEMES as theme (theme.name)}
        <button
          class="theme-item"
          type="button"
          aria-current={theme.name === currentTheme.name ? 'true' : undefined}
          onclick={() => pick(theme)}
          data-testid={`theme-option-${theme.name}`}
        >
          <span class="theme-swatch" data-swatch={theme.name} aria-hidden="true"></span>
          <span class="theme-text">
            <span class="theme-label">{theme.label}</span>
            <span class="theme-desc">{theme.description}</span>
          </span>
          {#if theme.name === currentTheme.name}
            <span class="theme-check" aria-hidden="true">✓</span>
          {/if}
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  /*
   * ⚠️ 这里**允许**出现颜色字面量，但**只能是主题自身的色板预览**
   * （切换器要展示每个主题长什么样，无法用当前主题的变量表达）。
   * 布局与常规状态色仍然走 `var(--ui-*)`。
   */
  .theme-switch {
    position: relative;
  }

  .theme-menu {
    position: absolute;
    top: calc(100% + 6px);
    right: 0;
    width: 268px;
    z-index: 50;
    border: 1px solid var(--ui-border-strong);
    border-radius: var(--ui-radius);
    background: var(--ui-bg);
    box-shadow: var(--ui-shadow-lg);
    padding: 5px;
  }

  .theme-item {
    display: flex;
    align-items: flex-start;
    gap: 9px;
    width: 100%;
    padding: 7px 8px;
    border: 0;
    border-radius: calc(var(--ui-radius) * 0.7);
    background: none;
    text-align: left;
    cursor: pointer;
    font-family: inherit;
  }

  .theme-item:hover {
    background: var(--ui-bg-hover);
  }

  .theme-swatch {
    width: 26px;
    height: 26px;
    border-radius: calc(var(--ui-radius) * 0.7);
    flex: none;
    border: 1px solid var(--ui-border);
  }

  /* 每个主题的色板预览（这些是「该主题」的取值，不是当前主题的）。 */
  .theme-swatch[data-swatch='neutral'] {
    background: linear-gradient(135deg, #171717 0 50%, #fafafa 50% 100%);
  }
  .theme-swatch[data-swatch='soft'] {
    background: linear-gradient(135deg, #2f43d9 0 50%, #eef0ff 50% 100%);
  }
  .theme-swatch[data-swatch='contrast'] {
    background: linear-gradient(135deg, #000000 0 50%, #ffffff 50% 100%);
  }

  .theme-text {
    display: flex;
    flex-direction: column;
    line-height: 1.35;
    min-width: 0;
  }

  .theme-label {
    font-size: 12.5px;
    font-weight: 500;
    color: var(--ui-fg);
  }

  .theme-desc {
    font-size: 11px;
    color: var(--ui-fg-3);
    margin-top: 1px;
  }

  .theme-check {
    margin-left: auto;
    color: var(--ui-accent);
    font-size: 12px;
    flex: none;
  }
</style>
