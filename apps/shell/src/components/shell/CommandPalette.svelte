<!--
  ⌘K 命令面板（原型 `.cmdk`）。

  # 它解决什么

  14 个菜单项散在 6 个分组里，找一个页面要滚侧栏。⌘K 提供**键盘直达**：
  输入几个字、回车就走。外壳 A / B 共用同一个面板。

  # 只收「导航」这一类动作

  原型还列了「新建条目」之类的动作按钮，但那些动作在本仓需要具体页面的上下文
  （哪个实体？哪个租户？），从命令面板凭空触发会绕开页面的参数校验。
  所以这里只做**跳转**，不做副作用动作 —— 少一个入口，少一类「从侧栏走正常、
  从 ⌘K 走绕过校验」的 bug。

  # 键盘

  | 键 | 行为 |
  |---|---|
  | ⌘K / Ctrl+K | 开（在任意页面） |
  | ↓ / ↑ | 移动高亮 |
  | Enter | 进当前高亮项 |
  | Esc | 关 |
-->
<script lang="ts">
  import { Icon } from '@base/ui';
  import type { IconName } from '@base/ui';
  import { i18nRuntime } from '../../lib/i18n';

  /** 一条可跳转的项。 */
  interface CommandItem {
    readonly id: string;
    readonly label: string;
    readonly icon: IconName;
    /** 所属分组名（显示在列表里）。 */
    readonly group: string;
  }

  interface Props {
    readonly open: boolean;
    /** 扁平化的可跳转项（已按权限过滤）。 */
    readonly items: readonly CommandItem[];
    readonly onClose: () => void;
    readonly onPick: (id: string) => void;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  let keyword = $state('');
  let active = $state(0);

  /** 过滤后的结果。 */
  const results = $derived.by(() => {
    const kw = keyword.trim().toLowerCase();
    if (kw === '') {
      return props.items;
    }
    return props.items.filter((item) => item.label.toLowerCase().includes(kw));
  });

  /** 结果变了就把高亮拉回第一项（否则可能指向已消失的下标）。 */
  $effect(() => {
    // 依赖 results 的长度：任何过滤变化都重置。
    void results.length;
    active = 0;
  });

  /** 打开时清空输入并聚焦。 */
  $effect(() => {
    if (props.open) {
      keyword = '';
      active = 0;
    }
  });

  function move(delta: number): void {
    if (results.length === 0) {
      return;
    }
    active = (active + delta + results.length) % results.length;
  }

  function confirm(): void {
    const target = results[active];
    if (target !== undefined) {
      props.onPick(target.id);
    }
  }

  function onKeydown(event: KeyboardEvent): void {
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      move(1);
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      move(-1);
    } else if (event.key === 'Enter') {
      event.preventDefault();
      confirm();
    } else if (event.key === 'Escape') {
      event.preventDefault();
      props.onClose();
    }
  }

  /** 分组标题（按出现顺序去重，保持菜单原有分组顺序）。 */
  const groupOrder = $derived.by(() => {
    const seen: string[] = [];
    for (const item of results) {
      if (!seen.includes(item.group)) {
        seen.push(item.group);
      }
    }
    return seen;
  });

  /** 某个分组下的项（保持扁平顺序）。 */
  function itemsOf(group: string): readonly CommandItem[] {
    return results.filter((item) => item.group === group);
  }

  /** 该项在 `results` 里的全局下标（用于高亮判定）。 */
  function indexOf(item: CommandItem): number {
    return results.findIndex((candidate) => candidate.id === item.id);
  }
</script>

<div class="pb-cmdk" class:pb-is-open={props.open} role="dialog" aria-modal="true" aria-label={$i18n.t('common.openCmdk')}>
  <div class="pb-cmdk-input">
    <Icon name="search" size={17} />
    <!-- svelte-ignore a11y_autofocus -->
    <input
      type="text"
      bind:value={keyword}
      placeholder={$i18n.t('common.cmdkPlaceholder')}
      aria-label={$i18n.t('common.cmdkPlaceholder')}
      onkeydown={onKeydown}
      autofocus
    />
    <span class="pb-kbd">Esc</span>
  </div>

  <div class="pb-cmdk-list" role="listbox" aria-label={$i18n.t('common.openCmdk')}>
    {#if results.length === 0}
      <p class="pb-small pb-muted" style="padding:14px 10px">{$i18n.t('common.noMatch')}</p>
    {:else}
      {#each groupOrder as group (group)}
        <div class="pb-cmdk-group">{group}</div>
        {#each itemsOf(group) as item (item.id)}
          <div
            class="pb-cmdk-item"
            class:pb-is-active={indexOf(item) === active}
            role="option"
            aria-selected={indexOf(item) === active}
            data-cmd-view={item.id}
            tabindex="-1"
            onclick={() => props.onPick(item.id)}
            onkeydown={(event) => {
              if (event.key === 'Enter') {
                props.onPick(item.id);
              }
            }}
          >
            <Icon name={item.icon} size={17} />
            <span>{item.label}</span>
          </div>
        {/each}
      {/each}
    {/if}
  </div>
</div>
