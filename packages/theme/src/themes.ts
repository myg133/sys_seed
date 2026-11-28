/**
 * 扩展令牌 —— **在既有 9 个契约令牌之上**新增的一层（REQ-020 UI 重构）。
 *
 * # 为什么不往 `tokens.ts` 里加
 *
 * `tokens.ts` 的 9 个变量是 `design-summary.md` §3.4.1 的**令牌契约**，
 * AC-S-073 的 `TC-011-038` 断言它们是**精确集合**
 * （`expect(written).toEqual(TOKEN_NAMES)`）。
 * 往那一层加变量会直接打破那条已验收的契约 —— 所以扩展项单独成层。
 *
 * # 命名空间：`--ui-*`
 *
 * - `--base-*`：语义令牌（9 个），跨主题稳定，**主题不得改写语义**；
 * - `--ui-*`：**主题**提供的扩展令牌（层次、阴影、状态色、密度…）。
 *
 * 一个主题 = 一组 `--ui-*` 取值 + 可选的骨架密度/圆角策略。
 * 换主题只换这一层 → 组件不必改一行，`--base-*` 契约也不动。
 *
 * # 取值约束
 *
 * 颜色一律十六进制或 `transparent` / `currentColor`；
 * 本文件是**除 `tokens.ts` 之外唯一允许出现颜色字面量的地方**，
 * 因为它是「主题定义」的第二处（扫描白名单见 `theme.test.ts`）。
 */

/** 主题定义：一组 `--ui-*` 取值。 */
export interface ThemeDefinition {
  /** 主题标识（写进 `data-theme-name`，便于调试与按主题覆写）。 */
  readonly name: string;
  /** 显示名（给人看的，不进 CSS）。 */
  readonly label: string;
  /** 说明（给人看的）。 */
  readonly description: string;
  /** `--ui-*` 令牌表。 */
  readonly tokens: Readonly<Record<string, string>>;
}

/**
 * 主题 A：Neutral（原型采用的克制风格）。
 *
 * 特征：无彩色主色（近黑）、细分隔线、无阴影、信息密度高。
 * 适合长时间盯表格的管理后台。
 */
export const THEME_NEUTRAL: ThemeDefinition = {
  name: 'neutral',
  label: '中性',
  description: '近黑主色、细线、无阴影。信息密度高，适合长时间阅读表格。',
  tokens: {
    // 中性阶（亮）
    '--ui-fg': '#171717',
    '--ui-fg-2': '#525252',
    '--ui-fg-3': '#8a8a8a',
    '--ui-fg-inverse': '#ffffff',
    '--ui-bg': '#ffffff',
    '--ui-bg-subtle': '#fafafa',
    '--ui-bg-hover': '#f5f5f5',
    '--ui-bg-active': '#ededed',
    '--ui-border': '#e5e5e5',
    '--ui-border-strong': '#d4d4d4',

    // 侧栏
    '--ui-side-bg': '#fafafa',
    '--ui-side-fg': '#525252',
    '--ui-side-fg-active': '#171717',
    '--ui-side-bg-active': '#ededed',

    // 主按钮
    '--ui-accent': '#171717',
    '--ui-accent-hover': '#000000',
    '--ui-accent-fg': '#ffffff',

    // 状态色（浅底 + 深字）
    '--ui-info': '#2563eb',
    '--ui-info-bg': '#eff6ff',
    '--ui-success': '#15803d',
    '--ui-success-bg': '#f0fdf4',
    '--ui-danger': '#b91c1c',
    '--ui-danger-bg': '#fef2f2',
    '--ui-warning': '#b45309',
    '--ui-warning-bg': '#fffbeb',
    '--ui-neutral-badge': '#525252',
    '--ui-neutral-badge-bg': '#f0f0f0',
    '--ui-special': '#7e22ce',
    '--ui-special-bg': '#faf5ff',

    // 形状与层次
    '--ui-radius': '4px',
    '--ui-shadow-sm': 'none',
    '--ui-shadow-md': 'none',
    '--ui-shadow-lg': '0 8px 24px rgba(0,0,0,.10)',
    '--ui-row-height': '38px',
    '--ui-density': 'compact',
    '--ui-font-size': '13px',
    '--ui-font-size-sm': '11.5px',
  },
};

/**
 * 主题 B：Soft（圆角 + 阴影 + 更松的密度）。
 *
 * 特征：白底浮起、圆角更大、有轻微阴影、行高更松。
 * 适合作战面板/面向业务用户的界面。同一个组件树，只换这一层。
 */
export const THEME_SOFT: ThemeDefinition = {
  name: 'soft',
  label: '柔和',
  description: '浮起卡片、大圆角、轻阴影。行距更松，适合面向业务用户的界面。',
  tokens: {
    '--ui-fg': '#1c1c1e',
    '--ui-fg-2': '#5c5c63',
    '--ui-fg-3': '#909099',
    '--ui-fg-inverse': '#ffffff',
    '--ui-bg': '#ffffff',
    '--ui-bg-subtle': '#fbfbfd',
    '--ui-bg-hover': '#f3f3f7',
    '--ui-bg-active': '#e9e9f0',
    '--ui-border': '#ebebf0',
    '--ui-border-strong': '#dcdce5',

    '--ui-side-bg': '#fbfbfd',
    '--ui-side-fg': '#5c5c63',
    '--ui-side-fg-active': '#1c1c1e',
    '--ui-side-bg-active': '#e9e9f0',

    '--ui-accent': '#2f43d9',
    '--ui-accent-hover': '#2333b8',
    '--ui-accent-fg': '#ffffff',

    '--ui-info': '#2f43d9',
    '--ui-info-bg': '#eef0ff',
    '--ui-success': '#12805c',
    '--ui-success-bg': '#e9faf3',
    '--ui-danger': '#c02a45',
    '--ui-danger-bg': '#feefF2',
    '--ui-warning': '#9a6206',
    '--ui-warning-bg': '#fff8e8',
    '--ui-neutral-badge': '#5c5c63',
    '--ui-neutral-badge-bg': '#f0f0f5',
    '--ui-special': '#7a34c4',
    '--ui-special-bg': '#f8f0ff',

    '--ui-radius': '8px',
    '--ui-shadow-sm': '0 1px 2px rgba(24,24,40,.06)',
    '--ui-shadow-md': '0 2px 8px rgba(24,24,40,.08)',
    '--ui-shadow-lg': '0 12px 32px rgba(24,24,40,.14)',
    '--ui-row-height': '44px',
    '--ui-density': 'comfortable',
    '--ui-font-size': '13.5px',
    '--ui-font-size-sm': '12px',
  },
};

/**
 * 主题 C：High Contrast（无障碍高对比）。
 *
 * 特征：纯黑纯白、边框加粗、无灰阶歧义。为低视力用户与亮光环境准备。
 */
export const THEME_CONTRAST: ThemeDefinition = {
  name: 'contrast',
  label: '高对比',
  description: '纯黑纯白、加粗边框、去除灰阶歧义。为低视力用户与强光环境准备。',
  tokens: {
    '--ui-fg': '#000000',
    '--ui-fg-2': '#1a1a1a',
    '--ui-fg-3': '#333333',
    '--ui-fg-inverse': '#ffffff',
    '--ui-bg': '#ffffff',
    '--ui-bg-subtle': '#ffffff',
    '--ui-bg-hover': '#e6e6e6',
    '--ui-bg-active': '#d0d0d0',
    '--ui-border': '#000000',
    '--ui-border-strong': '#000000',

    '--ui-side-bg': '#ffffff',
    '--ui-side-fg': '#1a1a1a',
    '--ui-side-fg-active': '#000000',
    '--ui-side-bg-active': '#d0d0d0',

    '--ui-accent': '#000000',
    '--ui-accent-hover': '#000000',
    '--ui-accent-fg': '#ffffff',

    '--ui-info': '#0033cc',
    '--ui-info-bg': '#e0e8ff',
    '--ui-success': '#005c1f',
    '--ui-success-bg': '#dcf7e3',
    '--ui-danger': '#a80000',
    '--ui-danger-bg': '#ffe0e0',
    '--ui-warning': '#6b3b00',
    '--ui-warning-bg': '#fff0cc',
    '--ui-neutral-badge': '#1a1a1a',
    '--ui-neutral-badge-bg': '#e6e6e6',
    '--ui-special': '#5a128f',
    '--ui-special-bg': '#f0e0ff',

    '--ui-radius': '2px',
    '--ui-shadow-sm': 'none',
    '--ui-shadow-md': 'none',
    '--ui-shadow-lg': '0 0 0 2px #000000',
    '--ui-row-height': '40px',
    '--ui-density': 'compact',
    '--ui-font-size': '14px',
    '--ui-font-size-sm': '12.5px',
  },
};

/** 全部内置主题（顺序 = 切换器里的顺序）。 */
export const THEMES: readonly ThemeDefinition[] = [
  THEME_NEUTRAL,
  THEME_SOFT,
  THEME_CONTRAST,
];

/** 默认主题名。 */
export const DEFAULT_THEME_NAME = THEME_NEUTRAL.name;

/** 按名字取主题（未知 → 默认主题，**不抛错**）。 */
export function themeByName(name: string): ThemeDefinition {
  return THEMES.find((item) => item.name === name) ?? THEME_NEUTRAL;
}

/**
 * 把主题的 `--ui-*` 令牌应用到根元素。
 *
 * **只写 `--ui-*`**：`--base-*` 的 9 个契约令牌由 `applyTheme` 负责，
 * 两者互不覆盖 —— 换主题不会破坏 AC-S-073 的精确集合断言。
 *
 * 同时写 `data-theme-name`（便于 CSS 里按主题做极端覆写）与
 * `data-density`（骨架据此调整行高/内边距）。
 */
export function applyThemeDefinition(
  theme: ThemeDefinition,
  options?: { readonly target?: ThemeTargetLike },
): void {
  const root = resolveRoot(options?.target);
  for (const [name, value] of Object.entries(theme.tokens)) {
    root.style.setProperty(name, value);
  }
  root.setAttribute('data-theme-name', theme.name);
  const density = theme.tokens['--ui-density'];
  if (typeof density === 'string') {
    root.setAttribute('data-density', density);
  }
}

/** 写入目标（与 `@base/theme` 的 `ThemeTarget` 同形，避免循环依赖）。 */
export interface ThemeTargetLike {
  readonly documentElement: {
    readonly style: { setProperty(name: string, value: string): void };
    setAttribute(name: string, value: string): void;
    getAttribute?(name: string): string | null;
  };
}

/** 解析写入目标（默认 `document`）。 */
function resolveRoot(target?: ThemeTargetLike): ThemeTargetLike['documentElement'] {
  return (target ?? (document as unknown as ThemeTargetLike)).documentElement;
}

/** 读当前主题名（按根元素的 `data-theme-name`；没有则默认主题）。 */
export function currentThemeName(options?: { readonly target?: ThemeTargetLike }): string {
  const root = resolveRoot(options?.target);
  const attribute = root.getAttribute?.('data-theme-name');
  return typeof attribute === 'string' && attribute !== '' ? attribute : DEFAULT_THEME_NAME;
}

/** 取某主题的 `--ui-*` 令牌表（未知主题 → 默认主题的表）。 */
export function themeTokensByName(name: string): Readonly<Record<string, string>> {
  return themeByName(name).tokens;
}
