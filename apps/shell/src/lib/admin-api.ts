/**
 * 外部模块管理面的接口适配（契约 `external-module-integration` §9 / §13）。
 *
 * 只负责请求与类型；组件不直接拼路径。
 */

import type { ApiClient } from '@base/sdk';

/** 数据源。 */
export interface AdminSource {
  readonly type: 'config' | 'proxy';
  readonly scope?: 'platform' | 'tenant' | 'user';
  readonly url?: string;
  readonly list?: string;
}

/** 表单字段。 */
export interface AdminField {
  readonly key: string;
  readonly label: string;
  readonly labelKey?: string;
  readonly type:
    | 'text'
    | 'textarea'
    | 'number'
    | 'integer'
    | 'boolean'
    | 'select'
    | 'date'
    | 'datetime'
    | 'stringList'
    | 'object'
    | 'array'
    | 'secretRef';
  readonly required?: boolean;
  readonly options?: readonly string[];
  readonly unit?: string;
  readonly placeholderKey?: string;
}

/** 管理面区块。 */
export interface AdminSection {
  readonly component: 'form' | 'table' | 'stats' | 'actions' | 'tabs' | 'section';
  readonly title?: string;
  readonly description?: string;
  readonly source?: AdminSource;
  readonly fields?: readonly AdminField[];
  readonly items?: readonly unknown[];
  readonly sections?: readonly AdminSection[];
}

/** 页面。 */
export interface AdminPage {
  readonly id: string;
  readonly placement: 'app' | 'profile';
  readonly title: string;
  readonly icon?: string;
  readonly permission?: string;
  readonly sections: readonly AdminSection[];
}

/** 管理面描述。 */
export interface AdminSpec {
  readonly version: string;
  readonly pages: readonly AdminPage[];
}

/** 一项有效配置。 */
export interface ConfigItem {
  readonly key: string;
  readonly value: unknown;
  readonly source: 'default' | 'platform' | 'tenant' | 'user';
}

/** 有效配置。 */
export interface EffectiveConfig {
  readonly revision: number | string;
  readonly items: readonly ConfigItem[];
}

/** 写入结果。 */
export interface SaveResult {
  readonly revision: number | string;
  readonly scope: string;
  readonly changedKeys: readonly string[];
}

/** 读当前 active 的管理面描述。 */
export async function loadAdmin(client: ApiClient, appId: string): Promise<AdminSpec> {
  return client.get<AdminSpec>(`/api/apps/${encodeURIComponent(appId)}/admin`);
}

/** 读有效配置。 */
export async function loadEffective(
  client: ApiClient,
  appId: string,
  userId?: string,
): Promise<EffectiveConfig> {
  const path =
    userId === undefined
      ? `/api/config/apps/${encodeURIComponent(appId)}?scope=effective`
      : `/api/config/apps/${encodeURIComponent(appId)}/users/${encodeURIComponent(userId)}`;
  return client.get<EffectiveConfig>(path);
}

/** 写配置。 */
export async function saveEntries(
  client: ApiClient,
  appId: string,
  scope: 'platform' | 'tenant' | 'user',
  entries: readonly { key: string; value: unknown }[],
): Promise<SaveResult> {
  return client.put<SaveResult>(`/api/config/apps/${encodeURIComponent(appId)}`, {
    scope,
    entries,
  });
}

/** 把 items 摊平成 key → value。 */
export function valuesOf(config: EffectiveConfig): Record<string, unknown> {
  const values: Record<string, unknown> = {};
  for (const item of config.items) {
    values[item.key] = item.value;
  }
  return values;
}

/** 把 items 摊平成 key → 来源层。 */
export function sourcesOf(config: EffectiveConfig): Record<string, AdminSourceLevel> {
  const sources: Record<string, AdminSourceLevel> = {};
  for (const item of config.items) {
    sources[item.key] = item.source;
  }
  return sources;
}

/** 来源层。 */
export type AdminSourceLevel = 'default' | 'platform' | 'tenant' | 'user';
