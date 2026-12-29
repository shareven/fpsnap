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
  /** 手柄控制鼠标总开关（Xbox 手柄） */
  gamepad_enabled: boolean;
  /** 前台是全屏窗口时自动暂停手柄控制 */
  gamepad_fullscreen_rule: boolean;
  /** 摇杆移鼠标的灵敏度倍率 */
  gamepad_sensitivity: number;
  /** 摇杆死区 0 – 0.5 */
  gamepad_deadzone: number;
  /** 前台进程命中名单时暂停手柄控制：exe 名或完整路径 */
  gamepad_game_list: string[];
  /** 配置结构版本，由后端维护，前端原样回传 */
  schema_version: number;
}

/** 与 Rust 端 `GamepadStatus` 一一对应 */
export interface GamepadStatus {
  supported: boolean;
  connected: boolean;
  enabled: boolean;
  active: boolean;
  /** Back + Start 长按的手动开关：null 跟随自动规则 */
  manual: boolean | null;
  reason: string;
  detail: string;
}

/** 设置页手柄状态一行的文案 */
export function gamepadStatusText(s: GamepadStatus): string {
  if (!s.supported) return "当前平台不支持手柄控制";
  if (!s.connected) return "未检测到手柄（Xbox 手柄请用 USB 连接或 Xbox 无线适配器配对）";
  const manual = s.manual === null ? "" : s.manual ? "，手动开启" : "，手动关闭";
  switch (s.reason) {
    case "ok":
      return `手柄已连接，正在控制鼠标${manual}`;
    case "game":
      return `已暂停：前台是游戏名单中的 ${s.detail || "程序"}${manual}`;
    case "fullscreen":
      return `已暂停：前台是全屏窗口${manual}`;
    case "disabled":
      return s.manual === false ? "已通过手柄关闭（长按 Back + Start 恢复）" : "已关闭";
    default:
      return "未检测到手柄";
  }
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
  /** 有分段时按段各自着色（如 GPU 占用率 + 显卡温度），此时 `level` 仅作兜底 */
  parts?: { text: string; level: Level }[];
}

export const ITEM_ORDER = ["fps", "frametime", "cpu", "ram", "gpu", "vram", "gputemp", "resolution"];

export const ITEM_DEFS: Record<string, { label: string; desc: string }> = {
  fps: { label: "FPS", desc: "游戏实际渲染帧率" },
  frametime: { label: "帧时间", desc: "每帧平均耗时 (ms)" },
  cpu: { label: "CPU", desc: "处理器占用率" },
  ram: { label: "内存", desc: "物理内存 已用 / 总量" },
  gpu: { label: "GPU 占用率", desc: "当前使用的显卡占用率" },
  vram: { label: "显存", desc: "显卡显存 已用 / 总量" },
  gputemp: { label: "GPU 温度", desc: "显卡核心温度 (°C)，与 GPU 占用率同时勾选时合并成一项显示" },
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
  bg_opacity: 0.35,
  corner_radius: 8,
  padding: 10,
  align: "center",
  layout: "horizontal",
  display: "simple",
  click_through: true,
  always_on_top: true,
  autostart: true,
  items_version: 2,
  interval_ms: 1000,
  gamepad_enabled: true,
  gamepad_fullscreen_rule: true,
  gamepad_sensitivity: 1,
  gamepad_deadzone: 0.15,
  gamepad_game_list: [],
  schema_version: 2,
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
    .map((r) => {
      const label = r.label ? `<span class="k">${r.label}</span>` : "";
      // 分段值：每段一个 span 各自着色，整体包一层避免被 .item 的 gap 拆开
      const value = r.parts?.length
        ? `<span class="vals">${r.parts.map((p) => `<span class="v ${p.level}">${p.text}</span>`).join("")}</span>`
        : `<span class="v ${r.level}">${r.value}</span>`;
      return `<div class="item">${label}${value}</div>`;
    })
    .join("");
}

/** 占用率越高越红：<warn 正常，<bad 黄色，>=bad 红色 */
function pctLevel(pct: number, warn = 75, bad = 95): Level {
  if (pct >= bad) return "bad";
  if (pct >= warn) return "warn";
  return "ok";
}

/**
 * 显卡温度：游戏中 60–80°C 属于正常区间，80°C 起偏热，90°C 起过热。
 * 70 多度不再标红。
 */
function gpuTempLevel(c: number): Level {
  if (c >= 90) return "bad";
  if (c >= 82) return "warn";
  return "ok";
}

/** 帧率越低越红：>=good 正常，>=poor 黄色，<poor 红色 */
function fpsLevel(fps: number): Level {
  if (fps < 30) return "bad";
  if (fps < 60) return "warn";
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
  // GPU 占用率与显卡温度同时勾选时合并成一项，避免出现两个 "GPU"
  const mergeGpu = cfg.items.includes("gpu") && cfg.items.includes("gputemp");
  for (const key of cfg.items) {
    const def = ITEM_DEFS[key];
    if (!def) continue;
    if (key === "gputemp" && mergeGpu) continue; // 已并入 GPU 占用率那一项
    let label = def.label;
    let value = "--";
    let level: Level = "ok";
    let parts: { text: string; level: Level }[] | undefined;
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
          // 帧时间与帧率反向：33.3ms ≈ 30fps（红），16.7ms ≈ 60fps（正常）
          level = fpsLevel(1000 / frameMs);
        }
        break;
      case "cpu":
        if (m) {
          value = Math.round(m.cpu) + "%";
          level = pctLevel(m.cpu);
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
          const usageText = Math.round(gpu.usage) + "%";
          const usageLv = pctLevel(gpu.usage);
          level = usageLv;
          if (mergeGpu && gpu.temp !== null && gpu.temp !== undefined) {
            // 合并显示时两段各着各的色：占用率红了不代表温度也红
            const t = Math.round(gpu.temp);
            const sep = simple ? " " : " · ";
            const tempText = simple ? `${t}°C` : `${t} °C`;
            parts = [
              { text: usageText, level: usageLv },
              { text: sep + tempText, level: gpuTempLevel(gpu.temp) },
            ];
            value = usageText + sep + tempText;
          } else {
            value = usageText;
          }
        }
        break;
      case "vram":
        if (gpu && gpu.mem_total > 0) {
          value = simple
            ? `${formatBytesCompact(gpu.mem_used)}/${formatBytesCompact(gpu.mem_total)}`
            : `${formatBytes(gpu.mem_used)} / ${formatBytes(gpu.mem_total)}`;
          level = pctLevel((gpu.mem_used / gpu.mem_total) * 100, 85, 95);
        }
        break;
      case "gputemp":
        // 只有单独勾选显卡温度时才走到这里
        if (gpu && gpu.temp !== null && gpu.temp !== undefined) {
          const t = Math.round(gpu.temp);
          value = simple ? `${t}°C` : `${t} °C`;
          level = gpuTempLevel(gpu.temp);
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
      label = { fps: "FPS", frametime: "", cpu: "CPU", ram: "RAM", gpu: "GPU", vram: "VRAM", gputemp: "GPU", resolution: "" }[key] ?? label;
    } else if (key === "fps") {
      label = "帧率";
    } else if (key === "cpu") {
      label = "处理器";
    } else if (key === "gpu") {
      label = "显卡";
    } else if (key === "gputemp") {
      label = "显卡温度";
    }
    rows.push(parts ? { key, label, value, level, parts } : { key, label, value, level });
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
