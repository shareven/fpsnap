/**
 * 轻量更新器（与 md66 相同的方案）：对比 GitHub Release 最新版本号，下载对应平台安装包并打开安装。
 *
 * 不依赖 tauri-plugin-updater（需要 minisign 签名密钥和 CI 配合），直接走 GitHub
 * Releases API + webview fetch，下载到系统"下载"目录后用 opener 打开（macOS 挂载 DMG、
 * Windows 运行安装程序、Linux 打开所在目录）。
 */
import { getVersion } from "@tauri-apps/api/app";
import { join, downloadDir } from "@tauri-apps/api/path";
import { writeFile } from "@tauri-apps/plugin-fs";
import { openPath, openUrl, revealItemInDir } from "@tauri-apps/plugin-opener";

/** 仓库地址：发布 Release 后，更新检查从这里读取（与 Cargo.toml / README 保持同步） */
export const APP_REPO = "https://github.com/shareven/fpsnap";

export type UpdatePhase = "idle" | "checking" | "available" | "downloading";

interface GhAsset {
  name: string;
  browser_download_url: string;
  size: number;
}

interface GhRelease {
  tag_name: string;
  html_url: string;
  assets: GhAsset[];
}

function apiUrl(): string {
  try {
    const path = new URL(APP_REPO).pathname.replace(/\/+$/, "");
    return `https://api.github.com/repos${path}/releases/latest`;
  } catch {
    return "";
  }
}

function fetchWithTimeout(url: string, ms: number): Promise<Response> {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), ms);
  return fetch(url, { signal: ctrl.signal, headers: { Accept: "application/vnd.github+json" } }).finally(
    () => clearTimeout(timer),
  );
}

/** 逐段数字比较（0.2.0 > 0.1.0；忽略预发布后缀） */
function isNewer(remote: string, current: string): boolean {
  const parse = (v: string) =>
    v.replace(/^v/i, "").split(/[.-]/).map((s) => parseInt(s, 10) || 0);
  const a = parse(remote);
  const b = parse(current);
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    const d = (a[i] ?? 0) - (b[i] ?? 0);
    if (d !== 0) return d > 0;
  }
  return false;
}

function platform(): "macos" | "windows" | "linux" | "other" {
  const ua = navigator.userAgent;
  if (/Mac|iPhone|iPad/.test(ua)) return "macos";
  if (/Windows/.test(ua)) return "windows";
  if (/Linux|X11/.test(ua) && !/Android/.test(ua)) return "linux";
  return "other";
}

function isArm(): boolean {
  const plat = typeof navigator.platform === "string" ? navigator.platform : "";
  return /aarch64|arm64|arm/i.test(navigator.userAgent + " " + plat);
}

/** 从 Release 资产中挑选当前平台的安装包 */
function pickAsset(assets: GhAsset[]): GhAsset | null {
  const list = assets ?? [];
  const arm = isArm();
  switch (platform()) {
    case "macos": {
      const dmgs = list.filter((a) => /\.dmg$/i.test(a.name));
      return (
        dmgs.find((a) => /universal/i.test(a.name)) ??
        (arm
          ? dmgs.find((a) => /aarch64|arm64/i.test(a.name))
          : dmgs.find((a) => /x86_64|x64/i.test(a.name))) ??
        dmgs[0] ?? null
      );
    }
    case "windows": {
      const exe = list.filter((a) => /\.exe$/i.test(a.name));
      const msi = list.filter((a) => /\.msi$/i.test(a.name));
      const cands = exe.length > 0 ? exe : msi;
      return (
        (arm
          ? cands.find((a) => /aarch64|arm64/i.test(a.name))
          : cands.find((a) => /x64|x86_64/i.test(a.name))) ??
        cands.find((a) => !/aarch64|arm64|x64|x86_64/i.test(a.name)) ??
        cands[0] ?? null
      );
    }
    case "linux": {
      const appimages = list.filter((a) => /\.AppImage$/i.test(a.name));
      return (
        (arm
          ? appimages.find((a) => /aarch64|arm64/i.test(a.name))
          : appimages.find((a) => /x86_64|amd64/i.test(a.name))) ??
        appimages[0] ?? null
      );
    }
    default:
      return null;
  }
}

export interface UpdateState {
  phase: UpdatePhase;
  /** 最新版本号（去 v 前缀）；有值且 phase=available 表示有更新 */
  latest: string;
  /** 下载进度 0-100 */
  progress: number;
}

type Notice = "upToDate" | "failed" | "opened" | "fallback";
type Listener = (s: UpdateState, notice?: Notice) => void;

class Updater {
  private state: UpdateState = { phase: "idle", latest: "", progress: 0 };
  private release: GhRelease | null = null;
  private listeners = new Set<Listener>();

  get snapshot(): UpdateState {
    return { ...this.state };
  }

  get hasUpdate(): boolean {
    return this.state.latest !== "" && this.state.phase !== "idle" && this.state.phase !== "checking";
  }

  subscribe(fn: Listener): void {
    this.listeners.add(fn);
  }

  private set(patch: Partial<UpdateState>, notice?: Notice): void {
    this.state = { ...this.state, ...patch };
    this.listeners.forEach((fn) => fn(this.snapshot, notice));
  }

  /** 检查更新；manual=true（按钮 / 托盘触发）时会给出"已是最新 / 检查失败"提示 */
  async check(manual = false): Promise<void> {
    if (this.state.phase === "checking" || this.state.phase === "downloading") return;
    const url = apiUrl();
    if (!url || !navigator.onLine) {
      if (manual) this.set({}, "failed");
      return;
    }
    this.set({ phase: "checking" });
    try {
      const res = await fetchWithTimeout(url, 8000);
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const rel = (await res.json()) as GhRelease;
      this.release = rel;
      const remote = (rel.tag_name ?? "").replace(/^v/i, "");
      const current = await getVersion();
      if (remote && isNewer(remote, current)) {
        this.set({ phase: "available", latest: remote, progress: 0 });
      } else {
        this.set({ phase: "idle", latest: "", progress: 0 }, manual ? "upToDate" : undefined);
      }
    } catch {
      // 网络不可达 / 尚未发布 Release（404）等：静默，保留此前已发现的新版本
      this.set({ phase: this.hasUpdate ? "available" : "idle" }, manual ? "failed" : undefined);
    }
  }

  /** 下载安装包到"下载"目录并打开（一键下载 + 安装） */
  async downloadAndInstall(): Promise<void> {
    if (this.state.phase !== "available" || !this.release) return;
    const asset = pickAsset(this.release.assets);
    if (!asset) {
      await openUrl(this.release.html_url);
      this.set({}, "fallback");
      return;
    }
    this.set({ phase: "downloading", progress: 0 });
    try {
      const data = await this.download(asset);
      const dest = await join(await downloadDir(), asset.name);
      await writeFile(dest, data);
      this.set({ phase: "available", progress: 100 });
      if (platform() === "linux") {
        // AppImage 下载后未必有执行权限，打开所在目录更稳妥
        await revealItemInDir(dest);
        this.set({}, "fallback");
      } else {
        // macOS 打开 DMG（挂载后拖入 Applications）；Windows 运行安装程序
        await openPath(dest);
        this.set({}, "opened");
      }
    } catch {
      this.set({ phase: "available" });
      if (this.release) await openUrl(this.release.html_url);
      this.set({}, "fallback");
    }
  }

  /** 流式下载并汇报进度 */
  private async download(asset: GhAsset): Promise<Uint8Array> {
    const total = asset.size || 0;
    const res = await fetchWithTimeout(asset.browser_download_url, 600_000);
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const len = Number(res.headers.get("content-length")) || total;
    if (!res.body) return new Uint8Array(await res.arrayBuffer());
    const reader = res.body.getReader();
    const chunks: Uint8Array[] = [];
    let received = 0;
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      if (!value) continue;
      chunks.push(value);
      received += value.length;
      if (len > 0) this.set({ progress: Math.min(99, Math.round((received / len) * 100)) });
    }
    const all = new Uint8Array(received);
    let off = 0;
    for (const c of chunks) {
      all.set(c, off);
      off += c.length;
    }
    return all;
  }
}

export const updater = new Updater();

/** 启动后静默检查一次（延迟 2s 避免抢启动性能；失败不打扰） */
export function scheduleUpdateCheck(): void {
  setTimeout(() => void updater.check(false), 2000);
}
