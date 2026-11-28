<!-- 空态（原型 `.empty` 结构：图标 + 标题 + 说明）。 -->
<script lang="ts">
  import type { Snippet } from 'svelte';
  import Icon from './Icon.svelte';
  import type { IconName } from './classes.js';

  interface EmptyProps {
    readonly title: string;
    readonly icon?: IconName;
    readonly testid?: string;
    readonly children?: Snippet;
  }

  const props: EmptyProps = $props();
</script>

<div class="pb-empty" data-testid={props.testid}>
  {#if props.icon}
    <div class="pb-empty-icon"><Icon name={props.icon} size={22} /></div>
  {/if}
  <h3>{props.title}</h3>
  {#if props.children}<p>{@render props.children()}</p>{/if}
</div>
