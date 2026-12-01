/**
 * 文件与任务页的**真实 UI 闭环** —— 导入导出（REQ-018）。
 *
 * # 覆盖什么
 *
 * 1. 「新建导入」可以在页面上**选 CSV 文件** → 上传到对象存储 → 建导入任务 →
 *    任务出现在列表（此前只能手填一个已存在的对象 key，页面上没有上传入口）；
 * 2. 任务表里**失败行**可点开「行级错误」弹窗（行号 / 列 / 原因）；
 * 3. 已完成的导出任务带「下载」按钮（列表接口带 `downloadUrl`）。
 *
 * # 前置
 *
 * 存储后端必须已配置（`scripts/e2e-server.sh` 默认注入本地 FS 三件套）。
 * 未配置时 `/api/storage/*` 不挂载 → 本 spec **明码跳过**，不假装通过。
 *
 * 新壳入口：`?shell=ball`（悬浮球导航）。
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

/** 进「文件与任务」页；存储后端未配置时返回 `false`（调用方跳过）。 */
async function goFiles(page: Page): Promise<boolean> {
  const ball = page.locator('[data-testid="fnav-ball"]');
  await ball.click();
  await page.locator('.pb-fnav-row[data-view="files"]').click();
  await expect(ball).toHaveAttribute('aria-expanded', 'false');
  await expect(page.getByRole('heading', { level: 1, name: '文件与任务' })).toBeVisible({
    timeout: 20_000,
  });
  // 等面板收起动画结束，避免它拦截后续点击
  await page.waitForTimeout(500);
  // 存储未挂载时页面会显示「存储 API 不可用：…」
  const unavailable = page.getByText(/存储 API 不可用/);
  return (await unavailable.count()) === 0;
}

test('文件页：新建导入 → 选文件上传 → 任务出现', async ({ page }) => {
  const jsErrors: string[] = [];
  page.on('pageerror', (error) => jsErrors.push(error.message));

  await login(page);
  if (!(await goFiles(page))) {
    test.skip(true, '存储后端未配置（BASE_STORAGE_*），/api/storage/* 未挂载');
    return;
  }

  await page.getByRole('button', { name: '新建导入' }).click();
  const dialog = page.getByTestId('pb-modal');
  await expect(dialog).toBeVisible();

  await dialog.getByLabel('目标实体').fill('probe_row');
  const fileName = `ui-import-${Date.now()}.csv`;
  await dialog.locator('input[type="file"]').setInputFiles({
    name: fileName,
    mimeType: 'text/csv',
    buffer: Buffer.from('email,amount,note\nui@example.com,7,ok\n', 'utf8'),
  });
  await expect(dialog.getByText(/已选文件/)).toBeVisible();

  // 上传走 PUT /api/storage/objects/imports%2F<file>，随后 POST /api/storage/imports
  const uploadRequest = page.waitForRequest(
    (request) =>
      request.method() === 'PUT' &&
      new URL(request.url()).pathname.startsWith('/api/storage/objects/imports'),
  );
  const importRequest = page.waitForRequest(
    (request) =>
      request.method() === 'POST' &&
      new URL(request.url()).pathname.endsWith('/api/storage/imports'),
  );
  await dialog.getByRole('button', { name: '保存' }).click();
  await uploadRequest;
  await importRequest;

  await expect(page.getByText('任务已创建')).toBeVisible();
  await expect(dialog).toHaveCount(0);

  await page.getByRole('button', { name: /任务/ }).first().click();
  await expect(page.locator('[data-testid="storage-jobs"] tbody tr').first()).toBeVisible();

  expect(jsErrors).toEqual([]);
});

test('任务页：失败行 → 行级错误弹窗；导出完成 → 下载按钮', async ({ page }) => {
  await login(page);
  if (!(await goFiles(page))) {
    test.skip(true, '存储后端未配置（BASE_STORAGE_*），/api/storage/* 未挂载');
    return;
  }
  await page.getByRole('button', { name: /任务/ }).first().click();
  await expect(page.locator('[data-testid="storage-jobs"]')).toBeVisible();

  // 失败行数（红色数字按钮）
  const failed = page.locator('[data-testid="storage-jobs"] tbody tr button', {
    hasText: /^\s*\d+\s*$/,
  });
  if ((await failed.count()) === 0) {
    test.skip(true, '当前没有带失败行的任务（本环境未跑导入错误回执的夹具）');
    return;
  }
  await failed.first().click();
  const dialog = page.getByTestId('pb-modal');
  await expect(dialog).toBeVisible();
  await expect(dialog.getByText('行号')).toBeVisible();
  await expect(dialog.getByText('列')).toBeVisible();
  await expect(dialog.getByText('原因')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);

  // 已完成的导出任务必须在列表里带下载入口（列表接口带 downloadUrl）
  const download = page.locator('[data-testid="storage-jobs"] tbody tr button', {
    hasText: '下载',
  });
  expect(await download.count(), '已完成的导出任务必须有下载按钮').toBeGreaterThan(0);
});
