/**
 * 租户级多 IdP 的管理 API（ADR-0002 D3 / 阶段 1）。
 *
 * 端点：`/api/iam/sso/idps`（读需要 `iam:sso:read`，写需要 `iam:sso:write`）。
 * 形状兜底：列表可能是一些非数组的东西（错误体、旧版本的空对象），
 * 一律当空数组 —— 设置页不能因为形状不对就白屏。
 */
import type { ApiClient } from '@base/sdk';

/** IdP 管理端点。 */
export const SSO_IDPS_PATH = '/api/iam/sso/idps';

/** 阶段 1 支持的协议。 */
export type IdpProtocol = 'oidc' | 'oauth2' | 'ldap' | 'saml';

/** 一个 IdP（与后端 `IdpView` 同形）。 */
export interface IdpView {
  readonly id: string;
  readonly protocol: string;
  readonly name: string;
  readonly enabled: boolean;
  readonly config: Record<string, unknown>;
  readonly domains: readonly string[];
  readonly priority: number;
}

/** 新建 / 更新 IdP 的请求体（与后端 `IdpBody` 同形）。 */
export interface IdpInput {
  readonly id?: string;
  readonly protocol: IdpProtocol;
  readonly name: string;
  readonly enabled?: boolean;
  readonly config: Record<string, unknown>;
  readonly domains?: readonly string[];
  readonly priority?: number;
}

function normalizeRow(raw: unknown): IdpView | undefined {
  if (typeof raw !== 'object' || raw === null) {
    return undefined;
  }
  const row = raw as Record<string, unknown>;
  const id = typeof row.id === 'string' ? row.id : '';
  if (id.trim() === '') {
    return undefined;
  }
  return {
    id,
    protocol: typeof row.protocol === 'string' ? row.protocol : '',
    name: typeof row.name === 'string' ? row.name : id,
    enabled: row.enabled === true,
    config:
      typeof row.config === 'object' && row.config !== null
        ? (row.config as Record<string, unknown>)
        : {},
    domains: Array.isArray(row.domains)
      ? row.domains.filter((value): value is string => typeof value === 'string')
      : [],
    priority: typeof row.priority === 'number' ? row.priority : 0,
  };
}

/** 列表（失败抛 `ApiError`，由页面显示）。 */
export async function listIdps(client: ApiClient): Promise<IdpView[]> {
  const raw = await client.get<unknown>(SSO_IDPS_PATH);
  if (!Array.isArray(raw)) {
    return [];
  }
  return raw.map(normalizeRow).filter((row): row is IdpView => row !== undefined);
}

/** 新建（后端校验后返回 201 + 视图）。 */
export function createIdp(client: ApiClient, body: IdpInput): Promise<unknown> {
  return client.post(SSO_IDPS_PATH, body);
}

/** 更新（PATCH；`id` 在路径里，body 里不需要）。 */
export function updateIdp(
  client: ApiClient,
  id: string,
  body: Omit<IdpInput, 'id'>,
): Promise<unknown> {
  return client.patch(`${SSO_IDPS_PATH}/${encodeURIComponent(id)}`, body);
}

/** 删除。 */
export function deleteIdp(client: ApiClient, id: string): Promise<unknown> {
  return client.delete(`${SSO_IDPS_PATH}/${encodeURIComponent(id)}`);
}
