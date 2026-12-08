/**
 * 应用注册表「接入配置」：一键生成 + 复制应用端需要的四项配置（REQ-020）。
 *
 * 判据：配置文本包含 PLATFORM_BASE_URL / TENANT_ID / APP_ID / SERVICE_TOKEN，
 * 且「一键复制」后按钮变「已复制」（局域网 http 下走 execCommand 兜底）。
 */
import { expect, test, type Page } from '@playwright/test';

test('应用注册表：接入配置一键复制', async ({ page }) => {
  await page.goto('/login?shell=ball');
  await page.getByLabel('租户').fill('aibridge');
  await page.getByLabel('用户名').fill('mayg@anchnet.com');
  await page.getByLabel('密码').fill('123456789012');
  await page.getByRole('button', { name: '登录' }).click();
  await expect(page.locator('.pb-app')).toBeVisible({ timeout: 20_000 });

  const ball = page.locator('[data-testid="fnav-ball"]');
  await ball.click();
  await page.locator('.pb-fnav-row[data-view="apps"]').click();
  await expect(ball).toHaveAttribute('aria-expanded', 'false');
  await expect(page.getByRole('heading', { level: 1, name: '应用注册表' })).toBeVisible({ timeout: 20_000 });
  await page.waitForTimeout(400);

  await page.getByRole('button', { name: '接入配置' }).first().click();
  const dialog = page.getByTestId('pb-modal');
  await expect(dialog).toBeVisible();
  const text = await dialog.getByTestId('provision-text').innerText();
  console.log('PROVISION:\n' + text.replace(/PLATFORM_SERVICE_TOKEN=.*/, 'PLATFORM_SERVICE_TOKEN=<redacted>'));
  expect(text).toContain('PLATFORM_BASE_URL=');
  expect(text).toContain('PLATFORM_TENANT_ID=aibridge');
  expect(text).toContain('PLATFORM_APP_ID=');
  expect(text).toContain('PLATFORM_SERVICE_TOKEN=sat.');

  await dialog.getByRole('button', { name: '一键复制' }).click();
  await expect(dialog.getByRole('button', { name: '已复制' })).toBeVisible();
});
