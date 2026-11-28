/**
 * 类名契约（与设计原型 `docs/ui-prototype` 对齐）。
 *
 * # 命名
 *
 * 原型用无前缀类名（`.btn` / `.card` / `.table`），本仓为避免与旧壳的
 * `base-*` 冲突，统一加 `pb-` 前缀（platform base）。样式见 `proto.css`。
 *
 * # 为什么类名集中在函数里
 *
 * 组件只调函数、样式表只认类名 → 换主题/换外壳时两边都不必改；
 * 也能被单测钉住（`buttonClass('primary','sm')` 的输出是确定字符串）。
 *
 * # 令牌分层（不变）
 *
 * | 层 | 变量 | 谁提供 |
 * |---|---|---|
 * | 语义 | `--base-*`（精确 9 个） | `@base/theme`（AC-S-073 冻结） |
 * | 主题 | `--ui-*` | `themes.ts`（原型配色，亮/暗） |
 *
 * 组件内**不写** `style={{ color: ... }}`：内联样式会盖掉主题。
 */

/** 按钮变体（与原型 `.btn--*` 一一对应）。 */
export type ButtonVariant = 'primary' | 'secondary' | 'soft' | 'danger' | 'ghost' | 'icon';

/** 大小。 */
export type Size = 'sm' | 'md';

/** 按钮类名。 */
export function buttonClass(
  variant: ButtonVariant = 'secondary',
  size: Size = 'md',
  extra?: string,
): string {
  const parts = ['pb-btn'];
  if (variant !== 'secondary') {
    parts.push(`pb-btn--${variant}`);
  }
  if (size === 'sm') {
    parts.push('pb-btn--sm');
  }
  if (extra !== undefined && extra !== '') {
    parts.push(extra);
  }
  return parts.join(' ');
}

/** 徽章色调（原型 `.badge--*`；`neutral` 是默认，不加修饰类）。 */
export type BadgeTone = 'neutral' | 'primary' | 'ok' | 'warn' | 'danger' | 'info';

/** 徽章类名。 */
export function badgeClass(tone: BadgeTone = 'neutral'): string {
  return tone === 'neutral' ? 'pb-badge' : `pb-badge pb-badge--${tone}`;
}

/** 卡片类名。 */
export function cardClass(): string {
  return 'pb-card';
}

/** 表格容器类名。 */
export function tableWrapClass(): string {
  return 'pb-table-wrap';
}

/** 表格本体类名。 */
export function tableClass(): string {
  return 'pb-table';
}

/** 输入框类名。 */
export function inputClass(error = false): string {
  return error ? 'pb-input pb-is-invalid' : 'pb-input';
}

/** 提示条色调。 */
export type NoticeTone = 'info' | 'ok' | 'danger' | 'warn';

/** 提示条类名。 */
export function noticeClass(tone: NoticeTone): string {
  return `pb-notice pb-notice--${tone}`;
}

/** 空态块。 */
export function emptyClass(): string {
  return 'pb-empty';
}

/** 分段控件。 */
export function segClass(): string {
  return 'pb-seg';
}

/** 统计卡。 */
export function statClass(): string {
  return 'pb-stat';
}

/** 应用卡片。 */
export function appCardClass(): string {
  return 'pb-app-card';
}

/** 图标类名（内联 SVG 统一描边）。 */
export function iconClass(): string {
  return 'pb-icon';
}

/** 面板（内联展开的表单）—— 复用卡片外观。 */
export function panelClass(): string {
  return 'pb-card';
}

/** 内置图标名（取自原型 `<symbol id="i-*">`）。 */
export type IconName =
  | 'grid'
  | 'inbox'
  | 'calendar'
  | 'flask'
  | 'tree'
  | 'shield'
  | 'apps'
  | 'receipt'
  | 'bell'
  | 'folder'
  | 'key'
  | 'sliders'
  | 'user'
  | 'search'
  | 'menu'
  | 'close'
  | 'sun'
  | 'moon'
  | 'monitor'
  | 'more'
  | 'chevron'
  | 'chevron-down'
  | 'upload'
  | 'plus'
  | 'check'
  | 'external'
  | 'lock'
  | 'refresh'
  | 'alert'
  | 'info'
  | 'clock'
  | 'arrow-left'
  | 'sparkle'
  | 'download'
  | 'filter'
  | 'globe'
  | 'logout'
  | 'layers';
