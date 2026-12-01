/**
 * 平台租户管理接口（REQ-023）。
 *
 * 只有 **`platform-ops` 租户的 super admin** 能访问（后端中间件校验租户 + 权限点
 * `platform:tenant:read|write`）；其它租户调用会得到 404。
 */

import type { ApiClient } from '@base/sdk';

/** 平台租户端点。 */
export const PLATFORM_TENANTS_PATH = '/api/platform/tenants';

/** 单个租户。 */
export function platformTenantPath(tenantId: string): string {
  return `${PLATFORM_TENANTS_PATH}/${encodeURIComponent(tenantId)}`;
}

/** 租户状态（`suspended` 不删数据）。 */
export const TENANT_STATUSES = ['active', 'suspended'] as const;

/** 租户视图（camelCase）。 */
export interface TenantView {
  tenantId: string;
  name: string;
  status: string;
  createdAt: string;
  createdBy: string | null;
}

/** 创建租户的请求体。 */
export interface CreateTenantBody {
  tenantId: string;
  name: string;
  adminEmail: string;
  adminPassword: string;
}

/** 解析租户列表（非数组 → `[]`，不白屏）。 */
export function parseTenants(payload: unknown): TenantView[] {
  return Array.isArray(payload) ? (payload as TenantView[]) : [];
}

/** 状态 → 徽标色调（与其它页面一致的三态）。 */
export function tenantStatusTone(status: string): 'ok' | 'warn' | 'neutral' {
  if (status === 'active') return 'ok';
  if (status === 'suspended') return 'warn';
  return 'neutral';
}

/** 租户列表。 */
export async function listTenants(client: ApiClient): Promise<TenantView[]> {
  return parseTenants(await client.get(PLATFORM_TENANTS_PATH));
}

/** 建租户（后端单事务：租户行 + 内置角色 + 管理员 + 绑定 + epoch）。 */
export async function createTenant(
  client: ApiClient,
  body: CreateTenantBody,
): Promise<TenantView> {
  return (await client.post(PLATFORM_TENANTS_PATH, body)) as TenantView;
}

/** 改状态（`active` / `suspended`）。 */
export async function setTenantStatus(
  client: ApiClient,
  tenantId: string,
  status: 'active' | 'suspended',
): Promise<TenantView> {
  return (await client.request({
    method: 'PATCH',
    path: platformTenantPath(tenantId),
    body: { status },
  })) as TenantView;
}
