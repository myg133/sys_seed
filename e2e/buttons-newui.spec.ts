/**
 * 新壳各页面「新建 / 提交」按钮的**可点性回归**（REQ-020 的按钮巡检）。
 *
 * # 为什么需要
 *
 * 用户多次反馈「按钮点了没反应」，根因有两类：
 * 1. 按钮绑定的处理函数没接上（如早期未接 API）；
 * 2. **悬浮菜单收起后仍覆盖页面**（`pointer-events` 没收口）→ 任何按钮都点不动。
 *
 * 这条 spec 不验证业务结果（那是各页自己的测试），只验证**每个入口能打开对应的
 * 弹窗 / 表单**——「点了没反应」在浏览器里立刻可见。
 */

import { expect, test, type Page } from '@playwright/test';

const TENANT = 'tenant-a';
const PASSWORD = 'Tr0ub4dor&3xKq';
const ADMIN = 'admin@example.com';

async function login(page: Page): Promise<void> {
  await page.goto('/login?shell=ball');
  await page.getByLabel('租户').fill(TENANT);
  await page.getByLabel('用户名').fill(ADMIN);
  await page.getByLabel('密码').fill(PASSWORD);
  await page.getByRole('button', { name: '登录' }).click();
  await expect(page.locator('.pb-app')).toBeVisible({ timeout: 20_000 });
}

/** 悬浮球导航到某页（`view` = 菜单项 `data-view`）。 */
async function gotoView(page: Page, view: string, heading: string): Promise<void> {
  const ball = page.locator('[data-testid="fnav-ball"]');
  await ball.click();
  await page.locator(`.pb-fnav-row[data-view="${view}"]`).click();
  await expect(ball).toHaveAttribute('aria-expanded', 'false');
  await expect(page.getByRole('heading', { level: 1, name: heading })).toBeVisible({
    timeout: 20_000,
  });
  await page.waitForTimeout(400);
}

/** 点「新建 X」→ 断言弹窗出现 → Esc 关闭。 */
async function expectModal(page: Page, buttonName: string): Promise<void> {
  await page.getByRole('button', { name: buttonName }).click();
  const dialog = page.getByTestId('pb-modal');
  await expect(dialog).toBeVisible();
  await expect(dialog).toHaveAttribute('aria-modal', 'true');
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
}

test('角色与权限：新建角色打开弹窗', async ({ page }) => {
  await login(page);
  await gotoView(page, 'rbac', '角色与权限');
  await expectModal(page, '新建角色');
});

test('通知中心：新建模板打开弹窗', async ({ page }) => {
  await login(page);
  await gotoView(page, 'notify', '通知中心');
  await expectModal(page, '新建模板');
});

test('OAuth 客户端：新建客户端打开弹窗', async ({ page }) => {
  await login(page);
  await gotoView(page, 'oauth', 'OAuth 客户端');
  await expectModal(page, '新建客户端');
});

test('组织架构：添加成员 / 新增部门打开弹窗', async ({ page }) => {
  await login(page);
  await gotoView(page, 'org', '组织架构');
  await expectModal(page, '添加成员');

  // 部门树的加号（Card actions 里的图标按钮，title = 新增部门）
  await page.locator('button[title="新增部门"]').click();
  const dialog = page.getByTestId('pb-modal');
  await expect(dialog).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
});

test('请假审批：申请请假打开表单', async ({ page }) => {
  await login(page);
  await gotoView(page, 'leave', '请假审批');
  await page.getByTestId('leave-new').click();
  // 表单是页面内的面板（不是 Modal）→ 提交按钮出现即证明已展开
  await expect(page.getByTestId('leave-create')).toBeVisible();
});

test('文件与任务：新建导入 / 新建导出打开弹窗', async ({ page }) => {
  await login(page);
  await gotoView(page, 'files', '文件与任务');
  await expectModal(page, '新建导入');
  await expectModal(page, '新建导出');
});

test('角色与权限：新建角色**真实提交**（POST /api/rbac/roles）', async ({ page }) => {
  await login(page);
  await gotoView(page, 'rbac', '角色与权限');

  const stamp = Date.now();
  const code = `e2e-role-${stamp}`;
  const name = `E2E 角色 ${stamp}`;
  await page.getByRole('button', { name: '新建角色' }).click();
  const dialog = page.getByTestId('pb-modal');
  await dialog.getByLabel('角色编码').fill(code);
  await dialog.getByLabel('角色名称').fill(name);

  const request = page.waitForRequest(
    (r) => r.method() === 'POST' && new URL(r.url()).pathname.endsWith('/api/rbac/roles'),
  );
  await dialog.getByRole('button', { name: '保存' }).click();
  await request;

  await expect(page.getByText('角色已创建')).toBeVisible();
  // 列表显示的是角色**名称**（不用编码）
  await expect(page.getByText(name, { exact: false })).toBeVisible();
  await expect(dialog).toHaveCount(0);
});

test('通知中心：新建模板**真实提交**（POST /api/notify/templates）', async ({ page }) => {
  await login(page);
  await gotoView(page, 'notify', '通知中心');

  const code = `e2e.tpl.${Date.now()}`;
  await page.getByRole('button', { name: '新建模板' }).click();
  const dialog = page.getByTestId('pb-modal');
  await dialog.getByLabel('模板编码').fill(code);
  await dialog.getByLabel('标题模板').fill('E2E {name}');
  await dialog.getByLabel('正文模板').fill('E2E body {name}');

  const request = page.waitForRequest(
    (r) => r.method() === 'POST' && new URL(r.url()).pathname.endsWith('/api/notify/templates'),
  );
  await dialog.getByRole('button', { name: '保存' }).click();
  await request;

  await expect(page.getByText('模板已创建')).toBeVisible();
  await expect(page.getByText(code).first()).toBeVisible();
});

test('OAuth 客户端：新建客户端**真实提交**（POST /api/oauth/clients）', async ({ page }) => {
  await login(page);
  await gotoView(page, 'oauth', 'OAuth 客户端');

  const name = `E2E 客户端 ${Date.now()}`;
  await page.getByRole('button', { name: '新建客户端' }).click();
  const dialog = page.getByTestId('pb-modal');
  await dialog.getByLabel('名称').fill(name);
  await dialog.getByLabel(/回调地址/).fill('https://e2e.example/callback');
  await dialog.getByLabel(/授权类型/).fill('authorization_code');
  await dialog.getByLabel(/Scope/).fill('openid');

  const request = page.waitForRequest(
    (r) => r.method() === 'POST' && new URL(r.url()).pathname.endsWith('/api/oauth/clients'),
  );
  await dialog.getByRole('button', { name: '保存' }).click();
  await request;

  await expect(page.getByText('客户端已创建').first()).toBeVisible();
  await expect(page.getByText(name).first()).toBeVisible();
});

test('组织架构：新增部门**真实提交**（POST /api/org/org-node）', async ({ page }) => {
  await login(page);
  await gotoView(page, 'org', '组织架构');

  const stamp = Date.now();
  await page.locator('button[title="新增部门"]').click();
  const dialog = page.getByTestId('pb-modal');
  await dialog.getByLabel('节点编码').fill(`e2e-dept-${stamp}`);
  await dialog.getByLabel('节点名称').fill(`E2E 部门 ${stamp}`);

  const request = page.waitForRequest(
    (r) => r.method() === 'POST' && new URL(r.url()).pathname.endsWith('/api/org/org-node'),
  );
  await dialog.getByRole('button', { name: '保存' }).click();
  await request;

  await expect(page.getByText('节点已创建')).toBeVisible();
  await expect(page.getByText(`E2E 部门 ${stamp}`).first()).toBeVisible();
});

test('请假审批：申请请假**真实提交**（POST /api/leave/requests）', async ({ page }) => {
  await login(page);
  await gotoView(page, 'leave', '请假审批');

  const stamp = Date.now();
  const reason = `E2E 请假 ${stamp}`;
  await page.getByTestId('leave-new').click();
  await expect(page.getByTestId('leave-create')).toBeVisible();
  await page.getByTestId('leave-starts-on').fill('2026-12-10');
  await page.getByTestId('leave-ends-on').fill('2026-12-11');
  await page.getByTestId('leave-reason').fill(reason);

  const request = page.waitForRequest(
    (r) => r.method() === 'POST' && new URL(r.url()).pathname.endsWith('/api/leave/requests'),
  );
  await page.getByTestId('leave-create').click();
  await request;

  await expect(page.getByText(/已保存为草稿/)).toBeVisible();
  await expect(page.getByText(reason).first()).toBeVisible();
});
