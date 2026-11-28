<!--
  占位视图（尚未实现的页面）。

  为什么不直接空白：菜单里点进去见空白，用户会以为坏了。
  这里明确说「还没实现」并给出返回入口，同时保持原型的外观。
-->
<script lang="ts">
  import { i18nRuntime } from '../../lib/i18n';
  import { Button, Empty } from '@base/ui';

  interface Props {
    readonly route: string;
    readonly onback: () => void;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  /** 路由 → 页面名（给用户看的，不是 id）。 */
  const TITLES: Record<string, string> = {
    inbox: 'nav.inbox',
    sandbox: 'nav.sandbox',
    files: 'nav.files',
    oauth: 'nav.oauth',
    config: 'nav.config',
    account: 'nav.account',
    design: 'nav.design',
  };
</script>

<div class="pb-page-head">
  <div>
    <h1>{$i18n.t(TITLES[props.route] ?? props.route)}</h1>
    <p class="pb-page-sub">{$i18n.t('pending.placeholderHint')}</p>
  </div>
</div>

<div class="pb-card">
  <Empty
    title={$i18n.t('pending.notWired')}
    icon="layers"
    testid="placeholder-view"
  >
    {$i18n.t('pending.hintWithRoute')}<code>{props.route}</code>
  </Empty>
  <div style="display:flex;justify-content:center;padding-bottom:20px">
    <Button onclick={props.onback}>{$i18n.t('common.backToWorkbench')}</Button>
  </div>
</div>
