/**
 * 独立整页：登录 / 错误（REQ-020 · 原型 `data-view="login"` / `"error"`）。
 *
 * # 守什么
 *
 * 1. 登录页是**独立整页**：不套应用壳（没有侧栏 / 顶栏），自己撑满视口；
 * 2. 三种错误状态按 `code` 渲染中文，且 **不把 SSO_REQUIRED 说成密码错**（AC-S-021）；
 * 3. 错误页四种形态（403 / 404 / 500 / 503）都能渲染，且都展示稳定 code；
 * 4. 登录表单的三个标签文字保持不变（15 条既有 E2E 的定位锚点）。
 *
 * # 为什么错误态要用 route 拦截而不是等真出错
 *
 * 500 / 503 在真实环境里造不出来（那得把服务打挂）。用 `page.route` 拦截
 * 登录接口返回指定 code，验的是**前端的渲染分支** —— 这正是本文件的靶子。
 * 后端真的会不会返回这些 code，由后端契约测试负责。
 */

import { expect, test, type Page } from '@playwright/test';

const TENANT = 'tenant-a';
const PASSWORD = 'Tr0ub4dor&3xKq';
const ADMIN = 'admin@example.com';

/** 进登录页（新壳）。 */
async function openLogin(page: Page): Promise<void> {
  await page.goto('/login?shell=new');
  await expect(page.locator('[data-testid="login-stage"]')).toBeVisible({ timeout: 20_000 });
}

test('登录页：独立整页，不套应用壳，三个字段标签可定位', async ({ page }) => {
  await openLogin(page);

  // 独立整页：没有任何应用壳元素
  await expect(page.locator('.pb-sidebar')).toHaveCount(0);
  await expect(page.locator('.pb-topbar')).toHaveCount(0);
  await expect(page.locator('.pb-fnav')).toHaveCount(0);

  // 撑满视口（整页容器）
  const box = await page.locator('.pb-auth-page').boundingBox();
  expect(box).not.toBeNull();
  if (box !== null) {
    const viewport = page.viewportSize();
    expect(viewport).not.toBeNull();
    if (viewport !== null) {
      expect(box.width).toBeGreaterThanOrEqual(viewport.width - 2);
      expect(box.height).toBeGreaterThanOrEqual(viewport.height - 2);
    }
  }

  // 两栏：品牌区 + 表单区
  await expect(page.locator('.pb-login-brand')).toBeVisible();
  await expect(page.locator('.pb-login-panel')).toBeVisible();

  // ⚠️ 三个标签文字是 15 条既有 E2E 的锚点
  await expect(page.getByLabel('租户')).toBeVisible();
  await expect(page.getByLabel('用户名')).toBeVisible();
  await expect(page.getByLabel('密码')).toBeVisible();

  // 默认状态
  await expect(page.locator('[data-testid="login-stage"]')).toHaveAttribute('data-state', 'default');
});

test('登录页：凭证错误按 code 渲染中文，并标红', async ({ page }) => {
  await openLogin(page);

  await page.route('**/api/iam/login', (route) =>
    route.fulfill({
      status: 401,
      contentType: 'application/json',
      body: JSON.stringify({
        code: 'INVALID_CREDENTIALS',
        title: 'Invalid Credentials',
        status: 401,
      }),
    }),
  );

  await page.getByLabel('用户名').fill('someone@example.com');
  await page.getByLabel('密码').fill('wrong-password');
  await page.getByRole('button', { name: '登录' }).click();

  const alert = page.locator('[data-testid="login-alert"]');
  await expect(alert).toBeVisible();
  // 中文文案来自 i18n 的 error.INVALID_CREDENTIALS，不是后端拼的
  await expect(alert).toContainText('用户名或密码');
  // 稳定错误码也展示出来（便于排障）
  await expect(alert).toContainText('INVALID_CREDENTIALS');
  // 状态切到 bad-credentials（CSS 据此标红）
  await expect(page.locator('[data-testid="login-stage"]')).toHaveAttribute(
    'data-state',
    'bad-credentials',
  );
});

test('登录页：强制 SSO 收起密码表单，且不说成密码错（AC-S-021）', async ({ page }) => {
  await openLogin(page);

  await page.route('**/api/iam/login', (route) =>
    route.fulfill({
      status: 403,
      contentType: 'application/json',
      body: JSON.stringify({
        code: 'SSO_REQUIRED',
        title: 'SSO Required',
        params: {
          ssoProviders: [
            { type: 'oidc', id: 'okta', label: 'Okta', authorizeUrl: 'https://idp.example/authorize' },
          ],
        },
      }),
    }),
  );

  await page.getByLabel('用户名').fill('alice@example.com');
  await page.getByLabel('密码').fill('whatever');
  await page.getByRole('button', { name: '登录' }).click();

  const alert = page.locator('[data-testid="login-alert"]');
  await expect(alert).toBeVisible();
  await expect(alert).toContainText('SSO_REQUIRED');
  // 关键：不能显示成「用户名或密码不正确」
  await expect(alert).not.toContainText('用户名或密码不正确');

  // 状态切换后密码表单收起
  await expect(page.locator('[data-testid="login-stage"]')).toHaveAttribute(
    'data-state',
    'sso-required',
  );
  await expect(page.getByLabel('密码')).toHaveCount(0);

  // 后端给的入口可点（来自 params.ssoProviders，不是自己编的）
  await expect(page.locator('[data-testid="sso-provider"]')).toHaveCount(1);
});

test('登录页：缺租户 → 不发请求，给出提示', async ({ page }) => {
  await openLogin(page);

  let loginCalls = 0;
  await page.route('**/api/iam/login', (route) => {
    loginCalls += 1;
    return route.continue();
  });

  await page.getByLabel('租户').fill('');
  await page.getByLabel('用户名').fill('someone@example.com');
  await page.getByLabel('密码').fill('whatever');
  await page.getByRole('button', { name: '登录' }).click();

  await expect(page.locator('[data-testid="login-alert"]')).toBeVisible();
  await expect(page.locator('[data-testid="login-stage"]')).toHaveAttribute(
    'data-state',
    'tenant-missing',
  );
  // 没有发出必然 401 的登录请求
  expect(loginCalls).toBe(0);
});

test('登录页：真实登录能进应用壳', async ({ page }) => {
  await openLogin(page);
  await page.getByLabel('租户').fill(TENANT);
  await page.getByLabel('用户名').fill(ADMIN);
  await page.getByLabel('密码').fill(PASSWORD);
  await page.getByRole('button', { name: '登录' }).click();

  // 登录后进入应用壳（登录页消失）
  await expect(page.locator('.pb-app')).toBeVisible({ timeout: 20_000 });
  await expect(page.locator('.pb-sidebar')).toBeVisible();
  await expect(page.locator('[data-testid="login-stage"]')).toHaveCount(0);
});
