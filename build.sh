#!/usr/bin/env bash
# =============================================================================
#  FPSnap 一键打包脚本
#  - 安装前端依赖 → 构建前端 → 编译 Rust → 生成安装包 → 复制到桌面
#  - 根据当前系统生成对应安装包：
#      macOS   : .dmg (+ .app)
#      Windows : .exe (NSIS) + .msi
#      Linux   : .AppImage + .deb
#
#  用法:
#    ./build.sh                     # 构建当前平台安装包并复制到桌面
#    ./build.sh --target universal-apple-darwin   # macOS 通用二进制 (Intel + Apple Silicon)
#    ./build.sh --bundles dmg       # 只生成指定类型
#    SKIP_DEPS=1 ./build.sh         # 跳过 pnpm install
# =============================================================================
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT"

log()  { printf '\033[1;32m[build]\033[0m %s\n' "$*"; }
warn() { printf '\033[1;33m[build]\033[0m %s\n' "$*"; }
die()  { printf '\033[1;31m[build]\033[0m %s\n' "$*" >&2; exit 1; }

usage() {
  sed -n '2,15p' "$0" | sed 's/^#  \{0,1\}//'
}

SKIP_DEPS="${SKIP_DEPS:-0}"
TARGET=""
BUNDLES=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --no-deps|-n)      SKIP_DEPS=1; shift ;;
    --target|-t)       TARGET="${2:-}"; [[ -n "$TARGET" ]] || die "--target 需要参数"; shift 2 ;;
    --bundles|-b)      BUNDLES="${2:-}"; [[ -n "$BUNDLES" ]] || die "--bundles 需要参数"; shift 2 ;;
    -h|--help)         usage; exit 0 ;;
    *)                 die "未知参数: $1 (使用 -h 查看帮助)" ;;
  esac
done

# ---------- 环境检测 ----------
case "$(uname -s)" in
  Darwin)                       OS="macos" ;;
  MINGW*|MSYS*|CYGWIN*)         OS="windows" ;;
  Linux*)                       OS="linux" ;;
  *)                            die "不支持的系统: $(uname -s)" ;;
esac

command -v node >/dev/null 2>&1 || die "未找到 node，请先安装 Node.js 18+: https://nodejs.org"
command -v cargo >/dev/null 2>&1 || die "未找到 cargo，请先安装 Rust: https://rustup.rs"

PM="pnpm"
if ! command -v pnpm >/dev/null 2>&1; then
  warn "未找到 pnpm，将使用 npx 临时调用 pnpm（建议: npm i -g pnpm 或 corepack enable）"
  PM="npx --yes pnpm@10"
fi

if [[ "$OS" == "macos" ]]; then
  DEFAULT_BUNDLES="dmg,app"
  command -v xcodebuild >/dev/null 2>&1 || warn "未检测到 Xcode Command Line Tools，若编译失败请执行: xcode-select --install"
elif [[ "$OS" == "windows" ]]; then
  DEFAULT_BUNDLES="nsis,msi"
  command -v makensis >/dev/null 2>&1 || true   # Tauri 会自动下载 NSIS
else
  DEFAULT_BUNDLES="appimage,deb"
  pkg-config --exists webkit2gtk-4.1 2>/dev/null || \
    warn "缺少 WebKitGTK 开发库，Debian/Ubuntu 可执行: sudo apt install libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf"
fi
BUNDLES="${BUNDLES:-$DEFAULT_BUNDLES}"

log "系统: $OS   安装包类型: $BUNDLES   目标: ${TARGET:-当前架构}"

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
TARGET_DIR="src-tauri/target"
BUILD_ARGS=(build --bundles "$BUNDLES")
[[ -n "$TARGET" ]] && { BUILD_ARGS+=(--target "$TARGET"); TARGET_DIR="$TARGET_DIR/$TARGET"; }

log "编译并打包（首次编译需要较长时间）..."
$PM tauri "${BUILD_ARGS[@]}"

# ---------- 收集产物 ----------
BUNDLE_DIR="$TARGET_DIR/release/bundle"
[[ -d "$BUNDLE_DIR" ]] || die "未找到打包目录: $BUNDLE_DIR"

ARTIFACTS=()
while IFS= read -r -d '' f; do
  ARTIFACTS+=("$f")
done < <(find "$BUNDLE_DIR" -type f \( -name "*.dmg" -o -name "*.exe" -o -name "*.msi" -o -name "*.AppImage" -o -name "*.deb" \) -print0)

[[ ${#ARTIFACTS[@]} -gt 0 ]] || die "在 $BUNDLE_DIR 中未找到安装包"

DESKTOP="${DESKTOP_DIR:-}"
if [[ -z "$DESKTOP" ]]; then
  if [[ -d "$HOME/Desktop" ]]; then DESKTOP="$HOME/Desktop"
  elif [[ -n "${USERPROFILE:-}" && -d "$USERPROFILE/Desktop" ]]; then DESKTOP="$USERPROFILE/Desktop"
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
