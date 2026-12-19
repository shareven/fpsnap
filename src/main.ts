import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  applyAlignClass,
  buildRows,
  DEFAULT_CONFIG,
  ITEM_DEFS,
  ITEM_ORDER,
  itemHtml,
  overlayStyleVars,
  startFpsSource,
  type Config,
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
      <label class="field"><span>宽度</span><input type="number" data-k="width" min="80" step="1" /></label>
      <label class="field"><span>高度</span><input type="number" data-k="height" min="40" step="1" /></label>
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
      <label class="field"><span>显卡</span><select data-k="gpu_index" id="gpu-select"></select></label>
      <label class="field"><span>刷新间隔</span>
        <select data-k="interval_ms">
          <option value="500">0.5 秒</option>
          <option value="1000">1 秒</option>
          <option value="2000">2 秒</option>
          <option value="5000">5 秒</option>
        </select>
      </label>
    </div>
  </section>

  <section class="card">
    <div class="card-head"><h2>系统</h2></div>
    <label class="check"><input type="checkbox" data-k="autostart" /> 开机自动启动（登录后仅在托盘运行）</label>
    <div class="about-row">
      <p class="muted" id="about"></p>
      <button class="btn" id="btn-update">检查更新</button>
    </div>
  </section>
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
const gpuSelect = $("#gpu-select") as HTMLSelectElement;
const toast = $("#toast") as HTMLDivElement;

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
function readInput(el: HTMLInputElement | HTMLSelectElement) {
  if (!cfg) return;
  const k = el.dataset.k as keyof Config;
  if (el instanceof HTMLInputElement && el.type === "checkbox") {
    (cfg as unknown as Record<string, unknown>)[k] = el.checked;
  } else if (el instanceof HTMLInputElement && el.type === "range") {
    const v = Number(el.value);
    (cfg as unknown as Record<string, unknown>)[k] = k === "bg_opacity" ? v / 100 : v;
  } else if (el instanceof HTMLInputElement && el.type === "number") {
    const v = Number(el.value);
    if (!Number.isFinite(v)) return;
    (cfg as unknown as Record<string, unknown>)[k] = Math.round(v);
  } else if (k === "gpu_index" || k === "interval_ms") {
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
  else if (k === "bg_opacity") el.value = String(Math.round(Number(v) * 100));
  else el.value = String(v);
}

function updateVals() {
  if (!cfg) return;
  for (const em of app.querySelectorAll<HTMLElement>("[data-val]")) {
    const k = em.dataset.val as keyof Config;
    em.textContent = k === "bg_opacity" ? `${Math.round(Number(cfg[k]) * 100)}%` : `${cfg[k]}${k === "corner_radius" || k === "padding" ? "px" : ""}`;
  }
}

function syncForm() {
  if (!cfg) return;
  inputs.forEach(writeInput);
  itemBoxes.forEach((b) => (b.checked = cfg!.items.includes(b.dataset.item!)));
  updateVals();
  updateButtons();
  updatePreview();
}

function updateButtons() {
  $("#btn-overlay").textContent = overlayVisible ? "隐藏悬浮窗" : "显示悬浮窗";
  $("#btn-edit").textContent = editing ? "完成调整 (Esc)" : "调整位置 / 大小";
  $("#btn-edit").classList.toggle("active", editing);
}

function updateGpuSelect() {
  const list = metrics?.gpus ?? [];
  const prev = String(cfg?.gpu_index ?? 0);
  gpuSelect.innerHTML =
    list.length === 0
      ? `<option value="0">未检测到显卡</option>`
      : list.map((g, i) => `<option value="${i}">${g.name}</option>`).join("");
  if (list.length) gpuSelect.value = Math.min(Number(prev), list.length - 1).toString();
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
  const had = metrics?.gpus.map((g) => g.name).join("|");
  metrics = e.payload;
  if (had !== metrics.gpus.map((g) => g.name).join("|")) updateGpuSelect();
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
  invoke<{ version: string; native_fps: boolean }>("get_app_info"),
]).then(([c, visible, info]) => {
  cfg = c;
  overlayVisible = visible;
  $("#about").textContent = `FPSnap v${info.version} · MIT License · Tauri 2`;
  startFpsSource(info.native_fps, (f, ms) => {
    fps = f;
    frameMs = ms;
    updatePreview();
  });
  syncForm();
  updateGpuSelect();
});
