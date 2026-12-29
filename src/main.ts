import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  applyAlignClass,
  buildRows,
  DEFAULT_CONFIG,
  FPS_STATUS_TEXT,
  ITEM_DEFS,
  ITEM_ORDER,
  itemHtml,
  overlayStyleVars,
  startFpsSource,
  gamepadStatusText,
  type Config,
  type FpsStatus,
  type GamepadStatus,
  type Metrics,
} from "./shared";
import { scheduleUpdateCheck, updater } from "./updater";

const app = document.getElementById("app") as HTMLDivElement;
app.innerHTML = `
<header class="topbar">
  <img class="logo" src="/icons/128x128.png" alt="" />
  <div class="title">
    <h1>FPSnap</h1>
    <p>游戏内实时监控悬浮窗</p>
  </div>
  <div class="topbar-actions">
    <button id="btn-overlay" class="btn"></button>
  </div>
</header>
<main>
  <section class="card compact" id="about-card">
    <span class="about-ver" id="about">FPSnap</span>
    <span class="about-note" id="update-note"></span>
    <button class="btn" id="btn-update">检查更新</button>
  </section>

  <div class="tabs" role="tablist">
    <button class="tab active" role="tab" aria-selected="true" data-tab="monitor">悬浮窗监控</button>
    <button class="tab" role="tab" aria-selected="false" data-tab="gamepad">手柄控制鼠标</button>
  </div>

  <div class="tab-panel" id="tab-monitor" role="tabpanel">
  <section class="card">
    <div class="card-head">
      <h2>悬浮窗</h2>
      <div class="toolbar">
        <button id="btn-edit" class="btn primary">调整位置 / 大小</button>
        <button id="btn-reset" class="btn">恢复默认位置</button>
      </div>
    </div>
    <div class="grid">
      <label class="field"><span>X 坐标</span><input type="number" data-k="x" step="1" /></label>
      <label class="field"><span>Y 坐标</span><input type="number" data-k="y" step="1" /></label>
      <label class="field"><span>宽度</span><input type="number" data-k="width" min="16" step="1" /></label>
      <label class="field"><span>高度</span><input type="number" data-k="height" min="16" step="1" /></label>
      <label class="field"><span>字体大小 <em class="val" data-val="font_size"></em></span><input type="range" data-k="font_size" min="10" max="32" step="1" /></label>
      <label class="field"><span>对齐</span>
        <select data-k="align"><option value="left">左对齐</option><option value="center">居中</option><option value="right">右对齐</option></select>
      </label>
      <label class="field"><span>排列方式</span>
        <select data-k="layout"><option value="horizontal">横向（一排）</option><option value="vertical">纵向（每项一行）</option></select>
      </label>
      <label class="field"><span>显示模式</span>
        <select data-k="display"><option value="simple">简单（短标签）</option><option value="detailed">详细（完整名称）</option></select>
      </label>
      <label class="field"><span>文字颜色</span><input type="color" data-k="text_color" /></label>
      <label class="field"><span>背景颜色</span><input type="color" data-k="bg_color" /></label>
      <label class="field"><span>背景不透明度 <em class="val" data-val="bg_opacity"></em></span><input type="range" data-k="bg_opacity" min="0" max="100" step="1" /></label>
      <label class="field"><span>圆角 <em class="val" data-val="corner_radius"></em></span><input type="range" data-k="corner_radius" min="0" max="24" step="1" /></label>
      <label class="field"><span>内边距 <em class="val" data-val="padding"></em></span><input type="range" data-k="padding" min="0" max="24" step="1" /></label>
    </div>
    <div class="checks">
      <label class="check"><input type="checkbox" data-k="click_through" /> 鼠标穿透（点击穿过悬浮窗）</label>
      <label class="check"><input type="checkbox" data-k="always_on_top" /> 窗口置顶</label>
    </div>
    <div class="preview-wrap">
      <div class="preview-title">实时预览</div>
      <div id="preview" class="preview"></div>
    </div>
  </section>

  <section class="card">
    <div class="card-head"><h2>监控项</h2></div>
    <div class="items">
      ${ITEM_ORDER.map(
        (k) => `<label class="check item"><input type="checkbox" data-item="${k}" /> <b>${ITEM_DEFS[k].label}</b><small>${ITEM_DEFS[k].desc}</small></label>`,
      ).join("")}
    </div>
    <div class="grid">
      <label class="field"><span>刷新间隔</span>
        <select data-k="interval_ms">
          <option value="500">0.5 秒</option>
          <option value="1000">1 秒</option>
          <option value="2000">2 秒</option>
          <option value="5000">5 秒</option>
        </select>
      </label>
    </div>
    <p class="muted" id="fps-status"></p>
  </section>

  <section class="card">
    <div class="card-head"><h2>系统</h2></div>
    <label class="check"><input type="checkbox" data-k="autostart" /> 开机自动启动（登录后仅在托盘运行）</label>
  </section>
  </div>

  <div class="tab-panel" id="tab-gamepad" role="tabpanel" hidden>
  <section class="card">
    <div class="card-head">
      <h2>手柄控制鼠标</h2>
      <span class="status-line" id="gamepad-status"></span>
    </div>
    <div class="checks">
      <label class="check"><input type="checkbox" data-k="gamepad_enabled" /> 启用手柄控制鼠标（Xbox 手柄，默认键位开箱即用）</label>
      <label class="check"><input type="checkbox" data-k="gamepad_fullscreen_rule" /> 前台是全屏窗口时自动暂停</label>
    </div>
    <div class="grid">
      <label class="field"><span>摇杆灵敏度 <em class="val" data-val="gamepad_sensitivity"></em></span><input type="range" data-k="gamepad_sensitivity" min="3" max="30" step="1" /></label>
      <label class="field"><span>摇杆死区 <em class="val" data-val="gamepad_deadzone"></em></span><input type="range" data-k="gamepad_deadzone" min="0" max="50" step="1" /></label>
    </div>
    <table class="keymap">
      <thead><tr><th>手柄</th><th>作用</th><th>手柄</th><th>作用</th></tr></thead>
      <tbody>
        <tr><td>左摇杆</td><td>移动鼠标（LT 减速 / RT 加速）</td><td>右摇杆</td><td>滚轮上下 / 左右</td></tr>
        <tr><td>A</td><td>鼠标左键</td><td>B</td><td>鼠标右键</td></tr>
        <tr><td>X</td><td>回车</td><td>Y</td><td>Win 键</td></tr>
        <tr><td>LB / RB</td><td>浏览器后退 / 前进</td><td>按下左摇杆</td><td>鼠标中键</td></tr>
        <tr><td>十字键</td><td>方向键</td><td>Back + Start（Xbox 键两侧的小键）长按 1 秒</td><td>开 / 关手柄控制</td></tr>
      </tbody>
    </table>
    <div class="field gamelist-field">
      <span>游戏名单：前台是这些程序时暂停手柄控制。点「添加当前游戏」后在 8 秒内切到游戏窗口即可自动记录；也可以手动填 exe 名（如 game.exe）或完整路径 / 目录</span>
      <div class="gamelist-add">
        <input type="text" id="game-add" placeholder="例如 game.exe" />
        <button class="btn" id="btn-game-add">添加</button>
        <button class="btn primary" id="btn-game-capture">添加当前游戏</button>
      </div>
      <div id="game-capture-status" class="capture-status"></div>
      <div id="game-list" class="gamelist"></div>
    </div>
    <p class="muted">前台切回桌面或普通窗口后自动恢复。托盘右键菜单也可一键开关。</p>
  </section>
  </div>
</main>
<div id="toast"></div>
`;

// ---- 状态 ----
let cfg: Config | null = null;
let metrics: Metrics | null = null;
let fps = 0;
let frameMs = 0;
let overlayVisible = true;
let editing = false;

const $ = <T extends HTMLElement>(sel: string) => app.querySelector(sel) as T;
const inputs = Array.from(app.querySelectorAll<HTMLInputElement | HTMLSelectElement>("input[data-k], select[data-k]"));
const itemBoxes = Array.from(app.querySelectorAll<HTMLInputElement>("input[data-item]"));
const preview = $("#preview") as HTMLDivElement;
const toast = $("#toast") as HTMLDivElement;
const fpsStatus = $("#fps-status") as HTMLParagraphElement;
const updateNote = $("#update-note") as HTMLSpanElement;
const gamepadStatusEl = $("#gamepad-status") as HTMLSpanElement;
const gameListEl = $("#game-list") as HTMLDivElement;
const gameAddInput = $("#game-add") as HTMLInputElement;
const gameCaptureBtn = $("#btn-game-capture") as HTMLButtonElement;
const gameCaptureStatus = $("#game-capture-status") as HTMLDivElement;

function showToast(msg: string) {
  toast.textContent = msg;
  toast.classList.add("show");
  window.clearTimeout((toast as unknown as { _t?: number })._t);
  (toast as unknown as { _t?: number })._t = window.setTimeout(() => toast.classList.remove("show"), 1200);
}

// ---- 保存 ----
let saveTimer: number | undefined;
function commit(immediate = false) {
  if (!cfg) return;
  updatePreview();
  window.clearTimeout(saveTimer);
  const run = () => void invoke("set_config", { config: cfg }).then(() => showToast("已保存"));
  if (immediate) run();
  else saveTimer = window.setTimeout(run, 150);
}

// ---- 表单同步 ----
/** 滑块只能存整数：不透明度 / 死区按 0–100 存，灵敏度按 0.3–3.0 存成 3–30 */
function sliderToValue(k: string, v: number): number {
  if (k === "bg_opacity" || k === "gamepad_deadzone") return v / 100;
  if (k === "gamepad_sensitivity") return v / 10;
  return v;
}

function valueToSlider(k: string, v: number): number {
  if (k === "bg_opacity" || k === "gamepad_deadzone") return Math.round(v * 100);
  if (k === "gamepad_sensitivity") return Math.round(v * 10);
  return v;
}

function formatValue(k: string, v: number): string {
  if (k === "bg_opacity" || k === "gamepad_deadzone") return `${Math.round(v * 100)}%`;
  if (k === "gamepad_sensitivity") return `${v.toFixed(1)}×`;
  return `${v}${k === "corner_radius" || k === "padding" ? "px" : ""}`;
}

function readInput(el: HTMLInputElement | HTMLSelectElement) {
  if (!cfg) return;
  const k = el.dataset.k as keyof Config;
  if (el instanceof HTMLInputElement && el.type === "checkbox") {
    (cfg as unknown as Record<string, unknown>)[k] = el.checked;
  } else if (el instanceof HTMLInputElement && el.type === "range") {
    const v = Number(el.value);
    (cfg as unknown as Record<string, unknown>)[k] = sliderToValue(k, v);
  } else if (el instanceof HTMLInputElement && el.type === "number") {
    const v = Number(el.value);
    if (!Number.isFinite(v)) return;
    (cfg as unknown as Record<string, unknown>)[k] = Math.round(v);
  } else if (k === "interval_ms") {
    (cfg as unknown as Record<string, unknown>)[k] = Number(el.value);
  } else {
    (cfg as unknown as Record<string, unknown>)[k] = el.value;
  }
  updateVals();
  commit();
}

function writeInput(el: HTMLInputElement | HTMLSelectElement) {
  if (!cfg) return;
  const k = el.dataset.k as keyof Config;
  const v = cfg[k];
  if (el instanceof HTMLInputElement && el.type === "checkbox") el.checked = Boolean(v);
  else if (el instanceof HTMLInputElement && el.type === "range") el.value = String(valueToSlider(k, Number(v)));
  else el.value = String(v);
}

function updateVals() {
  if (!cfg) return;
  for (const em of app.querySelectorAll<HTMLElement>("[data-val]")) {
    const k = em.dataset.val as keyof Config;
    em.textContent = formatValue(k, Number(cfg[k]));
  }
}

function syncForm() {
  if (!cfg) return;
  inputs.forEach(writeInput);
  itemBoxes.forEach((b) => (b.checked = cfg!.items.includes(b.dataset.item!)));
  updateVals();
  updateButtons();
  updatePreview();
  renderGameList();
}

// ---- Tab 切换：悬浮窗监控 / 手柄控制鼠标 ----
const tabButtons = Array.from(app.querySelectorAll<HTMLButtonElement>(".tab[data-tab]"));
function showTab(name: string) {
  for (const b of tabButtons) {
    const on = b.dataset.tab === name;
    b.classList.toggle("active", on);
    b.setAttribute("aria-selected", String(on));
  }
  for (const p of app.querySelectorAll<HTMLElement>(".tab-panel")) p.hidden = p.id !== `tab-${name}`;
}
tabButtons.forEach((b) => b.addEventListener("click", () => showTab(b.dataset.tab!)));

// ---- 手柄 ----
function renderGamepadStatus(s: GamepadStatus) {
  gamepadStatusEl.textContent = gamepadStatusText(s);
  gamepadStatusEl.classList.toggle("ok", s.connected && s.active);
  gamepadStatusEl.classList.toggle("warn", s.connected && !s.active);
}

function renderGameList() {
  if (!cfg) return;
  gameListEl.innerHTML = cfg.gamepad_game_list
    .map((g, i) => `<span class="chip">${escapeHtml(g)}<button class="chip-x" data-game-index="${i}" title="移除">×</button></span>`)
    .join("");
}

function escapeHtml(s: string): string {
  return s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);
}

function addGame() {
  if (!cfg) return;
  const entry = gameAddInput.value.trim().replace(/^"|"$/g, "");
  gameAddInput.value = "";
  if (!entry) return;
  if (cfg.gamepad_game_list.some((g) => g.toLowerCase() === entry.toLowerCase())) {
    showToast("名单里已经有了");
    return;
  }
  cfg.gamepad_game_list = [...cfg.gamepad_game_list, entry];
  renderGameList();
  commit(true);
}

// 「添加当前游戏」：后端开始监听前台切换，用户切到游戏窗口后由手柄线程捕获并推送 game-captured
let captureTimer: number | undefined;
function startCapture() {
  void invoke("capture_foreground_game")
    .then(() => {
      gameCaptureBtn.disabled = true;
      gameCaptureStatus.textContent = "请在 8 秒内切换到游戏窗口…";
      gameCaptureStatus.classList.add("warn");
      window.clearTimeout(captureTimer);
      captureTimer = window.setTimeout(resetCapture, 9000);
    })
    .catch((e) => showToast(String(e)));
}

function resetCapture() {
  window.clearTimeout(captureTimer);
  gameCaptureBtn.disabled = false;
  gameCaptureStatus.textContent = "";
  gameCaptureStatus.classList.remove("warn");
}

function updateButtons() {
  $("#btn-overlay").textContent = overlayVisible ? "隐藏悬浮窗" : "显示悬浮窗";
  $("#btn-edit").textContent = editing ? "完成调整 (Esc)" : "调整位置 / 大小";
  $("#btn-edit").classList.toggle("active", editing);
}

// ---- 预览 ----
function updatePreview() {
  if (!cfg) return;
  for (const [k, v] of Object.entries(overlayStyleVars(cfg))) preview.style.setProperty(k, v);
  applyAlignClass(preview, cfg.align);
  preview.innerHTML = `<div class="content ${cfg.layout} ${cfg.align}">${itemHtml(buildRows(cfg, metrics, fps, frameMs))}</div>`;
}

// ---- 事件 ----
inputs.forEach((el) => {
  const ev = el instanceof HTMLInputElement && (el.type === "range" || el.type === "color") ? "input" : "change";
  el.addEventListener(ev, () => readInput(el));
});
itemBoxes.forEach((b) =>
  b.addEventListener("change", () => {
    if (!cfg) return;
    const k = b.dataset.item!;
    cfg.items = b.checked ? [...cfg.items, k] : cfg.items.filter((i) => i !== k);
    commit(true);
  }),
);

$("#btn-overlay").addEventListener("click", () => {
  void invoke("set_overlay_visible", { visible: !overlayVisible });
});
$("#btn-edit").addEventListener("click", () => void invoke("set_edit_mode", { enabled: !editing }));
$("#btn-game-add").addEventListener("click", addGame);
$("#btn-game-capture").addEventListener("click", startCapture);
gameAddInput.addEventListener("keydown", (e) => {
  if (e.key === "Enter") addGame();
});
gameListEl.addEventListener("click", (e) => {
  const btn = (e.target as HTMLElement).closest<HTMLElement>("[data-game-index]");
  if (!btn || !cfg) return;
  const i = Number(btn.dataset.gameIndex);
  cfg.gamepad_game_list = cfg.gamepad_game_list.filter((_, idx) => idx !== i);
  renderGameList();
  commit(true);
});
$("#btn-reset").addEventListener("click", () => {
  if (!cfg) return;
  Object.assign(cfg, { x: DEFAULT_CONFIG.x, y: DEFAULT_CONFIG.y, width: DEFAULT_CONFIG.width, height: DEFAULT_CONFIG.height });
  void invoke("set_config", { config: cfg }).then(() => {
    syncForm();
    showToast("已恢复默认位置");
  });
});

// ---- 后端事件 ----
listen<Config>("config-changed", (e) => {
  cfg = e.payload;
  syncForm();
});
listen<Metrics>("metrics", (e) => {
  metrics = e.payload;
  updatePreview();
});
listen<boolean>("edit-mode", (e) => {
  editing = e.payload;
  updateButtons();
});
listen<boolean>("overlay-visibility", (e) => {
  overlayVisible = e.payload;
  updateButtons();
});
listen<FpsStatus>("fps-status", (e) => {
  fpsStatus.textContent = FPS_STATUS_TEXT[e.payload] ?? "";
  fpsStatus.classList.toggle("warn", e.payload !== "ok" && e.payload !== "idle");
});
listen<GamepadStatus>("gamepad-state", (e) => renderGamepadStatus(e.payload));
void invoke<GamepadStatus>("get_gamepad_status").then(renderGamepadStatus);
listen<string>("game-captured", (e) => {
  const existed = cfg?.gamepad_game_list.some((g) => g.toLowerCase() === e.payload.toLowerCase());
  resetCapture();
  showToast(existed ? "名单里已经有了" : "已添加当前游戏");
});
listen<null>("game-capture-timeout", () => {
  resetCapture();
  showToast("没有切换到其他窗口，已取消");
});

// ---- 更新检查（GitHub Release）----
const btnUpdate = $("#btn-update") as HTMLButtonElement;
function renderUpdate(s: { phase: string; latest: string; progress: number }, notice?: string): void {
  const busy = s.phase === "checking" || s.phase === "downloading";
  btnUpdate.disabled = busy;
  btnUpdate.classList.toggle("primary", s.phase === "available");
  if (s.phase === "checking") btnUpdate.textContent = "检查中…";
  else if (s.phase === "downloading") btnUpdate.textContent = `下载中 ${s.progress}%`;
  else if (s.phase === "available") btnUpdate.textContent = `↓ 下载 v${s.latest}`;
  else btnUpdate.textContent = "检查更新";

  if (s.phase === "available") {
    updateNote.textContent = `发现新版本 v${s.latest}`;
    updateNote.classList.add("has-update");
  } else {
    updateNote.textContent = "";
    updateNote.classList.remove("has-update");
  }

  if (notice === "upToDate") showToast("已是最新版本");
  else if (notice === "failed") showToast("检查更新失败，请稍后重试");
  else if (notice === "opened") showToast("安装包已下载并打开，按提示完成安装");
  else if (notice === "fallback") showToast("已打开下载页面，请手动下载安装");
}
updater.subscribe(renderUpdate);
renderUpdate(updater.snapshot);
btnUpdate.addEventListener("click", () => {
  if (updater.hasUpdate) void updater.downloadAndInstall();
  else void updater.check(true);
});
// 托盘菜单「检查更新…」
listen("check-update", () => void updater.check(true));
scheduleUpdateCheck();

// ---- 初始化 ----
Promise.all([
  invoke<Config>("get_config"),
  invoke<boolean>("get_overlay_visible"),
  invoke<{ version: string }>("get_app_info"),
]).then(([c, visible, info]) => {
  cfg = c;
  overlayVisible = visible;
  $("#about").textContent = `FPSnap v${info.version} · MIT License · Tauri 2`;
  startFpsSource((f, ms) => {
    fps = f;
    frameMs = ms;
    updatePreview();
  });
  syncForm();
});
