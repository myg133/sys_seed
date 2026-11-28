/**
 * 主题定义（REQ-020 / 原型对齐）。
 *
 * # 令牌分层（不变）
 *
 * | 层 | 前缀 | 谁提供 | 可换吗 |
 * |---|---|---|---|
 * | 语义 | `--base-*` | `@base/theme` 的 9 个契约令牌 | **不可**（AC-S-073 精确集合） |
 * | 主题 | `--ui-*` | 本文件 | **可以**，换主题只换这一层 |
 *
 * # 取值来源
 *
 * 亮色/暗色取值**逐字取自** `docs/ui-prototype/app.css` 的 `:root` 与
 * `[data-theme="dark"]`（暖亚麻底 + 雾松绿主色）。命名做了一层前缀映射：
 *
 * ```
 * 原型 --primary      → 本文件 --ui-primary
 * 原型 --surface-2    → 本文件 --ui-surface-2
 * 原型 --radius-sm    → 本文件 --ui-radius-sm
 * ```
 *
 * 这样「原型的视觉」和「我的主题机制」是同一份取值，不是两套。
 *
 * # 为什么色板写在这里而不在 tokens.css
 *
 * `packages/theme` 是**唯一允许出现颜色字面量**的地方（`TC-011-044` 扫描），
 * 样式表里只许出现 `var(--ui-*)`。换配色改这一个文件即可。
 */

/** 一个主题 = 亮色一组 + 暗色一组。 */
export interface ThemeDefinition {
  /** 主题标识（写进 `data-theme-name`）。 */
  readonly name: string;
  /** 显示名。 */
  readonly label: string;
  /** 说明。 */
  readonly description: string;
  /** 亮色令牌。 */
  readonly light: Readonly<Record<string, string>>;
  /** 暗色令牌（键集合必须与 `light` 完全一致）。 */
  readonly dark: Readonly<Record<string, string>>;
}

/**
 * 主主题：原型配色（暖亚麻 + 雾松绿）。
 *
 * 取值逐字来自 `docs/ui-prototype/app.css`。
 */
export const THEME_PROTOTYPE: ThemeDefinition = {
  name: 'prototype',
  label: '雾松',
  description: '暖亚麻底色、雾松绿主色。默认主题，与设计原型一致。',
  light: {
    '--ui-font':
      'system-ui, -apple-system, "PingFang SC", "Microsoft YaHei", "Noto Sans SC", sans-serif',
    '--ui-mono': 'ui-monospace, SFMono-Regular, "SF Mono", Menlo, Consolas, monospace',

    '--ui-bg': '#f6f4ef',
    '--ui-surface': '#fffdf9',
    '--ui-surface-2': '#efece4',
    '--ui-surface-3': '#e6e2d8',
    '--ui-ink': '#2c312e',
    '--ui-ink-2': '#5d6660',
    '--ui-ink-3': '#8b948d',
    '--ui-line': '#e4dfd4',
    '--ui-line-strong': '#d5cfc1',

    '--ui-primary': '#3f7a6b',
    '--ui-primary-hover': '#356859',
    '--ui-primary-soft': '#e7f0ec',
    '--ui-primary-ink': '#2b574b',

    '--ui-danger': '#b0524a',
    '--ui-danger-soft': '#f7eae8',
    '--ui-warn': '#a2763a',
    '--ui-warn-soft': '#f6eede',
    '--ui-ok': '#4e7d5b',
    '--ui-ok-soft': '#e9f1ea',
    '--ui-info': '#4b6e8c',
    '--ui-info-soft': '#e9eff5',

    '--ui-shadow-1': '0 1px 2px rgba(44, 49, 46, 0.05)',
    '--ui-shadow-2': '0 14px 36px rgba(44, 49, 46, 0.13)',

    '--ui-radius': '14px',
    '--ui-radius-sm': '10px',
    '--ui-radius-xs': '8px',
    '--ui-radius-pill': '999px',

    '--ui-sidebar-w': '248px',
    '--ui-topbar-h': '60px',
    '--ui-ease': 'cubic-bezier(0.2, 0.8, 0.3, 1)',

    '--ui-font-size': '15px',
    '--ui-font-size-sm': '13px',
    '--ui-font-size-xs': '11.5px',
    '--ui-line-height': '1.65',
    '--ui-row-height': '52px',

    /* 主色之上的前景色（按钮文字 / 徽章数字 / 开关滑块） */
    '--ui-on-primary': '#ffffff',
    /* 主色之上的前景色 —— 暗色主题里主色偏亮，需要深色字 */
    '--ui-on-primary-dark': '#12201b',
    /* 遮罩（抽屉 / 模态 / 命令面板）—— 与原型同值 */
    '--ui-scrim': 'rgba(20, 24, 22, 0.42)',
    /* 内描边（输入框聚焦时的柔和内阴影） */
    '--ui-inset-ring': 'rgba(0, 0, 0, 0.08)',
    /* 悬浮导航球：外阴影 / 高光 / 描边 / 渐变端点（变体 B） */
    '--ui-ball-shadow': '0 10px 24px rgba(30, 42, 37, 0.28)',
    '--ui-ball-shadow-hover': '0 14px 30px rgba(30, 42, 37, 0.34)',
    '--ui-ball-highlight': 'rgba(255, 255, 255, 0.3)',
    '--ui-ball-ring': '#000000',
    '--ui-ball-ring-soft': '#ffffff',
    /* 轻微遮罩（浮层展开时的背景压暗，比 `--ui-scrim` 淡） */
    '--ui-scrim-soft': 'rgba(20, 24, 22, 0.13)',
  },
  dark: {
    '--ui-font':
      'system-ui, -apple-system, "PingFang SC", "Microsoft YaHei", "Noto Sans SC", sans-serif',
    '--ui-mono': 'ui-monospace, SFMono-Regular, "SF Mono", Menlo, Consolas, monospace',

    '--ui-bg': '#171a18',
    '--ui-surface': '#1f2320',
    '--ui-surface-2': '#272c28',
    '--ui-surface-3': '#303632',
    '--ui-ink': '#e7e4da',
    '--ui-ink-2': '#a8b0a8',
    '--ui-ink-3': '#7f8880',
    '--ui-line': '#343a35',
    '--ui-line-strong': '#414841',

    '--ui-primary': '#8cbfae',
    '--ui-primary-hover': '#a3d0c1',
    '--ui-primary-soft': '#24322c',
    '--ui-primary-ink': '#bfe0d4',

    '--ui-danger': '#d98880',
    '--ui-danger-soft': '#33211f',
    '--ui-warn': '#d2ac72',
    '--ui-warn-soft': '#332a1b',
    '--ui-ok': '#8fbf9c',
    '--ui-ok-soft': '#1e2c22',
    '--ui-info': '#8fb0c8',
    '--ui-info-soft': '#1c2831',

    '--ui-shadow-1': '0 1px 2px rgba(0, 0, 0, 0.35)',
    '--ui-shadow-2': '0 18px 44px rgba(0, 0, 0, 0.55)',

    '--ui-radius': '14px',
    '--ui-radius-sm': '10px',
    '--ui-radius-xs': '8px',
    '--ui-radius-pill': '999px',

    '--ui-sidebar-w': '248px',
    '--ui-topbar-h': '60px',
    '--ui-ease': 'cubic-bezier(0.2, 0.8, 0.3, 1)',

    '--ui-font-size': '15px',
    '--ui-font-size-sm': '13px',
    '--ui-font-size-xs': '11.5px',
    '--ui-line-height': '1.65',
    '--ui-row-height': '52px',

    '--ui-on-primary': '#12201b',
    '--ui-on-primary-dark': '#e7e4da',
    '--ui-scrim': 'rgba(0, 0, 0, 0.58)',
    '--ui-inset-ring': 'rgba(255, 255, 255, 0.10)',
    /* 悬浮导航球（暗色：阴影更重，高光更弱 —— 否则在深底上发灰） */
    '--ui-ball-shadow': '0 10px 26px rgba(0, 0, 0, 0.62)',
    '--ui-ball-shadow-hover': '0 14px 34px rgba(0, 0, 0, 0.7)',
    '--ui-ball-highlight': 'rgba(255, 255, 255, 0.16)',
    '--ui-ball-ring': '#ffffff',
    '--ui-ball-ring-soft': '#0b0f0d',
    '--ui-scrim-soft': 'rgba(0, 0, 0, 0.34)',
  },
};

/**
 * 备用主题：高对比（无障碍）。
 *
 * 保留它是因为「可换肤」本身是这个底座的验证项之一 ——
 * 换主题只需换这一个对象，样式表与组件一行不改。
 */
export const THEME_CONTRAST: ThemeDefinition = {
  name: 'contrast',
  label: '高对比',
  description: '纯黑纯白、加粗边框。为低视力用户与强光环境准备。',
  light: {
    ...THEME_PROTOTYPE.light,
    '--ui-bg': '#ffffff',
    '--ui-surface': '#ffffff',
    '--ui-surface-2': '#ffffff',
    '--ui-surface-3': '#e0e0e0',
    '--ui-ink': '#000000',
    '--ui-ink-2': '#1a1a1a',
    '--ui-ink-3': '#333333',
    '--ui-line': '#000000',
    '--ui-line-strong': '#000000',
    '--ui-primary': '#000000',
    '--ui-primary-hover': '#000000',
    '--ui-primary-soft': '#e6e6e6',
    '--ui-primary-ink': '#000000',
    '--ui-on-primary': '#ffffff',
    '--ui-on-primary-dark': '#000000',
    '--ui-inset-ring': 'rgba(0, 0, 0, 0.4)',
    '--ui-shadow-1': 'none',
    '--ui-shadow-2': '0 0 0 2px #000000',
    '--ui-radius': '4px',
    '--ui-radius-sm': '3px',
    '--ui-radius-xs': '2px',
  },
  dark: {
    ...THEME_PROTOTYPE.dark,
    '--ui-bg': '#000000',
    '--ui-surface': '#000000',
    '--ui-surface-2': '#1a1a1a',
    '--ui-surface-3': '#2e2e2e',
    '--ui-ink': '#ffffff',
    '--ui-ink-2': '#e6e6e6',
    '--ui-ink-3': '#c0c0c0',
    '--ui-line': '#ffffff',
    '--ui-line-strong': '#ffffff',
    '--ui-primary': '#ffffff',
    '--ui-primary-hover': '#ffffff',
    '--ui-primary-soft': '#2e2e2e',
    '--ui-primary-ink': '#ffffff',
    '--ui-on-primary': '#000000',
    '--ui-on-primary-dark': '#ffffff',
    '--ui-inset-ring': 'rgba(255, 255, 255, 0.5)',
    '--ui-shadow-1': 'none',
    '--ui-shadow-2': '0 0 0 2px #ffffff',
    '--ui-radius': '4px',
    '--ui-radius-sm': '3px',
    '--ui-radius-xs': '2px',
  },
};

/** 全部主题（顺序 = 切换器里的顺序）。 */
export const THEMES: readonly ThemeDefinition[] = [THEME_PROTOTYPE, THEME_CONTRAST];

/** 默认主题名。 */
export const DEFAULT_THEME_NAME = THEME_PROTOTYPE.name;

/** 按名字取主题（未知 → 默认，**不抛错**）。 */
export function themeByName(name: string): ThemeDefinition {
  return THEMES.find((item) => item.name === name) ?? THEME_PROTOTYPE;
}

/**
 * 写入目标（与 `index.ts` 的 `ThemeTarget` 同形，避免循环依赖）。
 */
export interface ThemeTargetLike {
  readonly documentElement: {
    readonly style: { setProperty(name: string, value: string): void };
    setAttribute(name: string, value: string): void;
    getAttribute?(name: string): string | null;
  };
}

/** 解析写入目标（默认 `document`）。 */
export function resolveRoot(target?: ThemeTargetLike): ThemeTargetLike['documentElement'] {
  return (target ?? (document as unknown as ThemeTargetLike)).documentElement;
}
