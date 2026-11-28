<!-- 状态徽章（原型 `.badge--*`）。 -->
<script lang="ts">
  import { badgeClass, type BadgeTone } from './classes.js';
  import type { Snippet } from 'svelte';

  interface BadgeProps {
    readonly tone?: BadgeTone;
    readonly testid?: string;
    readonly children: Snippet;
  }

  const props: BadgeProps = $props();
</script>

<span class={badgeClass(props.tone ?? 'neutral')} data-testid={props.testid}>
  {@render props.children()}
</span>
