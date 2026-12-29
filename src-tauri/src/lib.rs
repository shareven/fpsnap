mod config;
mod display;
mod fps_win;
mod gamepad;
mod gpu;
mod metrics;
mod win_autostart;

use std::{
    path::Path,
    sync::Mutex,
    thread,
    time::Duration,
};

use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Runtime, State, WindowEvent,
};

use config::Config;
use metrics::{Collector, Metrics};

const AUTOSTART_ARG: &str = "--autostart";

pub struct AppState {
    pub cfg: Mutex<Config>,
    pub edit_mode: Mutex<bool>,
    /// 手柄线程维护的最新状态；其中 `manual` 是手柄上 Back + Start 的手动开关
    pub gamepad: Mutex<gamepad::GamepadStatus>,
    /// 托盘「手柄控制鼠标」勾选项，用于和设置页 / 手柄手动开关保持同步
    pub gamepad_menu: Mutex<Option<CheckMenuItem<tauri::Wry>>>,
    /// 「添加当前游戏」：Some(截止时间) 表示正在等用户切到目标程序，由手柄线程捕获并清空
    pub gamepad_capture: Mutex<Option<std::time::Instant>>,
}

/// 「添加当前游戏」最多等待多久
const GAME_CAPTURE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);

#[derive(serde::Serialize)]
struct AppInfo {
    version: &'static str,
}

type Result<T> = std::result::Result<T, String>;

// ---------------- 命令 ----------------

#[tauri::command]
fn get_config(state: State<'_, AppState>) -> Config {
    state.cfg.lock().map(|c| c.clone()).unwrap_or_default()
}

#[tauri::command]
fn get_overlay_visible(app: AppHandle) -> bool {
    app.get_webview_window("overlay")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(true)
}

#[tauri::command]
fn get_app_info() -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
    }
}

#[tauri::command]
fn get_gamepad_status(state: State<'_, AppState>) -> gamepad::GamepadStatus {
    state.gamepad.lock().map(|g| g.clone()).unwrap_or_default()
}

/// 「添加当前游戏」：开始等待用户切换到目标程序，之后由手柄线程捕获前台进程路径并写入游戏名单
#[tauri::command]
fn capture_foreground_game(state: State<'_, AppState>) -> Result<()> {
    if !cfg!(windows) {
        return Err("当前平台不支持手柄控制".into());
    }
    *state.gamepad_capture.lock().map_err(|e| e.to_string())? =
        Some(std::time::Instant::now() + GAME_CAPTURE_TIMEOUT);
    Ok(())
}

#[tauri::command]
fn set_config<R: Runtime>(app: tauri::AppHandle<R>, state: State<'_, AppState>, config: Config) -> Result<()> {
    let mut cfg = config.sanitized();
    // 「恢复默认位置」：负坐标表示自动放到主显示器顶部正中间，解析后固化
    if cfg.x < 0 || cfg.y < 0 {
        place_top_center(&app, &mut cfg);
    }
    let (prev_autostart, gamepad_switch_changed) = {
        let mut guard = state.cfg.lock().map_err(|e| e.to_string())?;
        let prev = guard.autostart;
        let changed = guard.gamepad_enabled != cfg.gamepad_enabled;
        *guard = cfg.clone();
        (prev, changed)
    };
    // 设置页里改了手柄总开关：以这次显式操作为准，清掉手柄上的手动开关
    if gamepad_switch_changed {
        if let Ok(mut g) = state.gamepad.lock() {
            g.manual = None;
        }
    }
    sync_gamepad_menu(&app, cfg.gamepad_enabled);
    let editing = *state.edit_mode.lock().map_err(|e| e.to_string())?;
    apply_overlay(&app, &cfg, editing, false).map_err(|e| e.to_string())?;
    if prev_autostart != cfg.autostart {
        sync_autostart(cfg.autostart)?;
    }
    persist(&app, &cfg)?;
    let _ = app.emit("config-changed", cfg);
    Ok(())
}

/// 悬浮窗被拖动 / 缩放后由前端回写几何信息（逻辑像素）
#[tauri::command]
fn save_geometry<R: Runtime>(app: tauri::AppHandle<R>, state: State<'_, AppState>, x: i32, y: i32, width: u32, height: u32) -> Result<()> {
    let cfg = {
        let mut guard = state.cfg.lock().map_err(|e| e.to_string())?;
        guard.x = x;
        guard.y = y;
        guard.width = width.max(80);
        guard.height = height.max(40);
        guard.clone()
    };
    persist(&app, &cfg)?;
    let _ = app.emit("config-changed", cfg);
    Ok(())
}

/// 编辑模式：临时关闭鼠标穿透，让用户拖动 / 缩放悬浮窗
#[tauri::command]
fn set_edit_mode<R: Runtime>(app: tauri::AppHandle<R>, state: State<'_, AppState>, enabled: bool) -> Result<()> {
    let cfg = state.cfg.lock().map_err(|e| e.to_string())?.clone();
    *state.edit_mode.lock().map_err(|e| e.to_string())? = enabled;
    apply_overlay(&app, &cfg, enabled, false).map_err(|e| e.to_string())?;
    let _ = app.emit("edit-mode", enabled);
    if enabled {
        if let Some(w) = app.get_webview_window("overlay") {
            let _ = w.show();
            let _ = w.set_focus();
        }
    }
    Ok(())
}

#[tauri::command]
fn set_overlay_visible<R: Runtime>(app: tauri::AppHandle<R>, visible: bool) -> Result<()> {
    if let Some(w) = app.get_webview_window("overlay") {
        if visible {
            w.show().map_err(|e| e.to_string())?;
        } else {
            w.hide().map_err(|e| e.to_string())?;
        }
    }
    let _ = app.emit("overlay-visibility", visible);
    Ok(())
}

// ---------------- 内部逻辑 ----------------

fn config_dir<R: Runtime>(app: &tauri::AppHandle<R>) -> std::result::Result<std::path::PathBuf, tauri::Error> {
    app.path().app_config_dir()
}

pub(crate) fn persist<R: Runtime>(app: &tauri::AppHandle<R>, cfg: &Config) -> Result<()> {
    let dir = config_dir(app).map_err(|e| e.to_string())?;
    cfg.save(&dir)
}

fn sync_autostart(enable: bool) -> Result<()> {
    win_autostart::set(enable)
}

/// 托盘菜单「手柄控制鼠标」勾选状态跟随总开关
fn sync_gamepad_menu<R: Runtime>(app: &tauri::AppHandle<R>, enabled: bool) {
    let item = app
        .state::<AppState>()
        .gamepad_menu
        .lock()
        .ok()
        .and_then(|g| g.clone());
    if let Some(item) = item {
        let _ = item.set_checked(enabled);
    }
}

/// 托盘菜单切换手柄控制：直接改总开关并持久化；手动开关随之清空，以这次显式操作为准
fn set_gamepad_enabled<R: Runtime>(app: &tauri::AppHandle<R>, enabled: bool) {
    let state = app.state::<AppState>();
    let cfg = {
        let Ok(mut guard) = state.cfg.lock() else {
            return;
        };
        guard.gamepad_enabled = enabled;
        guard.clone()
    };
    if let Ok(mut g) = state.gamepad.lock() {
        g.manual = None;
    }
    sync_gamepad_menu(app, enabled);
    let _ = persist(app, &cfg);
    let _ = app.emit("config-changed", cfg);
}

/// 把配置应用到悬浮窗窗口（位置 / 大小 / 置顶 / 鼠标穿透）。
/// `force` 为 true 时不比较当前值，直接设置（用于启动时窗口尚未显示的场景）。
fn apply_overlay<R: Runtime>(app: &tauri::AppHandle<R>, cfg: &Config, editing: bool, force: bool) -> tauri::Result<()> {
    let Some(w) = app.get_webview_window("overlay") else {
        return Ok(());
    };
    let scale = w.scale_factor().unwrap_or(1.0);

    // 先改尺寸再定位，避免尺寸变化影响最终位置
    let need_resize = force
        || w.outer_size().map(|s| {
            let l = s.to_logical::<f64>(scale);
            (l.width - cfg.width as f64).abs() > 0.6 || (l.height - cfg.height as f64).abs() > 0.6
        }).unwrap_or(true);
    if need_resize {
        w.set_size(LogicalSize::new(cfg.width as f64, cfg.height as f64))?;
    }

    if cfg.x >= 0 && cfg.y >= 0 {
        let need_move = force
            || w.outer_position().map(|p| {
                let l = p.to_logical::<f64>(scale);
                (l.x - cfg.x as f64).abs() > 0.6 || (l.y - cfg.y as f64).abs() > 0.6
            }).unwrap_or(true);
        if need_move {
            w.set_position(LogicalPosition::new(cfg.x as f64, cfg.y as f64))?;
        }
    }

    w.set_always_on_top(cfg.always_on_top)?;
    w.set_ignore_cursor_events(cfg.click_through && !editing)?;
    Ok(())
}

/// 首次运行：把悬浮窗放到主显示器顶部正中间
fn place_top_center<R: Runtime>(app: &tauri::AppHandle<R>, cfg: &mut Config) {
    let monitor = app
        .primary_monitor()
        .ok()
        .flatten()
        .or_else(|| app.get_webview_window("overlay").and_then(|w| w.current_monitor().ok().flatten()));
    if let Some(m) = monitor {
        let scale = m.scale_factor();
        let size = m.size().to_logical::<i32>(scale);
        // 多显示器下坐标可能为负，需加上显示器原点
        let origin = m.position().to_logical::<i32>(scale);
        let margin = 16;
        cfg.x = origin.x + (size.width - cfg.width as i32).max(0) / 2;
        cfg.y = origin.y + margin;
    } else {
        cfg.x = 100;
        cfg.y = 100;
    }
}

fn show_main<R: Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn toggle_overlay<R: Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(w) = app.get_webview_window("overlay") {
        match w.is_visible() {
            Ok(true) => {
                let _ = w.hide();
                let _ = app.emit("overlay-visibility", false);
            }
            _ => {
                let _ = w.show();
                let _ = app.emit("overlay-visibility", true);
            }
        }
    }
}

fn build_tray(app: &tauri::AppHandle) -> tauri::Result<()> {
    let toggle = MenuItem::with_id(app, "toggle", "显示 / 隐藏悬浮窗", true, None::<&str>)?;
    let gamepad_enabled = app
        .state::<AppState>()
        .cfg
        .lock()
        .map(|c| c.gamepad_enabled)
        .unwrap_or(true);
    let gamepad = CheckMenuItem::with_id(app, "gamepad", "手柄控制鼠标", true, gamepad_enabled, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "打开设置…", true, None::<&str>)?;
    let update = MenuItem::with_id(app, "update", "检查更新…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出 FPSnap", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&toggle, &gamepad, &settings, &update, &PredefinedMenuItem::separator(app)?, &quit])?;
    if let Ok(mut slot) = app.state::<AppState>().gamepad_menu.lock() {
        *slot = Some(gamepad);
    }

    let mut builder = TrayIconBuilder::with_id("main")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("FPSnap")
        .on_menu_event(|app, event| match event.id.as_ref() {
            "toggle" => toggle_overlay(app),
            "gamepad" => {
                // 以配置里的值为准翻转，而不是菜单项当前的勾选状态（点击时系统已自动翻转过一次）
                let enabled = app
                    .state::<AppState>()
                    .cfg
                    .lock()
                    .map(|c| !c.gamepad_enabled)
                    .unwrap_or(true);
                set_gamepad_enabled(app, enabled);
            }
            "settings" => show_main(app),
            "update" => {
                show_main(app);
                let _ = app.emit("check-update", ());
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_overlay(tray.app_handle());
            }
        });

    match tauri::image::Image::from_bytes(include_bytes!("../icons/icon.png")) {
        Ok(icon) => builder = builder.icon(icon),
        Err(e) => eprintln!("加载托盘图标失败: {e}"),
    }
    builder.build(app)?;
    Ok(())
}

/// 后台线程：按配置间隔采样并广播到所有窗口
fn spawn_metrics_collector<R: Runtime>(app: tauri::AppHandle<R>) {
    thread::spawn(move || {
        let mut collector = Collector::new();
        let _ = collector.refresh(); // 预热，让下一次 CPU 采样有基准
        loop {
            let interval = app
                .state::<AppState>()
                .cfg
                .lock()
                .map(|c| c.interval_ms)
                .unwrap_or(1000)
                .clamp(500, 5000);
            thread::sleep(Duration::from_millis(interval));

            let mut m: Metrics = collector.refresh();
            let monitor = app
                .get_webview_window("overlay")
                .and_then(|w| w.current_monitor().ok().flatten())
                .or_else(|| app.primary_monitor().ok().flatten());
            if let Some(mon) = monitor {
                let size = mon.size();
                m.res_w = size.width;
                m.res_h = size.height;
                m.refresh = display::primary_refresh_rate();
                m.scale = mon.scale_factor();
            }
            let _ = app.emit("metrics", m);
        }
    });
}

fn is_autostart_launch() -> bool {
    std::env::args().any(|a| a == AUTOSTART_ARG)
}

// ---------------- 入口 ----------------

pub fn run() {
    // 读取真实游戏帧率需要 ETW 权限：未提权时请求以管理员身份重新启动自身。
    // 开机自启由任务计划程序以最高权限拉起，已是管理员，不会再次触发。
    if !std::env::args().any(|a| a == "--elevated")
        && !fps_win::is_elevated()
        && fps_win::relaunch_elevated()
    {
        std::process::exit(0);
    }

    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_fs::init())
        .manage(AppState {
            cfg: Mutex::new(Config::default()),
            edit_mode: Mutex::new(false),
            gamepad: Mutex::new(gamepad::initial_status()),
            gamepad_menu: Mutex::new(None),
            gamepad_capture: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            get_overlay_visible,
            get_app_info,
            get_gamepad_status,
            capture_foreground_game,
            set_config,
            save_geometry,
            set_edit_mode,
            set_overlay_visible
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let dir = config_dir(&handle)?;
            let path: &Path = dir.as_path();
            let mut cfg = Config::load(path);
            // 全新安装（还没有配置文件）时默认开启开机自启
            let first_run = !path.join("config.json").exists();

            // 以系统的真实自启状态为准（用户可能手动删除了计划任务）
            let task_enabled = win_autostart::is_enabled();
            let legacy_enabled = win_autostart::legacy_run_enabled();
            if task_enabled == Some(true) {
                cfg.autostart = true;
                if legacy_enabled {
                    win_autostart::clear_legacy_run();
                }
            } else if legacy_enabled && fps_win::is_elevated() && win_autostart::set(true).is_ok() {
                // 迁移旧版本的注册表启动项到提权计划任务
                cfg.autostart = win_autostart::is_enabled().unwrap_or(true);
            } else if first_run && fps_win::is_elevated() {
                // 首次运行：按默认值开启自启（创建计划任务需要管理员权限，此时已提权）
                cfg.autostart = win_autostart::set(true).is_ok();
            } else if let Some(real) = task_enabled {
                cfg.autostart = real;
            }

            if cfg.x < 0 || cfg.y < 0 {
                place_top_center(&handle, &mut cfg);
            }

            apply_overlay(&handle, &cfg, false, true)?;
            if let Some(w) = handle.get_webview_window("overlay") {
                w.show()?;
            }
            if !is_autostart_launch() {
                show_main(&handle);
            }

            let _ = cfg.save(path);
            *app.state::<AppState>().cfg.lock().map_err(|e| e.to_string())? = cfg;
            build_tray(&handle)?;
            spawn_metrics_collector(handle.clone());
            fps_win::spawn(handle.clone());
            gamepad::spawn(handle.clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            // 关闭设置窗口 = 最小化到托盘，而不是退出
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        });

    builder
        .run(tauri::generate_context!())
        .expect("error while running FPSnap");
}
