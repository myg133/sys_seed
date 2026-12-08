/**
 * 租户管理页（REQ-023）：super admin 在页面上建 / 停用租户。
 *
 * 前置：`platform-ops` 租户与 super admin 由迁移初始化
 * （`superadmin` / `SuperAdmin!2026`）。
 */
import { expect, test, type Page } from '@playwright/test';

// ADR-0002：平台运维是**全局角色**，不再是保留租户 —— 用真实业务租户 + 全局角色登录。
const TENANT = 'aibridge';
const USER = 'mayg@anchnet.com';
const PASSWORD = '123456789012';

async function login(page: Page): Promise<void> {
  await page.goto('/login?shell=ball');
  await page.getByLabel('租户').fill(TENANT);
  await page.getByLabel('用户名').fill(USER);
  await page.getByLabel('密码').fill(PASSWORD);
  await page.getByRole('button', { name: '登录' }).click();
  await expect(page.locator('.pb-app')).toBeVisible({ timeout: 20_000 });
}

async function goTenants(page: Page): Promise<void> {
  const ball = page.locator('[data-testid="fnav-ball"]');
  await ball.click();
  await page.locator('.pb-fnav-row[data-view="tenants"]').click();
  await expect(ball).toHaveAttribute('aria-expanded', 'false');
  await expect(page.getByRole('heading', { level: 1, name: '租户管理' })).toBeVisible({
    timeout: 20_000,
  });
  await page.waitForTimeout(400);
}

test('租户管理：列表可见 + 新建租户 + 停用', async ({ page }) => {
  await login(page);
  await goTenants(page);
  await expect(page.locator('[data-testid="platform-tenants"]')).toBeVisible();
  await expect(page.getByText('platform-ops').first()).toBeVisible();

  const stamp = Date.now();
  const tenantId = `e2e-t${stamp}`;
  await page.getByRole('button', { name: '新建租户' }).click();
  const dialog = page.getByTestId('pb-modal');
  await dialog.getByLabel('租户 ID').fill(tenantId);
  await dialog.getByLabel('租户名称').fill(`E2E 租户 ${stamp}`);
  await dialog.getByLabel('管理员邮箱').fill(`admin@${tenantId}.local`);
  await dialog.getByLabel('管理员初始密码').fill('E2eTenant!2026');

  const request = page.waitForRequest(
    (r) => r.method() === 'POST' && new URL(r.url()).pathname.endsWith('/api/platform/tenants'),
  );
  await dialog.getByRole('button', { name: '保存' }).click();
  await request;

  await expect(page.getByText('租户已创建')).toBeVisible();
  await expect(page.getByText(tenantId).first()).toBeVisible();

  // 停用（行内按钮）
  const row = page.locator('[data-testid="platform-tenants"] tbody tr', {
    hasText: tenantId,
  });
  await row.getByRole('button', { name: '停用' }).click();
  await expect(page.getByText('租户已停用')).toBeVisible();
  await expect(row.getByText('已停用')).toBeVisible();

  // 停用后该租户**不能登录**（403 TENANT_SUSPENDED，在验密之前判定）
  const denied = await page.request.post('/api/iam/login', {
    headers: { 'content-type': 'application/json', 'x-tenant-id': tenantId },
    data: { username: `admin@${tenantId}.local`, password: 'E2eTenant!2026' },
  });
  expect(denied.status()).toBe(403);
  const problem = (await denied.json()) as { code?: string };
  expect(problem.code).toBe('TENANT_SUSPENDED');
});

test('租户管理入口只对 platform-ops 可见（其他租户的管理员看不到）', async ({ page }) => {
  // tenant-a 的内部管理员**也有** `platform:tenant:read`（内置角色 = 注册表全集），
  // 如果只按权限点判断，入口会出现在所有租户里 —— 点进去后端 404。
  await page.goto('/login?shell=ball');
  await page.getByLabel('租户').fill('tenant-a');
  await page.getByLabel('用户名').fill('admin@example.com');
  await page.getByLabel('密码').fill('Tr0ub4dor&3xKq');
  await page.getByRole('button', { name: '登录' }).click();
  await expect(page.locator('.pb-app')).toBeVisible({ timeout: 20_000 });

  const ball = page.locator('[data-testid="fnav-ball"]');
  await ball.click();
  await expect(page.locator('.pb-fnav-row[data-view="files"]')).toBeVisible();
  // 菜单数据源（navGroups）已按租户过滤 → DOM 里任何位置都不该有 tenants 入口
  await expect(page.locator('[data-view="tenants"]')).toHaveCount(0);
});
