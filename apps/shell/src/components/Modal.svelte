<!--
  新壳（AppNew）的弹窗。

  ⚠️ 不能用旧壳的 `Dialog.svelte`：它依赖 `apps/shell/src/app.css` 里的
  `.base-dialog*`，而新壳只加载 `@base/ui` 的 `proto.css` → 弹窗会完全没样式。
  这里用 proto.css 已定义的 `.pb-modal*`。
-->
<script lang="ts">
  import type { Snippet } from 'svelte';

  interface Props {
    readonly open: boolean;
    readonly title: string;
    readonly onClose: () => void;
    readonly children: Snippet;
    readonly footer?: Snippet;
    readonly width?: string;
  }

  const props: Props = $props();

  function onKeydown(event: KeyboardEvent): void {
    if (props.open && event.key === 'Escape') {
      props.onClose();
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

{#if props.open}
  <!-- 遮罩用 button：可聚焦、可回车关闭（避开 div + onclick 的 a11y 告警）。 -->
  <button
    type="button"
    class="pb-modal-scrim"
    aria-label="close"
    onclick={props.onClose}
  ></button>
  <div
    class="pb-modal pb-is-open"
    role="dialog"
    aria-modal="true"
    aria-label={props.title}
    data-testid="pb-modal"
    style={props.width === undefined ? undefined : `width: ${props.width}`}
  >
    <div class="pb-modal-head">
      <h2>{props.title}</h2>
      <button class="pb-icon-btn" type="button" onclick={props.onClose} aria-label="close">
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true">
          <path d="M6 6l12 12M18 6L6 18" />
        </svg>
      </button>
    </div>
    <div class="pb-modal-body">{@render props.children()}</div>
    {#if props.footer}
      <div class="pb-modal-foot">{@render props.footer()}</div>
    {/if}
  </div>
{/if}
