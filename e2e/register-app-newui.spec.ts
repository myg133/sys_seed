/**
 * 新租户注册应用（REQ-020/REQ-023）。
 *
 * 判据：**clientId 留空也能注册成功** —— 平台契约里 clientId 必填，但新租户
 * 没有任何 OAuth 客户端，页面必须自动创建一个（否则用户根本不知道该填什么）。
 *
 * 前置：`aibridge` 租户（平台运维创建）+ 其管理员。
 */
import { expect, test, type Page } from '@playwright/test';

async function login(page: Page): Promise<void> {
  await page.goto('/login?shell=ball');
  await page.getByLabel('租户').fill('aibridge');
  await page.getByLabel('用户名').fill('admin@aibridge.local');
  await page.getByLabel('密码').fill('Aibridge!2026');
  await page.getByRole('button', { name: '登录' }).click();
  await expect(page.locator('.pb-app')).toBeVisible({ timeout: 20_000 });
}

test('新租户：clientId 留空也能注册应用（自动建客户端）', async ({ page }) => {
  await login(page);
  const ball = page.locator('[data-testid="fnav-ball"]');
  await ball.click();
  await page.locator('.pb-fnav-row[data-view="apps"]').click();
  await expect(ball).toHaveAttribute('aria-expanded', 'false');
  await expect(page.getByRole('heading', { level: 1, name: '应用注册表' })).toBeVisible({ timeout: 20_000 });
  await page.waitForTimeout(400);

  await page.getByRole('button', { name: '注册应用' }).click();
  const dialog = page.getByTestId('pb-modal');
  const name = `E2E 应用 ${Date.now()}`;
  await dialog.getByLabel('应用', { exact: true }).fill(name);
  await dialog.getByRole('button', { name: '保存' }).click();
  await expect(page.getByText('应用已注册')).toBeVisible({ timeout: 20_000 });
  await expect(page.getByText(name).first()).toBeVisible();
});
