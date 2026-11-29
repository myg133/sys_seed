import { describe, expect, it } from 'vitest';

import {
  loadAdmin,
  loadEffective,
  saveEntries,
  sourcesOf,
  valuesOf,
  type EffectiveConfig,
} from '../src/lib/admin-api';
import type { ApiClient } from '@base/sdk';

function fakeClient(): { client: ApiClient; calls: unknown[] } {
  const calls: unknown[] = [];
  const client = {
    baseUrl: '',
    request: async (options: unknown) => {
      calls.push(options);
      return {};
    },
    get: async (path: string) => {
      calls.push({ method: 'GET', path });
      return {};
    },
    put: async (path: string, body: unknown) => {
      calls.push({ method: 'PUT', path, body });
      return {};
    },
  } as unknown as ApiClient;
  return { client, calls };
}

describe('admin-api', () => {
  it('loadAdmin 走 active manifest 的 admin 端点', async () => {
    const { client, calls } = fakeClient();
    await loadAdmin(client, 'hello');
    expect(calls).toEqual([{ method: 'GET', path: '/api/apps/hello/admin' }]);
  });

  it('loadEffective 不带用户时走租户级', async () => {
    const { client, calls } = fakeClient();
    await loadEffective(client, 'hello');
    expect(calls).toEqual([
      { method: 'GET', path: '/api/config/apps/hello?scope=effective' },
    ]);
  });

  it('loadEffective 带用户时走用户级', async () => {
    const { client, calls } = fakeClient();
    await loadEffective(client, 'hello', 'u1');
    expect(calls).toEqual([
      { method: 'GET', path: '/api/config/apps/hello/users/u1' },
    ]);
  });

  it('saveEntries 用 PUT + scope + entries', async () => {
    const { client, calls } = fakeClient();
    await saveEntries(client, 'hello', 'tenant', [
      { key: 'app.hello.mode', value: 'assist' },
    ]);
    expect(calls).toEqual([
      {
        method: 'PUT',
        path: '/api/config/apps/hello',
        body: {
          scope: 'tenant',
          entries: [{ key: 'app.hello.mode', value: 'assist' }],
        },
      },
    ]);
  });

  it('valuesOf / sourcesOf 摊平有效配置', () => {
    const config: EffectiveConfig = {
      revision: 3,
      items: [
        { key: 'app.hello.mode', value: 'assist', source: 'tenant' },
        { key: 'app.hello.timeout', value: 3000, source: 'default' },
      ],
    };
    expect(valuesOf(config)).toEqual({
      'app.hello.mode': 'assist',
      'app.hello.timeout': 3000,
    });
    expect(sourcesOf(config)).toEqual({
      'app.hello.mode': 'tenant',
      'app.hello.timeout': 'default',
    });
  });
});
