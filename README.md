<p align="center">
  <img src="src-tauri/icons/256x256.png" alt="FPSnap 图标" width="112" />
</p>

<h1 align="center">FPSnap</h1>

<p align="center">
  <img src="https://img.shields.io/badge/License-MIT-green" alt="License" />
  <img src="https://img.shields.io/badge/Tauri-2-blue" alt="Tauri" />
  <img src="https://img.shields.io/badge/Platform-Windows-lightgrey" alt="Platform" />
</p>

**FPSnap** 是一款基于 [Tauri 2](https://tauri.app) 的 Windows 游戏内实时监控悬浮窗，常驻在所有窗口最上层，实时显示 **游戏真实 FPS、帧时间、CPU 占用、内存、GPU 占用 / 显存 / 温度、显示器分辨率与刷新率**，数值按负载自动变色。还内置 **Xbox 手柄控制鼠标**：不在游戏里时，手柄直接当鼠标 / 键盘用，切进游戏自动停。无广告、无后台服务、体积小，开源免费。

> 悬浮窗始终置顶、默认鼠标穿透（不会挡住游戏操作），可自由调整位置、大小、颜色与显示项，默认开机自启；手柄控制默认开启、键位开箱即用，可在设置或托盘里一键关闭。

## 功能特性

| 功能 | 说明 |
| --- | --- |
| 📊 多项监控 | 游戏真实 FPS、帧时间、CPU、内存、GPU 占用率、显存、GPU 温度、分辨率 —— 自由勾选、按需显示；GPU 占用率与 GPU 温度同时勾选时合并成一项 |
| 🎮 手柄控制鼠标 | Xbox 手柄在非游戏时充当鼠标 / 键盘（左摇杆移鼠标、A 左键、B 右键、右摇杆滚轮、X 回车、Y Win 键……），前台切到游戏或全屏窗口时自动暂停，默认开启、无需配置 |
| 🚦 数值分级着色 | 占用率、显存、温度、帧率按负载自动变黄 / 变红，一眼看出瓶颈；正常时沿用自定义文字颜色 |
| ↔️ 横向 / 纵向排列 | 所有参数排成一排文字（默认），或每项一行纵向排列；切换后悬浮窗自动贴合内容尺寸 |
| 📝 简单 / 详细显示 | 简单模式用短标签直接列出参数（`FPS 120 · GPU 25% 62°C · VRAM 6.2GB/16GB`，默认）；详细模式显示完整名称与单位 |
| 🖥 常驻置顶 | 悬浮窗永远在最上层，适合无边框窗口化游戏 |
| 🖱 鼠标穿透 | 默认点击穿透，玩游戏时完全不影响操作；可一键进入「调整模式」拖动 / 缩放 |
| 🎨 外观自定义 | 字体大小、文字颜色、背景颜色与不透明度、圆角、内边距、对齐方式 |
| 🚀 开机自启 | 默认开启开机自动启动，登录后仅在托盘静默运行（通过任务计划程序提权，不弹 UAC）；可在设置里关闭 |
| 🧩 托盘控制 | 左键托盘图标快速显示 / 隐藏悬浮窗，右键打开设置、检查更新或退出 |
| 🔄 检查更新 | 启动后静默检查 GitHub Release 新版本，一键下载安装包并打开 |
| 🔋 轻量 | Rust + 系统 WebView2，无 Electron；后台仅一个低频采样线程 |
| 💻 平台 | Windows 10/11 (x64) |

## 截图

![FPSnap 设置窗口与悬浮窗](docs/screenshot.png)

> 上：设置窗口（「悬浮窗监控」标签页：外观 / 排列方式 / 实时预览，顶部可切换到「手柄控制鼠标」标签页）；下：置顶悬浮窗（绿色等宽字、半透明黑底、鼠标穿透）。

## 安装

在 [Releases](../../releases) 下载：

- `FPSnap_x.x.x_x64-setup.exe` —— NSIS 安装包（推荐，按当前用户安装）
- `FPSnap_x.x.x_x64_en-US.msi` —— MSI 安装包

首次安装若系统缺少 WebView2 Runtime，安装包会自动引导下载安装。

## 使用说明

启动后悬浮窗默认出现在 **主显示器顶部正中间**，以横向一排、简单模式显示默认参数；系统托盘中会出现 FPSnap 图标。

- **管理员权限**：读取游戏真实帧率需要管理员权限，手动启动时应用会自动请求 UAC 提权，请点击「是」。
- **打开设置**：点击托盘图标右键 → 「打开设置…」（关闭设置窗口只会最小化到托盘，不会退出）。设置页顶部有两个标签页：**「悬浮窗监控」**（外观、监控项、系统）和 **「手柄控制鼠标」**
- **排列方式 / 显示模式**：设置 → 「悬浮窗监控」→ 「排列方式」选择横向（一排）或纵向（每项一行），「显示模式」选择简单（短标签）或详细（完整名称）。切换后悬浮窗会自动贴合内容尺寸并保持居中 / 对齐位置，「恢复默认位置」可随时回到顶部正中间
- **调整位置 / 大小**：设置 → 「悬浮窗监控」→ 「调整位置 / 大小」，悬浮窗会显示虚线边框：
  - 按住拖动移动，右下角拉伸大小，`Esc` / ✕ / 再次点击按钮退出调整模式
  - 也可以直接在设置中输入精确的 X / Y / 宽度 / 高度（逻辑像素）
- **背景透明度**：设置 → 「悬浮窗监控」→ 「背景不透明度」可调 0%–100%（默认 35%，0% 为完全透明）
- **显示 / 隐藏悬浮窗**：左键点击托盘图标，或设置页右上角按钮
- **开机自启**：首次运行时自动开启；可在设置 → 「悬浮窗监控」→ 「系统」取消勾选「开机自动启动」
- **手柄控制鼠标**：默认开启，插上 Xbox 手柄即可用（详见下文「手柄控制鼠标」）；设置 → 「手柄控制鼠标」标签页或托盘右键 → 「手柄控制鼠标」可一键关闭
- **检查更新**：设置页顶部「检查更新」，或托盘右键 → 「检查更新…」。有新版本时按钮变为「↓ 下载 vX.Y.Z」，点击后下载到系统「下载」目录并自动运行安装程序。检查来源为 GitHub 最新 Release（`src/updater.ts` 中的 `APP_REPO`，fork 后请改为自己的仓库地址）
- **退出**：托盘右键 → 「退出 FPSnap」

### 监控项说明

| 项目 | 含义 |
| --- | --- |
| **FPS** | 通过 PresentMon（ETW）读取**进程实际 Present 的帧率**，与游戏内实测帧率一致。无游戏数据或未获管理员权限时显示 `--`，不会把屏幕刷新率误当帧率 |
| **帧时间** | 每帧平均耗时（ms），1000 / FPS，可用来观察卡顿与抖动 |
| **CPU** | 系统 CPU 总占用率 |
| **内存** | 物理内存已用 / 总量 |
| **GPU 占用率** | 当前正在使用的那块显卡的占用率（自动选择，无需手动挑显卡） |
| **显存** | 显卡显存已用 / 总量 |
| **GPU 温度** | 显卡核心温度（°C）；NVIDIA 显卡通过 `nvidia-smi` 读取，其他显卡可能不可用 |
| **分辨率** | 悬浮窗所在显示器的物理分辨率与刷新率 |

### 数值分级着色

数值会按负载自动变色，方便一眼看出瓶颈：正常时沿用你设置的文字颜色，偏高变黄、过高变红。

| 类型 | 正常 | 黄色 | 红色 |
| --- | --- | --- | --- |
| CPU / GPU 占用率、内存占用 | < 75% | 75% – 95% | ≥ 95% |
| 显存占用 | < 85% | 85% – 95% | ≥ 95% |
| GPU 温度 | < 82°C | 82°C – 90°C | ≥ 90°C |
| FPS | ≥ 60 | 30 – 60 | < 30 |

帧时间与 FPS 反向着色（16.7ms 及以下正常，33.3ms 及以上为红）。分辨率没有负载含义，不着色。

GPU 占用率与 GPU 温度同时勾选时合并成一项显示（`GPU 98% 72°C`），**两段各着各的色**：占用率按负载算，温度按上面的温度阈值算，互不影响（所以满载 99% 变红时，72°C 依然是正常色）。

### 手柄控制鼠标

![FPSnap 手柄控制鼠标设置](docs/screenshot-gamepad.png)

插上 Xbox 手柄（USB、Xbox 无线适配器或蓝牙，走系统 XInput 驱动）后，不在游戏里时手柄就是一套鼠标 / 键盘，默认开启、默认键位：

| 手柄 | 作用 | 手柄 | 作用 |
| --- | --- | --- | --- |
| 左摇杆 | 移动鼠标（推得越多越快；按住 LT 精细慢速，按住 RT 加速） | 右摇杆 | 滚轮：上下滚动 / 左右横向滚动 |
| **A** | **鼠标左键** | **B** | **鼠标右键** |
| X | 回车 | Y | Win 键（打开开始菜单） |
| LB / RB | 浏览器后退 / 前进（鼠标侧键） | 按下左摇杆 | 鼠标中键 |
| 十字键 | 方向键（按住连发） | Back + Start 长按 1 秒 | 临时开 / 关手柄控制（手柄会震动一下作为反馈）。Back / Start 就是 Xbox 键左右两侧的两个小键（新手柄上叫 View / Menu） |

**什么时候暂停**（鼠标交还给游戏，切回桌面 / 普通窗口后自动恢复）：

1. **游戏名单**：前台程序路径命中设置 → 「手柄控制鼠标」标签页 → 「游戏名单」中的任一项时暂停。最省事的做法：点「**添加当前游戏**」，然后在 8 秒内切到游戏窗口，FPSnap 会自动记下它的 exe 路径（终端、资源管理器等系统窗口会自动跳过，所以从命令行启动游戏也没问题）；也可以手动填 exe 名（如 `game.exe`）、完整路径或目录
2. **全屏窗口**（默认开，可关闭）：前台窗口铺满整个显示器（独占全屏、无边框全屏、浏览器 F11 等；普通程序的最大化窗口不算）时暂停
3. **总开关**：设置页的「启用手柄控制鼠标」或托盘右键 → 「手柄控制鼠标」，关闭后手柄完全不动鼠标

Back + Start 长按是**临时**手动开关，优先级高于上面三条（例如想在游戏启动器里用手柄点几下，长按一下即可强制开启），重启应用后恢复为设置里的值。设置页顶部会实时显示手柄状态：已连接 / 控制中 / 因哪个原因暂停。

> 仅支持 XInput 协议的手柄（Xbox 系列及大多数第三方 PC 手柄）。DualSense / Switch Pro 等需要先通过 Steam Input 等工具模拟成 XInput。

## 从源码构建

### 环境要求

- [Node.js](https://nodejs.org) 18+ 与 [pnpm](https://pnpm.io) 10（`npm i -g pnpm` 或 `corepack enable`）
- [Rust](https://rustup.rs) 稳定版工具链
- [Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) 与 WebView2 Runtime

### 一键构建

在项目根目录的 Git Bash 中执行：

```bash
./build.sh
```

脚本会自动安装依赖、下载 PresentMon、编译并生成安装包，然后复制到 **桌面**：

- `FPSnap_x.x.x_x64-setup.exe`（NSIS）
- `FPSnap_x.x.x_x64_en-US.msi`（MSI）

常用参数：

```bash
./build.sh --bundles nsis      # 只生成指定类型
SKIP_DEPS=1 ./build.sh         # 跳过 pnpm install
DESKTOP_DIR=/path ./build.sh   # 指定产物输出目录
```

> 推送 `v*` 标签会触发 GitHub Actions 工作流（`.github/workflows/release.yml`）自动构建 Windows 安装包并发布 Release。

### 手动命令

```bash
pnpm install             # 安装前端依赖
pnpm tauri dev           # 开发模式（热重载；读取帧率需管理员权限，建议在管理员终端运行）
pnpm tauri build         # 打包 release，产物位于 src-tauri/target/release/bundle/
```

> 首次构建会自动下载并校验 PresentMon 2.6.1 到 `src-tauri/binaries/`（可用 `node scripts/fetch-presentmon.mjs` 手动执行）。

## 配置文件

所有设置（位置、大小、颜色、监控项、自启等）会实时保存到：

`%APPDATA%\com.fpsnap.app\config.json`

删除该文件即可恢复全部默认设置。

## 已知限制

- **独占全屏**：DirectX 独占全屏游戏无法被任何外部悬浮窗覆盖；请使用「无边框窗口」或「窗口化」模式。
- **FPS 口径**：通过捆绑的 [PresentMon](https://github.com/GameTechDev/PresentMon)（MIT License，见 `THIRD_PARTY_NOTICES.md`）经 ETW 读取前台游戏进程的实际呈现帧率，需要管理员权限；切到桌面或普通应用时显示 `--`。
- **开机自启**：首次运行自动开启，通过任务计划程序以最高权限启动（避免登录时弹出 UAC）；关闭自启会删除该计划任务，并清理旧版本的注册表启动项。
- **手柄控制鼠标**：只识别 XInput 协议手柄（Xbox 系列及大多数第三方 PC 手柄），DualSense / Switch Pro 需先通过 Steam Input 等模拟成 XInput；「游戏中」靠游戏名单 + 全屏窗口两条规则判断，没有名单的全屏游戏会被全屏规则拦住，窗口化的小众游戏请把 exe 加进名单。

## 项目结构

```
fpsnap/
├── src/                  # 前端（Vite + TypeScript，无框架）
│   ├── main.ts           # 设置窗口
│   ├── updater.ts        # GitHub Release 更新检查与下载安装
│   ├── overlay.ts        # 悬浮窗（拖动 / 缩放 / 自动贴合）
│   └── shared.ts         # 配置类型、数据格式化、帧率事件订阅
├── src-tauri/
│   ├── src/
│   │   ├── lib.rs        # 命令、托盘、窗口管理、采样循环
│   │   ├── config.rs     # 配置持久化
│   │   ├── metrics.rs    # sysinfo 采集 CPU / 内存 / GPU
│   │   ├── fps_win.rs    # 真实游戏帧率（PresentMon / ETW）
│   │   ├── gamepad.rs    # Xbox 手柄控制鼠标（XInput 轮询 + 前台 / 全屏判定 + 注入鼠标键盘）
│   │   ├── win_autostart.rs # 提权开机自启（任务计划程序）
│   │   └── display.rs    # 显示器刷新率（Win32 API）
│   ├── tauri.conf.json
│   ├── binaries/         # 构建时自动下载的 PresentMon（已忽略，不提交）
│   └── capabilities/
├── docs/screenshot.png        # 设置窗口（悬浮窗监控）与悬浮窗
├── docs/screenshot-gamepad.png # 设置窗口（手柄控制鼠标）
├── scripts/gen_icons.py  # 生成应用图标（需 Python + Pillow：python3 scripts/gen_icons.py src-tauri/icons）
├── scripts/fetch-presentmon.mjs # 构建时自动下载并校验 PresentMon
├── THIRD_PARTY_NOTICES.md
├── build.sh              # 一键打包并复制到桌面
└── .github/workflows/release.yml
```

## 参与贡献

欢迎提交 Issue 与 Pull Request：新监控项、样式预设、多语言、快捷键等都是很好的方向。

## 许可证

[MIT](LICENSE) © FPSnap contributors
