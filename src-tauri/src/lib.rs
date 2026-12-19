mod config;
mod display;
mod fps;
mod metrics;

use std::{
    path::Path,
    sync::Mutex,
    thread,
    time::Duration,
};

use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Runtime, State, WindowEvent,
};
use tauri_plugin_autostart::ManagerExt as AutostartManagerExt;

use config::Config;
use metrics::{Collector, Metrics};

const AUTOSTART_ARG: &str = "--autostart";

pub struct AppState {
    pub cfg: Mutex<Config>,
    pub edit_mode: Mutex<bool>,
    pub native_fps: bool,
}

#[derive(serde::Serialize)]
struct AppInfo {
    version: &'static str,
    /// true 表示由 Rust 侧原生测量 FPS 并通过 `fps` 事件推送
    native_fps: bool,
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
fn get_app_info(state: State<'_, AppState>) -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        native_fps: state.native_fps,
    }
}

#[tauri::command]
fn set_config<R: Runtime>(app: tauri::AppHandle<R>, state: State<'_, AppState>, config: Config) -> Result<()> {
    let mut cfg = config.sanitized();
    // 「恢复默认位置」：负坐标表示自动放到主显示器顶部正中间，解析后固化
    if cfg.x < 0 || cfg.y < 0 {
        place_top_center(&app, &mut cfg);
    }
    let prev_autostart = {
        let mut guard = state.cfg.lock().map_err(|e| e.to_string())?;
        let prev = guard.autostart;
        *guard = cfg.clone();
        prev
    };
    let editing = *state.edit_mode.lock().map_err(|e| e.to_string())?;
    apply_overlay(&app, &cfg, editing, false).map_err(|e| e.to_string())?;
    if prev_autostart != cfg.autostart {
        sync_autostart(&app, cfg.autostart)?;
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

fn persist<R: Runtime>(app: &tauri::AppHandle<R>, cfg: &Config) -> Result<()> {
    let dir = config_dir(app).map_err(|e| e.to_string())?;
    cfg.save(&dir)
}

fn sync_autostart<R: Runtime>(app: &tauri::AppHandle<R>, enable: bool) -> Result<()> {
    let mgr = app.autolaunch();
    if enable {
        mgr.enable().map_err(|e| e.to_string())
    } else {
        mgr.disable().map_err(|e| e.to_string())
    }
}

/// 把配置应用到悬浮窗窗口（位置 / 大小 / 置顶 / 鼠标穿透）。
/// `force` 为 true 时不比较当前值，直接设置（用于启动时窗口尚未显示的场景）。
fn apply_overlay<R: Runtime>(app: &tauri::AppHandle<R>, cfg: &Config, editing: bool, force: bool) -> tauri::Result<()> {
    let Some(w) = app.get_webview_window("overlay") else {
        return Ok(());
    };
    let scale = w.scale_factor().unwrap_or(1.0);

    // 先改尺寸再定位：macOS 调整尺寸时固定的是左下角，若后改尺寸顶边会偏移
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
    #[cfg(target_os = "macos")]
    activate_app(app);
}

/// 菜单栏应用（Accessory）不会自动激活；打开设置时切回常规策略并显式激活，窗口才能获得键盘焦点
#[cfg(target_os = "macos")]
fn activate_app<R: Runtime>(app: &tauri::AppHandle<R>) {
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
    let _ = app.run_on_main_thread(|| unsafe {
        use objc2::MainThreadMarker;
        use objc2_app_kit::NSApplication;
        let mtm = MainThreadMarker::new_unchecked();
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    });
}

#[cfg(target_os = "macos")]
fn set_menu_bar_only<R: Runtime>(app: &tauri::AppHandle<R>) {
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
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

fn build_tray<R: Runtime>(app: &tauri::AppHandle<R>) -> tauri::Result<()> {
    let toggle = MenuItem::with_id(app, "toggle", "显示 / 隐藏悬浮窗", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "打开设置…", true, None::<&str>)?;
    let update = MenuItem::with_id(app, "update", "检查更新…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出 FPSnap", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&toggle, &settings, &update, &PredefinedMenuItem::separator(app)?, &quit])?;

    let mut builder = TrayIconBuilder::with_id("main")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("FPSnap")
        .on_menu_event(|app, event| match event.id.as_ref() {
            "toggle" => toggle_overlay(app),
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

    // macOS 菜单栏使用单色模板图标，随系统明暗模式自动变色
    #[cfg(target_os = "macos")]
    match tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template.png")) {
        Ok(icon) => builder = builder.icon(icon).icon_as_template(true),
        Err(e) => eprintln!("加载托盘图标失败: {e}"),
    }
    #[cfg(not(target_os = "macos"))]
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

/// 原生帧率：每 500ms 推送一次最近 1 秒内的平均帧率
fn spawn_fps_broadcaster<R: Runtime>(app: tauri::AppHandle<R>) {
    use std::collections::VecDeque;
    use std::time::Instant;

    thread::spawn(move || {
        let mut samples: VecDeque<(Instant, u64)> = VecDeque::new();
        samples.push_back((Instant::now(), fps::frames()));
        loop {
            thread::sleep(Duration::from_millis(500));
            let now = Instant::now();
            samples.push_back((now, fps::frames()));
            while samples.len() > 2 && now.duration_since(samples[0].0).as_secs_f64() > 1.0 {
                samples.pop_front();
            }
            let (t0, f0) = samples[0];
            let secs = now.duration_since(t0).as_secs_f64();
            if secs > 0.2 {
                let hz = (fps::frames().saturating_sub(f0)) as f64 / secs;
                let _ = app.emit("fps", hz);
            }
        }
    });
}

fn is_autostart_launch() -> bool {
    std::env::args().any(|a| a == AUTOSTART_ARG)
}

// ---------------- 入口 ----------------

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // 尽早启动原生帧率计数（仅 macOS），供 webview 前端决定帧率来源
    let native_fps = fps::start();

    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![AUTOSTART_ARG]),
        ))
        .manage(AppState {
            cfg: Mutex::new(Config::default()),
            edit_mode: Mutex::new(false),
            native_fps,
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            get_overlay_visible,
            get_app_info,
            set_config,
            save_geometry,
            set_edit_mode,
            set_overlay_visible
        ])
        .setup(|app| {
            #[cfg(target_os = "macos")]
            {
                // 自启动时直接以菜单栏应用运行（无 Dock 图标）；手动启动时保留常规策略，
                // 系统会激活应用并让设置窗口获得焦点，关闭设置窗口后再切换为菜单栏应用
                if is_autostart_launch() {
                    set_menu_bar_only(app.handle());
                }
            }

            let handle = app.handle().clone();
            let dir = config_dir(&handle)?;
            let path: &Path = dir.as_path();
            let mut cfg = Config::load(path);

            // 以系统的真实自启状态为准（用户可能手动删除了登录项）
            if let Ok(real) = handle.autolaunch().is_enabled() {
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
            if app.state::<AppState>().native_fps {
                spawn_fps_broadcaster(handle.clone());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // 关闭设置窗口 = 最小化到托盘，而不是退出
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                    #[cfg(target_os = "macos")]
                    set_menu_bar_only(window.app_handle());
                }
            }
        });

    builder
        .run(tauri::generate_context!())
        .expect("error while running FPSnap");
}
