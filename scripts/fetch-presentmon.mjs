// 下载 PresentMon 控制台程序（MIT License）作为 Windows sidecar，用于读取真实游戏帧率。
// 仅 Windows 需要；其他平台直接跳过。已存在且校验通过时不重复下载。
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

if (process.platform !== "win32") {
  process.exit(0);
}

const VERSION = "2.6.1";
const URL = `https://github.com/GameTechDev/PresentMon/releases/download/v${VERSION}/PresentMon-${VERSION}-x64.exe`;
const SHA256 = "809c339627136cb618b1c702a330045614d90bed42a9a4c74f0d817d8142845a";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const dest = join(root, "src-tauri", "binaries", "presentmon-x86_64-pc-windows-msvc.exe");

const sha256 = (buf) => createHash("sha256").update(buf).digest("hex");

if (existsSync(dest) && sha256(readFileSync(dest)) === SHA256) {
  process.exit(0);
}

console.log(`[presentmon] 下载 PresentMon v${VERSION} ...`);
const res = await fetch(URL, { redirect: "follow" });
if (!res.ok) {
  console.error(`[presentmon] 下载失败: HTTP ${res.status}`);
  process.exit(1);
}
const buf = Buffer.from(await res.arrayBuffer());
const got = sha256(buf);
if (got !== SHA256) {
  console.error(`[presentmon] 校验失败: 期望 ${SHA256}, 实际 ${got}`);
  process.exit(1);
}
mkdirSync(dirname(dest), { recursive: true });
writeFileSync(dest, buf);
console.log(`[presentmon] 已保存到 ${dest}`);
