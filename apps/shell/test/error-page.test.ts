import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import ErrorPage from '../src/pages/ErrorPage.svelte';
import ForbiddenPage from '../src/pages/ForbiddenPage.svelte';

/**
 * 错误页的四形态与三条规则（原型 `data-view="error"`）。
 *
 * # 为什么用 SSR 断言而不是 E2E
 *
 * 这是**纯展示组件**：给 props、出 HTML。没有请求、没有时序、没有并发。
 * 用 `svelte/server` 渲染一次就能把「状态码 / 标题 / 稳定 code / trace 展示」
 * 全部钉住 —— 比开浏览器快两个数量级，也不会被环境抖动干扰。
 *
 * 交互部分（复制 trace、点返回）由 E2E 负责，这里不重复。
 */

/**
 * 渲染成字符串（`svelte/server` 的 body 即 HTML 片段）。
 *
 * ⚠️ 两个**各自具体**的辅助函数，而不是一个泛型版：
 * 泛型版（`Parameters<typeof render>[0]` + `Record<string, unknown>`）会让
 * Svelte 的组件类型推成 `never`，`svelte-check` 直接报错（运行时不报，
 * 只有类型检查会红 —— 实测踩到）。
 */
type ErrorProps = {
  kind: 'forbidden' | 'not-found' | 'server' | 'unavailable';
  required?: string;
  code?: string;
  traceId?: string;
  onBack?: () => void;
  onRetry?: () => void;
  onSwitchAccount?: () => void;
};

type ForbiddenProps = { required: string; onback: () => void };

function html(props: ErrorProps): string {
  return render(ErrorPage, { props }).body;
}

function forbiddenHtml(props: ForbiddenProps): string {
  return render(ForbiddenPage, { props }).body;
}

describe('ErrorPage：四种形态的状态码与文案', () => {
  it('403：展示状态码、稳定 code 与缺失的权限点', () => {
    const out = html({ kind: 'forbidden', required: 'audit:events:read' });

    expect(out).toContain('403');
    expect(out).toContain('INSUFFICIENT_PERMISSION');
    // 缺失的权限点要显示出来，否则用户不知道找管理员要什么
    expect(out).toContain('audit:events:read');
    // 标题来自 i18n，不是后端拼的
    expect(out).toContain('没有权限访问这个页面');
  });

  it('404：展示状态码与 NOT_FOUND code', () => {
    const out = html({ kind: 'not-found' });

    expect(out).toContain('404');
    expect(out).toContain('RESOURCE_NOT_FOUND');
    expect(out).toContain('页面不存在');
  });

  it('500：展示状态码与 INTERNAL_ERROR code', () => {
    const out = html({ kind: 'server' });

    expect(out).toContain('500');
    expect(out).toContain('INTERNAL_ERROR');
    expect(out).toContain('服务出现异常');
  });

  it('503：展示状态码与 MODULE_UNAVAILABLE code', () => {
    const out = html({ kind: 'unavailable' });

    expect(out).toContain('503');
    expect(out).toContain('MODULE_UNAVAILABLE');
    expect(out).toContain('服务暂时不可用');
  });
});

describe('ErrorPage：三条规则', () => {
  it('规则②：有 trace_id 就展示（便于按链路排障）', () => {
    const out = html({ kind: 'server', traceId: '01H8X9C7D6E5F4A3' });

    expect(out).toContain('01H8X9C7D6E5F4A3');
    expect(out).toContain('trace');
  });

  it('没有 trace_id 时**不编一个假的**', () => {
    const out = html({ kind: 'server' });

    // 只有「trace」字样来自标签，不该出现任何形如 trace 后面跟一串 id
    expect(out).not.toMatch(/trace\s+[0-9A-Z]{8,}/);
    // 也不渲染「复制 trace」按钮 —— 没有可复制的东西
    expect(out).not.toContain('复制 trace');
  });

  it('规则③：404 不泄露资源是否存在（文案里如实说明两种情形同页）', () => {
    const out = html({ kind: 'not-found' });

    // 文案明确「地址变更」与「不在你的租户范围内」返回同一页
    expect(out).toContain('同一页面');
  });

  it('显式传入的 code 覆盖默认码（后端给了具体码就显示具体的）', () => {
    const out = html({
      kind: 'forbidden',
      code: 'OAUTH_CLIENT_DISABLED',
    });

    expect(out).toContain('OAUTH_CLIENT_DISABLED');
    expect(out).not.toContain('INSUFFICIENT_PERMISSION');
  });
});

describe('ErrorPage：按钮只在有回调时渲染', () => {
  it('没有 onBack / onRetry 时不渲染对应按钮', () => {
    const out = html({ kind: 'forbidden' });

    expect(out).not.toContain('返回工作台');
    expect(out).not.toContain('重试');
  });

  it('给了 onRetry 才出现重试按钮', () => {
    const out = html({ kind: 'server', onRetry: () => undefined });

    expect(out).toContain('重试');
  });
});

describe('ForbiddenPage：既有调用形状仍然可用（薄包装）', () => {
  it('`required` + `onback` 照旧渲染 403，并带返回按钮', () => {
    const out = forbiddenHtml({ required: 'rbac:role:write', onback: () => undefined });

    expect(out).toContain('403');
    expect(out).toContain('INSUFFICIENT_PERMISSION');
    expect(out).toContain('rbac:role:write');
    // 包装层给了 onback → 返回按钮必须出现（既有调用点依赖它）
    expect(out).toContain('返回工作台');
  });

  it('`required` 为空串时不显示权限点占位', () => {
    const out = forbiddenHtml({ required: '', onback: () => undefined });

    expect(out).toContain('403');
    // 不该出现空标签 `pb-mono` 包裹的空内容
    expect(out).not.toMatch(/<span class="[^"]*mono[^"]*">\s*<\/span>/);
  });
});

describe('登录页的样式契约（防止规则静默失效）', () => {
  /**
   * 原型里的登录状态样式是 `.login-password .input`；
   * 本仓输入框类名是 `pb-input` —— 照抄原型会让红框规则**永不命中**，
   * 而页面上不会有任何报错（只是密码框不变红）。实测踩到过。
   *
   * 这里直接扫样式表，确保错误态的规则指向真实存在的类名。
   */
  it('凭证错误态的红框规则用 pb-input（不是原型的 .input）', async () => {
    const { readFileSync } = await import('node:fs');
    const { fileURLToPath } = await import('node:url');
    const css = readFileSync(
      fileURLToPath(new URL('../../../packages/ui/src/proto.css', import.meta.url)),
      'utf8',
    );

    expect(css).toContain('.pb-login-stage[data-state="bad-credentials"] .pb-input:not(.pb-login-tenant)');
    // 原型的类名不该出现在本仓样式表里（出现即说明没做类名映射）
    expect(css).not.toContain('.pb-login-password .input');
  });

  it('登录页模板用 pb-input 类名（与样式表对齐）', async () => {
    const { readFileSync } = await import('node:fs');
    const { fileURLToPath } = await import('node:url');
    const page = readFileSync(
      fileURLToPath(new URL('../src/pages/LoginPage.svelte', import.meta.url)),
      'utf8',
    );

    expect(page).toContain('pb-input');
    // 没做映射的裸 `.input` 会让样式失配
    expect(page).not.toMatch(/class="input"/);
  });
});
