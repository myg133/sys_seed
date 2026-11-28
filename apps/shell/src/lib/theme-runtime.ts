/**
 * 主题运行时（REQ-020 UI 重构）。
 *
 * # 职责
 *
 * 把「主题名」变成根元素上的一组 `--ui-*` 变量，并记住用户选择。
 * **不动** `--base-*` 的 9 个契约令牌（那是 `applyTheme` 的事）。
 *
 * # 两条持久化规则
 *
 * | 偏好来源 | 存哪 | 为什么 |
 * |---|---|---|
 * | 用户显式选的主题 | `localStorage` | 跨会话记住；刷新不回到默认 |
 * | 品牌主色 | 由 `GET /api/config/branding` 每次拉 | 平台下发，不该被本地缓存盖掉 |
 *
 * 优先级：用户显式选择 > 品牌配置里的 `theme.name` > 默认主题。
 *
 * # 为什么不把主题名写进后端配置
 *
 * 主题是**表现层**偏好，且要在登录前（登录页）就生效 ——
 * 那时还没有令牌，拿不到 `/api/config/branding`。
 * 所以先按 localStorage 落下，登录后再叠一次品牌。
 */

import {
  applyThemeDefinition,
  currentThemeName,
  DEFAULT_THEME_NAME,
  themeByName,
  THEMES,
  type ThemeDefinition,
} from '@base/theme';

/** localStorage 键（带版本前缀，改结构时可换版本）。 */
export const THEME_STORAGE_KEY = 'base.shell.theme.v1';

/** 存取值的最小接口（便于单测注入）。 */
export interface ThemeStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

/** 解析持久化接口（默认 `localStorage`；不可用时静默降级）。 */
function resolveStorage(storage?: ThemeStorage): ThemeStorage | undefined {
  if (storage !== undefined) {
    return storage;
  }
  try {
    return globalThis.localStorage;
  } catch {
    // 隐私模式 / 无 DOM 环境下 `localStorage` 访问本身会抛。
    return undefined;
  }
}

/** 读用户选过的主题名（没有 / 非法 → 空串，交给上层决定回退到品牌或默认）。 */
export function storedThemeName(storage?: ThemeStorage): string {
  const store = resolveStorage(storage);
  if (store === undefined) {
    return '';
  }
  try {
    const raw = store.getItem(THEME_STORAGE_KEY);
    if (typeof raw !== 'string' || raw === '') {
      return '';
    }
    // 只认内置主题名：旧版本存下的名字要能安全忽略。
    return THEMES.some((item) => item.name === raw) ? raw : '';
  } catch {
    return '';
  }
}

/** 记住用户选的主题。 */
export function rememberThemeName(name: string, storage?: ThemeStorage): void {
  const store = resolveStorage(storage);
  if (store === undefined) {
    return;
  }
  try {
    store.setItem(THEME_STORAGE_KEY, name);
  } catch {
    // 配额满 / 隐私模式：记不住就不记，不影响当前会话。
  }
}

/**
 * 解析应当生效的主题。
 *
 * 优先级：用户显式选择 → 品牌下发的主题名 → 默认。
 */
export function resolveTheme(brandingThemeName?: string): ThemeDefinition {
  const stored = storedThemeName();
  if (stored !== '') {
    return themeByName(stored);
  }
  if (typeof brandingThemeName === 'string' && brandingThemeName !== '') {
    return themeByName(brandingThemeName);
  }
  return themeByName(DEFAULT_THEME_NAME);
}

/**
 * 应用主题（写 `--ui-*` + `data-theme-name` + `data-density`）。
 *
 * 返回真正生效的主题定义 —— 调用方据此更新切换器的选中项。
 */
export function applyThemeName(
  name: string,
  mode: 'light' | 'dark' = 'light',
): ThemeDefinition {
  const theme = themeByName(name);
  applyThemeDefinition(theme, { mode });
  rememberMode(mode);
  return theme;
}

/** localStorage 键：模式。 */
export const MODE_STORAGE_KEY = 'base.shell.mode.v1';

/** 记住亮/暗模式。 */
export function rememberMode(mode: 'light' | 'dark'): void {
  try {
    globalThis.localStorage?.setItem(MODE_STORAGE_KEY, mode);
  } catch {
    // 隐私模式忽略。
  }
}

/** 读上次的模式（没有 → light）。 */
export function storedMode(): 'light' | 'dark' {
  try {
    return globalThis.localStorage?.getItem(MODE_STORAGE_KEY) === 'dark' ? 'dark' : 'light';
  } catch {
    return 'light';
  }
}

/** 当前生效的主题名（按根元素属性读回）。 */
export function activeThemeName(): string {
  return currentThemeName();
}
