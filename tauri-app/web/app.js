(() => {
  'use strict';

  const tauri = window.__TAURI__;
  const invoke = tauri ? tauri.core.invoke : null;
  const $ = (id) => document.getElementById(id);

  const state = {
    loggedIn: false,
    uname: '',
    tasks: [],
    logs: [],
    qr: null,
    qrLoading: false,
    qrMessage: '',
    qrExpired: false,
    qrTimer: null,
    qrGen: 0,
    pendingUpdates: new Map(),
    starting: false,
    stopping: false,
    narrow: false,
    pillExpanded: false,
    alwaysOnTop: false,
    theme: 'light',
    logOpen: false,
    resumeAfterLogin: false,
    stopPromise: null,
    loginNotice: '请使用哔哩哔哩 App 扫码登录',
    toastTimer: null,
  };

  const ESCAPES = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };

  function escapeHtml(value) {
    return String(value ?? '').replace(/[&<>"']/g, (ch) => ESCAPES[ch]);
  }

  function errText(err) {
    if (typeof err === 'string') return err;
    if (err && typeof err.message === 'string') return err.message;
    try { return JSON.stringify(err); } catch (_) { return String(err); }
  }

  function storageGet(key) {
    try { return window.localStorage.getItem(key); } catch (_) { return null; }
  }

  function storageSet(key, value) {
    try { window.localStorage.setItem(key, value); } catch (_) { /* ignore */ }
  }

  function showToast(message) {
    const toast = $('toast');
    toast.textContent = message;
    toast.classList.add('show');
    window.clearTimeout(state.toastTimer);
    state.toastTimer = window.setTimeout(() => toast.classList.remove('show'), 2800);
  }

  /* ---------------------------------------------------------------
     Window sizing
     --------------------------------------------------------------- */

  let fitScheduled = false;

  function scheduleFit() {
    if (fitScheduled) return;
    fitScheduled = true;
    window.requestAnimationFrame(() => {
      fitScheduled = false;
      void fitWindow();
    });
  }

  async function fitWindow() {
    if (!invoke) return;
    const appWin = $('appWin');
    const targetWidth = state.narrow ? 280 : 340;
    // Measure at the target width so the height is right before the
    // window itself changes width (avoids a second layout pass).
    appWin.style.width = targetWidth + 'px';
    const height = Math.ceil(appWin.getBoundingClientRect().height);
    appWin.style.width = '';
    try {
      await invoke('resize_window', { width: targetWidth, height });
    } catch (_) { /* resize is best-effort */ }
  }

  /* ---------------------------------------------------------------
     Rendering
     --------------------------------------------------------------- */

  function render() {
    const appWin = $('appWin');
    appWin.classList.toggle('logged-out', !state.loggedIn);
    appWin.classList.toggle('mode-pill', state.narrow);
    appWin.classList.toggle('pill-expanded', state.pillExpanded);
    appWin.classList.toggle('pinned', state.alwaysOnTop);

    $('loginView').classList.toggle('hidden', state.loggedIn);
    $('mainView').classList.toggle('hidden', !state.loggedIn);

    $('avatar').textContent = avatarLetter(state.uname);
    $('accountName').textContent = state.uname || 'B站用户';
    $('accountName').title = state.uname || '';

    $('pinBtn').classList.toggle('active', state.alwaysOnTop);
    $('pinBtn').setAttribute('aria-pressed', String(state.alwaysOnTop));
    $('pinBtn').title = state.alwaysOnTop ? '取消置顶' : '窗口置顶';

    $('themeBtn').textContent = state.theme === 'dark' ? '浅色' : '深色';
    const narrowBtn = $('narrowBtn');
    narrowBtn.textContent = state.narrow ? '标准' : '超窄';
    narrowBtn.title = state.narrow ? '切换回 340px 标准窗口' : '切换 280px 超窄模式';
    $('expandPillBtn').textContent = state.pillExpanded ? '收起列表' : '查看列表';
    $('expandPillBtn').setAttribute('aria-expanded', String(state.pillExpanded));

    renderLogin();
    renderTasks();
    renderLogPreview();
    scheduleFit();
  }

  function avatarLetter(name) {
    const trimmed = String(name || '').trim();
    return trimmed ? Array.from(trimmed)[0].toUpperCase() : 'B';
  }

  function renderLogin() {
    const box = $('qrBox');
    const hint = $('qrHint');
    const refreshBtn = $('refreshQrBtn');

    refreshBtn.disabled = state.qrLoading;
    refreshBtn.textContent = state.qrLoading ? '正在生成…' : '刷新二维码';

    if (state.qr && state.qr.qrSvg) {
      box.innerHTML = state.qr.qrSvg;
    } else {
      box.innerHTML = '<span class="qr-placeholder" id="qrPlaceholder"></span>';
      const placeholder = $('qrPlaceholder');
      placeholder.textContent = state.qrLoading ? '正在生成二维码…' : (state.qrMessage || '暂无二维码');
    }
    box.classList.toggle('qr-failed', !state.qr && !state.qrLoading);

    hint.textContent = state.qrMessage || state.loginNotice;
    hint.classList.toggle('qr-error', state.qrExpired || (!state.qrLoading && !state.qr && !!state.qrMessage));
  }

  function renderTasks() {
    let running = 0;
    let success = 0;
    let failed = 0;
    let cancelled = 0;
    for (const task of state.tasks) {
      if (task.status === 'running') running += 1;
      else if (task.status === 'success') success += 1;
      else if (task.status === 'failed') failed += 1;
      else if (task.status === 'cancelled') cancelled += 1;
    }
    const total = state.tasks.length;

    $('emptyState').classList.toggle('hidden', total !== 0);
    $('taskList').innerHTML = state.tasks.map((task, index) => taskRowHtml(task, index)).join('');

    $('countText').textContent = countLabel(total, running, success, failed, cancelled);
    $('pillText').textContent = pillLabel(total, running, success, failed, cancelled);

    const startBtn = $('startBtn');
    const allSuccess = total > 0 && success === total;
    if (running > 0) {
      startBtn.textContent = `停止 (${running} 进行中)`;
      startBtn.classList.add('stop');
      startBtn.disabled = state.starting || state.stopping;
    } else {
      startBtn.textContent = allSuccess ? '重新执行' : '全部开始';
      startBtn.classList.remove('stop');
      startBtn.disabled = total === 0 || state.starting || state.stopping;
    }

    const busy = running > 0 || state.starting || state.stopping;
    $('clearBtn').disabled = busy || total === 0;
    $('logoutBtn').disabled = running > 0 || state.starting;

    const dot = $('statusDot');
    dot.className = 'dot-status' + (state.loggedIn ? (running > 0 ? ' running' : ' online') : '');

    scheduleFit();
  }

  function countLabel(total, running, success, failed, cancelled) {
    if (total === 0) return '待执行 0 条';
    if (running > 0) return `执行中 ${success + failed + cancelled}/${total}`;
    if (success === total) return `已完成 · 成功 ${success}`;
    if (success > 0 || failed > 0 || cancelled > 0) {
      if (cancelled > 0) return `已停止 · 成功 ${success} / 失败 ${failed} / 已停止 ${cancelled}`;
      return `已完成 · 成功 ${success} / 失败 ${failed}`;
    }
    return `待执行 ${total} 条`;
  }

  function pillLabel(total, running, success, failed, cancelled) {
    if (total === 0) return '已就绪 · 0 条任务';
    if (running > 0) return `执行中 ${success + failed + cancelled}/${total}`;
    if (success === total) return `已完成 · 成功 ${success}`;
    if (cancelled > 0) return `已停止 · 成功 ${success} / 失败 ${failed}`;
    if (success > 0 || failed > 0) return `已就绪 · 成功 ${success} / 失败 ${failed}`;
    return `已就绪 · ${total} 条任务`;
  }

  function shortUrl(value) {
    try {
      const url = new URL(value);
      return url.hostname + (url.pathname && url.pathname !== '/' ? url.pathname : '');
    } catch (_) {
      return String(value || '');
    }
  }

  function shortReason(value) {
    const text = String(value || '领取失败').replace(/\s+/g, ' ').trim();
    return text.length > 90 ? text.slice(0, 90) + '…' : text;
  }

  function taskRowHtml(task, index) {
    const status = task.status || 'idle';
    let cls = '';
    let meta = '';
    let badge = '';
    let canRemove = true;

    if (status === 'idle') {
      meta = escapeHtml(shortUrl(task.url));
      badge = '<span class="badge idle">待开始</span>';
    } else if (status === 'running') {
      cls = 'running';
      canRemove = false;
      meta = '正在并发检测并尝试领取';
      badge = '<span class="badge running">请求中…</span>';
    } else if (status === 'success') {
      cls = 'ok';
      const code = task.cdkey || '';
      meta = code
        ? `<span class="cdkey" title="${escapeHtml(code)}">${escapeHtml(code)}</span>`
        : '已领取成功';
      badge = `<button type="button" class="badge ok copy-btn" data-action="copy" data-index="${index}" title="复制兑换码" aria-label="复制兑换码">复制码</button>`;
    } else if (status === 'failed') {
      cls = 'err';
      const reason = task.error || '领取失败';
      meta = `<span class="task-error" title="${escapeHtml(reason)}">${escapeHtml(shortReason(reason))}</span>`;
      badge = `<button type="button" class="badge err retry-btn" data-action="retry" data-index="${index}" title="重试此任务">重试</button>`;
    } else if (status === 'cancelled') {
      cls = 'cancelled';
      meta = '已停止，可重试';
      badge = `<button type="button" class="badge cancel retry-btn" data-action="retry" data-index="${index}" title="重试此任务">重试</button>`;
    } else {
      meta = escapeHtml(task.error || '');
      badge = '<span class="badge idle">待开始</span>';
    }

    const title = task.title || (task.taskId ? `任务 ${task.taskId}` : '待领取任务');
    const remove = canRemove
      ? `<button type="button" class="row-remove" data-action="remove" data-index="${index}" title="移除任务" aria-label="移除任务">×</button>`
      : '';

    return `<div class="task-item ${cls}">
      <div class="task-info">
        <div class="task-title" title="${escapeHtml(title)}">${escapeHtml(title)}</div>
        <div class="task-meta">${meta}</div>
      </div>
      <div class="task-right">${badge}${remove}</div>
    </div>`;
  }

  function renderLogPreview() {
    const last = state.logs[state.logs.length - 1];
    $('logPreview').textContent = last ? `[${last.time}] ${last.message}` : '就绪';
  }

  function renderLogList() {
    const list = $('logList');
    if (state.logs.length === 0) {
      list.innerHTML = '<div class="log-line">暂无日志</div>';
      return;
    }
    list.innerHTML = state.logs
      .map((line) => `<div class="log-line ${escapeHtml(line.level)}">[${escapeHtml(line.time)}] ${escapeHtml(line.message)}</div>`)
      .join('');
    list.scrollTop = list.scrollHeight;
  }

  function applyTheme() {
    document.documentElement.dataset.theme = state.theme;
    $('themeBtn').textContent = state.theme === 'dark' ? '浅色' : '深色';
  }

  /* ---------------------------------------------------------------
     Tasks
     --------------------------------------------------------------- */

  function extractTaskId(value) {
    try {
      const url = new URL(value);
      const raw = url.searchParams.get('task_id') ?? url.searchParams.get('taskId');
      const id = String(raw || '').trim();
      return id || null;
    } catch (_) {
      return null;
    }
  }

  function addLinks(raw) {
    if (!state.loggedIn) return false;
    const text = String(raw || '').trim();
    if (!text) {
      showToast('请输入活动链接');
      return false;
    }
    const tokens = text.split(/\s+/).filter(Boolean);
    const parsed = [];
    for (let i = 0; i < tokens.length; i += 1) {
      const token = tokens[i].replace(/^[<"']+|[>"']+$/g, '');
      const taskId = extractTaskId(token);
      if (!taskId) {
        showToast(tokens.length > 1 ? `第 ${i + 1} 条链接无效：未解析到 task_id` : '领取链接无效：未解析到 task_id');
        return false;
      }
      parsed.push({ url: token, taskId });
    }

    const existing = new Set(state.tasks.map((task) => task.url));
    const fresh = [];
    let duplicates = 0;
    for (const item of parsed) {
      if (existing.has(item.url)) {
        duplicates += 1;
        continue;
      }
      existing.add(item.url);
      fresh.push(item);
    }
    if (fresh.length === 0) {
      showToast('这些链接已经在任务列表中');
      return false;
    }
    for (const item of fresh) {
      state.tasks.push({
        id: null,
        url: item.url,
        taskId: item.taskId,
        title: `任务 ${item.taskId}`,
        status: 'idle',
        cdkey: null,
        error: null,
      });
    }
    const input = $('urlInput');
    input.value = '';
    renderTasks();
    if (duplicates > 0) showToast(`已添加 ${fresh.length} 条，跳过 ${duplicates} 条重复链接`);
    return true;
  }

  function applyUpdate(task, update) {
    if (!update) return;
    if (update.id != null) task.id = update.id;
    if (update.url) task.url = update.url;
    if (update.taskId) task.taskId = update.taskId;
    if (update.title) task.title = update.title;
    task.status = update.status;
    task.cdkey = update.cdkey ?? null;
    task.error = update.error ?? null;
  }

  function handleTaskUpdate(payload) {
    if (!payload || payload.id == null) return;
    const task = state.tasks.find((item) => item.id === payload.id);
    if (!task) {
      // Events can arrive before start_tasks() returns the new ids.
      state.pendingUpdates.set(payload.id, payload);
      return;
    }
    applyUpdate(task, payload);
    renderTasks();
  }

  async function startAll() {
    if (state.starting || !state.loggedIn) return;
    const total = state.tasks.length;
    if (total === 0) return;
    const allSuccess = state.tasks.every((task) => task.status === 'success');
    const pending = state.tasks.filter((task) => task.id == null);
    const retryTargets = allSuccess
      ? state.tasks.slice()
      : state.tasks.filter((task) => task.id != null && (task.status === 'failed' || task.status === 'cancelled'));

    if (pending.length === 0 && retryTargets.length === 0) return;

    state.starting = true;
    for (const task of retryTargets) {
      task.status = 'running';
      task.cdkey = null;
      task.error = null;
    }
    renderTasks();

    try {
      if (pending.length > 0) {
        try {
          const updates = await invoke('start_tasks', { urls: pending.map((task) => task.url) });
          const list = Array.isArray(updates) ? updates : [];
          list.forEach((update, index) => {
            const task = pending[index];
            if (!task) return;
            task.id = update.id;
            task.url = update.url || task.url;
            task.taskId = update.taskId || task.taskId;
            task.title = update.title || task.title;
            task.status = update.status;
            task.cdkey = update.cdkey ?? null;
            task.error = update.error ?? null;
          });
          for (const task of pending) {
            if (task.id != null && state.pendingUpdates.has(task.id)) {
              applyUpdate(task, state.pendingUpdates.get(task.id));
              state.pendingUpdates.delete(task.id);
            }
          }
          renderTasks();
        } catch (err) {
          showToast(errText(err));
          renderTasks();
        }
      }

      if (retryTargets.length > 0) {
        await Promise.all(retryTargets.map(async (task) => {
          if (task.id == null) return;
          try {
            await invoke('retry_task', { id: task.id, url: task.url });
          } catch (err) {
            if (task.status === 'running') {
              task.status = 'failed';
              task.error = errText(err);
            }
            showToast(errText(err));
          }
        }));
        renderTasks();
      }
    } finally {
      state.starting = false;
      renderTasks();
    }
  }

  async function stopAll() {
    if (state.stopping) return;
    state.stopping = true;
    renderTasks();
    try {
      await invoke('stop_tasks');
    } catch (err) {
      showToast(errText(err));
    } finally {
      state.stopping = false;
    }
    // The backend emits cancelled updates; keep the UI honest even if one
    // arrives late or a run had already ended.
    for (const task of state.tasks) {
      if (task.status === 'running') {
        task.status = 'cancelled';
        task.error = null;
      }
    }
    renderTasks();
  }

  async function onPrimaryClick() {
    if (state.starting || state.stopping) return;
    if (state.tasks.some((task) => task.status === 'running')) await stopAll();
    else await startAll();
  }

  async function retrySingle(task) {
    if (!task || task.id == null || task.status === 'running') return;
    task.status = 'running';
    task.error = null;
    task.cdkey = null;
    renderTasks();
    try {
      await invoke('retry_task', { id: task.id, url: task.url });
    } catch (err) {
      if (task.status === 'running') {
        task.status = 'failed';
        task.error = errText(err);
      }
      showToast(errText(err));
      renderTasks();
    }
  }

  function removeTask(task) {
    if (!task || task.status === 'running') return;
    const index = state.tasks.indexOf(task);
    if (index >= 0) state.tasks.splice(index, 1);
    renderTasks();
  }

  function clearTasks() {
    if (state.tasks.some((task) => task.status === 'running') || state.starting || state.stopping) return;
    if (state.tasks.length === 0) return;
    state.tasks = [];
    state.pendingUpdates.clear();
    renderTasks();
    showToast('已清空任务列表');
  }

  async function handleTaskListClick(event) {
    const button = event.target.closest('button[data-action]');
    if (!button) return;
    if (state.stopping) return;
    const index = Number(button.dataset.index);
    const task = state.tasks[index];
    if (!task) return;
    const action = button.dataset.action;
    if (action === 'copy') {
      if (!task.cdkey) {
        showToast('没有可复制的兑换码');
        return;
      }
      const ok = await copyText(task.cdkey);
      showToast(ok ? '兑换码已复制' : '复制失败，请重试');
    } else if (action === 'retry') {
      await retrySingle(task);
    } else if (action === 'remove') {
      removeTask(task);
    }
  }

  async function copyText(text) {
    try {
      if (navigator.clipboard && window.isSecureContext) {
        await navigator.clipboard.writeText(text);
        return true;
      }
    } catch (_) { /* fall through */ }
    let area = null;
    try {
      area = document.createElement('textarea');
      area.value = text;
      area.setAttribute('readonly', '');
      area.style.position = 'fixed';
      area.style.left = '-9999px';
      area.style.top = '0';
      document.body.appendChild(area);
      area.focus();
      area.select();
      area.setSelectionRange(0, text.length);
      const ok = document.execCommand('copy');
      area.remove();
      return ok;
    } catch (_) {
      if (area) area.remove();
      return false;
    }
  }

  /* ---------------------------------------------------------------
     Log drawer
     --------------------------------------------------------------- */

  function handleLogEvent(payload) {
    if (!payload) return;
    state.logs.push({
      time: payload.time || '',
      level: payload.level || 'info',
      message: payload.message || '',
    });
    if (state.logs.length > 200) state.logs.splice(0, state.logs.length - 200);
    renderLogPreview();
    if (state.logOpen) {
      renderLogList();
      scheduleFit();
    }
  }

  function toggleLog() {
    state.logOpen = !state.logOpen;
    $('logDrawer').classList.toggle('open', state.logOpen);
    $('logToggle').setAttribute('aria-expanded', String(state.logOpen));
    if (state.logOpen) renderLogList();
    scheduleFit();
  }

  async function copyLogs() {
    if (state.logs.length === 0) {
      showToast('暂无日志可复制');
      return;
    }
    const text = state.logs.map((line) => `[${line.time}] ${line.message}`).join('\n');
    const ok = await copyText(text);
    showToast(ok ? '运行日志已复制' : '复制失败，请重试');
  }

  function clearLogs() {
    state.logs = [];
    renderLogPreview();
    renderLogList();
    scheduleFit();
    showToast('日志已清空');
  }

  /* ---------------------------------------------------------------
     QR login / auth
     --------------------------------------------------------------- */

  function stopQrTimer() {
    if (state.qrTimer != null) {
      window.clearTimeout(state.qrTimer);
      state.qrTimer = null;
    }
  }

  async function startQrLogin() {
    const gen = (state.qrGen += 1);
    stopQrTimer();
    state.qr = null;
    state.qrLoading = true;
    state.qrExpired = false;
    state.qrMessage = '正在生成登录二维码…';
    renderLogin();
    scheduleFit();
    try {
      const payload = await invoke('create_qr_login');
      if (gen !== state.qrGen) return;
      state.qr = payload;
      state.qrLoading = false;
      state.qrExpired = false;
      state.qrMessage = state.loginNotice || '请使用哔哩哔哩 App 扫码登录';
      renderLogin();
      scheduleFit();
      state.qrTimer = window.setTimeout(() => { void pollQrLogin(payload.qrcodeKey, gen); }, 900);
    } catch (err) {
      if (gen !== state.qrGen) return;
      state.qr = null;
      state.qrLoading = false;
      state.qrExpired = true;
      state.qrMessage = '二维码生成失败：' + errText(err);
      renderLogin();
      scheduleFit();
    }
  }

  async function pollQrLogin(qrcodeKey, gen) {
    if (gen !== state.qrGen) return;
    try {
      const result = await invoke('poll_qr_login', { qrcodeKey });
      if (gen !== state.qrGen) return;
      state.qrMessage = result.message || state.qrMessage;
      if (result.status === 'waiting' || result.status === 'scanned') {
        state.qrExpired = false;
        renderLogin();
        scheduleFit();
        state.qrTimer = window.setTimeout(() => { void pollQrLogin(qrcodeKey, gen); }, 1500);
      } else if (result.status === 'success') {
        state.qrExpired = false;
        state.qrMessage = result.message || '登录成功，正在进入…';
        renderLogin();
        scheduleFit();
        // Normally auth-update switches the view. As a fallback, confirm
        // the saved login once if the event was missed.
        state.qrTimer = window.setTimeout(async () => {
          if (gen !== state.qrGen || state.loggedIn) return;
          try {
            const status = await invoke('get_auth_status');
            if (status.loggedIn) handleAuthUpdate({ loggedIn: true, uname: status.uname, reason: null });
            else {
              state.qrMessage = '登录状态确认失败，请刷新二维码重试';
              renderLogin();
              scheduleFit();
            }
          } catch (err) {
            state.qrMessage = '登录状态确认失败：' + errText(err);
            renderLogin();
            scheduleFit();
          }
        }, 1200);
      } else {
        state.qrExpired = true;
        renderLogin();
        scheduleFit();
      }
    } catch (err) {
      if (gen !== state.qrGen) return;
      state.qrExpired = true;
      state.qrMessage = '登录状态查询失败：' + errText(err);
      renderLogin();
      scheduleFit();
      state.qrTimer = window.setTimeout(() => { void pollQrLogin(qrcodeKey, gen); }, 3000);
    }
  }

  function handleAuthUpdate(payload) {
    if (!payload) return;

    if (payload.loggedIn) {
      state.loggedIn = true;
      state.uname = payload.uname || state.uname || 'B站用户';
      state.qr = null;
      state.qrLoading = false;
      state.qrExpired = false;
      state.qrMessage = '';
      state.qrGen += 1;
      stopQrTimer();
      state.loginNotice = '请使用哔哩哔哩 App 扫码登录';
      render();
      if (state.resumeAfterLogin) {
        state.resumeAfterLogin = false;
        window.setTimeout(async () => {
          if (state.stopPromise) {
            try { await state.stopPromise; } catch (_) { /* ignore */ }
            state.stopPromise = null;
          }
          if (state.loggedIn) await startAll();
        }, 80);
      }
      return;
    }

    const reason = payload.reason || 'logout';
    const wasLoggedIn = state.loggedIn;
    state.loggedIn = false;
    state.uname = '';
    if (reason === 'expired') {
      state.resumeAfterLogin = true;
      state.loginNotice = '登录已失效，请重新扫码，登录后会自动继续';
    } else {
      state.resumeAfterLogin = false;
      state.loginNotice = '已退出登录，请扫码重新登录';
    }

    if (!wasLoggedIn) {
      // Duplicate event, or the event arrived after the logout fallback.
      if (!state.qr && !state.qrLoading) void startQrLogin();
      render();
      return;
    }

    state.qr = null;
    state.qrLoading = false;
    state.qrExpired = false;
    state.qrMessage = '';
    state.qrGen += 1;
    stopQrTimer();
    render();
    if (reason === 'expired') {
      showToast('登录已失效，请重新扫码');
      state.stopPromise = invoke('stop_tasks').catch(() => {});
    }
    void startQrLogin();
  }

  async function handleLogoutClick() {
    if (state.tasks.some((task) => task.status === 'running') || state.starting || state.stopping) return;
    try {
      await invoke('logout');
    } catch (err) {
      showToast(errText(err));
      return;
    }
    // The auth-update event normally switches the view. If it somehow
    // did not arrive, fall back after a short grace period.
    window.setTimeout(() => {
      if (state.loggedIn) {
        handleAuthUpdate({ loggedIn: false, uname: null, reason: 'logout' });
      }
    }, 400);
  }

  /* ---------------------------------------------------------------
     Window controls and preferences
     --------------------------------------------------------------- */

  function toggleTheme() {
    state.theme = state.theme === 'dark' ? 'light' : 'dark';
    storageSet('gla-theme', state.theme);
    applyTheme();
  }

  function toggleNarrow() {
    state.narrow = !state.narrow;
    state.pillExpanded = false;
    storageSet('gla-narrow', state.narrow ? '1' : '0');
    render();
  }

  async function togglePin() {
    const next = !state.alwaysOnTop;
    try {
      await invoke('set_always_on_top', { on: next });
      state.alwaysOnTop = next;
      render();
    } catch (err) {
      showToast(errText(err));
    }
  }

  async function openDataDir() {
    try { await invoke('open_data_dir'); } catch (err) { showToast(errText(err)); }
  }

  function hideWinMenu() {
    $('winMenu').classList.add('hidden');
  }

  function showWinMenu(x, y) {
    const menu = $('winMenu');
    menu.classList.remove('hidden');
    const rect = menu.getBoundingClientRect();
    const maxX = Math.max(4, window.innerWidth - rect.width - 4);
    const maxY = Math.max(4, window.innerHeight - rect.height - 4);
    menu.style.left = Math.max(4, Math.min(x, maxX)) + 'px';
    menu.style.top = Math.max(4, Math.min(y, maxY)) + 'px';
  }

  function bindEvents() {
    const input = $('urlInput');
    input.addEventListener('keydown', (event) => {
      if (event.key === 'Enter') {
        event.preventDefault();
        addLinks(input.value);
      }
    });
    input.addEventListener('paste', (event) => {
      const data = event.clipboardData || window.clipboardData;
      const text = data ? data.getData('text') : '';
      if (!text) return;
      const tokens = text.split(/\s+/).filter(Boolean);
      if (tokens.length > 1) {
        event.preventDefault();
        if (!addLinks(text)) input.value = tokens.join(' ');
      }
    });
    $('addBtn').addEventListener('click', () => { addLinks(input.value); });
    $('startBtn').addEventListener('click', () => { void onPrimaryClick(); });
    $('clearBtn').addEventListener('click', clearTasks);
    $('logoutBtn').addEventListener('click', () => { void handleLogoutClick(); });
    $('dataDirBtn').addEventListener('click', () => { void openDataDir(); });
    $('expandPillBtn').addEventListener('click', () => {
      state.pillExpanded = !state.pillExpanded;
      render();
    });
    $('taskList').addEventListener('click', (event) => { void handleTaskListClick(event); });
    $('refreshQrBtn').addEventListener('click', () => {
      if (!state.loggedIn && !state.qrLoading) void startQrLogin();
    });
    $('themeBtn').addEventListener('click', toggleTheme);
    $('narrowBtn').addEventListener('click', toggleNarrow);
    $('pinBtn').addEventListener('click', () => { void togglePin(); });
    $('logToggle').addEventListener('click', toggleLog);
    $('copyLogBtn').addEventListener('click', () => { void copyLogs(); });
    $('clearLogBtn').addEventListener('click', clearLogs);

    const titlebar = $('titlebar');
    titlebar.addEventListener('contextmenu', (event) => {
      event.preventDefault();
      showWinMenu(event.clientX, event.clientY);
    });
    titlebar.addEventListener('mousedown', (event) => {
      if (event.button !== 0 || event.target.closest('button')) return;
      event.preventDefault();
      hideWinMenu();
      invoke('start_window_drag').catch(() => {});
    });
    $('menuMinimize').addEventListener('click', () => {
      hideWinMenu();
      invoke('window_minimize').catch((err) => showToast(errText(err)));
    });
    $('menuQuit').addEventListener('click', () => {
      hideWinMenu();
      invoke('window_close').catch((err) => showToast(errText(err)));
    });
    document.addEventListener('click', (event) => {
      if (!event.target.closest('#winMenu')) hideWinMenu();
    });
    document.addEventListener('keydown', (event) => {
      if (event.key === 'Escape') hideWinMenu();
    });
    window.addEventListener('blur', hideWinMenu);
  }

  /* ---------------------------------------------------------------
     Boot
     --------------------------------------------------------------- */

  async function init() {
    bindEvents();
    state.theme = storageGet('gla-theme') === 'dark' ? 'dark' : 'light';
    state.narrow = storageGet('gla-narrow') === '1';
    applyTheme();
    render();

    if (!tauri) {
      showToast('请从 GetLiveAward 桌面应用打开此页面');
      return;
    }

    try {
      await tauri.event.listen('task-update', (event) => handleTaskUpdate(event.payload));
      await tauri.event.listen('log-event', (event) => handleLogEvent(event.payload));
      await tauri.event.listen('auth-update', (event) => handleAuthUpdate(event.payload));
    } catch (err) {
      showToast('监听后端事件失败：' + errText(err));
    }

    // Show the shell immediately; network checks must not leave the
    // window hidden for the whole request timeout.
    state.qrLoading = true;
    state.qrMessage = '正在检查登录状态…';
    renderLogin();
    await fitWindow();
    try {
      await invoke('show_window');
    } catch (err) {
      showToast(errText(err));
    }
    scheduleFit();

    let status = { loggedIn: false, uname: null };
    try {
      status = await invoke('get_auth_status');
    } catch (err) {
      showToast('检查登录状态失败：' + errText(err));
    }
    state.qrLoading = false;
    state.loggedIn = !!status.loggedIn;
    state.uname = status.uname || '';
    state.loginNotice = '请使用哔哩哔哩 App 扫码登录';
    render();
    if (!state.loggedIn) await startQrLogin();

    if (document.fonts && document.fonts.ready) {
      document.fonts.ready.then(() => scheduleFit()).catch(() => {});
    }
    await fitWindow();
    scheduleFit();
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', () => { void init(); });
  } else {
    void init();
  }
})();
