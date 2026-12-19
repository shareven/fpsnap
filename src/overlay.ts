import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow, LogicalPosition, LogicalSize } from "@tauri-apps/api/window";
import { applyAlignClass, buildRows, itemHtml, overlayStyleVars, startFpsSource, type Config, type Metrics } from "./shared";

const win = getCurrentWindow();
const panel = document.getElementById("panel") as HTMLDivElement;
const content = document.getElementById("content") as HTMLDivElement;
const handle = document.getElementById("handle") as HTMLDivElement;
const done = document.getElementById("done") as HTMLButtonElement;

let cfg: Config | null = null;
let metrics: Metrics | null = null;
let fps = 0;
let frameMs = 0;
let editing = false;
let lastHtml = "";

/** 影响内容尺寸的配置签名，变化时让窗口精确贴合内容 */
function contentSig(c: Config): string {
  return [c.layout, c.display, c.font_size, c.padding, c.items.join(",")].join("|");
}
let lastSig = "";

function applyStyle(c: Config) {
  for (const [k, v] of Object.entries(overlayStyleVars(c))) document.documentElement.style.setProperty(k, v);
  applyAlignClass(panel, c.align);
  content.classList.toggle("horizontal", c.layout === "horizontal");
  content.classList.toggle("vertical", c.layout === "vertical");
  applyAlignClass(content, c.align);
}

/** 渲染监控项；内容有变化时检查窗口是否放得下 */
function render() {
  if (!cfg) return;
  const html = itemHtml(buildRows(cfg, metrics, fps, frameMs));
  if (html === lastHtml) return;
  lastHtml = html;
  content.innerHTML = html;
  scheduleFit(false);
}

function setEditing(on: boolean) {
  editing = on;
  document.body.classList.toggle("editing", on);
  if (!on) scheduleFit(false);
}

// ---- 自动贴合内容：窗口至少要能完整显示内容；`exact` 为 true 时同时收缩 ----
let fitTimer: number | undefined;
let fitExact = false;
function scheduleFit(exact: boolean) {
  fitExact = fitExact || exact;
  window.clearTimeout(fitTimer);
  fitTimer = window.setTimeout(() => void fit(), 50);
}

async function fit() {
  const exact = fitExact;
  fitExact = false;
  if (!cfg || editing) return;
  const pad = cfg.padding * 2;
  const rect = content.getBoundingClientRect();
  const wantW = Math.ceil(Math.max(rect.width, content.scrollWidth) + pad);
  const wantH = Math.ceil(Math.max(rect.height, content.scrollHeight) + pad);
  const [size, pos, sc] = await Promise.all([win.outerSize(), win.outerPosition(), win.scaleFactor()]);
  const curW = size.width / sc;
  const curH = size.height / sc;
  const newW = Math.max(80, exact ? wantW : Math.max(wantW, curW));
  const newH = Math.max(40, exact ? wantH : Math.max(wantH, curH));
  if (Math.abs(newW - curW) < 1 && Math.abs(newH - curH) < 1) return;
  // 宽度变化时按对齐方式锚定：居中保持中心不动，右对齐保持右边缘不动
  const dx = cfg.align === "center" ? (curW - newW) / 2 : cfg.align === "right" ? curW - newW : 0;
  await win.setSize(new LogicalSize(newW, newH));
  // 改尺寸后顶边可能被系统移动，总是重新定位
  await win.setPosition(new LogicalPosition(pos.x / sc + dx, pos.y / sc));
  scheduleSave();
}

// ---- 数据 ----
listen<Config>("config-changed", (e) => {
  const sig = contentSig(e.payload);
  const contentChanged = sig !== lastSig;
  lastSig = sig;
  cfg = e.payload;
  applyStyle(cfg);
  render();
  if (contentChanged) scheduleFit(true);
});
listen<Metrics>("metrics", (e) => {
  metrics = e.payload;
  render();
});
listen<boolean>("edit-mode", (e) => setEditing(e.payload));

invoke<{ native_fps: boolean }>("get_app_info").then((info) =>
  startFpsSource(info.native_fps, (f, ms) => {
    fps = f;
    frameMs = ms;
    render();
  }),
);

// ---- 编辑模式下的拖动 / 缩放 ----
panel.addEventListener("mousedown", (e) => {
  if (!editing || e.button !== 0) return;
  e.preventDefault();
  win.startDragging();
});
panel.addEventListener("dblclick", () => {
  if (editing) void invoke("set_edit_mode", { enabled: false });
});
handle.addEventListener("mousedown", (e) => {
  if (!editing) return;
  e.preventDefault();
  e.stopPropagation();
  win.startResizeDragging("SouthEast");
});
done.addEventListener("click", () => void invoke("set_edit_mode", { enabled: false }));
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && editing) void invoke("set_edit_mode", { enabled: false });
});

// ---- 位置变化时写回配置（逻辑像素，防抖） ----
let timer: number | undefined;
async function saveGeometry() {
  const [p, s, sc] = await Promise.all([win.outerPosition(), win.outerSize(), win.scaleFactor()]);
  await invoke("save_geometry", {
    x: Math.round(p.x / sc),
    y: Math.round(p.y / sc),
    width: Math.round(s.width / sc),
    height: Math.round(s.height / sc),
  });
}
function scheduleSave() {
  window.clearTimeout(timer);
  timer = window.setTimeout(() => void saveGeometry(), 250);
}
void win.onMoved(scheduleSave);
void win.onResized(scheduleSave);

// 初始化
invoke<Config>("get_config").then((c) => {
  lastSig = contentSig(c);
  cfg = c;
  applyStyle(c);
  render();
});
