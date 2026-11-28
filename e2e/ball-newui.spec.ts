/**
 * 外壳 B（悬浮球 + 弧形菜单）的 E2E —— REQ-020。
 *
 * # 与外壳 A 的分工
 *
 * 外壳 A 由 `menu-newui.spec.ts` 覆盖（14 项侧栏菜单逐项点开）。
 * 这里验的是**导航方式换掉之后，功能没有丢**：
 *
 * 1. 侧栏不在（`?shell=ball` 下不应出现 `.pb-sidebar`）；
 * 2. 球可点击展开弧形菜单，菜单项点得通；
 * 3. 「全部导航」面板能列出**全部** 14 项（弧形只放 7 项，其余全靠它）；
 * 4. 球可拖动并记住位置（刷新后还在原处）；
 * 5. 顶栏的「全部导航」是兜底入口 —— 即使球被拖到角落也能进任何页面。
 *
 * # 为什么每条都要真浏览器
 *
 * 球的位置、吸附、`localStorage` 往返、弧形角度计算全是运行期行为，
 * 单测（没有 jsdom）证明不了。而「菜单项点不通」这种问题恰恰只在
 * 真的点下去时才暴露。
 */

import { expect, test, type Page } from '@playwright/test';

const TENANT = 'tenant-a';
const PASSWORD = 'Tr0ub4dor&3xKq';
const ADMIN = 'admin@example.com';

/** 外壳 B 的入口（`?shell=ball` 同时选中新壳 + 球导航）。 */
const BALL_URL = '/login?shell=ball';

async function login(page: Page): Promise<void> {
  await page.goto(BALL_URL);
  await page.getByLabel('租户').fill(TENANT);
  await page.getByLabel('用户名').fill(ADMIN);
  await page.getByLabel('密码').fill(PASSWORD);
  await page.getByRole('button', { name: '登录' }).click();
  await expect(page.locator('.pb-app')).toBeVisible({ timeout: 20_000 });
}

test('外壳 B：无侧栏，球可展开导航，菜单项点得通', async ({ page }) => {
  const jsErrors: string[] = [];
  page.on('pageerror', (error) => {
    jsErrors.push(error.message);
  });
  page.on('console', (message) => {
    if (message.type() === 'error' && !message.text().includes('Failed to load resource')) {
      jsErrors.push(message.text());
    }
  });

  await page.goto(BALL_URL);
  await page.evaluate(() => {
    window.localStorage.removeItem('base.shell.fnav.v1');
    window.localStorage.removeItem('base.shell.fnav.hint.v1');
  });

  await login(page);

  // ---- 1. 侧栏不在 ----
  await expect(page.locator('.pb-sidebar')).toHaveCount(0);
  await expect(page.locator('.pb-nav-item')).toHaveCount(0);

  // ---- 2. 球存在且可点 ----
  const ball = page.locator('[data-testid="fnav-ball"]');
  await expect(ball).toBeVisible();
  await expect(ball).toHaveAttribute('aria-expanded', 'false');

  await ball.click();
  await expect(ball).toHaveAttribute('aria-expanded', 'true');

  // 弧形菜单展开：至少有一项可点（`.pb-fnav-item`）
  const ringItems = page.locator('.pb-fnav-item');
  expect(await ringItems.count()).toBeGreaterThanOrEqual(2);

  // ---- 3. 点一个菜单项，真的换了页面 ----
  // 点「请假审批」（弧形菜单里排得比较前，稳定存在）。
  const leaveItem = page.locator('.pb-fnav-item[data-view="leave"]');
  await expect(leaveItem).toBeVisible();
  await leaveItem.click();

  await expect(
    page.locator('.pb-main').getByRole('heading', { level: 1, name: '请假审批' }),
  ).toBeVisible({ timeout: 20_000 });

  // 点完之后菜单收起
  await expect(ball).toHaveAttribute('aria-expanded', 'false');

  // ---- 4. 全部导航面板列出全部 14 项 ----
  await page.locator('[data-testid="fnav-all"]').click();
  const panel = page.locator('.pb-navpanel.pb-is-open');
  await expect(panel).toBeVisible();

  const panelItems = panel.locator('.pb-np-item');
  await expect(panelItems).toHaveCount(14);

  // 面板里点另一个页面（沙箱）
  await panel.locator('.pb-np-item[data-view="sandbox"]').click();
  await expect(
    page.locator('.pb-main').getByRole('heading', { level: 1, name: '沙箱示例' }),
  ).toBeVisible({ timeout: 20_000 });
  await expect(panel).not.toBeVisible();

  // ---- 零 JS 异常 ----
  expect(jsErrors).toEqual([]);
});

test('外壳 B：球可拖动并记住位置（刷新后不回原位）', async ({ page }) => {
  /*
    ⚠️ 先清掉上一条用例留下的位置。

    球的位置写在 `localStorage`，而同一个浏览器上下文在用例之间是复用的。
    不清的话，这条用例的起点取决于前一条把球拖到了哪 —— 混跑时就会
    「单跑绿、混跑红」（实测踩到）。
  */
  await page.goto(BALL_URL);
  await page.evaluate(() => {
    window.localStorage.removeItem('base.shell.fnav.v1');
    window.localStorage.removeItem('base.shell.fnav.hint.v1');
  });

  await login(page);

  const ball = page.locator('[data-testid="fnav-ball"]');
  await expect(ball).toBeVisible();

  const before = await ball.boundingBox();
  expect(before).not.toBeNull();
  if (before === null) return;

  // 拖到屏幕左侧偏上（远离吸附边界，避免被吸附回原位看不出来）。
  const targetX = 120;
  const targetY = 320;

  await page.mouse.move(before.x + before.width / 2, before.y + before.height / 2);
  await page.mouse.down();
  // 分几步移动：单步跳跃容易被判定为 click 而不是 drag。
  for (let i = 1; i <= 8; i += 1) {
    await page.mouse.move(
      before.x + before.width / 2 + ((targetX - before.x) * i) / 8,
      before.y + before.height / 2 + ((targetY - before.y) * i) / 8,
    );
  }
  await page.mouse.up();

  // 松手后吸附到左边缘（吸附留白 16px）。
  // ⚠️ 吸附是 `left/top` 的 0.24s 过渡动画 —— 必须等它**停稳**再量，
  // 否则量到的是动画中间值（实测差 5px，导致与刷新后的值对不上）。
  await expect
    .poll(async () => {
      const box = await ball.boundingBox();
      return box === null ? -1 : Math.round(box.x);
    }, { timeout: 10_000 })
    .toBeLessThan(20);

  // 再等一帧，确保过渡结束（避免量到 15.x → 16 的抖动）。
  await page.waitForTimeout(400);

  const afterDrag = await ball.boundingBox();
  expect(afterDrag).not.toBeNull();
  if (afterDrag === null) return;

  // 位置写进了 localStorage
  const stored = await page.evaluate(() => window.localStorage.getItem('base.shell.fnav.v1'));
  expect(stored).not.toBeNull();

  // 刷新后位置保留（不是回到默认的右下角）
  await page.reload();
  await expect(page.locator('.pb-app')).toBeVisible({ timeout: 20_000 });
  const afterReload = await page.locator('[data-testid="fnav-ball"]').boundingBox();
  expect(afterReload).not.toBeNull();
  if (afterReload === null) return;
  expect(Math.abs(afterReload.x - afterDrag.x)).toBeLessThan(4);
  expect(Math.abs(afterReload.y - afterDrag.y)).toBeLessThan(4);
});

test('外壳 B：⌘K 命令面板同样可用（两个外壳共用同一个面板）', async ({ page }) => {
  await login(page);

  // 球壳没有侧栏，⌘K 是比侧栏更快的主入口 —— 它必须能用。
  await page.keyboard.press('Control+k');
  const palette = page.locator('.pb-cmdk');
  await expect(palette).toHaveClass(/pb-is-open/);

  // 面板项数 = 14（与外壳 A 一致，因为 `cmdkItems` 从同一份 `navGroups` 派生）
  await expect(palette.locator('.pb-cmdk-item')).toHaveCount(14);

  // 键盘跳转
  await palette.locator('input').fill('账号');
  await page.keyboard.press('Enter');
  await expect(palette).not.toHaveClass(/pb-is-open/);
  await expect(
    page.locator('.pb-main').getByRole('heading', { level: 1, name: '账号与安全' }),
  ).toBeVisible({ timeout: 20_000 });
});
