<!--
  沙箱（业务模块 `modules/sandbox`，与原型 `data-view="sandbox"` 对齐）。

  # 这一页故意写得很薄

  真正的渲染全交给 `SchemaPage`（元数据驱动）：字段、表头、表单、校验、
  游标分页、字段级权限，都由 `GET /api/schema/sandbox/<entity>` 决定。
  本文件只做一件事 —— **在一组实体之间切换**。

  # 为什么实体清单来自模块而不是这里

  本仓有硬约束（REQ-012 / AC-S-085 / `apps/shell/test/zero-code.test.ts`）：
  shell 源码里不许出现任何实体键。实体的所有者是模块，
  清单在 `modules/sandbox/frontend/entities.ts`，这里只 import。

  # 「数据范围」不在这里

  `scope-item` 不是元数据声明的实体（它返回裸数组、没有 schema 段），
  所以走不了通配渲染器，页面上不做。这是当前接口能力的边界，不是遗漏。
-->
<script lang="ts">
  import { Badge, Card, Icon, Notice } from '@base/ui';
  import type { ApiClient } from '@base/sdk';

  import SchemaPage from '../SchemaPage.svelte';
  import { i18nRuntime } from '../../lib/i18n';
  import {
    sandboxEntities,
    type SandboxEntity,
  } from '../../../../../modules/sandbox/frontend/entities';

  interface Props {
    readonly client: ApiClient;
    readonly permissions: readonly string[];
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  /** 模块标识（通配渲染器只认「模块 + 实体」两个参数）。 */
  const MODULE_ID = 'sandbox';

  /** 当前实体（默认第一个；清单为空时页面显示提示，不是崩）。 */
  let current = $state<SandboxEntity | undefined>(sandboxEntities[0]);
</script>

<div class="pb-page-head">
  <div>
    <p class="pb-eyebrow">{$i18n.t('nav.groupBusiness')}</p>
    <h1>{$i18n.t('nav.sandbox')}</h1>
    <p class="pb-page-sub">{$i18n.t('sandbox.pageDesc')}</p>
  </div>
  <div class="pb-page-actions">
    <!-- 切换实体：只换实体键，字段/表单/校验全由元数据决定 -->
    <div class="pb-seg">
      {#each sandboxEntities as entity (entity.key)}
        <button
          type="button"
          aria-pressed={current?.key === entity.key}
          onclick={() => (current = entity)}
          data-testid="sandbox-entity-tab"
          data-entity={entity.key}
        >
          {entity.label}
        </button>
      {/each}
    </div>
  </div>
</div>

{#if current === undefined}
  <!-- 清单为空：说明模块没声明实体，不是前端坏了 -->
  <Notice tone="warn">{$i18n.t('sandbox.noEntities')}</Notice>
{:else}
  <Notice tone="info">
    {$i18n.t('sandbox.metaDrivenPrefix')}
    <span class="pb-mono">GET /api/schema/{MODULE_ID}/{current.key}</span>
    {$i18n.t('sandbox.metaDrivenTail')}
  </Notice>

  <Card title={current.label}>
    {#snippet actions()}
      <span class="pb-small pb-muted">
        <Icon name="flask" size={13} /> {current?.note}
      </span>
    {/snippet}

    <!--
      ⚠️ `{#key}` 是必须的：`SchemaPage` 用 `$effect` 监听 `moduleId/entityKey`，
      但组件实例复用时分页游标栈（`cursors` / `pageIndex`）不会自动重置。
      换实体 = 换一次全新的页面实例，语义最干净。
    -->
    {#key current.key}
      <SchemaPage client={props.client} moduleId={MODULE_ID} entityKey={current.key} />
    {/key}
  </Card>
{/if}

<Card title={$i18n.t('sandbox.capsTitle')}>
  {#snippet actions()}
    <Badge tone="ok">{$i18n.t('sandbox.capsEnforced')}</Badge>
  {/snippet}
  <div class="pb-list">
    <div class="pb-list-row">
      <div class="pb-grow">
        <div class="pb-title">{$i18n.t('sandbox.cap1Title')}</div>
        <div class="pb-sub">{$i18n.t('sandbox.cap1Desc')}</div>
      </div>
      <span class="pb-mono pb-small pb-muted">SchemaProjector</span>
    </div>
    <div class="pb-list-row">
      <div class="pb-grow">
        <div class="pb-title">{$i18n.t('sandbox.cap2Title')}</div>
        <div class="pb-sub">{$i18n.t('sandbox.cap2Desc')}</div>
      </div>
      <span class="pb-mono pb-small pb-muted">nextCursor</span>
    </div>
    <div class="pb-list-row">
      <div class="pb-grow">
        <div class="pb-title">{$i18n.t('sandbox.cap3Title')}</div>
        <div class="pb-sub">{$i18n.t('sandbox.cap3Desc')}</div>
      </div>
      <span class="pb-mono pb-small pb-muted">sandbox:demo:secret</span>
    </div>
    <div class="pb-list-row">
      <div class="pb-grow">
        <div class="pb-title">{$i18n.t('sandbox.cap4Title')}</div>
        <div class="pb-sub">{$i18n.t('sandbox.cap4Desc')}</div>
      </div>
      <span class="pb-mono pb-small pb-muted">manifest.json</span>
    </div>
  </div>
</Card>
