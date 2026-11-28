/**
 * 沙箱模块的前端路由与**实体清单**（REQ-020 UI 重构）。
 *
 * # 为什么实体键写在这里，而不是 `apps/shell/src/**`
 *
 * 本仓有一条硬约束（REQ-012 / AC-S-085 / `apps/shell/test/zero-code.test.ts`）：
 * shell 源码里**不许出现任何实体键**。数据页面只认通配路由
 * `/schema/:moduleId/:entityKey`，字段由 `GET /api/schema/<module>/<entity>` 下发。
 *
 * 所以「沙箱有哪些实体」这件事只能由**模块自己**声明 —— 模块是实体的所有者，
 * 它知道自己的 manifest 里写了什么。shell 只负责把这份清单渲染成入口。
 *
 * # 平台没有「枚举实体」的接口
 *
 * 实测：`/api/schema` 只挂了 `GET /{module_id}/{entity_key}`
 * （`crates/platform-schema/src/http.rs`），没有列实体的端点。
 * 因此清单必须在这里维护 —— 与 `modules/sandbox/manifest.json` 的 `schema` 段保持一致。
 * 加实体时**两处都要改**，这是当前接口能力下的取舍。
 */

import { SANDBOX_ROUTE_PERMISSION } from './routes';

/**
 * 一个可在前端打开的实体。
 *
 * `key` 必须是 `manifest.json` 的 `schema` 里的键，否则
 * `GET /api/schema/sandbox/<key>` 会 404 —— 页面自己会显示错误，不会白屏。
 */
export interface SandboxEntity {
  /** 实体键（与 manifest 的 `schema` 段一致）。 */
  readonly key: string;
  /** 卡片上显示的标题（中文 —— 沙箱模块没有 i18n 命名空间）。 */
  readonly label: string;
  /** 一句话说明这个实体演示了什么能力。 */
  readonly note: string;
}

/**
 * 沙箱对外暴露的实体（顺序即页面上的顺序）。
 *
 * ⚠️ 与 `manifest.json` 的 `schema` 段一一对应。当前两个：
 * - `demoItem` —— 含字段级权限字段与引用类型；
 * - `demoNote` —— 最简实体，用来验证「新增实体不改前端」。
 */
export const sandboxEntities: readonly SandboxEntity[] = [
  {
    key: 'demoItem',
    label: '示例条目',
    note: '字段级权限 + 引用类型：没有权限时受限字段连键都不存在。',
  },
  {
    key: 'demoNote',
    label: '示例笔记',
    note: '最简实体，用来验证新增实体只需要改后端元数据。',
  },
];

/** 沙箱 SPA 路径（页内切换实体，不换路由）。 */
export const SANDBOX_ROUTE_PATH = '/sandbox';

/** 访问沙箱页需要的权限点。 */
export const SANDBOX_ROUTE_REQUIRED = SANDBOX_ROUTE_PERMISSION;
