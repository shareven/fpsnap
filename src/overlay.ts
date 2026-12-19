import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { buildRows, overlayStyleVars, startFpsSource, type Config, type Metrics } from "./shared";

const win = getCurrentWindow();
const panel = document.getElementById("panel") as HTMLDivElement;
const handle = document.getElementById("handle") as HTMLDivElement;
const done = document.getElementById("done") as HTMLButtonElement;

let cfg: Config | null = null;
let metrics: Metrics | null = null;
let fps = 0;
let frameMs = 0;
let editing = false;

function applyStyle(c: Config) {
  for (const [k, v] of Object.entries(overlayStyleVars(c))) document.documentElement.style.setProperty(k, v);
  panel.style.justifyContent = c.align === "right" ? "flex-end" : c.align === "center" ? "center" : "flex-start";
}

function render() {
  if (!cfg) return;
  const rows = buildRows(cfg, metrics, fps, frameMs);
  panel.innerHTML = rows
    .map((r) => `<div class="row ${cfg!.align}">${cfg!.show_labels ? `<span class="k">${r.label}</span>` : ""}<span class="v">${r.value}</span></div>`)
    .join("");
}

function setEditing(on: boolean) {
  editing = on;
  document.body.classList.toggle("editing", on);
}

// ---- 数据 ----
listen<Config>("config-changed", (e) => {
  cfg = e.payload;
  applyStyle(cfg);
  render();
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
  cfg = c;
  applyStyle(c);
  render();
});
