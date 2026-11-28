<!--
  按钮。

  `primary` 走**主题主色**（`--ui-primary`，随主题/暗色模式变化）；
  品牌色（`--base-primary`，来自 `GET /api/config/branding`）由调用方
  叠加类名使用 —— 主题决定「平台长什么样」，品牌决定「这家客户是什么色」。
-->
<script lang="ts">
  import { buttonClass, type ButtonVariant, type Size } from './classes.js';

  interface ButtonProps {
    readonly variant?: ButtonVariant;
    readonly size?: Size;
    readonly disabled?: boolean;
    readonly type?: 'button' | 'submit';
    readonly testid?: string;
    readonly title?: string;
    readonly onclick?: (event: MouseEvent) => void;
    /** 前置图标（snippet）。 */
    readonly icon?: import('svelte').Snippet;
    readonly children: import('svelte').Snippet;
  }

  const props: ButtonProps = $props();
  const cls = $derived(buttonClass(props.variant ?? 'secondary', props.size ?? 'md'));
</script>

<button
  class={cls}
  type={props.type ?? 'button'}
  disabled={props.disabled ?? false}
  data-testid={props.testid}
  title={props.title}
  onclick={props.onclick}
>
  {#if props.icon}{@render props.icon()}{/if}
  {@render props.children()}
</button>
