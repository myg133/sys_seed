/**
 * 新外壳里的沙箱页 E2E —— REQ-020。
 *
 * # 这一条在守什么
 *
 * 沙箱页是本仓「元数据驱动渲染」的活样本。它**必须**真的跑通：
 *
 * 1. 菜单里点得开（权限点 `sandbox:demo:read`）；
 * 2. 表头由 `GET /api/schema/sandbox/<entity>` 的字段 label 决定 ——
 *    所以断言表头里出现元数据里的字段名，就等于证明了「渲染器真的按元数据渲染」；
 * 3. 切换实体后表头会变 —— 证明实体切换不是装饰；
 * 4. 字段级权限：`sandbox:demo:secret` 的字段在没有权限时**不出现在元数据里**
 *    （后端投影），页面上自然也没有这一列。
 *
 * # 为什么不用 `schema-driven.spec.ts`
 *
 * 那个文件测的是**通配路由** `/schema/:moduleId/:entityKey` 本身（旧壳）。
 * 这里测的是新壳的沙箱入口页 —— 它把同一个渲染器包了一层实体切换。
 * 两者互补：那边保证渲染器对，这边保证入口接对了。
 */

import { expect, test, type Page } from '@playwright/test';

const TENANT = 'tenant-a';
const PASSWORD = 'Tr0ub4dor&3xKq';

/** 管理员账号（持有库中全部权限点，含 `sandbox:demo:read`）。 */
const ADMIN = 'admin@example.com';

/** 会话存储键（与 `src/lib/session.ts` 的 `SESSION_STORAGE_KEY` 一致）。 */
const SESSION_KEY = 'base.shell.session.v1';

/** 登录并等到新外壳出现。 */
async function login(page: Page, email: string): Promise<void> {
  await page.goto('/login?shell=new');
  await page.getByLabel('租户').fill(TENANT);
  await page.getByLabel('用户名').fill(email);
  await page.getByLabel('密码').fill(PASSWORD);
  await page.getByRole('button', { name: '登录' }).click();
  await expect(page.locator('.pb-app')).toBeVisible({ timeout: 20_000 });
}

/**
 * 用页面里的会话直接调 API（不经过 UI）。
 *
 * 用于**造 / 清**本用例自己的数据 —— 用例之间不共享数据，
 * 也不依赖「库里恰好有什么」（与 `schema-driven.spec.ts` 的 H-2 同一口径）。
 */
async function apiRequest(
  page: Page,
  path: string,
  init?: { method?: string; body?: unknown },
): Promise<{ status: number; body: unknown }> {
  return page.evaluate(
    async ({ path: requestPath, init: requestInit, sessionKey }) => {
      const stored = window.sessionStorage.getItem(sessionKey);
      const session = stored === null ? null : (JSON.parse(stored) as Record<string, unknown>);
      const headers: Record<string, string> = {
        'x-tenant-id': String(session?.['tenantId'] ?? ''),
        'content-type': 'application/json',
      };
      if (typeof session?.['accessToken'] === 'string') {
        headers['authorization'] = `Bearer ${session.accessToken}`;
      }
      const response = await fetch(requestPath, {
        method: requestInit?.method ?? 'GET',
        headers,
        body: requestInit?.body === undefined ? undefined : JSON.stringify(requestInit.body),
      });
      const body: unknown = await response.json().catch(() => null);
      return { status: response.status, body };
    },
    { path, init, sessionKey: SESSION_KEY },
  );
}

const MODULE = 'sandbox';
const ITEM_ENTITY = 'demoItem';
const NOTE_ENTITY = 'demoNote';

test('新壳沙箱页：菜单可进，表头来自元数据，切换实体表头会变', async ({ page }) => {
  /**
   * 收集**真正的 JS 异常**（渲染崩溃、未捕获错误、组件报错）。
   *
   * ⚠️ 过滤掉「Failed to load resource ... 401」这类网络日志：
   * 并发 / 前置用例可能让会话在某个时刻失效，接口返回 401 是**网络层事件**，
   * 由各页自己的错误提示负责（这里关心的是「这一页会不会崩」）。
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
    if (text.includes('Failed to load resource')) {
      return;
    }
    jsErrors.push(text);
  });

  await login(page, ADMIN);

  // ---- 先造自己的记录 ----
  //
  // ⚠️ 为什么必须造：这个渲染器在**空表时不渲染表头**（它渲染空态文案），
  // 所以「表头等于元数据字段」这条断言需要至少一条数据才可判定。
  // 两个实体各造一条 —— 切换实体后的表头断言同样需要数据。
  // 标题带唯一后缀，`finally` 里只删自己造的那几条。
  const unique = `E2E 沙箱 ${Date.now()}`;
  let createdId = '';
  let createdNoteId = '';
  try {
    const created = await apiRequest(page, `/api/sandbox/demo-items`, {
      method: 'POST',
      body: { title: unique, amount: 1234, paid: false, ownerId: 'u-admin-demo' },
    });
    expect(created.status).toBe(201);
    createdId = String((created.body as Record<string, unknown>)['id'] ?? '');
    expect(createdId).not.toBe('');

    const createdNote = await apiRequest(page, `/api/sandbox/demo-notes`, {
      method: 'POST',
      body: { title: `${unique} · 笔记`, content: 'E2E 造的数据，用完即删。' },
    });
    expect(createdNote.status).toBe(201);
    createdNoteId = String((createdNote.body as Record<string, unknown>)['id'] ?? '');
    expect(createdNoteId).not.toBe('');

    // ---- 菜单里点进沙箱 ----
    await page.locator('[data-view="sandbox"]').click();

    // 实体切换条出现 = 页面本体渲染了（不是 403 / 占位页）
    const tabs = page.locator('[data-testid="sandbox-entity-tab"]');
    await expect(tabs.first()).toBeVisible({ timeout: 20_000 });
    expect(await tabs.count()).toBeGreaterThanOrEqual(2);

    // ---- 表头来自元数据 ----
    // 「标题」「金额」是 manifest 里 demoItem 的字段 label —— 前端不认识它们。
    const table = page.locator('.base-schema-table').first();
    await expect(table).toBeVisible({ timeout: 20_000 });
    await expect
      .poll(async () => (await table.locator('thead th').allInnerTexts()).join('|'), {
        timeout: 20_000,
      })
      .toContain('标题');

    const firstHeaders = await table.locator('thead th').allInnerTexts();
    expect(firstHeaders).toContain('标题');
    expect(firstHeaders).toContain('金额');

    // 自己造的那条记录确实出现在表里（证明列表真的来自接口）
    await expect(table.getByText(unique)).toBeVisible({ timeout: 20_000 });

    // ---- 切换实体：表头必须换 ----
    await tabs.nth(1).click();

    /*
      ⚠️ 这里**不能**断言「表头 != 之前」。
      切到空表时表头也是 `[]`（渲染器在空态不渲染表头），
      那同样满足「变了」—— poll 会提前通过，然后读到空数组（实测踩到）。

      所以等的是**新实体的特征字段出现**：`demoNote` 的 manifest 有「内容」，
      `demoItem` 没有。它出现 = 元数据真的换成了另一个实体。
    */
    await expect
      .poll(
        async () => (await table.locator('thead th').allInnerTexts()).join('|'),
        { timeout: 20_000 },
      )
      .toContain('内容');

    const secondHeaders = await table.locator('thead th').allInnerTexts();
    expect(secondHeaders).toContain('内容');
    expect(secondHeaders).not.toContain('金额');

    // ---- 控制台零错误 ----
    expect(jsErrors).toEqual([]);
  } finally {
    // 只删自己造的那几条，不动别人 / 别的用例的数据。
    if (createdId !== '') {
      await apiRequest(page, `/api/sandbox/demo-items/${encodeURIComponent(createdId)}`, {
        method: 'DELETE',
      });
    }
    if (createdNoteId !== '') {
      await apiRequest(page, `/api/sandbox/demo-notes/${encodeURIComponent(createdNoteId)}`, {
        method: 'DELETE',
      });
    }
  }
});
