<!-- 提示条（info / success / danger）。 -->
<script lang="ts">
  import { noticeClass, type NoticeTone } from './classes.js';
  import Icon from './Icon.svelte';
  import type { Snippet } from 'svelte';

  interface NoticeProps {
    readonly tone: NoticeTone;
    readonly testid?: string;
    readonly ondismiss?: () => void;
    readonly children: Snippet;
  }

  const props: NoticeProps = $props();
</script>

<div class={noticeClass(props.tone)} data-testid={props.testid} role="status">
  <span>{@render props.children()}</span>
  {#if props.ondismiss}
    <button class="base-ui-notice-close" type="button" onclick={props.ondismiss} title="关闭">
      <Icon name="close" size={11} />
    </button>
  {/if}
</div>
