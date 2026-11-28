<!-- 空态。 -->
<script lang="ts">
  import type { Snippet } from 'svelte';

  interface EmptyProps {
    readonly title: string;
    readonly testid?: string;
    readonly children?: Snippet;
  }

  const props: EmptyProps = $props();
</script>

<div class="base-ui-empty" data-testid={props.testid}>
  <div class="base-ui-empty-title">{props.title}</div>
  {#if props.children}{@render props.children()}{/if}
</div>
