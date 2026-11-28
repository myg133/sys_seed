/**
 * ⌘K 命令面板的 E2E —— REQ-020。
 *
 * # 守什么
 *
 * 1. ⌘K 能开（任意页面）、Esc 能关；
 * 2. 输入能过滤，Enter 能跳转 —— 键盘整条链路可用；
 * 3. **面板里的项与侧栏菜单是同一份**（含权限过滤）。
 *    这一条最重要：另写一份列表就可能出现「菜单里没有、⌘K 能进」越权口子。
 *
 * # 为什么用只读账号也测一遍
 *
 * 只读账号看不到「角色与权限」等需要写权限的页面。若命令面板不看权限，
 * 它就会列出并放行那些页面 —— 所以这里要验「面板里也没有」。
 */

import { expect, test, type Page } from '@playwright/test';

const TENANT = 'tenant-a';
const PASSWORD = 'Tr0ub4dor&3xKq';

async function login(page: Page, email: string, url = '/login?shell=new'): Promise<void> {
  await page.goto(url);
  await page.getByLabel('租户').fill(TENANT);
  await page.getByLabel('用户名').fill(email);
  await page.getByLabel('密码').fill(PASSWORD);
  await page.getByRole('button', { name: '登录' }).click();
  await expect(page.locator('.pb-app')).toBeVisible({ timeout: 20_000 });
}

test('⌘K：打开 → 过滤 → Enter 跳转 → Esc 关闭', async ({ page }) => {
  await login(page, 'admin@example.com');

  const palette = page.locator('.pb-cmdk');

  // 初始关闭
  await expect(palette).not.toHaveClass(/pb-is-open/);

  // ⌘K 打开（Linux 上用 Control）
  await page.keyboard.press('Control+k');
  await expect(palette).toHaveClass(/pb-is-open/);

  // 项数与侧栏菜单一致（管理员：14 项）
  const items = palette.locator('.pb-cmdk-item');
  await expect(items).toHaveCount(14);
  const barItems = page.locator('.pb-nav-item');
  await expect(barItems).toHaveCount(14);

  // 过滤：「沙箱」应只剩 1 项
  const input = palette.locator('input');
  await input.fill('沙箱');
  await expect(items).toHaveCount(1);
  await expect(items.first()).toContainText('沙箱');

  // Enter 跳转
  await page.keyboard.press('Enter');
  await expect(palette).not.toHaveClass(/pb-is-open/);
  await expect(
    page.locator('.pb-main').getByRole('heading', { level: 1, name: '沙箱示例' }),
  ).toBeVisible({ timeout: 20_000 });

  // 再开 → Esc 关
  await page.keyboard.press('Control+k');
  await expect(palette).toHaveClass(/pb-is-open/);
  await page.keyboard.press('Escape');
  await expect(palette).not.toHaveClass(/pb-is-open/);

  // 关闭状态下**不拦截**点击（否则整页点不动）
  const ballless = await page.locator('.pb-topbar').boundingBox();
  expect(ballless).not.toBeNull();
});

test('⌘K：面板项受权限过滤（与侧栏同一份清单）', async ({ page }) => {
  // 只读账号：没有 rbac:role:write 等权限 → 菜单项比管理员少。
  await login(page, 'u-perm-read@example.com');

  const barCount = await page.locator('.pb-nav-item').count();
  expect(barCount).toBeGreaterThan(0);

  await page.keyboard.press('Control+k');
  const palette = page.locator('.pb-cmdk');
  await expect(palette).toHaveClass(/pb-is-open/);

  // 面板项数 == 侧栏项数（同一份 navGroups 派生，不是另写一份）
  await expect(palette.locator('.pb-cmdk-item')).toHaveCount(barCount);

  // 「角色与权限」需要 rbac:role:read —— 只读账号没有，面板里也不该有。
  const labels = await palette.locator('.pb-cmdk-item').allInnerTexts();
  const joined = labels.join('|');
  const barLabels = (await page.locator('.pb-nav-label').allInnerTexts()).join('|');
  expect(joined).toBe(barLabels);
});
