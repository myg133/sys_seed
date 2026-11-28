<!--
  登录页（UI 重构版）。

  ⚠️ 逻辑复用旧壳：`createAppApi()` 的登录方法 + sessionStorage 落盘，
  这里只换外观。字段仍是「租户 / 用户名 / 密码」三项（D98）。
-->
<script lang="ts">
  import { Button } from '@base/ui';
  import { i18nRuntime } from '../lib/i18n';
  import { Notice } from '@base/ui';
  import type { AppApi } from '../lib/api';
  import type { SessionState } from '../AppNew.svelte';

  interface Props {
    /**
     * ⚠️ **必须由父组件传入**，不能在这里 `createAppApi()`。
     *
     * `createAppApi()` 每次调用都新建一份**内存会话**（`current`）与
     * 一个绑定它的 SDK 客户端。页面自己再建一个 → 登录写进实例 A，
     * 而页面请求走实例 B → **全部 401**。这是实测踩到的坑。
     */
    readonly app: AppApi;
    readonly onlogin: (session: SessionState) => void;
  }

  const props: Props = $props();

  const i18n = i18nRuntime();

  let tenant = $state('tenant-a');
  let username = $state('');
  let password = $state('');
  let busy = $state(false);
  let error = $state('');

  async function submit(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    error = '';

    if (tenant.trim() === '' || username.trim() === '' || password === '') {
      error = $i18n.t('common.tenantCredentialsRequired');
      return;
    }

    busy = true;
    try {
      await props.app.auth.login({
        tenantId: tenant.trim(),
        username: username.trim(),
        password,
      });
      // 登录态由 `auth` 维护，这里读回来再交给壳（单一数据源）。
      const state = props.app.auth.state;
      props.onlogin({
        authenticated: true,
        userId: state.userId ?? username.trim(),
        tenantId: state.tenantId ?? tenant.trim(),
        permissions: state.permissions,
        displayName: state.userId ?? username.trim(),
      });
    } catch (caught) {
      error = caught instanceof Error ? caught.message : $i18n.t('common.loginFailed');
    } finally {
      busy = false;
    }
  }
</script>

<form class="login-form" onsubmit={(event) => void submit(event)} data-testid="login-form">
  <h1>{$i18n.t('common.login')}</h1>

  {#if error !== ''}
    <Notice tone="danger">{error}</Notice>
  {/if}

  <div class="base-ui-field">
    <label for="login-tenant">{$i18n.t('common.tenant')}</label>
    <input id="login-tenant" class="base-ui-input" bind:value={tenant}
           placeholder={$i18n.t('common.tenantPlaceholder')} autocomplete="organization" />
  </div>

  <div class="base-ui-field">
    <label for="login-username">{$i18n.t('common.username')}</label>
    <input id="login-username" class="base-ui-input" bind:value={username}
           autocomplete="username" />
  </div>

  <div class="base-ui-field">
    <label for="login-password">{$i18n.t('common.password')}</label>
    <input id="login-password" class="base-ui-input" type="password" bind:value={password}
           autocomplete="current-password" />
  </div>

  <Button variant="primary" type="submit" disabled={busy}>
    {$i18n.t(busy ? 'common.loggingIn' : 'common.login')}
  </Button>
</form>

<style>
  .login-form {
    display: flex;
    flex-direction: column;
    gap: 12px;
    width: 288px;
    padding: 22px;
    border: 1px solid var(--ui-border);
    border-radius: var(--ui-radius);
    background: var(--ui-bg);
    box-shadow: var(--ui-shadow-md);
  }

  .login-form h1 {
    margin: 0 0 2px;
    font-size: 17px;
    font-weight: 600;
  }
</style>
