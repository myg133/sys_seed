<!--
  图标（内联 SVG）。

  ⚠️ **不用图标库**：多一个依赖就多一处版本与安全面。
  路径逐字取自设计原型的 `<symbol id="i-*">`（见 `icons.ts`），
  才能与设计稿逐笔一致；颜色由 `currentColor` 从主题继承。
-->
<script lang="ts">
  import { ICON_PATHS } from './icons.js';
  import type { IconName } from './classes.js';

  interface IconProps {
    readonly name: IconName;
    readonly size?: number;
  }

  const props: IconProps = $props();
  const size = $derived(props.size ?? 18);
</script>

<svg
  class="pb-icon"
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width="1.7"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
>
  <!-- eslint-disable-next-line svelte/no-at-html-tags -- 常量路径表，不含用户输入 -->
  {@html ICON_PATHS[props.name]}
</svg>
