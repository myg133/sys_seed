/**
 * 新外壳（UI 重构）的 E2E —— REQ-020。
 *
 * # 与 `leave.spec.ts` 的分工
 *
 * | 用例 | 靶子 | 断言什么 |
 * |---|---|---|
 * | `leave.spec.ts` | 旧壳（`?shell=old`） | 4 个端点的业务闭环（AC-S-192） |
 * | 本文件 | 新壳（默认） | 新外壳、权限差异、主题切换**真的生效** |
 *
 * # 为什么主题也要 E2E
 *
 * 主题是「运行期写 CSS 变量」——单测只能证明函数写对了变量名，
 * 证明不了**浏览器真的按它渲染**。这里读回 `getComputedStyle` 的值。
 */

import { expect, test, type Page } from '@playwright/test';

const TENANT = 'tenant-a';
const PASSWORD = 'Tr0ub4dor&3xKq';
const APPLICANT = 'u-leave-applicant@example.com';
const APPROVER = 'u-leave-approver@example.com';

/** 登录并等到外壳出现（新壳没有「已就绪」文案，用外壳根节点判定）。 */
async function login(page: Page, email: string): Promise<void> {
  await page.goto('/login');
  await page.getByLabel('租户').fill(TENANT);
  await page.getByLabel('用户名').fill(email);
  await page.getByLabel('密码').fill(PASSWORD);
  await page.getByRole('button', { name: '登录' }).click();
  await expect(page.locator('.base-ui-shell')).toBeVisible({ timeout: 20_000 });
}

test('新壳：审批人能审批，申请人看不到审批按钮（AC-S-192 + D356）', async ({ page }) => {
  // ---- 审批人：看到待审批单与「通过 / 驳回」 ----
  await login(page, APPROVER);

  await page.locator('[data-route="leave"]').click();
  await expect(page.locator('[data-testid="leave-table"]')).toBeVisible({ timeout: 20_000 });

  const approveButtons = page.locator('[data-testid="leave-approve"]');
  await expect(approveButtons.first()).toBeVisible();
  expect(await approveButtons.count()).toBeGreaterThan(0);

  // 新壳的菜单按权限过滤：审批人**没有** rbac:role:read，看不到「角色与权限」。
  const labels = await page.locator('.base-ui-navitem-label').allInnerTexts();
  expect(labels).toContain('请假审批');
  expect(labels).not.toContain('角色与权限');

  // ---- 切到申请人：同一页，审批按钮必须消失 ----
  await page.evaluate(() => window.sessionStorage.clear());
  await login(page, APPLICANT);
  await page.locator('[data-route="leave"]').click();
  await expect(page.locator('[data-testid="leave-table"]')).toBeVisible({ timeout: 20_000 });

  // 申请人的列表里只有自己的单，且一条审批按钮都不该有。
  await expect(page.locator('[data-testid="leave-approve"]')).toHaveCount(0);
  await expect(page.locator('[data-testid="leave-reject"]')).toHaveCount(0);
});

test('新壳：主题切换真的改了 CSS 变量（不是只改属性名）', async ({ page }) => {
  await login(page, APPROVER);

  const readTokens = () =>
    page.evaluate(() => {
      const style = getComputedStyle(document.documentElement);
      return {
        name: document.documentElement.getAttribute('data-theme-name'),
        radius: style.getPropertyValue('--ui-radius').trim(),
        accent: style.getPropertyValue('--ui-accent').trim(),
      };
    });

  // 默认主题（neutral）：圆角 4px、近黑主色。
  const neutral = await readTokens();
  expect(neutral.name).toBe('neutral');
  expect(neutral.radius).toBe('4px');

  // 切到 soft：圆角变大、主色变蓝。
  await page.locator('[data-testid="theme-toggle"]').click();
  await page.locator('[data-testid="theme-option-soft"]').click();

  const soft = await readTokens();
  expect(soft.name).toBe('soft');
  expect(soft.radius).toBe('8px');
  expect(soft.accent).not.toBe(neutral.accent);

  // 切到 contrast：圆角最小。
  await page.locator('[data-testid="theme-toggle"]').click();
  await page.locator('[data-testid="theme-option-contrast"]').click();

  const contrast = await readTokens();
  expect(contrast.name).toBe('contrast');
  expect(contrast.radius).toBe('2px');

  // 刷新后主题保持（localStorage 生效）。
  await page.reload();
  await expect(page.locator('.base-ui-shell')).toBeVisible({ timeout: 20_000 });
  expect((await readTokens()).name).toBe('contrast');
});
