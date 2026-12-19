import { listen } from "@tauri-apps/api/event";

export type Align = "left" | "center" | "right";
/** 横向：所有监控项排成一排；纵向：每项一行 */
export type Layout = "horizontal" | "vertical";
/** 简单：短标签 + 紧凑数值；详细：中文标签 + 完整数值 */
export type DisplayMode = "simple" | "detailed";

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
  layout: Layout;
  display: DisplayMode;
  click_through: boolean;
  always_on_top: boolean;
  autostart: boolean;
  /** 监控项列表版本号，由后端维护，前端原样回传 */
  items_version: number;
  interval_ms: number;
}

/** 当前正在使用的显卡（后端只上报一块） */
export interface GpuStat {
  name: string;
  usage: number;
  mem_used: number;
  mem_total: number;
  temp: number | null;
}

export interface Metrics {
  cpu: number;
  cpu_temp: number | null;
  mem_used: number;
  mem_total: number;
  gpu: GpuStat | null;
  res_w: number;
  res_h: number;
  refresh: number | null;
  scale: number;
}

/** 数值健康度：ok 用用户配置的文字颜色，warn 黄色，bad 红色 */
export type Level = "ok" | "warn" | "bad";

export interface Row {
  key: string;
  label: string;
  value: string;
  level: Level;
}

export const ITEM_ORDER = ["fps", "frametime", "cpu", "cputemp", "ram", "gpu", "vram", "gputemp", "resolution"];

export const ITEM_DEFS: Record<string, { label: string; desc: string }> = {
  fps: { label: "FPS", desc: "游戏实际渲染帧率" },
  frametime: { label: "帧时间", desc: "每帧平均耗时 (ms)" },
  cpu: { label: "CPU", desc: "处理器占用率" },
  cputemp: { label: "CPU 温度", desc: "处理器温度 (°C)" },
  ram: { label: "内存", desc: "物理内存 已用 / 总量" },
  gpu: { label: "GPU", desc: "当前使用的显卡占用率" },
  vram: { label: "显存", desc: "显卡显存 已用 / 总量" },
  gputemp: { label: "显卡温度", desc: "显卡核心温度 (°C)" },
  resolution: { label: "分辨率", desc: "显示器分辨率与刷新率" },
};

export const DEFAULT_CONFIG: Config = {
  items: ["fps", "gpu", "vram", "gputemp"],
  x: -1,
  y: -1,
  width: 520,
  height: 40,
  font_size: 14,
  text_color: "#4ade80",
  bg_color: "#000000",
  bg_opacity: 0.55,
  corner_radius: 8,
  padding: 10,
  align: "center",
  layout: "horizontal",
  display: "simple",
  click_through: true,
  always_on_top: true,
  autostart: false,
  items_version: 2,
  interval_ms: 1000,
};

const GB = 1024 ** 3;
const MB = 1024 ** 2;

export function formatBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return "N/A";
  if (bytes >= GB) return (bytes / GB).toFixed(1) + " GB";
  return Math.round(bytes / MB) + " MB";
}

/** 简单模式用的紧凑容量：10.2GB / 32GB / 850MB */
function formatBytesCompact(bytes: number): string {
  if (!bytes || bytes <= 0) return "N/A";
  if (bytes >= GB) return (bytes / GB).toFixed(1).replace(/\.0$/, "") + "GB";
  return Math.round(bytes / MB) + "MB";
}

/** 悬浮窗与设置页预览共用的监控项结构 */
export function itemHtml(rows: Row[]): string {
  return rows
    .map(
      (r) =>
        `<div class="item">${r.label ? `<span class="k">${r.label}</span>` : ""}<span class="v ${r.level}">${r.value}</span></div>`,
    )
    .join("");
}

/** 占用率越高越红：<warn 正常，<bad 黄色，>=bad 红色 */
function pctLevel(pct: number, warn = 60, bad = 85): Level {
  if (pct >= bad) return "bad";
  if (pct >= warn) return "warn";
  return "ok";
}

/** 温度越高越红 */
function tempLevel(c: number, warn: number, bad: number): Level {
  if (c >= bad) return "bad";
  if (c >= warn) return "warn";
  return "ok";
}

/** 帧率越低越红：>=good 正常，>=poor 黄色，<poor 红色 */
function fpsLevel(fps: number): Level {
  if (fps < 30) return "bad";
  if (fps < 50) return "warn";
  return "ok";
}

export function applyAlignClass(el: HTMLElement, align: Align): void {
  el.classList.remove("left", "center", "right");
  el.classList.add(align);
}

/** 根据配置与当前数据生成悬浮窗要显示的行 */
export function buildRows(cfg: Config, m: Metrics | null, fps: number, frameMs: number): Row[] {
  const rows: Row[] = [];
  const gpu = m?.gpu ?? null;
  const simple = cfg.display === "simple";
  for (const key of cfg.items) {
    const def = ITEM_DEFS[key];
    if (!def) continue;
    let label = def.label;
    let value = "--";
    let level: Level = "ok";
    switch (key) {
      case "fps":
        if (fps > 0) {
          value = simple ? Math.round(fps).toString() : `${Math.round(fps)} FPS`;
          level = fpsLevel(fps);
        }
        break;
      case "frametime":
        if (frameMs > 0) {
          value = simple ? frameMs.toFixed(1) + "ms" : frameMs.toFixed(1) + " ms";
          // 帧时间与帧率反向：33ms ≈ 30fps，20ms ≈ 50fps
          level = fpsLevel(1000 / frameMs);
        }
        break;
      case "cpu":
        if (m) {
          value = Math.round(m.cpu) + "%";
          level = pctLevel(m.cpu);
        }
        break;
      case "cputemp":
        if (m && m.cpu_temp !== null && m.cpu_temp !== undefined) {
          const t = Math.round(m.cpu_temp);
          value = simple ? `${t}°C` : `${t} °C`;
          level = tempLevel(m.cpu_temp, 70, 85);
        }
        break;
      case "ram":
        if (m) {
          value = simple
            ? `${formatBytesCompact(m.mem_used)}/${formatBytesCompact(m.mem_total)}`
            : `${formatBytes(m.mem_used)} / ${formatBytes(m.mem_total)}`;
          if (m.mem_total > 0) level = pctLevel((m.mem_used / m.mem_total) * 100);
        }
        break;
      case "gpu":
        if (gpu) {
          value = Math.round(gpu.usage) + "%";
          level = pctLevel(gpu.usage);
        }
        break;
      case "vram":
        if (gpu && gpu.mem_total > 0) {
          value = simple
            ? `${formatBytesCompact(gpu.mem_used)}/${formatBytesCompact(gpu.mem_total)}`
            : `${formatBytes(gpu.mem_used)} / ${formatBytes(gpu.mem_total)}`;
          level = pctLevel((gpu.mem_used / gpu.mem_total) * 100, 70, 90);
        }
        break;
      case "gputemp":
        if (gpu && gpu.temp !== null && gpu.temp !== undefined) {
          const t = Math.round(gpu.temp);
          value = simple ? `${t}°C` : `${t} °C`;
          level = tempLevel(gpu.temp, 75, 90);
        }
        break;
      case "resolution":
        if (m) {
          value = simple ? `${m.res_w}×${m.res_h}${m.refresh ? `@${m.refresh}Hz` : ""}` : `${m.res_w}×${m.res_h}${m.refresh ? ` @ ${m.refresh}Hz` : ""}`;
        }
        break;
    }
    // 简单模式：短标签；帧时间与分辨率靠单位 / 格式即可辨认，不再加文字
    if (simple) {
      label = { fps: "FPS", frametime: "", cpu: "CPU", cputemp: "CPU", ram: "RAM", gpu: "GPU", vram: "VRAM", gputemp: "GPU", resolution: "" }[key] ?? label;
    } else if (key === "fps") {
      label = "帧率";
    } else if (key === "cpu") {
      label = "处理器";
    } else if (key === "gpu") {
      label = "显卡";
    }
    rows.push({ key, label, value, level });
  }
  return rows;
}

/** 监听 Rust 端推送的真实游戏帧率（PresentMon / ETW） */
export function startFpsSource(onUpdate: (fps: number, frameMs: number) => void): void {
  listen<number>("fps", (e) => onUpdate(e.payload, e.payload > 0 ? 1000 / e.payload : 0));
}

/** 帧率采集状态：ok / idle / waiting / starting / no-presentmon / not-elevated */
export type FpsStatus = "ok" | "idle" | "waiting" | "starting" | "no-presentmon" | "not-elevated";

export const FPS_STATUS_TEXT: Record<FpsStatus, string> = {
  ok: "帧率来源：PresentMon（正常）",
  idle: "帧率来源：PresentMon（当前没有进程在渲染）",
  waiting: "帧率来源：PresentMon（正在等待帧数据）",
  starting: "帧率来源：PresentMon（正在启动）",
  "no-presentmon": "帧率不可用：未找到 presentmon.exe",
  "not-elevated": "帧率不可用：需要管理员权限（请以管理员身份运行）",
};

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
