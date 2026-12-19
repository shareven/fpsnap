<p align="center">
  <img src="src-tauri/icons/256x256.png" alt="FPSnap 图标" width="112" />
</p>

<h1 align="center">FPSnap</h1>

<p align="center">
  <img src="https://img.shields.io/badge/License-MIT-green" alt="License" />
  <img src="https://img.shields.io/badge/Tauri-2-blue" alt="Tauri" />
  <img src="https://img.shields.io/badge/Platform-macOS%20%7C%20Windows%20%7C%20Linux-lightgrey" alt="Platform" />
</p>

**FPSnap** 是一款基于 [Tauri 2](https://tauri.app) 的游戏内实时监控悬浮窗，常驻在所有窗口最上层，实时显示 **FPS、帧时间、CPU 占用、内存、GPU 占用、显存、显示器分辨率 / 刷新率**。无广告、无后台服务、体积小，开源免费。

> 悬浮窗始终置顶、默认鼠标穿透（不会挡住游戏操作），可自由调整位置、大小、颜色与显示项，支持开机自启。

## 功能特性

| 功能 | 说明 |
| --- | --- |
| 📊 多项监控 | FPS、帧时间、CPU、内存、GPU、显存、分辨率 —— 自由勾选、按需显示 |
| ↔️ 横向 / 纵向排列 | 所有参数排成一排文字（默认），或每项一行纵向排列；切换后悬浮窗自动贴合内容尺寸 |
| 📝 简单 / 详细显示 | 简单模式用短标签直接列出参数（`FPS 120 · CPU 28% · RAM 24.6GB/32GB · GPU 25% · VRAM 统一内存 32GB · 3024×1964@120Hz`，默认）；详细模式显示完整名称与单位 |
| 🖥 常驻置顶 | 悬浮窗永远在最上层，跨桌面 / 工作区可见，适合无边框窗口化游戏 |
| 🖱 鼠标穿透 | 默认点击穿透，玩游戏时完全不影响操作；可一键进入「调整模式」拖动 / 缩放 |
| 🎨 外观自定义 | 字体大小、文字颜色、背景颜色与不透明度、圆角、内边距、对齐方式 |
| 🚀 开机自启 | 可选开机自动启动，登录后仅在托盘静默运行 |
| 🧩 托盘控制 | 左键托盘图标快速显示 / 隐藏悬浮窗，右键打开设置、检查更新或退出 |
| 🔄 检查更新 | 启动后静默检查 GitHub Release 新版本，一键下载安装包并打开（macOS 挂载 DMG / Windows 运行安装程序） |
| 🔋 轻量 | Rust + 系统 WebView，无 Electron；后台仅一个低频采样线程 |
| 💻 跨平台 | macOS（Apple Silicon / Intel）、Windows 10/11、Linux |

## 截图

![FPSnap 设置窗口与悬浮窗](docs/screenshot.png)

> 上：设置窗口（排列方式 / 显示模式 / 外观 / 实时预览）；下：置顶悬浮窗（默认横向一排 + 简单模式，绿色等宽字、半透明黑底、鼠标穿透）。

## 安装

### macOS

1. 在 [Releases](../../releases) 下载 `FPSnap_x.x.x_universal.dmg`（Apple Silicon / Intel 通用；本地用 `build.sh` 构建时为 `_aarch64.dmg` / `_x64.dmg`）。
2. 打开 DMG，将 **FPSnap** 拖入「应用程序」。
3. 首次启动若提示「无法验证开发者」，请在「应用程序」中 **右键 → 打开**，或执行：

   ```bash
   xattr -d com.apple.quarantine /Applications/FPSnap.app
   ```

> 需 macOS 10.15+。

### Windows

在 [Releases](../../releases) 下载：

- `FPSnap_x.x.x_x64-setup.exe` —— NSIS 安装包（推荐，按当前用户安装，无需管理员权限）
- `FPSnap_x.x.x_x64_en-US.msi` —— MSI 安装包

首次安装若系统缺少 WebView2 Runtime，安装包会自动引导下载安装。

### Linux

下载 `.AppImage` 直接运行，或使用 `.deb` 安装（需要 `libwebkit2gtk-4.1`）。

## 使用说明

启动后悬浮窗默认出现在 **主显示器顶部正中间**（菜单栏下方），以横向一排、简单模式显示全部参数；菜单栏 / 托盘中会出现 FPSnap 图标。

- **打开设置**：点击托盘图标右键 → 「打开设置…」（关闭设置窗口只会最小化到托盘，不会退出）
- **排列方式 / 显示模式**：设置 → 「悬浮窗」→ 「排列方式」选择横向（一排）或纵向（每项一行），「显示模式」选择简单（短标签）或详细（完整名称）。切换后悬浮窗会自动贴合内容尺寸并保持居中 / 对齐位置，「恢复默认位置」可随时回到顶部正中间
- **调整位置 / 大小**：设置 → 「悬浮窗」→ 「调整位置 / 大小」，悬浮窗会显示虚线边框：
  - 按住拖动移动，右下角拉伸大小，`Esc` / ✕ / 再次点击按钮退出调整模式
  - 也可以直接在设置中输入精确的 X / Y / 宽度 / 高度（逻辑像素）
- **显示 / 隐藏悬浮窗**：左键点击托盘图标，或设置页右上角按钮
- **开机自启**：设置 → 「系统」→ 勾选「开机自动启动」
- **检查更新**：设置 → 「系统」→ 「检查更新」，或托盘右键 → 「检查更新…」。有新版本时按钮变为「↓ 下载 vX.Y.Z」，点击后下载到系统「下载」目录并自动打开安装包。检查来源为 GitHub 最新 Release（`src/updater.ts` 中的 `APP_REPO`，fork 后请改为自己的仓库地址）
- **退出**：托盘右键 → 「退出 FPSnap」
- **macOS Dock 图标**：FPSnap 以菜单栏应用运行，默认不占用 Dock；仅在设置窗口打开时临时显示 Dock 图标，关闭设置后自动隐藏

### 监控项说明

| 项目 | 含义 |
| --- | --- |
| **FPS** | 显示器当前的刷新帧率（例如 60 / 120 / 144 / 165）。macOS 通过 CoreVideo `CVDisplayLink` 跟随垂直同步计数，可正确反映 ProMotion 等高刷新率屏幕；Windows / Linux 由悬浮窗 WebView 的渲染循环统计 |
| **帧时间** | 每帧平均耗时（ms），1000 / FPS，可用来观察卡顿与抖动 |
| **CPU / 内存** | 系统 CPU 总占用率、物理内存已用 / 总量 |
| **GPU / 显存** | 所选显卡的占用率与显存已用 / 总量；多显卡可在设置中选择。Apple Silicon 为统一内存架构，显存项显示为「统一内存 总量」 |
| **分辨率** | 悬浮窗所在显示器的物理分辨率与刷新率 |

## 从源码构建

### 环境要求

- [Node.js](https://nodejs.org) 18+ 与 [pnpm](https://pnpm.io) 10（`npm i -g pnpm` 或 `corepack enable`）
- [Rust](https://rustup.rs) 稳定版工具链
- macOS：Xcode Command Line Tools（`xcode-select --install`）
- Windows：[Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) 与 WebView2 Runtime
- Linux：`libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf`

### 一键构建

在项目根目录执行：

```bash
./build.sh
```

脚本会自动安装依赖、编译并生成 **当前平台** 的安装包，然后复制到 **桌面**：

| 平台 | 产物 |
| --- | --- |
| macOS | `FPSnap_x.x.x_aarch64.dmg` / `_x64.dmg` |
| Windows | `FPSnap_x.x.x_x64-setup.exe`（NSIS）+ `.msi` |
| Linux | `.AppImage` + `.deb` |

常用参数：

```bash
./build.sh --target universal-apple-darwin   # macOS Intel + Apple Silicon 通用包
./build.sh --bundles dmg                     # 只生成指定类型
SKIP_DEPS=1 ./build.sh                       # 跳过 pnpm install
DESKTOP_DIR=/path ./build.sh                 # 指定产物输出目录
```

> Tauri 不支持在 macOS 上交叉编译 Windows 安装包（需要 MSVC 工具链），反之亦然。要同时获得两端安装包，请在对应系统上运行 `build.sh`，或推送 `v*` 标签使用附带的 GitHub Actions 工作流（`.github/workflows/release.yml`）自动构建两端并发布 Release。

### 手动命令

```bash
pnpm install          # 安装前端依赖
pnpm tauri dev        # 开发模式（热重载）
pnpm tauri build      # 打包 release，产物位于 src-tauri/target/release/bundle/
```

## 配置文件

所有设置（位置、大小、颜色、监控项、自启等）会实时保存到：

| 平台 | 路径 |
| --- | --- |
| macOS | `~/Library/Application Support/com.fpsnap.app/config.json` |
| Windows | `%APPDATA%\com.fpsnap.app\config.json` |
| Linux | `~/.config/com.fpsnap.app/config.json` |

删除该文件即可恢复全部默认设置。

## 已知限制

- **独占全屏**：DirectX 独占全屏（Windows）与 macOS 原生全屏空间中的游戏无法被任何外部悬浮窗覆盖；请使用「无边框窗口」或「窗口化」模式。
- **FPS 口径**：FPS 为显示器刷新帧率，而非读取游戏进程内部计数（这需要注入游戏进程，本项目不做）。在游戏运行时它等于游戏实际呈现帧率的上限。
- **显存**：macOS（Apple Silicon 统一内存）与部分 Linux 显卡驱动不提供独立显存数据，此时显示「统一内存 总量」或 N/A。
- **开机自启**：Windows 下通过注册表启动项实现，macOS 下为 LaunchAgent。

## 项目结构

```
fpsnap/
├── src/                  # 前端（Vite + TypeScript，无框架）
│   ├── main.ts           # 设置窗口
│   ├── updater.ts        # GitHub Release 更新检查与下载安装
│   ├── overlay.ts        # 悬浮窗（FPS 统计、拖动/缩放）
│   └── shared.ts         # 配置类型、数据格式化
├── src-tauri/
│   ├── src/
│   │   ├── lib.rs        # 命令、托盘、窗口管理、采样循环
│   │   ├── config.rs     # 配置持久化
│   │   ├── metrics.rs    # sysinfo 采集 CPU / 内存 / GPU
│   │   ├── fps.rs        # 原生帧率（macOS CVDisplayLink）
│   │   └── display.rs    # 显示器刷新率（系统 API）
│   ├── tauri.conf.json
│   └── capabilities/
├── docs/screenshot.png
├── scripts/gen_icons.py  # 生成应用图标（需 Python + Pillow：python3 scripts/gen_icons.py src-tauri/icons）
├── build.sh              # 一键打包并复制到桌面
└── .github/workflows/release.yml
```

## 参与贡献

欢迎提交 Issue 与 Pull Request：新监控项、样式预设、多语言、快捷键等都是很好的方向。

## 许可证

[MIT](LICENSE) © FPSnap contributors
