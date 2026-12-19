import { listen } from "@tauri-apps/api/event";

export type Align = "left" | "center" | "right";

/** 与 Rust 端 `Config` 一一对应，字段名保持 snake_case */
export interface Config {
  items: string[];
  x: number;
  y: number;
  width: number;
  height: number;
  font_size: number;
  text_color: string;
  bg_color: string;
  bg_opacity: number;
  corner_radius: number;
  padding: number;
  align: Align;
  show_labels: boolean;
  click_through: boolean;
  always_on_top: boolean;
  autostart: boolean;
  gpu_index: number;
  interval_ms: number;
}

export interface GpuStat {
  name: string;
  usage: number;
  vram_used: number;
  vram_total: number;
  /** 统一内存架构（如 Apple Silicon），显存与系统内存共享 */
  unified: boolean;
}

export interface Metrics {
  cpu: number;
  mem_used: number;
  mem_total: number;
  gpus: GpuStat[];
  res_w: number;
  res_h: number;
  refresh: number | null;
  scale: number;
}

export interface Row {
  key: string;
  label: string;
  value: string;
}

export const ITEM_ORDER = ["fps", "frametime", "cpu", "ram", "gpu", "vram", "resolution"];

export const ITEM_DEFS: Record<string, { label: string; desc: string }> = {
  fps: { label: "FPS", desc: "渲染帧率" },
  frametime: { label: "帧时间", desc: "每帧平均耗时 (ms)" },
  cpu: { label: "CPU", desc: "处理器占用率" },
  ram: { label: "内存", desc: "物理内存 已用 / 总量" },
  gpu: { label: "GPU", desc: "显卡占用率" },
  vram: { label: "显存", desc: "显存 已用 / 总量" },
  resolution: { label: "分辨率", desc: "显示器分辨率与刷新率" },
};

export const DEFAULT_CONFIG: Config = {
  items: ["fps", "cpu", "ram", "gpu", "vram", "resolution"],
  x: -1,
  y: -1,
  width: 240,
  height: 150,
  font_size: 14,
  text_color: "#4ade80",
  bg_color: "#000000",
  bg_opacity: 0.55,
  corner_radius: 8,
  padding: 10,
  align: "left",
  show_labels: true,
  click_through: true,
  always_on_top: true,
  autostart: false,
  gpu_index: 0,
  interval_ms: 1000,
};

const GB = 1024 ** 3;
const MB = 1024 ** 2;

export function formatBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return "N/A";
  if (bytes >= GB) return (bytes / GB).toFixed(1) + " GB";
  return Math.round(bytes / MB) + " MB";
}

export function pickGpu(m: Metrics | null, index: number): GpuStat | null {
  if (!m || m.gpus.length === 0) return null;
  return m.gpus[Math.min(Math.max(index, 0), m.gpus.length - 1)];
}

/** 根据配置与当前数据生成悬浮窗要显示的行 */
export function buildRows(cfg: Config, m: Metrics | null, fps: number, frameMs: number): Row[] {
  const rows: Row[] = [];
  const gpu = pickGpu(m, cfg.gpu_index);
  for (const key of cfg.items) {
    const def = ITEM_DEFS[key];
    if (!def) continue;
    let value = "--";
    switch (key) {
      case "fps":
        if (fps > 0) value = Math.round(fps).toString();
        break;
      case "frametime":
        if (frameMs > 0) value = frameMs.toFixed(1) + " ms";
        break;
      case "cpu":
        if (m) value = Math.round(m.cpu) + "%";
        break;
      case "ram":
        if (m) value = `${formatBytes(m.mem_used)} / ${formatBytes(m.mem_total)}`;
        break;
      case "gpu":
        if (gpu) value = Math.round(gpu.usage) + "%";
        break;
      case "vram":
        if (gpu) {
          if (gpu.unified) value = `统一内存 ${formatBytes(m ? m.mem_total : 0)}`;
          else value = gpu.vram_total > 0 ? `${formatBytes(gpu.vram_used)} / ${formatBytes(gpu.vram_total)}` : "N/A";
        }
        break;
      case "resolution":
        if (m) {
          const hz = m.refresh ? ` @ ${m.refresh}Hz` : "";
          value = `${m.res_w}×${m.res_h}${hz}`;
        }
        break;
    }
    rows.push({ key, label: def.label, value });
  }
  return rows;
}

/** 用 requestAnimationFrame 统计帧率，每 ~500ms 回调一次 */
function startFpsMeter(onUpdate: (fps: number, frameMs: number) => void): void {
  let frames = 0;
  let last = performance.now();
  let prev = last;
  const deltas: number[] = [];
  const loop = (t: number) => {
    frames++;
    const d = t - prev;
    prev = t;
    if (d > 0 && d < 1000) deltas.push(d);
    if (t - last >= 500) {
      const fps = (frames * 1000) / (t - last);
      const ms = deltas.length ? deltas.reduce((a, b) => a + b, 0) / deltas.length : 0;
      frames = 0;
      deltas.length = 0;
      last = t;
      onUpdate(fps, ms);
    }
    requestAnimationFrame(loop);
  };
  requestAnimationFrame(loop);
}

/**
 * 启动帧率来源。
 * `native` 为 true 时监听 Rust 推送的 `fps` 事件（macOS 的 WKWebView 会把 rAF 锁在 60Hz），
 * 否则使用 webview 自身的 requestAnimationFrame。
 */
export function startFpsSource(native: boolean, onUpdate: (fps: number, frameMs: number) => void): void {
  if (native) {
    listen<number>("fps", (e) => onUpdate(e.payload, e.payload > 0 ? 1000 / e.payload : 0));
  } else {
    startFpsMeter(onUpdate);
  }
}

export function overlayStyleVars(cfg: Config): Record<string, string> {
  const r = parseInt(cfg.bg_color.slice(1, 3), 16);
  const g = parseInt(cfg.bg_color.slice(3, 5), 16);
  const b = parseInt(cfg.bg_color.slice(5, 7), 16);
  return {
    "--font-size": `${cfg.font_size}px`,
    "--color": cfg.text_color,
    "--bg": `rgba(${r}, ${g}, ${b}, ${cfg.bg_opacity})`,
    "--radius": `${cfg.corner_radius}px`,
    "--padding": `${cfg.padding}px`,
  };
}
