<!--
  外壳 B：悬浮导航球 + 弧形菜单（变体 B）。

  # 与外壳 A 的关系

  同一套令牌、同一套视图，**只换导航方式**：没有侧栏，导航收进右下角的
  可拖动圆球，点击展开弧形菜单；完整菜单走「全部导航」面板。
  两者由 `main.ts` 的 `?shell=sidebar|ball` 切换（默认 A）。

  # 交互要点（逐条对齐原型 `docs/ui-prototype/v2`）

  | 行为 | 实现 |
  |---|---|
  | 按住拖动 | Pointer Events（触屏/鼠标同一套） |
  | 松手吸附 | 吸附到较近的左右边缘 |
  | 位置记忆 | `localStorage` |
  | 点击展开 | 弧形菜单，按钮均匀分布在背离屏幕中心的方向 |
  | 窄屏降级 | < 720px 改竖向 dock（弧形会糊成一团） |
  | 键盘 | Tab 聚焦球、Enter 展开、Esc 收起、方向键移动 |
  | 可发现性兜底 | 顶栏有「全部导航」按钮 |

  # 为什么弧形只放 7 项

  球靠边时可用角度有限，再多会互相压叠。其余入口走「全部导航」面板 ——
  这不是偷懒，是原型实测后定的取舍（`v2/README.md` 有记录）。
-->
<script lang="ts">
  import { Icon } from '@base/ui';
  import type { IconName } from '@base/ui';
  import { i18nRuntime } from '../../lib/i18n';

  /** 一个菜单项。 */
  export interface NavItem {
    readonly id: string;
    readonly label: string;
    readonly icon: IconName;
    readonly count?: number;
  }

  /** 一个菜单分组。 */
  export interface NavGroup {
    readonly title: string;
    readonly items: readonly NavItem[];
  }

  interface Props {
    readonly brand: string;
    readonly env?: string;
    readonly tenant: string;
    readonly route: string;
    readonly nav: readonly NavGroup[];
    readonly userName: string;
    readonly unread?: number;
    readonly themeIcon?: IconName;
    readonly onNavigate: (id: string) => void;
    readonly onOpenSearch: () => void;
    readonly onCycleTheme: () => void;
    readonly onLogout: () => void;
    readonly onSwitchLayout: () => void;
    readonly children: import('svelte').Snippet;
  }

  const props: Props = $props();
  const i18n = i18nRuntime();

  /** 球的位置持久化键。 */
  const POS_KEY = 'base.shell.fnav.v1';
  /** 是否已经看过提示气泡。 */
  const HINT_KEY = 'base.shell.fnav.hint.v1';

  const BALL_SIZE = 56;
  const TOPBAR = 60;
  const RING_MAX = 7;

  /* ── 位置 ── */

  function clamp(value: number, min: number, max: number): number {
    return Math.min(Math.max(value, min), max);
  }

  function readSavedPos(): { x: number; y: number } {
    try {
      const raw = globalThis.localStorage?.getItem(POS_KEY);
      if (typeof raw === 'string' && raw !== '') {
        const parsed = JSON.parse(raw) as { x?: unknown; y?: unknown };
        if (typeof parsed.x === 'number' && typeof parsed.y === 'number') {
          return { x: parsed.x, y: parsed.y };
        }
      }
    } catch {
      // 隐私模式 / 坏数据 → 用默认位置。
    }
    return {
      x: globalThis.innerWidth - BALL_SIZE - 28,
      y: Math.round(globalThis.innerHeight * 0.62),
    };
  }

  let pos = $state({ x: 0, y: 0 });
  let dragging = $state(false);
  let snapping = $state(false);
  /** 移动过阈值 = 是拖动而不是点击（否则每次拖动都会顺带展开菜单）。 */
  let moved = false;
  let startX = 0;
  let startY = 0;
  let origX = 0;
  let origY = 0;

  let open = $state(false);
  let panelOpen = $state(false);
  let keyword = $state('');
  let hintVisible = $state(false);
  /** 键盘在弧形菜单里的当前下标（-1 = 未进入）。 */
  let activeIndex = $state(-1);

  /** 弧形菜单项：取前 7 项（见注释「为什么弧形只放 7 项」）。 */
  const ringItems = $derived.by(() => {
    const all: NavItem[] = [];
    for (const group of props.nav) {
      for (const item of group.items) {
        all.push(item);
      }
    }
    return all.slice(0, RING_MAX);
  });

  /** 「全部导航」面板里的过滤结果。 */
  const panelGroups = $derived.by(() => {
    const kw = keyword.trim().toLowerCase();
    if (kw === '') {
      return props.nav;
    }
    return props.nav
      .map((group) => ({
        title: group.title,
        items: group.items.filter((item) => item.label.toLowerCase().includes(kw)),
      }))
      .filter((group) => group.items.length > 0);
  });

  /**
   * 开始菜单式面板的位置。
   *
   * 球心对准面板的**一个角**：球盖住那个圆角，两个组件的边界融在一起。
   * - 上下：向上展开时面板底边 = 球心 y；向下展开时顶边 = 球心 y
   * - 左右：球在右半屏 → 面板右缘 = 球心 x（盖右下/右上角）；反之盖左角
   *
   * 球 z-index 高于面板，所以重叠处只看得到球。
   */
  const panelLayout = $derived.by(() => {
    const W = globalThis.innerWidth;
    const H = globalThis.innerHeight;
    const margin = 10;
    const rowHeight = 44;
    const rowGap = 2;
    const pad = 8;
    // 列表给球让出的留白：球半径 + 一点余量（球心落在面板边上，一半在外）。
    const ballPad = BALL_SIZE / 2 + 10;

    const width = Math.min(240, Math.max(160, W - margin * 2));
    const listHeight =
      ringItems.length * rowHeight + Math.max(0, ringItems.length - 1) * rowGap;

    const ballCx = pos.x + BALL_SIZE / 2;
    const ballCy = pos.y + BALL_SIZE / 2;

    const spaceAbove = ballCy - margin;
    const spaceBelow = H - ballCy - margin;
    const openUp = spaceAbove >= spaceBelow;

    const wanted = listHeight + ballPad + pad * 2;
    const maxHeight = Math.max(120, openUp ? spaceAbove : spaceBelow);
    const height = Math.min(wanted, maxHeight);
    const top = openUp ? ballCy - height : ballCy;

    const alignRight = ballCx > W / 2;
    const rawLeft = alignRight ? ballCx - width : ballCx;
    const left = Math.min(Math.max(rawLeft, margin), Math.max(margin, W - width - margin));

    return { left, top, width, openUp, alignRight, height };
  });

  /* ── 生命周期 ── */

  $effect(() => {
    // 首帧再把球放到保存的位置：SSR / 无 window 时不能读。
    const saved = readSavedPos();
    pos = { x: clamp(saved.x, 8, globalThis.innerWidth - BALL_SIZE - 8), y: clamp(saved.y, TOPBAR + 10, globalThis.innerHeight - BALL_SIZE - 12) };

    try {
      if (globalThis.localStorage?.getItem(HINT_KEY) !== 'seen') {
        hintVisible = true;
        globalThis.setTimeout(() => {
          hintVisible = false;
          try {
            globalThis.localStorage?.setItem(HINT_KEY, 'seen');
          } catch {
            // 记不住就算了。
          }
        }, 5000);
      }
    } catch {
      // 隐私模式：不显示提示。
    }
  });

  /** 拖动 / 吸附。 */
  function onPointerDown(event: PointerEvent): void {
    if (event.button !== 0) return;
    dragging = true;
    moved = false;
    snapping = false;
    startX = event.clientX;
    startY = event.clientY;
    origX = pos.x;
    origY = pos.y;
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  }

  function onPointerMove(event: PointerEvent): void {
    if (!dragging) return;
    const dx = event.clientX - startX;
    const dy = event.clientY - startY;
    if (Math.abs(dx) > 4 || Math.abs(dy) > 4) {
      moved = true;
    }
    pos = {
      x: clamp(origX + dx, 8, globalThis.innerWidth - BALL_SIZE - 8),
      y: clamp(origY + dy, TOPBAR + 10, globalThis.innerHeight - BALL_SIZE - 12),
    };
  }

  function onPointerUp(event: PointerEvent): void {
    if (!dragging) return;
    dragging = false;
    (event.currentTarget as HTMLElement).releasePointerCapture?.(event.pointerId);

    // 吸附到较近的左右边缘。
    snapping = true;
    const center = pos.x + BALL_SIZE / 2;
    const snapX =
      center < globalThis.innerWidth / 2 ? 16 : globalThis.innerWidth - BALL_SIZE - 16;
    pos = { x: snapX, y: pos.y };
    globalThis.setTimeout(() => {
      snapping = false;
    }, 260);

    try {
      globalThis.localStorage?.setItem(POS_KEY, JSON.stringify(pos));
    } catch {
      // 记不住就算了 —— 不影响本次会话。
    }
  }

  function onBallClick(): void {
    // 拖动结束时的 click 不算「点我展开」。
    if (moved) {
      moved = false;
      return;
    }
    hintVisible = false;
    open = !open;
    activeIndex = -1;
  }

  /** 选中一项。 */
  function pick(id: string): void {
    props.onNavigate(id);
    open = false;
    panelOpen = false;
    activeIndex = -1;
    keyword = '';
  }

  /** 弧形菜单上的方向键。 */
  function onRingKeydown(event: KeyboardEvent): void {
    if (!open) return;
    if (event.key === 'ArrowDown' || event.key === 'ArrowRight') {
      event.preventDefault();
      activeIndex = (activeIndex + 1) % ringItems.length;
    } else if (event.key === 'ArrowUp' || event.key === 'ArrowLeft') {
      event.preventDefault();
      activeIndex = (activeIndex - 1 + ringItems.length) % ringItems.length;
    } else if (event.key === 'Enter' && activeIndex >= 0) {
      event.preventDefault();
      const target = ringItems[activeIndex];
      if (target !== undefined) pick(target.id);
    }
  }

  /** 全局 Esc：先收面板，再收弧形。 */
  function onWindowKeydown(event: KeyboardEvent): void {
    if (event.key !== 'Escape') return;
    if (panelOpen) {
      panelOpen = false;
    } else if (open) {
      open = false;
      activeIndex = -1;
    }
  }

  $effect(() => {
    globalThis.addEventListener('keydown', onWindowKeydown);
    return () => globalThis.removeEventListener('keydown', onWindowKeydown);
  });

  /** 顶栏日期（与外壳 A 一致）。 */
  const today = $derived(
    new Intl.DateTimeFormat('zh-CN', {
      year: 'numeric',
      month: 'long',
      day: 'numeric',
      weekday: 'long',
    }).format(new Date()),
  );
</script>

<div class="pb-app pb-app--float">
  <header class="pb-topbar">
    <!--
      顶栏的「全部导航」按钮是**可发现性兜底**：
      球可能被拖到角落、也可能被内容遮挡，这里始终能进任何页面。
    -->
    <button
      class="pb-icon-btn"
      type="button"
      onclick={() => (panelOpen = true)}
      title={$i18n.t('common.allNavigation')}
      aria-label={$i18n.t('common.allNavigation')}
      data-testid="fnav-all"
    >
      <Icon name="menu" size={20} />
    </button>

    <a
      class="pb-brand"
      href="#workbench"
      aria-label={props.brand}
      onclick={(event) => {
        event.preventDefault();
        props.onNavigate('workbench');
      }}
    >
      <span class="pb-brand-mark">{props.brand.slice(0, 1)}</span>
      <span class="pb-brand-text" style="display:flex;gap:7px;align-items:center">
        <span class="pb-brand-name">{props.brand}</span>
        {#if props.env}
          <span class="pb-brand-env">{props.env}</span>
        {/if}
      </span>
    </a>

    <span class="pb-tenant-chip" title={$i18n.t('common.currentTenant')}>
      <Icon name="layers" size={14} />
      <span>{$i18n.t('common.tenant')}</span>
      <strong>{props.tenant}</strong>
      <span class="pb-dot"></span>
    </span>

    <div class="pb-topbar-spacer"></div>

    <button
      class="pb-search-trigger"
      type="button"
      onclick={props.onOpenSearch}
      aria-label={$i18n.t('common.openCmdk')}
    >
      <Icon name="search" size={16} />
      <span class="pb-label">{$i18n.t('common.searchPlaceholder')}</span>
      <span class="pb-kbd">⌘K</span>
    </button>

    <button
      class="pb-icon-btn"
      type="button"
      onclick={props.onCycleTheme}
      title={$i18n.t('common.switchThemeHint')}
    >
      <Icon name={props.themeIcon ?? 'sun'} size={19} />
    </button>

    <button
      class="pb-icon-btn"
      type="button"
      onclick={() => props.onNavigate('notify')}
      title={$i18n.t('nav.notify')}
    >
      <Icon name="bell" size={19} />
      {#if (props.unread ?? 0) > 0}
        <span class="pb-badge-dot">{props.unread}</span>
      {/if}
    </button>

    <button
      class="pb-avatar"
      type="button"
      onclick={() => props.onNavigate('account')}
      title={props.userName}
    >
      {props.userName.slice(0, 1)}
    </button>
  </header>

  <main class="pb-main" id="main">
    <div class="pb-main-inner">
      <p class="pb-eyebrow">{today}</p>
      {@render props.children()}
    </div>
  </main>
</div>

<!-- ── 悬浮球 + 开始菜单式面板 ─────────────────────────── -->
<div class="pb-fnav" data-open={open ? 'true' : 'false'}>
  <!-- 展开时的背景压暗（点击关闭） -->
  <div
    class="pb-fnav-scrim"
    role="presentation"
    onclick={() => {
      open = false;
      activeIndex = -1;
    }}
  ></div>

  <!-- 面板：锚在球的上/下顶点，圆角矩形里竖排子菜单 -->
  <div
    class="pb-fnav-panel"
    class:pb-is-up={panelLayout.openUp}
    class:pb-align-right={panelLayout.alignRight}
    role="menu"
    aria-hidden={!open}
    style={`left:${panelLayout.left}px;top:${panelLayout.top}px;width:${panelLayout.width}px;height:${panelLayout.height}px`}
  >
    <div class="pb-fnav-list">
      {#each ringItems as item, index (item.id)}
      <button
        class="pb-fnav-row"
        class:pb-is-current={props.route === item.id}
        class:pb-is-active={activeIndex === index}
        type="button"
        role="menuitem"
        data-view={item.id}
        tabindex={open ? 0 : -1}
        onclick={() => pick(item.id)}
      >
        <Icon name={item.icon} size={18} />
        <span>{item.label}</span>
      </button>
      {/each}
    </div>
  </div>

  <!-- 球本体 -->
  <button
    class="pb-fnav-ball"
    class:pb-is-dragging={dragging}
    class:pb-is-snapping={snapping}
    type="button"
    aria-label={open ? $i18n.t('common.closeNav') : $i18n.t('common.openNav')}
    aria-expanded={open}
    data-testid="fnav-ball"
    style={`left:${pos.x}px;top:${pos.y}px`}
    onpointerdown={onPointerDown}
    onpointermove={onPointerMove}
    onpointerup={onPointerUp}
    onpointercancel={onPointerUp}
    onclick={onBallClick}
    onkeydown={onRingKeydown}
  >
    <!-- 两个图标交叉淡入淡出（CSS 用 [data-open] 控制 opacity/旋转）：
         只放一个并动态换 name 的话，展开态会把唯一的图标也藏掉。 -->
    <span class="pb-fnav-icon"><Icon name="grid" size={22} /></span>
    <span class="pb-fnav-x"><Icon name="close" size={22} /></span>
  </button>

  <!-- 首次提示气泡 -->
  {#if hintVisible}
    <div
      class="pb-fnav-hint pb-is-visible"
      style={`left:${pos.x + BALL_SIZE / 2}px;top:${pos.y < 96 ? pos.y + BALL_SIZE + 10 : pos.y - 38}px`}
    >
      {$i18n.t('common.fnavHint')}
    </div>
  {/if}
</div>

<!-- ── 全部导航面板 ─────────────────────────────────────── -->
<div class="pb-navpanel" class:pb-is-open={panelOpen}>
  <div class="pb-navpanel-scrim" role="presentation" onclick={() => (panelOpen = false)}></div>
  <div class="pb-navpanel-sheet" role="dialog" aria-modal="true" aria-label={$i18n.t('common.allNavigation')}>
    <div class="pb-navpanel-head">
      <h2>{$i18n.t('common.allNavigation')}</h2>
      <button
        class="pb-icon-btn"
        type="button"
        onclick={() => (panelOpen = false)}
        aria-label={$i18n.t('common.close')}
      >
        <Icon name="close" size={18} />
      </button>
    </div>
    <div class="pb-navpanel-search">
      <Icon name="search" size={16} />
      <input
        type="search"
        placeholder={$i18n.t('common.filterNav')}
        bind:value={keyword}
        aria-label={$i18n.t('common.filterNav')}
      />
    </div>
    <div class="pb-navpanel-body">
      {#each panelGroups as group (group.title)}
        <div class="pb-np-group">
          <h3>{group.title}</h3>
          <div class="pb-np-grid">
            {#each group.items as item (item.id)}
              <button
                class="pb-np-item"
                class:pb-is-current={props.route === item.id}
                type="button"
                data-view={item.id}
                onclick={() => pick(item.id)}
              >
                <span class="pb-np-ico"><Icon name={item.icon} size={18} /></span>
                <span class="pb-np-name">{item.label}</span>
              </button>
            {/each}
          </div>
        </div>
      {/each}
      {#if panelGroups.length === 0}
        <p class="pb-small pb-muted">{$i18n.t('common.noMatch')}</p>
      {/if}
      <div class="pb-np-foot">
        <button class="pb-btn pb-btn--ghost pb-btn--sm" type="button" onclick={props.onSwitchLayout}>
          <Icon name="layers" size={15} /> {$i18n.t('common.switchLayout')}
        </button>
        <button class="pb-btn pb-btn--ghost pb-btn--sm" type="button" onclick={props.onLogout}>
          <Icon name="logout" size={15} /> {$i18n.t('common.logout')}
        </button>
      </div>
    </div>
  </div>
</div>

<style>
  /* 开始菜单式面板：圆角矩形，从球的上/下顶点展开 */
  .pb-fnav-panel {
    position: fixed;
    z-index: 1;
    display: flex;
    flex-direction: column;
    overflow-y: auto;
    overscroll-behavior: contain;
    /* 球所在的那个角向内挖一个圆弧（球半径 + 余量），让面板「咬」住球。
       mask 会连 box-shadow 一起裁掉 → 阴影改用 drop-shadow 跟随形状。 */
    --notch: 34px;
    -webkit-mask-image: var(--notch-mask);
    mask-image: var(--notch-mask);
    filter: drop-shadow(0 10px 24px rgb(0 0 0 / 0.14));
    gap: 2px;
    padding: 8px;
    border: 1px solid var(--ui-line);
    border-radius: 16px;
    background: var(--ui-surface);
    opacity: 0;
    pointer-events: none;
    transform: translateY(8px) scale(0.98);
    transform-origin: bottom center;
    transition:
      opacity 0.16s var(--ui-ease),
      transform 0.18s var(--ui-ease);
  }

  /* 凹口位置：球盖哪个角，就在哪个角挖 */
  .pb-fnav-panel.pb-is-up.pb-align-right {
    --notch-mask: radial-gradient(circle var(--notch) at right bottom, transparent 98.5%, #000 100%);
  }
  .pb-fnav-panel.pb-is-up:not(.pb-align-right) {
    --notch-mask: radial-gradient(circle var(--notch) at left bottom, transparent 98.5%, #000 100%);
  }
  .pb-fnav-panel:not(.pb-is-up).pb-align-right {
    --notch-mask: radial-gradient(circle var(--notch) at right top, transparent 98.5%, #000 100%);
  }
  .pb-fnav-panel:not(.pb-is-up):not(.pb-align-right) {
    --notch-mask: radial-gradient(circle var(--notch) at left top, transparent 98.5%, #000 100%);
  }

  /* 向下展开时，锚点在上边 */
  .pb-fnav-panel:not(.pb-is-up) {
    transform: translateY(-8px) scale(0.98);
    transform-origin: top center;
  }

  .pb-fnav[data-open='true'] .pb-fnav-panel {
    opacity: 1;
    pointer-events: auto;
    transform: none;
  }

  .pb-fnav-list {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-height: 0;
  }

  /* 向上展开：球在面板底部留白；向下展开：球在顶部。 */
  .pb-fnav-panel.pb-is-up .pb-fnav-list {
    margin-bottom: 38px;
  }

  .pb-fnav-panel:not(.pb-is-up) .pb-fnav-list {
    margin-top: 38px;
  }

  .pb-fnav-row {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 44px;
    padding: 0 12px;
    border: 0;
    border-radius: 10px;
    background: transparent;
    color: var(--ui-ink);
    font: inherit;
    font-size: 14px;
    text-align: left;
    cursor: pointer;
    pointer-events: auto;
    white-space: nowrap;
  }

  .pb-fnav-row:hover,
  .pb-fnav-row.pb-is-active {
    background: color-mix(in srgb, var(--ui-primary) 10%, transparent);
  }

  .pb-fnav-row.pb-is-current {
    color: var(--ui-primary);
    font-weight: 600;
  }

  .pb-fnav-row :global(svg) {
    flex: none;
    opacity: 0.85;
  }
</style>
