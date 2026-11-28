<!--
  表格（表头 + 行 slot）。

  ⚠️ **不做泛型列配置**：本平台各页的列宽/对齐差异大，硬套一套配置会把
  特殊列（操作列、身份列）逼成 hack。这里只锁**边框与行高**，列由页面写。
-->
<script lang="ts">
  import type { Snippet } from 'svelte';

  interface TableProps {
    readonly testid?: string;
    readonly head: Snippet;
    readonly children: Snippet;
  }

  const props: TableProps = $props();
</script>

<div class="base-ui-table-wrap">
  <table class="base-ui-table" data-testid={props.testid}>
    <thead>{@render props.head()}</thead>
    <tbody>{@render props.children()}</tbody>
  </table>
</div>
