/* ============================================================
   原型交互：视图切换 / 主题 / 侧栏 / 抽屉 / 表单 / 命令面板
   纯原生 JS，无依赖；数据为演示用假数据（字段名与后端对齐）
   ============================================================ */
(() => {
  'use strict';

  const $ = (sel, root = document) => root.querySelector(sel);
  const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));

  const app = $('#app');
  const scrim = $('#scrim');
  const drawer = $('#drawer');
  const leaveModal = $('#leave-modal');
  const confirmModal = $('#confirm-modal');
  const cmdk = $('#cmdk');
  const toasts = $('#toasts');

  const VIEW_TITLES = {
    workbench: '工作台', inbox: '我的待办', leave: '请假审批', sandbox: '沙箱示例',
    org: '组织架构', rbac: '角色与权限', apps: '应用注册表', audit: '审计日志',
    notify: '通知中心', files: '文件与任务', oauth: 'OAuth 客户端',
    config: '系统配置', account: '账号与安全', design: '设计规范',
    login: '登录页', error: '错误页',
  };

  /* ── 持久化 ──────────────────────────────────────────── */
  const store = {
    get(key, fallback) {
      try { const v = localStorage.getItem('proto.' + key); return v === null ? fallback : JSON.parse(v); }
      catch { return fallback; }
    },
    set(key, value) {
      try { localStorage.setItem('proto.' + key, JSON.stringify(value)); } catch { /* 隐私模式忽略 */ }
    },
  };

  /* ── Toast ───────────────────────────────────────────── */
  let toastTimer = [];
  function toast(title, sub = '', tone = '') {
    const el = document.createElement('div');
    el.className = 'toast' + (tone ? ' toast--' + tone : '');
    el.innerHTML = `<svg width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" style="flex:0 0 auto;margin-top:2px"><use href="#i-check"/></svg>
      <div><strong></strong>${sub ? '<span></span>' : ''}</div>`;
    el.querySelector('strong').textContent = title;
    if (sub) el.querySelector('span').textContent = sub;
    toasts.appendChild(el);
    const t = setTimeout(() => { el.style.opacity = '0'; el.style.transform = 'translateY(6px)'; setTimeout(() => el.remove(), 200); }, 3400);
    toastTimer.push(t);
    if (toasts.children.length > 4) toasts.firstElementChild.remove();
  }

  /* ── 视图 ────────────────────────────────────────────── */
  let currentView = 'workbench';

  function showView(name, opts = {}) {
    if (!VIEW_TITLES[name]) name = 'workbench';
    currentView = name;
    $$('.view').forEach((v) => v.classList.toggle('is-active', v.dataset.view === name));
    $$('.nav-item').forEach((n) => n.classList.toggle('is-active', n.dataset.view === name));
    $$('.tabbar button').forEach((n) => n.classList.toggle('is-active', n.dataset.view === name));
    document.title = `${VIEW_TITLES[name]} · 企业底座`;
    app.classList.remove('nav-open');
    if (!opts.keepScroll) $('#main').scrollTo({ top: 0, behavior: 'instant' });
    if (location.hash.slice(1) !== name) {
      try { history.replaceState(null, '', '#' + name); } catch { location.hash = name; }
    }
  }

  function bootView() {
    const initial = location.hash.slice(1);
    showView(VIEW_TITLES[initial] ? initial : 'workbench', { keepScroll: true });
  }

  /* ── 主题 ────────────────────────────────────────────── */
  const THEME_ORDER = ['light', 'dark', 'auto'];
  const THEME_ICON = { light: '#i-moon', dark: '#i-monitor', auto: '#i-sun' };
  const THEME_LABEL = { light: '浅色', dark: '深色', auto: '跟随系统' };
  const media = window.matchMedia('(prefers-color-scheme: dark)');
  let themeMode = store.get('theme', 'light');

  function resolvedTheme(mode) {
    return mode === 'auto' ? (media.matches ? 'dark' : 'light') : mode;
  }

  function applyTheme(mode, announce) {
    themeMode = THEME_ORDER.includes(mode) ? mode : 'light';
    document.documentElement.dataset.theme = resolvedTheme(themeMode);
    const icon = $('.theme-icon use');
    if (icon) icon.setAttribute('href', THEME_ICON[themeMode]);
    const btn = $('[data-action="cycle-theme"]');
    if (btn) btn.title = `主题：${THEME_LABEL[themeMode]}（点击切换）`;
    const select = $('#theme-select');
    if (select) select.value = themeMode;
    store.set('theme', themeMode);
    if (announce) toast(`主题已切换为「${THEME_LABEL[themeMode]}」`);
  }

  function cycleTheme() {
    const idx = THEME_ORDER.indexOf(themeMode);
    applyTheme(THEME_ORDER[(idx + 1) % THEME_ORDER.length], true);
  }

  media.addEventListener('change', () => { if (themeMode === 'auto') applyTheme('auto'); });

  /* ── 侧栏 / 移动抽屉 ─────────────────────────────────── */
  function isNarrow() { return window.matchMedia('(max-width: 900px)').matches; }

  function toggleNav() {
    if (isNarrow()) {
      app.classList.toggle('nav-open');
      return;
    }
    app.classList.toggle('is-collapsed');
    store.set('collapsed', app.classList.contains('is-collapsed'));
  }

  if (store.get('collapsed', false)) app.classList.add('is-collapsed');

  /* ── 浮层 ────────────────────────────────────────────── */
  function syncScrim() {
    const open = drawer.classList.contains('is-open') || leaveModal.classList.contains('is-open') || confirmModal.classList.contains('is-open');
    scrim.classList.toggle('is-open', open);
    document.body.style.overflow = open ? 'hidden' : '';
  }

  function closeOverlays() {
    drawer.classList.remove('is-open');
    drawer.setAttribute('aria-hidden', 'true');
    leaveModal.classList.remove('is-open');
    confirmModal.classList.remove('is-open');
    cmdk.classList.remove('is-open');
    syncScrim();
    pendingConfirm = null;
  }

  function openModal(el) {
    closeOverlays();
    el.classList.add('is-open');
    syncScrim();
    const focusable = el.querySelector('input, select, textarea, button');
    if (focusable) setTimeout(() => focusable.focus(), 120);
  }

  /* ── 请假数据与抽屉 ──────────────────────────────────── */
  const leaves = {
    1: { id: 'LV-2026-0142', title: '陈曦 · 年假 3 天', sub: '提交于今天 09:40 · 审批 SLA 剩余 4 小时', status: 'pending', range: '2026-12-01 → 2026-12-03', days: '3.0 天', reason: '回老家，已与周敏完成值班交接。', applicant: '陈曦 · 平台组' },
    2: { id: 'LV-2026-0141', title: '周敏 · 事假 1 天', sub: '提交于今天 08:15', status: 'pending', range: '2026-11-30', days: '1.0 天', reason: '房屋交接，需半天办理。', applicant: '周敏 · 设计组' },
    3: { id: 'LV-2026-0139', title: '吴桐 · 调休 0.5 天', sub: '提交于昨天 18:22', status: 'pending', range: '2026-11-29 下午', days: '0.5 天', reason: '上周六加班调休。', applicant: '吴桐 · 业务组' },
    4: { id: 'LV-2026-0131', title: '林知远 · 年假 2 天', sub: '已于 11-18 通过', status: 'approved', range: '2026-11-20 → 2026-11-21', days: '2.0 天', reason: '家庭出行。', applicant: '林知远 · 平台组' },
    5: { id: 'LV-2026-0128', title: '赵一 · 事假 1 天', sub: '已于 11-24 驳回', status: 'rejected', range: '2026-11-26', days: '1.0 天', reason: '个人事务。', applicant: '赵一 · 财务组' },
  };

  const STATUS_TEXT = {
    pending: ['待审批', 'badge--warn'],
    approved: ['已通过', 'badge--ok'],
    rejected: ['已驳回', 'badge--danger'],
    draft: ['草稿', 'badge--neutral'],
  };

  let openLeaveId = null;

  function renderTimeline(status) {
    const timeline = $('#drawer-timeline');
    const items = [
      ['创建草稿', '申请人 · 今天 09:38', 'is-done'],
      ['提交审批', '申请人 · 今天 09:40', 'is-done'],
      status === 'approved'
        ? ['审批通过', '林知远 · 今天 10:02 · 备注已写入审计', 'is-done']
        : status === 'rejected'
          ? ['审批驳回', '林知远 · 今天 10:02 · 理由：工作交接待补充', 'is-reject']
          : status === 'draft'
            ? ['草稿未提交', '仅自己可见 · 提交后才进入审批', '']
            : ['等待林知远处理', 'SLA 剩余 4 小时', 'is-current'],
    ];
    timeline.innerHTML = items.map(([t, s, cls]) => `
      <div class="timeline-item">
        <span class="timeline-dot ${cls}"></span>
        <div><div class="timeline-title">${t}</div><div class="timeline-sub">${s}</div></div>
      </div>`).join('');
  }

  function openLeave(id) {
    const data = leaves[id];
    if (!data) return;
    openLeaveId = id;
    const [text, tone] = STATUS_TEXT[data.status];
    const badge = $('#drawer-badge');
    badge.textContent = text;
    badge.className = 'badge ' + tone;
    $('#drawer-id').textContent = data.id;
    $('#drawer-title').textContent = data.title;
    $('#drawer-sub').textContent = data.sub;
    $('#drawer-range').textContent = data.range;
    $('#drawer-days').textContent = data.days;
    $('#drawer-reason').textContent = data.reason;
    const kvApplicant = drawer.querySelector('.kv dd .person');
    if (kvApplicant) kvApplicant.lastChild.textContent = ' ' + data.applicant;
    renderTimeline(data.status);

    const foot = drawer.querySelector('.drawer-foot');
    const note = foot.querySelector('.decided-note');
    const noteInput = drawer.querySelector('textarea');
    if (data.status === 'pending') {
      foot.querySelector('[data-action="decide-approve"]').style.display = '';
      foot.querySelector('[data-action="decide-reject"]').style.display = '';
      if (note) note.remove();
      if (noteInput) { noteInput.disabled = false; noteInput.classList.remove('is-error'); }
    } else {
      foot.querySelector('[data-action="decide-approve"]').style.display = 'none';
      foot.querySelector('[data-action="decide-reject"]').style.display = 'none';
      if (noteInput) noteInput.disabled = true;
      if (!note) {
        const span = document.createElement('span');
        span.className = 'grow small muted decided-note';
        span.textContent = data.status === 'approved' ? '该单已通过，动作不可再执行' : '该单已驳回，动作不可再执行';
        foot.prepend(span);
      }
    }

    drawer.classList.add('is-open');
    drawer.setAttribute('aria-hidden', 'false');
    syncScrim();
  }

  function updatePendingBadges() {
    const pending = $$('#leave-table tr[data-status="pending"]').length;
    $$('.nav-item[data-view="leave"] .nav-count, .tabbar [data-view="inbox"] .nav-count').forEach((el) => {
      el.textContent = pending;
      el.style.display = pending ? '' : 'none';
    });
    const workbenchStat = $('[data-view="workbench"] .stat.is-accent .stat-value');
    if (workbenchStat) workbenchStat.textContent = pending;
    const inboxCount = $('.seg button .count');
    if (inboxCount && currentView === 'inbox') inboxCount.textContent = pending + 3;
  }

  function setRowStatus(id, status) {
    const row = $(`#leave-table tr[data-leave="${id}"]`);
    if (!row) return;
    row.dataset.status = status;
    const cell = row.querySelector('td[data-label="状态"]');
    if (cell) {
      const [text, tone] = STATUS_TEXT[status];
      cell.innerHTML = `<span class="badge ${tone}">${text}</span>`;
    }
    const ops = row.querySelector('.ops');
    if (ops) ops.innerHTML = `<button class="btn btn--sm btn--ghost" data-action="open-leave" data-leave="${id}">详情</button>`;
    if (leaves[id]) {
      leaves[id].status = status;
      leaves[id].sub = status === 'approved' ? '刚刚通过 · 已通知申请人' : '刚刚驳回 · 已通知申请人';
    }
    applyLeaveFilter();
    updatePendingBadges();
  }

  function decide(id, status) {
    const note = drawer.querySelector('textarea');
    if (status === 'rejected' && note && !note.value.trim()) {
      note.classList.add('is-error');
      note.placeholder = '驳回必须填写原因';
      note.focus();
      toast('请填写驳回原因', '原因会随通知发给申请人', 'warn');
      return;
    }
    setRowStatus(id, status);
    closeOverlays();
    toast(status === 'approved' ? '已通过并通知申请人' : '已驳回并通知申请人',
      status === 'approved' ? '审计事件 leave.request.decide 已记录' : '原因已写入审计事件');
  }

  /* ── 请假筛选 ────────────────────────────────────────── */
  let leaveTab = 'pending';
  let leaveStatus = 'all';

  function applyLeaveFilter() {
    const keyword = ($('#leave-search')?.value || '').trim();
    $$('#leave-table tbody tr').forEach((row) => {
      const status = row.dataset.status || 'all';
      const name = row.dataset.name || '';
      const text = row.textContent;
      let visible = true;
      if (leaveTab === 'pending') visible = status === 'pending';
      else if (leaveTab === 'mine') visible = name.includes('林知远');
      if (visible && leaveStatus !== 'all') visible = status === leaveStatus;
      if (visible && keyword) visible = text.includes(keyword);
      row.hidden = !visible;
    });
    const shown = $$('#leave-table tbody tr').filter((r) => !r.hidden).length;
    const pager = $('#leave-table').closest('.card')?.querySelector('.table-pager span');
    if (pager) pager.textContent = `显示 ${shown} 条 · 共 12 条（游标分页，每页 20）`;
  }

  /* ── 新建请假 ────────────────────────────────────────── */
  function calcDays() {
    const start = $('#leave-start').value;
    const end = $('#leave-end').value;
    if (!start || !end) return 0;
    const a = new Date(start + 'T00:00:00');
    const b = new Date(end + 'T00:00:00');
    const diff = Math.round((b - a) / 86400000) + 1;
    return diff > 0 ? diff : 0;
  }

  function syncDays() {
    const days = calcDays();
    $('#leave-days').textContent = days;
    return days;
  }

  function openNewLeave() {
    $('#leave-start').value = '';
    $('#leave-end').value = '';
    $('#leave-reason').value = '';
    $('#leave-days').textContent = '0';
    const err = $('#leave-error');
    err.hidden = true;
    openModal(leaveModal);
  }

  function showLeaveError(message) {
    const err = $('#leave-error');
    err.hidden = false;
    err.querySelector('span').textContent = message;
  }

  function submitLeave(asDraft) {
    const start = $('#leave-start').value;
    const end = $('#leave-end').value;
    const reason = $('#leave-reason').value.trim();
    if (!asDraft) {
      if (!start || !end) { showLeaveError('请选择开始与结束日期'); return; }
      if (calcDays() <= 0) { showLeaveError('结束日期不能早于开始日期'); return; }
      if (!reason) { showLeaveError('请填写请假事由'); return; }
    }
    const days = calcDays() || 0;
    const status = asDraft ? 'draft' : 'pending';
    const [text, tone] = STATUS_TEXT[status];
    const id = 'LV-2026-' + String(150 + $$('#leave-table tbody tr').length);
    const range = start && end
      ? (start === end ? start.slice(5) : `${start.slice(5)} → ${end.slice(5)}`)
      : '待补充';

    const tr = document.createElement('tr');
    tr.className = 'is-clickable';
    tr.dataset.leave = id;
    tr.dataset.status = status;
    tr.dataset.name = '林知远';
    tr.innerHTML = `
      <td data-label="申请人"><div class="person"><span class="avatar">林</span><div><div class="strong">林知远（我）</div><div class="cell-sub">研发中心 · 平台组</div></div></div></td>
      <td data-label="事由">${$('#leave-type').value} · ${reason || '（未填写）'}</td>
      <td data-label="区间" class="nowrap">${range}</td>
      <td data-label="天数" class="num">${days.toFixed(1)}</td>
      <td data-label="状态"><span class="badge ${tone}">${text}</span></td>
      <td data-label="提交时间" class="nowrap muted">刚刚</td>
      <td data-label="操作"><div class="ops"><button class="btn btn--sm btn--ghost" data-action="open-leave" data-leave="${id}">详情</button></div></td>`;
    $('#leave-table tbody').prepend(tr);
    leaves[id] = {
      id, title: `林知远 · ${$('#leave-type').value} ${days} 天`,
      sub: asDraft ? '草稿 · 刚刚保存' : '提交于刚刚 · 等待审批',
      status, range: range || '待补充', days: days.toFixed(1) + ' 天',
      reason: reason || '（未填写）', applicant: '林知远 · 平台组',
    };

    closeOverlays();
    applyLeaveFilter();
    updatePendingBadges();
    toast(asDraft ? '已存为草稿' : '已提交审批', asDraft ? '可在“我发起的”中找到' : '审批人已收到通知');
  }

  /* ── 确认框 ──────────────────────────────────────────── */
  let pendingConfirm = null;

  function askConfirm({ title, sub, text, yes, danger = true, onYes }) {
    $('#confirm-title').textContent = title;
    $('#confirm-sub').textContent = sub || '';
    $('#confirm-text').textContent = text;
    const btn = $('#confirm-yes');
    btn.textContent = yes || '确认';
    btn.className = 'btn ' + (danger ? 'btn--danger' : 'btn--primary');
    openModal(confirmModal);
    pendingConfirm = onYes;
  }

  /* ── 审计 ────────────────────────────────────────────── */
  function verifyAudit() {
    const btn = $('#verify-btn');
    if (btn.disabled) return;
    btn.disabled = true;
    const original = btn.innerHTML;
    btn.innerHTML = '<svg width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8"><use href="#i-refresh"/></svg>校验中…';
    setTimeout(() => {
      btn.disabled = false;
      btn.innerHTML = original;
      const now = new Date();
      const hhmm = `${String(now.getHours()).padStart(2, '0')}:${String(now.getMinutes()).padStart(2, '0')}`;
      const sub = $('#verify-sub');
      if (sub) sub.textContent = `最近校验 今天 ${hhmm} · 12,486 条事件 · 连续哈希一致`;
      toast('审计链校验通过', '12,486 条事件，耗时 842 ms');
    }, 1200);
  }

  /* ── 配置脏状态 ──────────────────────────────────────── */
  let configChanges = 0;
  function markConfigDirty() {
    configChanges += 1;
    const bar = $('#config-save-bar');
    if (!bar) return;
    bar.classList.add('is-dirty');
    const label = bar.querySelector('.grow strong');
    if (label) label.textContent = `${configChanges} 项未保存的改动`;
    const badge = $('#config-change-badge');
    if (badge) badge.textContent = `${configChanges} 项变更`;
  }

  function clearConfigDirty() {
    configChanges = 0;
    const bar = $('#config-save-bar');
    if (bar) bar.classList.remove('is-dirty');
  }

  /* ── 命令面板 ────────────────────────────────────────── */
  function openCmdk() {
    closeOverlays();
    cmdk.classList.add('is-open');
    const input = $('#cmdk-input');
    input.value = '';
    filterCmdk('');
    setTimeout(() => input.focus(), 60);
  }

  function filterCmdk(q) {
    const query = q.trim().toLowerCase();
    $$('#cmdk-list .cmdk-item').forEach((item) => {
      item.hidden = query ? !item.textContent.toLowerCase().includes(query) : false;
    });
    $$('#cmdk-list .cmdk-group').forEach((group) => {
      let has = false;
      let node = group.nextElementSibling;
      while (node && !node.classList.contains('cmdk-group')) {
        if (!node.hidden) has = true;
        node = node.nextElementSibling;
      }
      group.hidden = !has;
    });
  }

  /* ── 事件委托 ────────────────────────────────────────── */
  document.addEventListener('click', (event) => {
    const target = event.target.closest('[data-action], [data-cmdk-go], [data-cmdk-action], [data-leave-tab], [data-status], [data-notify-tab], [data-files-tab], [data-oauth-tab], [data-role-tab], [data-org], [data-role]');
    if (!target) return;

    // 命令面板项
    if (target.dataset.cmdkGo) { closeOverlays(); showView(target.dataset.cmdkGo); return; }
    if (target.dataset.cmdkAction) {
      const action = target.dataset.cmdkAction;
      closeOverlays();
      if (action === 'new-leave') openNewLeave();
      else if (action === 'verify-audit') { showView('audit'); setTimeout(verifyAudit, 260); }
      else if (action === 'cycle-theme') cycleTheme();
      return;
    }

    // Tab 组
    if (target.dataset.leaveTab) {
      leaveTab = target.dataset.leaveTab;
      $$('#leave-seg button').forEach((b) => b.classList.toggle('is-active', b === target));
      applyLeaveFilter();
      return;
    }
    if (target.dataset.status !== undefined && target.closest('#leave-chips')) {
      leaveStatus = target.dataset.status;
      $$('#leave-chips .chip').forEach((b) => b.classList.toggle('is-active', b === target));
      applyLeaveFilter();
      return;
    }
    if (target.dataset.notifyTab) { switchTab('notify', target.dataset.notifyTab); return; }
    if (target.dataset.filesTab) { switchTab('files', target.dataset.filesTab); return; }
    if (target.dataset.oauthTab) { switchTab('oauth', target.dataset.oauthTab); return; }
    if (target.dataset.roleTab) { switchTab('role', target.dataset.roleTab); return; }
    if (target.dataset.role !== undefined) {
      $$('#role-list .list-row').forEach((r) => {
        r.style.background = '';
        r.classList.remove('is-active');
      });
      target.style.background = 'var(--primary-soft)';
      const map = {
        'tenant-admin': ['租户管理员', '8 名成员 · 数据范围：全租户'],
        approver: ['审批人', '23 名成员 · 数据范围：本部门及下级'],
        employee: ['普通员工', '126 名成员 · 数据范围：仅本人'],
        auditor: ['审计员', '3 名成员 · 数据范围：全租户（只读）'],
        custom: ['项目观察员', '6 名成员 · 数据范围：本部门'],
      };
      const [name, sub] = map[target.dataset.role] || ['角色', ''];
      $('#role-title').textContent = name;
      $('#role-sub').textContent = sub;
      return;
    }
    if (target.dataset.org) {
      $$('#org-tree .node').forEach((n) => n.classList.remove('is-active'));
      target.classList.add('is-active');
      $('#org-title').textContent = target.dataset.org + ' · 成员';
      $('#org-sub').textContent = `${target.dataset.count} 人 · 组织同步于 10:24`;
      return;
    }

    const action = target.dataset.action;
    switch (action) {
      case 'nav':
        event.preventDefault();
        showView(target.dataset.view);
        break;
      case 'toggle-nav': toggleNav(); break;
      case 'cycle-theme': cycleTheme(); break;
      case 'open-cmdk': openCmdk(); break;
      case 'close-overlays': closeOverlays(); break;
      case 'new-leave': openNewLeave(); break;
      case 'open-leave': openLeave(target.dataset.leave); break;
      case 'quick-approve':
        setRowStatus(target.dataset.leave, 'approved');
        toast('已通过并通知申请人', '审计事件 leave.request.decide 已记录');
        break;
      case 'decide-approve': decide(openLeaveId, 'approved'); break;
      case 'decide-reject': decide(openLeaveId, 'rejected'); break;
      case 'submit-leave': submitLeave(false); break;
      case 'save-draft': submitLeave(true); break;
      case 'verify-audit': verifyAudit(); break;
      case 'archive-audit':
        askConfirm({ title: '归档审计日志？', sub: '归档后查询范围不变，冷数据转入归档表。', text: '将归档 2026-10-01 之前的 8,420 条事件，操作会写入审计链。', yes: '归档', onYes: () => toast('归档任务已提交', '完成后可在任务中心查看') });
        break;
      case 'toggle-audit': {
        const row = target.closest('tr');
        const detail = row?.nextElementSibling;
        if (detail && detail.classList.contains('row-detail')) detail.hidden = !detail.hidden;
        break;
      }
      case 'confirm-delete-role':
        askConfirm({ title: '删除角色「审批人」？', sub: '此操作不可撤销。', text: '将解绑 23 名成员，并立即影响他们的审批权限。历史审计记录保留。', yes: '删除角色', onYes: () => toast('角色已删除', '23 名成员已解绑', 'danger') });
        break;
      case 'confirm-delete-client':
        askConfirm({ title: '删除 OAuth 客户端？', sub: '删除后该应用将无法再获取令牌。', text: '现有授权记录会保留，但所有刷新令牌立即失效。', yes: '删除客户端', onYes: () => toast('客户端已删除', '相关刷新令牌已失效', 'danger') });
        break;
      case 'confirm-revoke':
        askConfirm({ title: '撤销授权？', sub: '应用将立即失去访问权限。', text: '撤销后，该应用需要用户重新授权才能访问数据。', yes: '撤销授权', onYes: () => toast('授权已撤销') });
        break;
      case 'confirm-logout':
        askConfirm({ title: '退出全部会话？', sub: '包括当前浏览器。', text: '所有设备上的登录状态将失效，需要重新登录（含 SSO）。', yes: '全部退出', onYes: () => toast('已退出全部会话', '请重新登录', 'warn') });
        break;
      case 'confirm-yes': {
        const fn = pendingConfirm;
        closeOverlays();
        if (fn) fn();
        break;
      }
      case 'toggle-switch': {
        target.classList.toggle('is-on');
        target.setAttribute('aria-checked', target.classList.contains('is-on') ? 'true' : 'false');
        if (target.hasAttribute('data-dirty')) markConfigDirty();
        break;
      }
      case 'save-config': {
        clearConfigDirty();
        toast('配置已保存', '下个请求生效，无需重启');
        break;
      }
      case 'discard-config': {
        clearConfigDirty();
        toast('已放弃未保存的改动');
        break;
      }
      case 'preview-template':
        toast('模板预览', '请假待审批 · zh-CN：你有 1 张请假单待审批，请在 4 小时内处理。');
        break;
      case 'toast':
        toast(target.dataset.toast || '操作完成');
        break;
      default:
        break;
    }
  });

  function switchTab(group, name) {
    const btnSel = `[data-${group}-tab]`;
    const panelSel = `[data-${group}-panel]`;
    $$(btnSel).forEach((b) => b.classList.toggle('is-active', b.dataset[group + 'Tab'] === name));
    $$(panelSel).forEach((p) => p.classList.toggle('is-active', p.dataset[group + 'Panel'] === name));
    if (group === 'files' && name === 'jobs') toast('任务每 3 秒轮询一次', '也可手动刷新');
  }

  // 行点击（仅带 data-leave 的行）
  $('#leave-table')?.addEventListener('click', (event) => {
    if (event.target.closest('button')) return;
    const row = event.target.closest('tr[data-leave]');
    if (row) openLeave(row.dataset.leave);
  });

  // 表单联动
  $('#leave-start')?.addEventListener('change', syncDays);
  $('#leave-end')?.addEventListener('change', syncDays);
  $('#leave-reason')?.addEventListener('input', () => { $('#leave-error').hidden = true; });

  // 配置输入 → 脏
  $$('#config input, #config select').forEach((el) => el.addEventListener('input', markConfigDirty));
  // 主题选择
  $('#theme-select')?.addEventListener('change', (e) => applyTheme(e.target.value, true));

  // 品牌色
  $$('#swatches .swatch').forEach((sw) => sw.addEventListener('click', () => {
    $$('#swatches .swatch').forEach((s) => s.classList.remove('is-active'));
    sw.classList.add('is-active');
    const color = sw.dataset.color;
    document.documentElement.style.setProperty('--primary', color);
    document.documentElement.style.setProperty('--primary-hover', `color-mix(in srgb, ${color} 86%, #000)`);
    toast('品牌主色已更新', '仅本机预览，保存后写入租户配置');
  }));

  // 权限矩阵
  const matrix = $('#perm-matrix');
  if (matrix) {
    let permChanges = 0;
    matrix.addEventListener('change', (event) => {
      if (event.target.matches('[data-perm-all]')) {
        $$('input[type="checkbox"]:not([data-perm-all]):not([disabled])', matrix)
          .forEach((cb) => { cb.checked = event.target.checked; });
      }
      permChanges += 1;
      const count = $$('input[type="checkbox"]:checked:not([data-perm-all])', matrix).length;
      const bar = $('#rbac .save-bar .grow strong');
      if (bar) bar.textContent = String(permChanges);
      toast('权限变更未保存', `当前勾选 ${count} 项 · 保存后更新判定缓存`, 'warn');
    });
  }

  // 命令面板输入
  $('#cmdk-input')?.addEventListener('input', (e) => filterCmdk(e.target.value));

  // 点击遮罩关闭
  scrim.addEventListener('click', closeOverlays);

  // 键盘
  document.addEventListener('keydown', (event) => {
    const mod = event.metaKey || event.ctrlKey;
    if (mod && event.key.toLowerCase() === 'k') {
      event.preventDefault();
      cmdk.classList.contains('is-open') ? closeOverlays() : openCmdk();
      return;
    }
    if (event.key === 'Escape') { closeOverlays(); return; }
    if (event.key === 'Enter' && event.target.matches('[data-action="toggle-switch"]')) {
      event.preventDefault();
      event.target.click();
    }
    if (event.key === ' ' && event.target.matches('[data-action="toggle-switch"]')) {
      event.preventDefault();
      event.target.click();
    }
  });

  // hash 变化（浏览器前进/后退）
  window.addEventListener('hashchange', () => {
    const name = location.hash.slice(1);
    if (VIEW_TITLES[name] && name !== currentView) showView(name, { keepScroll: true });
  });

  // 窗口尺寸变化时清理移动态
  window.addEventListener('resize', () => {
    if (!isNarrow()) app.classList.remove('nav-open');
  });

  /* ── 登录页样例状态 ──────────────────────────────────── */
  const LOGIN_STATES = {
    default: {
      lede: '使用租户账号登录，或选择企业账号。',
      alert: null,
    },
    'bad-credentials': {
      lede: '请检查账号与密码后重试。',
      alert: { title: '账号或密码不正确', body: '连续失败 5 次将锁定 10 分钟。', code: 'INVALID_CREDENTIALS', tone: 'danger' },
    },
    'sso-required': {
      lede: '该租户已关闭密码登录，请使用企业账号。',
      alert: { title: '该租户要求企业账号登录', body: '本地密码登录已关闭，请选择下面的企业入口。', code: 'SSO_REQUIRED', tone: 'warn' },
    },
    'tenant-missing': {
      lede: '先填写租户，再输入账号。',
      alert: { title: '请填写租户', body: '租户由管理员提供，留空无法登录。', code: 'TENANT_CONTEXT_MISSING', tone: 'danger' },
    },
  };

  function setLoginState(state) {
    const stage = $('#login-stage');
    if (!stage) return;
    const conf = LOGIN_STATES[state] || LOGIN_STATES.default;
    stage.dataset.state = state;
    $$('[data-login-state-btn]').forEach((b) => {
      b.classList.toggle('is-active', b.dataset.loginStateBtn === state);
    });
    const lede = $('#login-lede');
    if (lede) lede.textContent = conf.lede;
    const alert = $('#login-alert');
    if (!alert) return;
    if (!conf.alert) { alert.hidden = true; return; }
    alert.hidden = false;
    alert.classList.toggle('login-alert--warn', conf.alert.tone === 'warn');
    $('#login-alert-title').textContent = conf.alert.title;
    $('#login-alert-body').textContent = conf.alert.body;
    $('#login-alert-code').textContent = conf.alert.code;
  }

  $$('[data-login-state-btn]').forEach((btn) => {
    btn.addEventListener('click', () => setLoginState(btn.dataset.loginStateBtn));
  });

  $('#login-form')?.addEventListener('submit', (event) => {
    event.preventDefault();
    const state = $('#login-stage')?.dataset.state || 'default';
    if (state === 'default') {
      toast('登录成功', '正在进入工作台（原型）');
      setTimeout(() => showView('workbench'), 650);
    } else if (state === 'sso-required') {
      toast('需要企业账号', '请使用下方 SSO 入口', 'warn');
    } else if (state === 'tenant-missing') {
      toast('请填写租户', 'TENANT_CONTEXT_MISSING', 'danger');
    } else {
      toast('登录失败', '账号或密码不正确（INVALID_CREDENTIALS）', 'danger');
    }
  });

  setLoginState('default');

  /* ── 启动 ────────────────────────────────────────────── */
  applyTheme(themeMode);
  bootView();
  updatePendingBadges();

  // 折叠成图标栏时用 data-tip 提供悬停标签
  $$('.nav-item').forEach((item) => {
    const label = item.querySelector('.nav-label');
    if (label) item.dataset.tip = label.textContent.trim();
  });

  // 首次进入给一个轻提示，说明这是原型
  setTimeout(() => {
    toast('这是可交互原型', '按 ⌘K 打开命令面板 · 顶栏可切换主题', '');
  }, 700);
})();
