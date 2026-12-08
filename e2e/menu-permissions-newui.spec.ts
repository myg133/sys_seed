/**
 * 菜单按权限显示（REQ-020/REQ-023 的菜单权限回归）。
 *
 * 判据：**没有权限点的菜单不出现**。此前 `inbox` / `sandbox` 的 `permission`
 * 是 `null`（任何登录用户都能看到），点进去才 403；租户管理则因为内置管理员
 * 的权限是注册表全集而出现在所有租户里（后端只认 `platform-ops`）。
 */
import { expect, test } from '@playwright/test';

async function login(page: import('@playwright/test').Page, user: string): Promise<void> {
  await page.goto('/login?shell=ball');
  await page.getByLabel('租户').fill('tenant-a');
  await page.getByLabel('用户名').fill(user);
  await page.getByLabel('密码').fill('Tr0ub4dor&3xKq');
  await page.getByRole('button', { name: '登录' }).click();
  await expect(page.locator('.pb-app')).toBeVisible({ timeout: 20_000 });
}

test('无权限账号的菜单只剩个人项', async ({ page }) => {
  await login(page, 'u-perm-none@example.com');
  const ball = page.locator('[data-testid="fnav-ball"]');
  await ball.click();
  await page.waitForTimeout(400);
  const views = await page.locator('.pb-fnav-row').evaluateAll((els) =>
    els.map((el) => el.getAttribute('data-view')),
  );
  console.log('u-perm-none 可见菜单:', JSON.stringify(views));
  expect(views).not.toContain('inbox');
  expect(views).not.toContain('sandbox');
  expect(views).not.toContain('files');
  expect(views).not.toContain('tenants');
});

test('管理员仍有待办与沙箱', async ({ page }) => {
  await login(page, 'admin@example.com');
  const ball = page.locator('[data-testid="fnav-ball"]');
  await ball.click();
  await page.waitForTimeout(400);
  const views = await page.locator('.pb-fnav-row').evaluateAll((els) =>
    els.map((el) => el.getAttribute('data-view')),
  );
  console.log('admin 可见菜单:', JSON.stringify(views));
  expect(views).toContain('inbox');
  expect(views).toContain('sandbox');
  expect(views).not.toContain('tenants');
});
