<!-- 统计卡（原型 `.stat`：标签 + 大数字 + 备注）。 -->
<script lang="ts">
  import type { Snippet } from 'svelte';
  import Icon from './Icon.svelte';
  import type { IconName } from './classes.js';

  interface StatProps {
    readonly label: string;
    readonly value: string;
    readonly icon?: IconName;
    /** 是否用主色凸起（原型 `.stat.is-accent`）。 */
    readonly accent?: boolean;
    readonly testid?: string;
    readonly note?: Snippet;
  }

  const props: StatProps = $props();
</script>

<div class="pb-stat" class:pb-is-accent={props.accent ?? false} data-testid={props.testid}>
  <div class="pb-stat-label">
    {#if props.icon}<Icon name={props.icon} size={15} />{/if}
    {props.label}
  </div>
  <div class="pb-stat-value">{props.value}</div>
  {#if props.note}<div class="pb-stat-note">{@render props.note()}</div>{/if}
</div>
