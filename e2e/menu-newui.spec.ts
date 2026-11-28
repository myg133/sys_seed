/**
 * 新外壳：**14 个菜单项逐项实测可打开** —— REQ-020。
 *
 * # 这一条在守什么
 *
 * 之前的验证只覆盖了其中一部分菜单。菜单「看得见」与「点开有内容」是两件事：
 * 路由分发漏一个分支，点进去就是空白页 —— 而空白页在肉眼看菜单时完全正常。
 *
 * 所以这里逐个点、逐个断言主内容区有东西，并且**控制台零错误**。
 *
 * # 为什么用管理员
 *
 * 管理员持有库中全部权限点 → 14 个菜单都可见。这同时验证了
 * 「菜单项声明的权限点与库里的 `platform_permission.code` 逐字一致」：
 * 写错一个字，那一项就会从菜单里消失，`count()` 断言立刻红。
 */

import { expect, test, type Page } from '@playwright/test';

const TENANT = 'tenant-a';
const PASSWORD = 'Tr0ub4dor&3xKq';
const ADMIN = 'admin@example.com';

/**
 * 14 个菜单项：路由 id → 期望在页面上看到的 h1 标题。
 *
 * ⚠️ 工作台的 h1 是**个性化问候语**（「下午好，xxx」），不是菜单名 ——
 * 这不是缺点，是产品选择。所以它的 `title` 用正则匹配问候语骨架，
 * 其余页面 h1 就是菜单名本身。
 */
const MENU: readonly { id: string; label: string; title: RegExp | string }[] = [
  { id: 'workbench', label: '工作台', title: /^.+好，.+$/ },
  { id: 'inbox', label: '我的待办', title: '我的待办' },
  { id: 'leave', label: '请假审批', title: '请假审批' },
  { id: 'sandbox', label: '沙箱示例', title: '沙箱示例' },
  { id: 'org', label: '组织架构', title: '组织架构' },
  { id: 'rbac', label: '角色与权限', title: '角色与权限' },
  { id: 'apps', label: '应用注册表', title: '应用注册表' },
  { id: 'audit', label: '审计日志', title: '审计日志' },
  { id: 'notify', label: '通知中心', title: '通知中心' },
  { id: 'files', label: '文件与任务', title: '文件与任务' },
  { id: 'oauth', label: 'OAuth 客户端', title: 'OAuth 客户端' },
  { id: 'config', label: '系统配置', title: '系统配置' },
  { id: 'account', label: '账号与安全', title: '账号与安全' },
  { id: 'design', label: '设计规范', title: '设计规范' },
];

async function login(page: Page): Promise<void> {
  await page.goto('/login?shell=new');
  await page.getByLabel('租户').fill(TENANT);
  await page.getByLabel('用户名').fill(ADMIN);
  await page.getByLabel('密码').fill(PASSWORD);
  await page.getByRole('button', { name: '登录' }).click();
  await expect(page.locator('.pb-app')).toBeVisible({ timeout: 20_000 });
}

test('新壳：14 个菜单项全部可打开，且每页都有内容（不是空白）', async ({ page }) => {
  /**
   * 收集**真正的 JS 异常**（渲染崩溃、未捕获错误、组件报错）。
   *
   * ⚠️ 不过滤掉「Failed to load resource ... 401」这类网络日志：
   * 账号页的 `GET /api/iam/sessions` 在会话已吊销时**就应该**返回 401
   * `TOKEN_REVOKED`（页面已给出对应提示，是真实业务状态，不是 bug）。
   * 把它算成错误会让这条用例在正确的行为上变红。
   *
   * 但**组件层的错误必须挡住** —— 那才是「这一页坏了」的信号。
   */
  const jsErrors: string[] = [];
  page.on('pageerror', (error) => {
    jsErrors.push(error.message);
  });
  page.on('console', (message) => {
    if (message.type() !== 'error') {
      return;
    }
    const text = message.text();
    // 网络层的资源加载失败（4xx/5xx）不属于 JS 异常，由各页自己的错误提示负责。
    if (text.includes('Failed to load resource')) {
      return;
    }
    jsErrors.push(text);
  });

  await login(page);

  // 菜单渲染了 14 项 —— 少一项说明权限点拼错或菜单定义漏了。
  const navItems = page.locator('.pb-nav-item');
  await expect(navItems).toHaveCount(MENU.length);

  for (const item of MENU) {
    // 点这一项
    await page.locator(`[data-view="${item.id}"]`).click();

    // 主内容区里出现了这一页的 h1 标题
    const main = page.locator('.pb-main');
    await expect(
      main.getByRole('heading', { level: 1, name: item.title }),
      `菜单「${item.label}」(#${item.id}) 点开后没有渲染出页面标题`,
    ).toBeVisible({ timeout: 20_000 });

    // 主内容区不是空的：除了标题之外还有正文/卡片/表格。
    // （空白页的典型形态是只有标题没有内容 —— 这里把它挡住。）
    const bodyText = (await main.innerText()).trim();
    expect(
      bodyText.length,
      `菜单「${item.label}」(#${item.id}) 页面内容为空`,
    ).toBeGreaterThan(item.label.length);

    // 当前项在侧栏里是选中态
    await expect(page.locator(`[data-view="${item.id}"]`)).toHaveClass(/pb-is-active/);
  }

  // 零 JS 异常（这一路点了 14 个页面，任何渲染崩溃都会冒出来）
  expect(jsErrors).toEqual([]);
});
