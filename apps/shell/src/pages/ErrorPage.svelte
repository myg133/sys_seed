<!--
  错误页（独立整页，与原型 `data-view="error"` 对齐）。

  # 为什么是独立整页

  错误页不该让用户看见侧栏 —— 那会让人以为「还能点别的菜单继续用」，
  实际当前请求已经失败。整页居中、只给「返回 / 重试 / 复制 trace」三个出口。

  # 三条规则（原型 `data-view="error"` 里写死的，本仓当真）

  ① 用户文案由**前端按 `code` 渲染**，后端不拼中文（`error.<CODE>` 键族）；
  ② 任何错误都展示 `trace_id`，便于按链路排障；
  ③ **资源越权与不存在返回同一个 404**，不泄露存在性。

  第 ③ 条是安全要求：`403` 只用于「你明确无权访问这个功能」（权限点缺失），
  「这条记录不属于你」一律走 404，两种在响应层就无法区分。

  # 与既有 403 页的关系

  本组件是 `ForbiddenPage.svelte` 的超集：既有 403 用法（`required` 权限点）
  照旧走 `kind="forbidden"`。旧壳与新壳共用这一份。
-->
<script lang="ts">
  import { Button, Icon } from '@base/ui';
  import type { IconName } from '@base/ui';
  import { i18nRuntime } from '../lib/i18n';

  /** 错误页的四种形态（对应原型四个卡片）。 */
  export type ErrorKind = 'forbidden' | 'not-found' | 'server' | 'unavailable';

  interface Props {
    readonly kind: ErrorKind;
    /** 缺少的权限点（仅 `forbidden` 用；空串 = 未知路由）。 */
    readonly required?: string;
    /** 后端给的稳定错误码（缺省按 kind 推导）。 */
    readonly code?: string;
    /** 链路 id（有就展示，没有就不展示 —— 不编一个假的）。 */
    readonly traceId?: string;
    readonly onBack?: () => void;
    /** 「重试」回调（缺省不渲染重试按钮）。 */
    readonly onRetry?: () => void;
    /** 切换到别的账号（缺省不渲染）。 */
    readonly onSwitchAccount?: () => void;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  /** 每种形态的固定外观（图标 / 色系 / 默认错误码 / 文案键）。 */
  const SPEC: Record<
    ErrorKind,
    {
      readonly status: string;
      readonly icon: IconName;
      /** 审计用：`--warn` 系还是 `--danger` 系。 */
      readonly tone: 'warn' | 'danger' | 'info' | 'neutral';
      readonly defaultCode: string;
      readonly titleKey: string;
      readonly bodyKey: string;
    }
  > = {
    forbidden: {
      status: '403',
      icon: 'shield',
      tone: 'warn',
      defaultCode: 'INSUFFICIENT_PERMISSION',
      titleKey: 'errorPage.forbiddenTitle',
      bodyKey: 'errorPage.forbiddenBody',
    },
    'not-found': {
      status: '404',
      icon: 'search',
      tone: 'neutral',
      defaultCode: 'RESOURCE_NOT_FOUND',
      titleKey: 'errorPage.notFoundTitle',
      bodyKey: 'errorPage.notFoundBody',
    },
    server: {
      status: '500',
      icon: 'alert',
      tone: 'danger',
      defaultCode: 'INTERNAL_ERROR',
      titleKey: 'errorPage.serverTitle',
      bodyKey: 'errorPage.serverBody',
    },
    unavailable: {
      status: '503',
      icon: 'clock',
      tone: 'info',
      defaultCode: 'MODULE_UNAVAILABLE',
      titleKey: 'errorPage.unavailableTitle',
      bodyKey: 'errorPage.unavailableBody',
    },
  };

  const spec = $derived(SPEC[props.kind]);
  /** 展示的错误码：显式传入的优先，否则用该形态的默认码。 */
  const shownCode = $derived(
    props.code !== undefined && props.code !== '' ? props.code : spec.defaultCode,
  );

  /** 复制 trace_id（失败就什么都不做 —— 剪贴板可能被策略禁用）。 */
  let copied = $state(false);
  async function copyTrace(): Promise<void> {
    if (props.traceId === undefined || props.traceId === '') {
      return;
    }
    try {
      await globalThis.navigator?.clipboard?.writeText(props.traceId);
      copied = true;
      globalThis.setTimeout(() => (copied = false), 1600);
    } catch {
      // 剪贴板不可用：用户仍能手动选中文字。
    }
  }
</script>

<div class="pb-error-page" data-testid="error-page" data-kind={props.kind}>
  <article
    class="pb-error-card pb-error-page"
    class:pb-error-page--warn={spec.tone === 'warn'}
    class:pb-error-page--danger={spec.tone === 'danger'}
    class:pb-error-page--info={spec.tone === 'info'}
  >
    <div class="pb-error-icon"><Icon name={spec.icon} size={22} /></div>
    <div class="pb-error-code" data-testid="error-status">{spec.status}</div>
    <h3>{$i18n.t(spec.titleKey)}</h3>
    <p>
      {$i18n.t(spec.bodyKey)}
      {#if props.kind === 'forbidden' && props.required !== undefined && props.required !== ''}
        <span class="pb-mono">{props.required}</span>
      {/if}
    </p>

    <div class="pb-error-meta">
      <span class="pb-tag">{shownCode}</span>
      {#if props.traceId !== undefined && props.traceId !== ''}
        <span class="pb-mono" data-testid="error-trace">trace {props.traceId}</span>
      {/if}
    </div>

    <div class="pb-row" style="gap:8px;flex-wrap:wrap;justify-content:center">
      {#if props.onBack !== undefined}
        <Button variant="primary" onclick={() => props.onBack?.()}>
          {$i18n.t('common.backToWorkbench')}
        </Button>
      {/if}
      {#if props.onRetry !== undefined}
        <Button
          variant={props.onBack === undefined ? 'primary' : 'secondary'}
          onclick={() => props.onRetry?.()}
        >
          {$i18n.t('errorPage.retry')}
        </Button>
      {/if}
      {#if props.onSwitchAccount !== undefined}
        <Button variant="ghost" onclick={() => props.onSwitchAccount?.()}>
          {$i18n.t('errorPage.switchAccount')}
        </Button>
      {/if}
      {#if props.traceId !== undefined && props.traceId !== ''}
        <Button variant="ghost" onclick={() => void copyTrace()}>
          {$i18n.t(copied ? 'errorPage.copied' : 'errorPage.copyTrace')}
        </Button>
      {/if}
    </div>
  </article>
</div>
