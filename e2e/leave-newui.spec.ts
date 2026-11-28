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

/** 登录并等到外壳出现（新壳根节点是 `.pb-app`）。 */
async function login(page: Page, email: string): Promise<void> {
  await page.goto('/login?shell=new');
  await page.getByLabel('租户').fill(TENANT);
  await page.getByLabel('用户名').fill(email);
  await page.getByLabel('密码').fill(PASSWORD);
  await page.getByRole('button', { name: '登录' }).click();
  await expect(page.locator('.pb-app')).toBeVisible({ timeout: 20_000 });
}

test('新壳：审批人能审批，申请人看不到审批按钮（AC-S-192 + D356）', async ({ page }) => {
  // ---- 审批人：看到待审批单与「通过 / 驳回」 ----
  await login(page, APPROVER);

  await page.locator('[data-view="leave"]').click();
  await expect(page.locator('[data-testid="leave-table"]')).toBeVisible({ timeout: 20_000 });

  const approveButtons = page.locator('[data-testid="leave-approve"]');
  await expect(approveButtons.first()).toBeVisible();
  expect(await approveButtons.count()).toBeGreaterThan(0);

  // 新壳的菜单按权限过滤：审批人**没有** rbac:role:read，看不到「角色与权限」。
  const labels = await page.locator('.pb-nav-label').allInnerTexts();
  expect(labels).toContain('请假审批');
  expect(labels).not.toContain('角色与权限');

  // ---- 切到申请人：同一页，审批按钮必须消失 ----
  await page.evaluate(() => window.sessionStorage.clear());
  await login(page, APPLICANT);
  await page.locator('[data-view="leave"]').click();
  await expect(page.locator('[data-testid="leave-table"]')).toBeVisible({ timeout: 20_000 });

  // 申请人的列表里只有自己的单，且一条审批按钮都不该有。
  await expect(page.locator('[data-testid="leave-approve"]')).toHaveCount(0);
  await expect(page.locator('[data-testid="leave-reject"]')).toHaveCount(0);
});

test('新壳：暗色切换真的改了 CSS 变量（不是只改属性名）', async ({ page }) => {
  await login(page, APPROVER);

  /** 读根元素上的主题事实：主题名、模式、几个关键令牌的计算值。 */
  const readTokens = () =>
    page.evaluate(() => {
      const root = document.documentElement;
      const style = getComputedStyle(root);
      return {
        name: root.getAttribute('data-theme-name'),
        mode: root.getAttribute('data-theme'),
        bg: style.getPropertyValue('--ui-bg').trim(),
        ink: style.getPropertyValue('--ui-ink').trim(),
        radius: style.getPropertyValue('--ui-radius').trim(),
      };
    });

  const light = await readTokens();
  // 默认是原型主题（暖亚麻底 + 墨绿字）。
  expect(light.name).toBe('prototype');
  expect(light.mode).toBe('light');
  expect(light.bg).toBe('#f6f4ef');
  expect(light.radius).toBe('14px');

  // 点顶栏的主题按钮 → 切到暗色。
  // 按钮没有 testid，用 title 定位（title 走 i18n 的 common.switchThemeHint）。
  await page.locator('.pb-topbar button[title="切换主题（亮 / 暗）"]').click();

  await expect
    .poll(async () => (await readTokens()).mode, { timeout: 10_000 })
    .toBe('dark');

  const dark = await readTokens();
  // 三个断言各守一件事：
  // 1. 底色真的变了（不是只改属性名）；
  // 2. 字色真的变了（对比度反转）；
  // 3. 圆角**不变**（同一主题的暗色只换取值里跟颜色相关的部分，
  //    形状令牌亮暗一致 —— 这是 themes.ts 里亮暗键集合相同的必然结果）。
  expect(dark.bg).toBe('#171a18');
  expect(dark.ink).toBe('#e7e4da');
  expect(dark.bg).not.toBe(light.bg);
  expect(dark.ink).not.toBe(light.ink);
  expect(dark.radius).toBe(light.radius);
  // 主题名不变：切的是模式，不是主题。
  expect(dark.name).toBe(light.name);

  // 刷新后模式保持（localStorage 的 `base.shell.mode.v1` 生效）。
  await page.reload();
  await expect(page.locator('.pb-app')).toBeVisible({ timeout: 20_000 });
  expect((await readTokens()).mode).toBe('dark');
});
