<!--
  登录页（独立整页，与原型 `data-view="login"` 对齐）。

  # 为什么是独立整页而不是应用壳里的视图

  登录前**还没有会话**，谈不上导航 —— 套一个侧栏只会显示一堆点不动的菜单。
  所以这一页不挂在 `SidebarLayout` / `FloatingLayout` 里，而是自己撑满视口。

  # 逻辑没有重写，只是换外观

  | 环节 | 复用 |
  |---|---|
  | 认证 | `props.app.auth.login()`（`createAppApi()` 单实例，见 Props 注释） |
  | 错误码 → 中文 | `@base/sdk` 的 `ApiError.code` + i18n 的 `error.<CODE>` 键 |
  | 强制 SSO | `403 SSO_REQUIRED` 的 `params.ssoProviders`（D109） |
  | 企业入口探测 | `listProviders()`（按租户拉，AC-S-109） |

  # 四个状态（对应原型的分段切换）

  | 状态 | 触发 |
  |---|---|
  | 默认 | 首次进入 |
  | 凭证错误 | `INVALID_CREDENTIALS` → 告警块 + 红框 |
  | 强制 SSO | `SSO_REQUIRED` → 收起密码表单，只留企业入口 |
  | 缺租户 | 租户为空 → 不发请求，提示并标红租户框 |

  # ⚠️ 标签文字不能改

  E2E 里 15 处 `getByLabel('租户' / '用户名' / '密码')` 依赖这三处 `<label>` 的**精确文字**。
  改文案会让那 15 条用例全红 —— 要改先改测试。
-->
<script lang="ts">
  import { ApiError } from '@base/sdk';
  import { Icon } from '@base/ui';
  import { i18nRuntime } from '../lib/i18n';
  import type { AppApi } from '../lib/api';
  import type { SessionState } from '../AppNew.svelte';
  import {
    listProviders,
    providersFromParams,
    type SsoProviderView,
  } from '../lib/sso-api';

  interface Props {
    /**
     * ⚠️ **必须由父组件传入**，不能在这里 `createAppApi()`。
     *
     * `createAppApi()` 每次调用都新建一份**内存会话**与绑定它的 SDK 客户端。
     * 页面自己再建一个 → 登录写进实例 A，而页面请求走实例 B → **全部 401**。
     * 这是实测踩到的坑。
     */
    readonly app: AppApi;
    readonly onlogin: (session: SessionState) => void;
    /** 品牌名（登录页左侧展示）。 */
    readonly brand?: string;
    /** 当前语言等元信息（表单下方一行）。 */
    readonly locale?: string;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  /** 四种登录状态（原型 `.login-stage[data-state]`）。 */
  type LoginState = 'default' | 'bad-credentials' | 'sso-required' | 'tenant-missing';

  let tenant = $state('tenant-a');
  let username = $state('');
  let password = $state('');
  let busy = $state(false);
  let loginState = $state<LoginState>('default');
  /** 错误码（有值时渲染告警块）。 */
  let errorCode = $state('');
  /** 已经解码好的错误文案（避免模板里反复翻译）。 */
  let errorText = $state('');
  /** 强制 SSO 时后端给的企业入口。 */
  let providers = $state<readonly SsoProviderView[]>([]);

  const brandName = $derived(
    props.brand === undefined || props.brand === ''
      ? $i18n.t('common.platformTitle')
      : props.brand,
  );

  /** 副标题随状态变化（与原型一致）。 */
  const lede = $derived(
    loginState === 'sso-required' ? $i18n.t('login.ssoRequiredLede') : $i18n.t('login.lede'),
  );

  /**
   * 错误码 → 中文。
   *
   * 复用 `@base/i18n` 的 `error.<CODE>` 键族（后端只给稳定 code，不拼中文）。
   * 键缺失时退回 code 本身 —— 技术信息比「未知错误」有用。
   */
  function textOf(code: string, params?: Record<string, string | number>): string {
    const text = i18n.t(`error.${code}`, params);
    return text === '?' ? code : text;
  }

  /** 统一落地错误：状态 + 文案 + 错误码。 */
  function fail(code: string, next: LoginState, params?: Record<string, string | number>): void {
    loginState = next;
    errorCode = code;
    errorText = textOf(code, params);
  }

  /**
   * 处理 `403 SSO_REQUIRED`：把后端给的入口渲染出来。
   *
   * 关键语义（AC-S-021）：**不能**把 SSO_REQUIRED 显示成「用户名或密码不正确」——
   * 那会让用户以为是自己密码错，实际是这个租户不允许密码登录。
   *
   * 返回 `true` = 已按强制 SSO 处理。
   */
  function adoptForcedSso(caught: unknown): boolean {
    if (!(caught instanceof ApiError) || caught.code !== 'SSO_REQUIRED') {
      return false;
    }
    const fromParams = providersFromParams(caught.params);
    if (fromParams.length > 0) {
      // 后端给的入口比之前探测的更可信：走到这里说明本地登录确实被拒了。
      providers = fromParams;
    }
    fail('SSO_REQUIRED', 'sso-required');
    return true;
  }

  /** 拉当前租户的企业入口（失败静默 —— 不能因为探测失败就挡住密码登录）。 */
  async function probeProviders(tenantId: string): Promise<void> {
    if (tenantId === '') {
      providers = [];
      return;
    }
    try {
      providers = await listProviders(props.app.client, tenantId);
    } catch {
      providers = [];
    }
  }

  async function submit(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    errorCode = '';
    errorText = '';

    const tenantId = tenant.trim();
    if (tenantId === '') {
      // 不发一个必然 401 的请求（后端缺租户头 → TENANT_CONTEXT_MISSING）。
      fail('TENANT_CONTEXT_MISSING', 'tenant-missing');
      return;
    }
    if (username.trim() === '' || password === '') {
      loginState = 'default';
      errorCode = 'client.VALIDATION';
      errorText = $i18n.t('common.tenantCredentialsRequired');
      return;
    }

    busy = true;
    loginState = 'default';
    try {
      await props.app.auth.login({ tenantId, username: username.trim(), password });
      const auth = props.app.auth.state;
      props.onlogin({
        authenticated: true,
        userId: auth.userId ?? username.trim(),
        tenantId: auth.tenantId ?? tenantId,
        permissions: auth.permissions,
        globalRoles: auth.globalRoles ?? [],
        displayName: auth.userId ?? username.trim(),
      });
    } catch (caught) {
      // ① 强制 SSO 优先：必须先判，不能落到「凭证错误」。
      if (adoptForcedSso(caught)) {
        return;
      }
      // ② 其余错误：按 code 渲染中文。
      if (caught instanceof ApiError) {
        const next: LoginState =
          caught.code === 'INVALID_CREDENTIALS' ? 'bad-credentials' : 'default';
        fail(caught.code, next, caught.params as Record<string, string | number> | undefined);
      } else {
        fail('client.NETWORK_ERROR', 'default');
      }
    } finally {
      busy = false;
    }
  }

  /** 租户变化：重新探测企业入口，并清掉「缺租户」的红框。 */
  function onTenantInput(): void {
    if (loginState === 'tenant-missing') {
      loginState = 'default';
      errorCode = '';
      errorText = '';
    }
    void probeProviders(tenant.trim());
  }

  /** 企业入口点击：OIDC 整页跳转；其余类型如实说明未支持。 */
  function useProvider(provider: SsoProviderView): void {
    if (
      provider.type === 'oidc' &&
      provider.authorizeUrl !== undefined &&
      provider.authorizeUrl !== ''
    ) {
      globalThis.location?.assign(provider.authorizeUrl);
      return;
    }
    // LDAP 需要单独的「目录账号」表单，不在本页范围内 ——
    // 如实提示，而不是给一个点了没反应的按钮。
    errorCode = '';
    errorText = $i18n.t('login.providerUnsupported');
  }

  /** 进入页面探测一次（默认租户已填好）。 */
  $effect(() => {
    void probeProviders(tenant.trim());
  });
</script>

<div class="pb-auth-page">
  <div class="pb-login-stage" data-state={loginState} data-testid="login-stage">
    <!-- 左侧品牌区（窄屏隐藏要点列表，见 CSS 的 @media） -->
    <div class="pb-login-brand">
      <div class="pb-login-brand-inner">
        <div class="pb-brand-mark pb-login-brand-mark">{brandName.slice(0, 1)}</div>
        <h2>{brandName}</h2>
        <p class="pb-login-brand-lede">{$i18n.t('login.brandLede')}</p>
        <ul class="pb-login-points">
          <li><Icon name="check" size={15} />{$i18n.t('login.point1')}</li>
          <li><Icon name="check" size={15} />{$i18n.t('login.point2')}</li>
          <li><Icon name="check" size={15} />{$i18n.t('login.point3')}</li>
        </ul>
        <div class="pb-login-brand-foot">{$i18n.t('login.brandFoot')}</div>
      </div>
    </div>

    <!-- 右侧表单区 -->
    <div class="pb-login-panel">
      <div class="pb-login-card">
        <h2>{$i18n.t('common.login')}</h2>
        <p class="pb-login-lede">{lede}</p>

        {#if errorText !== ''}
          <div
            class="pb-login-alert"
            class:pb-login-alert--warn={loginState === 'sso-required'}
            role="alert"
            data-testid="login-alert"
          >
            <Icon name="alert" size={16} />
            <div class="pb-grow">
              <strong>{$i18n.t('login.alertTitle')}</strong>
              <div class="pb-small">{errorText}</div>
              {#if errorCode !== ''}
                <div class="pb-mono pb-login-alert-code">{errorCode}</div>
              {/if}
            </div>
          </div>
        {/if}

        <form onsubmit={(event) => void submit(event)} data-testid="login-form" novalidate>
          <div class="pb-field">
            <!-- ⚠️ 标签文字是 E2E 定位锚点，不要改 -->
            <label class="pb-field-label" for="login-tenant">
              {$i18n.t('common.tenant')} <span class="pb-login-required">*</span>
            </label>
            <input
              id="login-tenant"
              class="pb-input pb-login-tenant"
              bind:value={tenant}
              oninput={onTenantInput}
              placeholder={$i18n.t('common.tenantPlaceholder')}
              autocomplete="organization"
            />
            <span class="pb-field-hint">{$i18n.t('login.tenantHint')}</span>
          </div>

          <!-- 强制 SSO 时收起密码表单（原型同款） -->
          {#if loginState !== 'sso-required'}
            <div class="pb-field">
              <label class="pb-field-label" for="login-username">{$i18n.t('common.username')}</label>
              <input
                id="login-username"
                class="pb-input"
                bind:value={username}
                autocomplete="username"
              />
            </div>

            <div class="pb-field">
              <label class="pb-field-label" for="login-password">{$i18n.t('common.password')}</label>
              <input
                id="login-password"
                class="pb-input"
                type="password"
                bind:value={password}
                autocomplete="current-password"
              />
              <div class="pb-row pb-row--between" style="margin-top:2px">
                <label class="pb-checkbox">
                  <input type="checkbox" checked /> {$i18n.t('login.rememberTenant')}
                </label>
                <button
                  class="pb-btn pb-btn--ghost pb-btn--sm"
                  type="button"
                  onclick={() => {
                    errorCode = '';
                    errorText = $i18n.t('login.forgotHint');
                  }}>{$i18n.t('login.forgotPassword')}</button
                >
              </div>
            </div>

            <button class="pb-btn pb-btn--primary pb-login-submit" type="submit" disabled={busy}>
              {$i18n.t(busy ? 'common.loggingIn' : 'common.login')}
            </button>
          {/if}
        </form>

        {#if providers.length > 0}
          {#if loginState !== 'sso-required'}
            <div class="pb-login-alt">{$i18n.t('login.or')}</div>
          {/if}
          <div class="pb-login-sso">
            {#each providers as provider (provider.id)}
              <button
                class="pb-btn pb-login-sso-btn"
                type="button"
                data-testid="sso-provider"
                onclick={() => useProvider(provider)}
              >
                <Icon name={provider.type === 'ldap' ? 'layers' : 'shield'} size={16} />
                {provider.type === 'ldap'
                  ? $i18n.t('login.useLdap')
                  : $i18n.t('login.useEnterprise')}
              </button>
            {/each}
          </div>
        {/if}

        <p class="pb-login-foot">{$i18n.t('login.foot')}</p>
      </div>

      {#if props.locale !== undefined && props.locale !== ''}
        <div class="pb-login-meta">
          <span>{props.locale}</span>
        </div>
      {/if}
    </div>
  </div>
</div>
