<!--
  403 页（`ErrorPage` 的薄包装）。

  # 为什么还要这一层

  `AppNew.svelte` 等既有调用点用的是「缺少某个权限点 → 403」这个具体形状
  （`required` + `onback`）。保留这层包装，调用点一行不用改，
  而视觉与文案统一到 `ErrorPage` —— 将来要加 trace_id、重试按钮只改一处。

  新代码请直接用 `ErrorPage`（它支持 403 / 404 / 500 / 503 四种形态）。
-->
<script lang="ts">
  import ErrorPage from './ErrorPage.svelte';

  interface Props {
    /** 缺少的权限点（空串 = 未知路由）。 */
    readonly required: string;
    readonly onback: () => void;
  }

  const props: Props = $props();
</script>

<ErrorPage
  kind="forbidden"
  required={props.required}
  onBack={props.onback}
  onSwitchAccount={() => {
    // 「切换账号」= 回到登录页重新登录（会话由壳持有，回登录页即可）。
    globalThis.location?.assign('/login');
  }}
/>
