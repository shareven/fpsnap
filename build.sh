#!/usr/bin/env bash
# =============================================================================
#  FPSnap 一键打包脚本（Windows）
#  - 安装前端依赖 → 下载 PresentMon → 构建前端 → 编译 Rust → 生成安装包 → 复制到桌面
#
#  用法:
#    ./build.sh                     # 构建 Windows 安装包并复制到桌面
#    ./build.sh --bundles nsis      # 只生成指定类型（nsis / msi）
#    SKIP_DEPS=1 ./build.sh         # 跳过 pnpm install
# =============================================================================
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT"

log()  { printf '\033[1;32m[build]\033[0m %s\n' "$*"; }
warn() { printf '\033[1;33m[build]\033[0m %s\n' "$*"; }
die()  { printf '\033[1;31m[build]\033[0m %s\n' "$*" >&2; exit 1; }

usage() {
  sed -n '2,10p' "$0" | sed 's/^#  \{0,1\}//'
}

SKIP_DEPS="${SKIP_DEPS:-0}"
BUNDLES=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --no-deps|-n)      SKIP_DEPS=1; shift ;;
    --bundles|-b)      BUNDLES="${2:-}"; [[ -n "$BUNDLES" ]] || die "--bundles 需要参数"; shift 2 ;;
    -h|--help)         usage; exit 0 ;;
    *)                 die "未知参数: $1 (使用 -h 查看帮助)" ;;
  esac
done

# ---------- 环境检测 ----------
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*)         OS="windows" ;;
  *)                            die "本项目仅支持 Windows 构建（请在 Windows 的 Git Bash 中运行）" ;;
esac

command -v node >/dev/null 2>&1 || die "未找到 node，请先安装 Node.js 18+: https://nodejs.org"
command -v cargo >/dev/null 2>&1 || die "未找到 cargo，请先安装 Rust: https://rustup.rs"

PM="pnpm"
if ! command -v pnpm >/dev/null 2>&1; then
  warn "未找到 pnpm，将使用 npx 临时调用 pnpm（建议: npm i -g pnpm 或 corepack enable）"
  PM="npx --yes pnpm@10"
fi

DEFAULT_BUNDLES="nsis,msi"
BUNDLES="${BUNDLES:-$DEFAULT_BUNDLES}"

log "系统: Windows   安装包类型: $BUNDLES"

# ---------- 依赖 ----------
if [[ "$SKIP_DEPS" == "1" ]]; then
  log "跳过依赖安装 (SKIP_DEPS=1)"
else
  log "安装前端依赖..."
  if [[ -f pnpm-lock.yaml ]]; then
    $PM install --frozen-lockfile || $PM install
  else
    $PM install
  fi
fi

# ---------- 构建 ----------
log "准备 PresentMon sidecar..."
node scripts/fetch-presentmon.mjs

TARGET_DIR="src-tauri/target"
log "编译并打包（首次编译需要较长时间）..."
$PM tauri build --bundles "$BUNDLES"

# ---------- 收集产物 ----------
BUNDLE_DIR="$TARGET_DIR/release/bundle"
[[ -d "$BUNDLE_DIR" ]] || die "未找到打包目录: $BUNDLE_DIR"

ARTIFACTS=()
while IFS= read -r -d '' f; do
  # tauri 打出的 MSI 文件名带语言后缀（_en-US），去掉，与 Release 附件名一致
  if [[ "$f" == *_en-US.msi ]]; then
    mv -f "$f" "${f%_en-US.msi}.msi"
    f="${f%_en-US.msi}.msi"
  fi
  ARTIFACTS+=("$f")
done < <(find "$BUNDLE_DIR" -type f \( -name "*.exe" -o -name "*.msi" \) -print0)

[[ ${#ARTIFACTS[@]} -gt 0 ]] || die "在 $BUNDLE_DIR 中未找到安装包"

DESKTOP="${DESKTOP_DIR:-}"
if [[ -z "$DESKTOP" ]]; then
  if [[ -n "${USERPROFILE:-}" && -d "$USERPROFILE/Desktop" ]]; then DESKTOP="$USERPROFILE/Desktop"
  elif [[ -d "$HOME/Desktop" ]]; then DESKTOP="$HOME/Desktop"
  else DESKTOP="$HOME"; warn "未找到桌面目录，产物将复制到 $DESKTOP"; fi
fi
mkdir -p "$DESKTOP"

log "复制安装包到桌面: $DESKTOP"
for f in "${ARTIFACTS[@]}"; do
  cp -f "$f" "$DESKTOP/"
  printf '   ✔ %-52s %s\n' "$(basename "$f")" "$(du -h "$f" | cut -f1 | tr -d ' ')"
done

log "完成！共 ${#ARTIFACTS[@]} 个安装包："
for f in "${ARTIFACTS[@]}"; do echo "   $DESKTOP/$(basename "$f")"; done
