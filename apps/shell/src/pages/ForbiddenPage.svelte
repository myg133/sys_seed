<!-- 403 页。 -->
<script lang="ts">
  import { Button } from '@base/ui';
  import { i18nRuntime } from '../lib/i18n';

  interface Props {
    /** 缺少的权限点（空串 = 未知路由）。 */
    readonly required: string;
    readonly onback: () => void;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();
</script>

<div class="base-ui-table-wrap">
  <div class="base-ui-empty" data-testid="forbidden">
    <div class="base-ui-empty-title">403 · {$i18n.t('common.forbiddenMessage')}</div>
    <div>
      {#if props.required !== ''}
        {$i18n.t('common.requiredPermission')} <span class="base-ui-tag">{props.required}</span>
      {:else}
        {$i18n.t('common.forbiddenMessage')}
      {/if}
    </div>
    <div style="margin-top:14px">
      <Button onclick={props.onback}>{$i18n.t('common.backToWorkbench')}</Button>
    </div>
  </div>
</div>
