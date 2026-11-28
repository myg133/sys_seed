/**
 * @base/ui —— 基础组件的**逻辑与样式契约**（REQ-011 / AC-S-075）。
 *
 * # 落地形态（rev 2 裁定 #7）
 *
 * | 位置 | 内容 |
 * |---|---|
 * | `packages/ui/src/**`（本文件） | 变体名、类名、props 类型、行为函数 |
 * | `apps/shell/src/components/*.svelte` | Svelte 组件（薄封装，调用本文件的逻辑） |
 *
 * 包的构建是 `tsc`（`include` 只有 `src` 下的 `.ts`），`.svelte` 文件**进不了产物**；
 * 引 `svelte-package` 又是**新增依赖**（违反本期零新依赖约束）。
 * 所以：**组件库发逻辑，宿主应用发视图**。
 *
 * # 颜色：零字面量
 *
 * 组件只给出**类名**，样式由宿主样式表消费 `@base/theme` 的 CSS 变量
 * （`var(--base-primary)` 等）—— 本包里**一个颜色字面量都没有**（D95）。
 *
 * # Table 只接受 props
 *
 * 表格**不引用** `@base/hooks`：分页与表格状态由消费方用 `@base/hooks` 组合后
 * 以 props 传进来（rows / columns / page / pageSize / total / onPageChange）。
 *
 * # 视图层契约（组件 props 类型）也在这里
 *
 * `apps/shell` 的 `.svelte` 组件是**薄封装** —— 它们只是把本包的逻辑
 * （`buttonClass` / `cellValue` / `pageInfo` …）套上视图。
 * 组件的 **props 类型**同样在本包（`*ComponentProps`），
 * 组件里只写 `const props: ButtonComponentProps = $props()` ——
 * **不重复定义**一套 props 接口（否则契约就散在两处、迟早对不上）。
 */

import type { Snippet } from 'svelte';

/**
 * 内容插槽（视图层）。
 *
 * 与 svelte 的 `Snippet` **同型** —— 组件用 `{@render}` 渲染它。
 *
 * 这里只引**类型**（`import type`）：`@base/ui` 依旧是零运行时依赖的逻辑包
 * （rev 2 裁定 #7：组件库发逻辑，宿主应用发视图）。
 */
export type Slot = Snippet;

/** 点击回调（按钮、遮罩）。 */
export type ClickHandler = (event: MouseEvent) => void;

/** 关闭回调（对话框）。 */
export type CloseHandler = () => void;

/** 输入值回调（输入框）—— 拿的是**字符串**值，不是原生事件。 */
export type ValueHandler = (value: string) => void;

/** 基础色调。 */
export type Tone = 'default' | 'primary' | 'danger';

/** 全部可选色调。 */
export const TONES: readonly Tone[] = ['default', 'primary', 'danger'];

/** 色调对应的样式类名。 */
export function toneClass(tone: Tone): string {
  return `base-tone base-tone--${tone}`;
}

/** 圆角 token，单位 px。 */
export interface RadiusTokens {
  readonly small: number;
  readonly medium: number;
  readonly large: number;
}

/** 默认圆角 token。 */
export function defaultRadius(): RadiusTokens {
  return { small: 2, medium: 4, large: 8 };
}

/** 按钮变体。 */
export type ButtonVariant = 'primary' | 'secondary' | 'danger' | 'ghost';

/** 全部按钮变体。 */
export const BUTTON_VARIANTS: readonly ButtonVariant[] = [
  'primary',
  'secondary',
  'danger',
  'ghost',
];

/** 按钮尺寸。 */
export type ButtonSize = 'small' | 'medium' | 'large';

/** 按钮属性契约。 */
export interface ButtonProps {
  /** 变体（默认 `primary`）。 */
  readonly variant?: ButtonVariant;
  /** 尺寸（默认 `medium`）。 */
  readonly size?: ButtonSize;
  /** 是否禁用。 */
  readonly disabled?: boolean;
  /** 原生 button 类型（默认 `button`）。 */
  readonly type?: 'button' | 'submit' | 'reset';
  /** 追加的自定义类名。 */
  readonly class?: string;
}

/** 按钮类名（样式契约）。 */
export function buttonClass(props: ButtonProps = {}): string {
  const variant = props.variant ?? 'primary';
  const size = props.size ?? 'medium';
  const names = ['base-button', `base-button--${variant}`, `base-button--${size}`];
  if (props.disabled === true) {
    names.push('base-button--disabled');
  }
  if (props.class !== undefined && props.class !== '') {
    names.push(props.class);
  }
  return names.join(' ');
}

/**
 * 按钮组件的属性契约（视图层）。
 *
 * = `ButtonProps`（逻辑 / 样式契约）+ 插槽 + 点击回调。
 */
export interface ButtonComponentProps extends ButtonProps {
  /** 点击回调。 */
  readonly onclick?: ClickHandler;
  /** 按钮内容（插槽）。 */
  readonly children?: Slot;
}

/** 输入框类型。 */
export type InputType = 'text' | 'password' | 'email' | 'number' | 'search';

/** 输入框属性契约。 */
export interface InputProps {
  /** 可见标签。 */
  readonly label?: string;
  /** 表单字段名。 */
  readonly name?: string;
  /** 输入类型（默认 `text`）。 */
  readonly type?: InputType;
  /** 当前值。 */
  readonly value?: string;
  /** 占位文案。 */
  readonly placeholder?: string;
  /** 是否禁用。 */
  readonly disabled?: boolean;
  /** 是否必填。 */
  readonly required?: boolean;
  /** 错误提示（有值时组件进入错误态）。 */
  readonly error?: string;
  /** 追加的自定义类名。 */
  readonly class?: string;
}

/** 输入框类名（样式契约）。 */
export function inputClass(props: InputProps = {}): string {
  const names = ['base-input'];
  if (props.disabled === true) {
    names.push('base-input--disabled');
  }
  if (props.error !== undefined && props.error !== '') {
    names.push('base-input--error');
  }
  if (props.class !== undefined && props.class !== '') {
    names.push(props.class);
  }
  return names.join(' ');
}

/**
 * 输入框组件的属性契约（视图层）。
 *
 * = `InputProps`（逻辑 / 样式契约）+ 输入值回调。
 */
export interface InputComponentProps extends InputProps {
  /** 输入值回调（拿到的是**字符串**值，不是原生事件）。 */
  readonly oninput?: ValueHandler;
}

/** 卡片属性契约。 */
export interface CardProps {
  /** 卡片标题。 */
  readonly title?: string;
  /** 是否带页脚。 */
  readonly footer?: boolean;
  /** 追加的自定义类名。 */
  readonly class?: string;
}

/** 卡片类名（样式契约）。 */
export function cardClass(props: CardProps = {}): string {
  const names = ['base-card'];
  if (props.footer === true) {
    names.push('base-card--with-footer');
  }
  if (props.class !== undefined && props.class !== '') {
    names.push(props.class);
  }
  return names.join(' ');
}

/**
 * 卡片组件的属性契约（视图层）。
 *
 * ⚠️ `footer` 在这里**不是布尔**：
 * `CardProps.footer` 是「有没有页脚」的**逻辑开关**，
 * 而组件的 `footer` 是**页脚内容**（给了就渲染页脚区域）——
 * 所以这里 `Omit` 掉 `CardProps` 的 `footer`，换成插槽。
 */
export interface CardComponentProps extends Omit<CardProps, 'footer'> {
  /** 页脚内容（给了就渲染页脚区域）。 */
  readonly footer?: Slot;
  /** 卡片主体内容（插槽）。 */
  readonly children?: Slot;
}

/** 表格列定义。 */
export interface TableColumn<Row = unknown> {
  /** 列键（取行数据的字段名）。 */
  readonly key: string;
  /** 表头文案。 */
  readonly label: string;
  /** 对齐方式。 */
  readonly align?: 'left' | 'center' | 'right';
  /** 列宽（CSS 长度）。 */
  readonly width?: string;
  /** 是否可排序（排序由消费方实现）。 */
  readonly sortable?: boolean;
  /** 自定义单元格取值（不给时按 `key` 取字段）。 */
  readonly render?: (row: Row) => string;
}

/**
 * 表格属性契约。
 *
 * **只接受 props** —— 表格不持有分页 / 排序状态（那是 `@base/hooks` 的事）。
 */
export interface TableProps<Row = unknown> {
  /** 当前页的数据行。 */
  readonly rows: readonly Row[];
  /** 列定义。 */
  readonly columns: readonly TableColumn<Row>[];
  /** 当前页码（从 1 开始）。 */
  readonly page?: number;
  /** 每页行数。 */
  readonly pageSize?: number;
  /** 总行数。 */
  readonly total?: number;
  /** 翻页回调（消费方拿它去改自己的状态）。 */
  readonly onPageChange?: (page: number) => void;
  /** 行键（默认用行索引）。 */
  readonly rowKey?: (row: Row, index: number) => string;
  /** 空数据文案。 */
  readonly emptyText?: string;
  /** 追加的自定义类名。 */
  readonly class?: string;
}

/** 表格类名（样式契约）。 */
export function tableClass(props: { class?: string } = {}): string {
  const names = ['base-table'];
  if (props.class !== undefined && props.class !== '') {
    names.push(props.class);
  }
  return names.join(' ');
}

/** 分页信息（纯计算，不持有状态）。 */
export interface PageInfo {
  /** 当前页码（从 1 开始）。 */
  readonly page: number;
  /** 每页行数。 */
  readonly pageSize: number;
  /** 总行数。 */
  readonly total: number;
  /** 总页数（至少 1）。 */
  readonly pageCount: number;
  /** 当前页第一行的序号（从 1 开始；空数据时为 0）。 */
  readonly from: number;
  /** 当前页最后一行的序号（从 1 开始；空数据时为 0）。 */
  readonly to: number;
}

/** 计算分页信息。 */
export function pageInfo(page: number, pageSize: number, total: number): PageInfo {
  const safeSize = pageSize > 0 ? Math.floor(pageSize) : 1;
  const safeTotal = total > 0 ? Math.floor(total) : 0;
  const pageCount = safeTotal === 0 ? 1 : Math.ceil(safeTotal / safeSize);
  const current = Math.min(Math.max(Math.floor(page) || 1, 1), pageCount);
  const from = safeTotal === 0 ? 0 : (current - 1) * safeSize + 1;
  const to = safeTotal === 0 ? 0 : Math.min(current * safeSize, safeTotal);
  return { page: current, pageSize: safeSize, total: safeTotal, pageCount, from, to };
}

/** 对话框属性契约。 */
export interface DialogProps {
  /** 是否打开。 */
  readonly open?: boolean;
  /** 标题。 */
  readonly title?: string;
  /** 宽度（CSS 长度）。 */
  readonly width?: string;
  /** 是否可以点遮罩 / 按 Esc 关闭。 */
  readonly closable?: boolean;
  /** 追加的自定义类名。 */
  readonly class?: string;
}

/** 对话框类名（样式契约）。 */
export function dialogClass(props: DialogProps = {}): string {
  const names = ['base-dialog'];
  if (props.open === true) {
    names.push('base-dialog--open');
  }
  if (props.closable === false) {
    names.push('base-dialog--static');
  }
  if (props.class !== undefined && props.class !== '') {
    names.push(props.class);
  }
  return names.join(' ');
}

/**
 * 对话框组件的属性契约（视图层）。
 *
 * = `DialogProps`（逻辑 / 样式契约）+ 关闭回调 + 插槽。
 */
export interface DialogComponentProps extends DialogProps {
  /** 关闭回调（点遮罩 / 按 Esc / 点右上角 × 都走它）。 */
  readonly onclose?: CloseHandler;
  /** 主体内容（插槽）。 */
  readonly children?: Slot;
  /** 页脚内容（插槽）。 */
  readonly footer?: Slot;
}

/** 取行的键（默认用行索引）。 */
export function rowKeyOf<Row>(
  row: Row,
  index: number,
  rowKey?: (row: Row, index: number) => string,
): string {
  return rowKey ? rowKey(row, index) : String(index);
}

/** 取单元格的文本（列给了 `render` 就用它，否则按列键取字段）。 */
export function cellValue<Row>(row: Row, column: TableColumn<Row>): string {
  if (column.render !== undefined) {
    return column.render(row);
  }
  const record = row as unknown as Record<string, unknown>;
  const value = record[column.key];
  return value === undefined || value === null ? '' : String(value);
}

/* -------------------------------------------------------------------------- */
/* 原型组件层（REQ-020，与 docs/ui-prototype 对齐）                             */
/* -------------------------------------------------------------------------- */
//
// 与上面的旧 API（`buttonClass` / `tableClass` / …）并存：旧类名 `base-*`
// 被 422 条 shell 测试与旧壳依赖。新一层用 `pb-*` 词法，样式在 `proto.css`。
//
// 主题：`@base/theme` 的 `--base-*`（9 个语义令牌，契约冻结）
// + `themes.ts` 的 `--ui-*`（原型配色，亮/暗两套）。

import Badge from './Badge.svelte';
import Button from './Button.svelte';
import Card from './Card.svelte';
import Empty from './Empty.svelte';
import Icon from './Icon.svelte';
import Notice from './Notice.svelte';
import Stat from './Stat.svelte';
import Table from './Table.svelte';

export { Badge, Button, Card, Empty, Icon, Notice, Stat, Table };

export {
  appCardClass as pbAppCardClass,
  badgeClass as pbBadgeClass,
  buttonClass as pbButtonClass,
  cardClass as pbCardClass,
  emptyClass as pbEmptyClass,
  iconClass as pbIconClass,
  inputClass as pbInputClass,
  noticeClass as pbNoticeClass,
  panelClass as pbPanelClass,
  segClass as pbSegClass,
  statClass as pbStatClass,
  tableClass as pbTableClass,
  tableWrapClass as pbTableWrapClass,
  type BadgeTone,
  type ButtonVariant as PbButtonVariant,
  type IconName,
  type NoticeTone,
  type Size as PbSize,
} from './classes.js';

export { ICON_PATHS } from './icons.js';
