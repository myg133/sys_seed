<!-- 指标卡。 -->
<script lang="ts">
  import type { Snippet } from 'svelte';

  interface CardProps {
    readonly label: string;
    readonly value: string;
    readonly testid?: string;
    /** 副标题（可含富文本）。 */
    readonly sub?: Snippet;
  }

  const props: CardProps = $props();
</script>

<div class="base-ui-card" data-testid={props.testid}>
  <div class="base-ui-card-key">{props.label}</div>
  <div class="base-ui-card-value">{props.value}</div>
  {#if props.sub}<div class="base-ui-card-sub">{@render props.sub()}</div>{/if}
</div>
