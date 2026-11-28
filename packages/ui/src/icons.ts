/**
 * 图标路径表 —— **逐字取自** `docs/ui-prototype/index.html` 的 `<symbol id="i-*">`。
 *
 * 只有几何（path / rect / circle），没有颜色 —— 颜色由 `currentColor` 从主题继承。
 * 不引入图标库：这些图形是设计稿给的，直接复用才能与原型逐笔一致。
 */

import type { IconName } from './classes.js';

/** 图标名 → SVG 内部标记。 */
export const ICON_PATHS: Record<IconName, string> = {
  grid: "<rect x=\"3\" y=\"3\" width=\"7\" height=\"7\" rx=\"1.6\"/><rect x=\"14\" y=\"3\" width=\"7\" height=\"7\" rx=\"1.6\"/><rect x=\"3\" y=\"14\" width=\"7\" height=\"7\" rx=\"1.6\"/><rect x=\"14\" y=\"14\" width=\"7\" height=\"7\" rx=\"1.6\"/>",
  inbox: "<path d=\"M4 13h4l2 3h4l2-3h4\"/><path d=\"M5.5 5h13l2.5 8v4.5A1.5 1.5 0 0 1 19.5 19h-15A1.5 1.5 0 0 1 3 17.5V13z\"/>",
  calendar: "<rect x=\"3.5\" y=\"5\" width=\"17\" height=\"16\" rx=\"2\"/><path d=\"M3.5 10h17M8 3v4M16 3v4\"/><path d=\"M8 14h2v2H8zM14 14h2v2h-2z\"/>",
  flask: "<path d=\"M9 3h6M10 3v6l-5.6 9.2A1.6 1.6 0 0 0 5.8 21h12.4a1.6 1.6 0 0 0 1.4-2.8L14 9V3\"/><path d=\"M7.5 15h9\"/>",
  tree: "<rect x=\"9\" y=\"3\" width=\"6\" height=\"5\" rx=\"1.4\"/><rect x=\"3\" y=\"16\" width=\"6\" height=\"5\" rx=\"1.4\"/><rect x=\"15\" y=\"16\" width=\"6\" height=\"5\" rx=\"1.4\"/><path d=\"M12 8v4M6 16v-2h12v2\"/>",
  shield: "<path d=\"M12 3l7 3v5.5c0 4.4-2.9 8.2-7 9.5-4.1-1.3-7-5.1-7-9.5V6z\"/><path d=\"M9 12l2 2 4-4\"/>",
  apps: "<path d=\"M4 8.5V6a2 2 0 0 1 2-2h2.5M4 15.5V18a2 2 0 0 0 2 2h2.5M20 8.5V6a2 2 0 0 0-2-2h-2.5M20 15.5V18a2 2 0 0 1-2 2h-2.5\"/><circle cx=\"12\" cy=\"12\" r=\"3\"/>",
  receipt: "<path d=\"M6 3h12v18l-3-2-3 2-3-2-3 2z\"/><path d=\"M9 8h6M9 12h6M9 16h4\"/>",
  bell: "<path d=\"M18 9a6 6 0 1 0-12 0c0 5-2 6-2 6h16s-2-1-2-6\"/><path d=\"M10.5 20a2 2 0 0 0 3 0\"/>",
  folder: "<path d=\"M3.5 7.5A1.5 1.5 0 0 1 5 6h4l2 2.5h8a1.5 1.5 0 0 1 1.5 1.5v8A1.5 1.5 0 0 1 19 19.5H5A1.5 1.5 0 0 1 3.5 18z\"/>",
  key: "<circle cx=\"8\" cy=\"8\" r=\"4\"/><path d=\"M11 11l9 9M17 17l2-2M14.5 14.5l2-2\"/>",
  sliders: "<path d=\"M4 7h9M17 7h3M4 17h3M11 17h9\"/><circle cx=\"15\" cy=\"7\" r=\"2\"/><circle cx=\"9\" cy=\"17\" r=\"2\"/>",
  user: "<circle cx=\"12\" cy=\"8\" r=\"4\"/><path d=\"M4.5 20a7.5 7.5 0 0 1 15 0\"/>",
  search: "<circle cx=\"11\" cy=\"11\" r=\"6.5\"/><path d=\"M16 16l4 4\"/>",
  menu: "<path d=\"M4 7h16M4 12h16M4 17h16\"/>",
  close: "<path d=\"M6 6l12 12M18 6L6 18\"/>",
  sun: "<circle cx=\"12\" cy=\"12\" r=\"4\"/><path d=\"M12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2M5.2 5.2l1.4 1.4M17.4 17.4l1.4 1.4M18.8 5.2l-1.4 1.4M6.6 17.4l-1.4 1.4\"/>",
  moon: "<path d=\"M20 14.5A8.5 8.5 0 0 1 9.5 4a8.5 8.5 0 1 0 10.5 10.5z\"/>",
  monitor: "<rect x=\"3\" y=\"4\" width=\"18\" height=\"12\" rx=\"2\"/><path d=\"M9 20h6M12 16v4\"/>",
  more: "<circle cx=\"5\" cy=\"12\" r=\"1.4\"/><circle cx=\"12\" cy=\"12\" r=\"1.4\"/><circle cx=\"19\" cy=\"12\" r=\"1.4\"/>",
  chevron: "<path d=\"M9 6l6 6-6 6\"/>",
  'chevron-down': "<path d=\"M6 9l6 6 6-6\"/>",
  upload: "<path d=\"M12 16V4M7 9l5-5 5 5\"/><path d=\"M4 16v3a1.5 1.5 0 0 0 1.5 1.5h13A1.5 1.5 0 0 0 20 19v-3\"/>",
  plus: "<path d=\"M12 5v14M5 12h14\"/>",
  check: "<path d=\"M5 12.5l4.5 4.5L19 7\"/>",
  external: "<path d=\"M14 4h6v6M20 4l-8 8\"/><path d=\"M18 14v4.5A1.5 1.5 0 0 1 16.5 20h-11A1.5 1.5 0 0 1 4 18.5v-11A1.5 1.5 0 0 1 5.5 6H10\"/>",
  lock: "<rect x=\"4.5\" y=\"10\" width=\"15\" height=\"10.5\" rx=\"2\"/><path d=\"M8 10V7a4 4 0 0 1 8 0v3\"/>",
  refresh: "<path d=\"M20 11a8 8 0 0 0-13.7-5.3L4 8\"/><path d=\"M4 4v4h4\"/><path d=\"M4 13a8 8 0 0 0 13.7 5.3L20 16\"/><path d=\"M20 20v-4h-4\"/>",
  alert: "<path d=\"M12 4l9 16H3z\"/><path d=\"M12 10v4M12 17.2v.3\"/>",
  info: "<circle cx=\"12\" cy=\"12\" r=\"9\"/><path d=\"M12 11v5M12 8v.3\"/>",
  clock: "<circle cx=\"12\" cy=\"12\" r=\"9\"/><path d=\"M12 7v5l3 2\"/>",
  'arrow-left': "<path d=\"M19 12H5M11 6l-6 6 6 6\"/>",
  sparkle: "<path d=\"M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8z\"/><path d=\"M18.5 15.5l.8 2.2 2.2.8-2.2.8-.8 2.2-.8-2.2-2.2-.8 2.2-.8z\"/>",
  download: "<path d=\"M12 4v12M7 11l5 5 5-5\"/><path d=\"M4 16v3a1.5 1.5 0 0 0 1.5 1.5h13A1.5 1.5 0 0 0 20 19v-3\"/>",
  filter: "<path d=\"M3.5 6h17l-6.5 8v5.5l-4 2V14z\"/>",
  globe: "<circle cx=\"12\" cy=\"12\" r=\"9\"/><path d=\"M3.5 9h17M3.5 15h17\"/><path d=\"M12 3c2.5 2.6 3.8 5.6 3.8 9s-1.3 6.4-3.8 9c-2.5-2.6-3.8-5.6-3.8-9S9.5 5.6 12 3z\"/>",
  logout: "<path d=\"M14 5.5A1.5 1.5 0 0 0 12.5 4h-6A1.5 1.5 0 0 0 5 5.5v13A1.5 1.5 0 0 0 6.5 20h6a1.5 1.5 0 0 0 1.5-1.5\"/><path d=\"M10 12h11M18 8.5l3.5 3.5-3.5 3.5\"/>",
  layers: "<path d=\"M12 3l9 5-9 5-9-5z\"/><path d=\"M3.5 12.5L12 17l8.5-4.5M3.5 16.5L12 21l8.5-4.5\"/>",
};
