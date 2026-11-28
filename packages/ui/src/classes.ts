/**
 * 样式表：**唯一消费 `--ui-*` 与 `--base-*` 的地方**。
 *
 * # 为什么样式集中在一张表
 *
 * 组件只输出类名（`base-*` 词法），样式全部落在这里 —— 于是：
 * - 换主题 = 换 `--ui-*` 取值，**组件与样式表一行不改**；
 * - 颜色字面量**一个都没有**（AC-S-073 步骤 4 的扫描对 `@base/ui` 生效）；
 * - 找不到某个类名时，问题定位只有一处。
 *
 * # 分层
 *
 * | 层 | 变量 | 谁提供 |
 * |---|---|---|
 * | 语义 | `--base-primary` / `--base-text` / … | `@base/theme` 的 9 个契约令牌 |
 * | 主题 | `--ui-fg` / `--ui-bg-subtle` / `--ui-radius` / … | 主题定义（`themes.ts`） |
 *
 * 组件内**不写** `style={{ color: ... }}`：内联样式会盖掉主题。
 */

/** 按钮变体。 */
export type ButtonVariant = 'primary' | 'secondary' | 'danger' | 'ghost';

/** 按钮尺寸。 */
export type Size = 'sm' | 'md';

/**
 * 按钮类名。
 *
 * `base-ui-btn--primary` 用 `--ui-accent`（主题决定）；
 * 需要品牌主色时用 `base-ui-btn--brand`（走 `--base-primary`）。
 */
export function buttonClass(
  variant: ButtonVariant = 'secondary',
  size: Size = 'md',
  extra?: string,
): string {
  const classes = ['base-ui-btn', `base-ui-btn--${variant}`, `base-ui-btn--${size}`];
  if (extra !== undefined && extra !== '') {
    classes.push(extra);
  }
  return classes.join(' ');
}

/** 徽章色调。 */
export type BadgeTone = 'neutral' | 'info' | 'success' | 'danger' | 'warning' | 'special' | 'outline';

/** 徽章类名（浅底 + 深字，取值由主题给）。 */
export function badgeClass(tone: BadgeTone = 'neutral'): string {
  return `base-ui-badge base-ui-badge--${tone}`;
}

/** 输入框类名（`error` → 红边）。 */
export function inputClass(error = false): string {
  return error ? 'base-ui-input base-ui-input--error' : 'base-ui-input';
}

/** 表格容器类名。 */
export function tableWrapClass(): string {
  return 'base-ui-table-wrap';
}

/** 空态块。 */
export function emptyClass(): string {
  return 'base-ui-empty';
}

/** 卡片。 */
export function cardClass(): string {
  return 'base-ui-card';
}

/** 提示条色调。 */
export type NoticeTone = 'info' | 'success' | 'danger';

/** 提示条类名。 */
export function noticeClass(tone: NoticeTone): string {
  return `base-ui-notice base-ui-notice--${tone}`;
}

/** 分段控件类名。 */
export function segmentedClass(): string {
  return 'base-ui-seg';
}

/** 图标类名（内联 SVG 用，统一描边宽度）。 */
export function iconClass(): string {
  return 'base-ui-icon';
}

/** 面板（内联展开的表单容器）。 */
export function panelClass(): string {
  return 'base-ui-panel';
}

/** 内置图标名（与 `Icon.svelte` 的路径表键集合一致）。 */
export type IconName =
  | 'grid' | 'box' | 'calendar' | 'shield' | 'tree' | 'user' | 'bell'
  | 'key' | 'list' | 'cog' | 'search' | 'chevron-down' | 'close' | 'check';
