<!--
  卡片（原型 `.card` 结构：头 / 体 / 脚）。

  ⚠️ 与 `Stat` 分开：`Stat` 是首页那种大数字卡，
  `Card` 是带标题与分区的通用容器。
-->
<script lang="ts">
  import type { Snippet } from 'svelte';

  interface CardProps {
    /** 卡片标题（可空 —— 纯容器时不显示头部）。 */
    readonly title?: string;
    readonly testid?: string;
    /** 头部右侧的动作区。 */
    readonly actions?: Snippet;
    readonly children: Snippet;
  }

  const props: CardProps = $props();
</script>

<section class="pb-card" data-testid={props.testid}>
  {#if props.title !== undefined && props.title !== ''}
    <div class="pb-card-head">
      <h3>{props.title}</h3>
      {#if props.actions}{@render props.actions()}{/if}
    </div>
  {/if}
  <div class="pb-card-body">
    {@render props.children()}
  </div>
</section>
