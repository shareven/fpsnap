//! Xbox 手柄控制鼠标：在非游戏场景下把手柄映射为鼠标 / 键盘，默认开启、键位开箱即用。
//!
//! 独立线程以约 125 Hz 轮询 XInput：
//!   - 左摇杆 = 移动鼠标（平方曲线，LT 按住减速、RT 按住加速）
//!   - 右摇杆 = 滚轮（上下 / 左右）
//!   - A = 左键，B = 右键，按下左摇杆 = 中键
//!   - X = 回车，Y = Win 键，十字键 = 方向键（支持连发）
//!   - LB / RB = 浏览器后退 / 前进（XBUTTON1 / XBUTTON2）
//!   - Back + Start 长按 1 秒 = 手动开 / 关手柄控制（优先于自动规则，手柄会震动一下作为反馈，重启后失效）
//!
//! 「游戏中」的判定（任一命中即暂停，前台切回桌面后自动恢复）：
//!   1. 前台进程 exe 路径命中设置里的「游戏名单」（与 AntiMicroX / DS4Windows 的做法一致）
//!   2. 前台窗口铺满所在显示器（可关闭）
//!
//! 只有 Windows 有实现，其他平台为空实现。

use serde::Serialize;
use tauri::{AppHandle, Runtime};

/// 给设置页显示的手柄状态，由手柄线程维护并推送到前端
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct GamepadStatus {
    /// 当前平台是否支持（仅 Windows）
    pub supported: bool,
    pub connected: bool,
    /// 设置里的总开关
    pub enabled: bool,
    /// 当前是否真的在注入鼠标 / 键盘
    pub active: bool,
    /// Back + Start 手动开关：None 表示跟随自动规则，Some(true / false) 为手动开 / 关
    pub manual: Option<bool>,
    /// 未生效原因：ok / disabled / game / fullscreen / no_device / unsupported
    pub reason: String,
    /// 附加信息，如命中的游戏名
    pub detail: String,
}

impl GamepadStatus {
    fn unsupported() -> Self {
        Self {
            supported: false,
            reason: "unsupported".into(),
            ..Default::default()
        }
    }
}

/// 启动手柄轮询线程
pub fn spawn<R: Runtime>(app: AppHandle<R>) {
    imp::spawn(app)
}

/// 线程启动前的初始状态
pub fn initial_status() -> GamepadStatus {
    if cfg!(windows) {
        GamepadStatus {
            supported: true,
            enabled: true,
            reason: "no_device".into(),
            ..Default::default()
        }
    } else {
        GamepadStatus::unsupported()
    }
}

/// 径向死区：把 -1..1 的摇杆输入在死区内归零，死区外重新拉伸到 0..1，方向保持不变
fn apply_deadzone(x: f64, y: f64, deadzone: f64) -> (f64, f64) {
    let mag = (x * x + y * y).sqrt().min(1.0);
    if mag <= deadzone || deadzone >= 1.0 {
        return (0.0, 0.0);
    }
    let scale = ((mag - deadzone) / (1.0 - deadzone)) / mag;
    (x * scale, y * scale)
}

fn normalize_path(p: &str) -> String {
    p.trim()
        .trim_matches('"')
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

/// 前台进程路径是否命中游戏名单。名单项可以只写 exe 名（如 `game.exe`，按文件名精确匹配），
/// 也可以写完整路径或目录（含分隔符时按子串匹配），均不区分大小写。返回命中的原始名单项。
pub fn match_game_list(foreground: &str, list: &[String]) -> Option<String> {
    let fg = normalize_path(foreground);
    if fg.is_empty() {
        return None;
    }
    let file_name = fg.rsplit('\\').next().unwrap_or(&fg);
    list.iter().find(|entry| {
        let e = normalize_path(entry);
        if e.is_empty() {
            false
        } else if e.contains('\\') {
            fg.contains(&e)
        } else {
            file_name == e
        }
    }).cloned()
}

/// 终端、资源管理器等系统程序不是游戏：「添加当前游戏」时跳过它们，
/// 这样从命令行启动游戏时记下的是游戏窗口而不是终端
pub(crate) fn is_shell_program(path: &str) -> bool {
    let normalized = normalize_path(path);
    let file_name = normalized.rsplit('\\').next().unwrap_or("");
    matches!(
        file_name,
        "explorer.exe"
            | "conhost.exe"
            | "openconsole.exe"
            | "windowsterminal.exe"
            | "cmd.exe"
            | "powershell.exe"
            | "pwsh.exe"
    )
}

#[cfg(windows)]
mod imp {
    use super::{
        apply_deadzone, is_shell_program, match_game_list, AppHandle, GamepadStatus, Runtime,
    };
    use crate::{config::Config, AppState};
    use std::thread;
    use std::time::{Duration, Instant};
    use tauri::{Emitter, Manager};
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{CloseHandle, HWND, POINT, RECT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS,
        KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
        MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN,
        MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT,
        MOUSE_EVENT_FLAGS, VK_DOWN, VK_LEFT, VK_LWIN, VK_RETURN, VK_RIGHT, VK_UP, VIRTUAL_KEY,
    };
    use windows::Win32::UI::Input::XboxController::{
        XInputGetState, XInputSetState, XINPUT_GAMEPAD, XINPUT_STATE, XINPUT_VIBRATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
        GetWindowThreadProcessId, IsZoomed, SetCursorPos, GWL_STYLE, WS_CAPTION,
    };

    const TICK: Duration = Duration::from_millis(8);
    /// 前台窗口 / 全屏状态的检查间隔
    const FG_CHECK_EVERY: Duration = Duration::from_millis(250);
    /// Back + Start 长按多久触发手动开关
    const TOGGLE_HOLD: Duration = Duration::from_millis(1000);
    /// 十字键连发：按住多久开始连发、连发间隔
    const KEY_REPEAT_DELAY: Duration = Duration::from_millis(350);
    const KEY_REPEAT_INTERVAL: Duration = Duration::from_millis(60);
    /// 灵敏度 1.0、摇杆满偏移时的鼠标速度（像素 / 秒）
    const BASE_SPEED_PX: f64 = 2200.0;
    /// 右摇杆满偏移时每秒滚动的格数
    const BASE_WHEEL_NOTCHES: f64 = 4.0;
    const WHEEL_DELTA: f64 = 120.0;
    /// XInput 最多支持 4 个手柄
    const MAX_PADS: u32 = 4;

    // XInput 按键位，取自 xinput.h。windows crate 0.62 里的 XINPUT_GAMEPAD_* 常量数值与头文件不一致，
    // 不能直接用。十字键的值不是独立位（左 = 0x3 同时包含上 / 下两位），所以判断时必须比较相等而不是按位与。
    const BTN_DPAD_UP: u16 = 0x0001;
    const BTN_DPAD_DOWN: u16 = 0x0002;
    const BTN_DPAD_LEFT: u16 = 0x0003;
    const BTN_DPAD_RIGHT: u16 = 0x0004;
    const BTN_START: u16 = 0x0008;
    const BTN_BACK: u16 = 0x0009;
    const BTN_L3: u16 = 0x000A;
    const BTN_LB: u16 = 0x0010;
    const BTN_RB: u16 = 0x0020;
    const BTN_A: u16 = 0x1000;
    const BTN_B: u16 = 0x2000;
    const BTN_X: u16 = 0x4000;
    const BTN_Y: u16 = 0x8000;

    /// 鼠标侧键标识（winuser.h 的 XBUTTON1 / XBUTTON2，windows crate 未提供）
    const XBUTTON1: u32 = 0x0001;
    const XBUTTON2: u32 = 0x0002;

    fn btn_down(buttons: u16, btn: u16) -> bool {
        buttons & btn == btn
    }

    pub fn spawn<R: Runtime>(app: AppHandle<R>) {
        thread::spawn(move || run(app));
    }

    /// 正在按下、尚未释放的输出，暂停时统一释放，避免出现「按住不放」的鼠标键 / 按键
    #[derive(Default)]
    struct Output {
        /// 鼠标移动的亚像素累积
        fx: f64,
        fy: f64,
        /// 滚轮累积（格 × 120）
        wheel_v: f64,
        wheel_h: f64,
        /// 当前按下的鼠标键 flags（LEFTDOWN / RIGHTDOWN / MIDDLEDOWN / XDOWN）
        mouse_down: u32,
        /// XDOWN 按的是哪个侧键
        x_down: u32,
        /// 当前按下的虚拟键
        keys_down: Vec<u16>,
        /// 当前按住的十字键方向（用于连发）
        arrow: Option<u16>,
        arrow_since: Option<Instant>,
        arrow_repeat_at: Option<Instant>,
    }

    impl Output {
        fn mouse(&mut self, flags: u32, data: u32) {
            send(&[mouse_input(flags, data)]);
        }

        /// 处理一个手柄按键 → 鼠标键的按下 / 松开
        fn mouse_button(&mut self, pressed: u16, released: u16, btn: u16, down: u32, up: u32, data: u32) {
            if btn_down(pressed, btn) {
                self.mouse(down, data);
                self.mouse_down |= down;
                if down == MOUSEEVENTF_XDOWN.0 {
                    self.x_down = data;
                }
            }
            if btn_down(released, btn) {
                self.mouse(up, data);
                self.mouse_down &= !down;
                if down == MOUSEEVENTF_XDOWN.0 {
                    self.x_down = 0;
                }
            }
        }

        fn key(&mut self, vk: u16, up: bool, extended: bool) {
            send(&[key_input(vk, up, extended)]);
        }

        /// 处理一个手柄按键 → 键盘键的按下 / 松开
        fn key_button(&mut self, pressed: u16, released: u16, btn: u16, vk: u16, extended: bool) {
            if btn_down(pressed, btn) {
                self.key(vk, false, extended);
                self.keys_down.push(vk);
            }
            if btn_down(released, btn) {
                self.key(vk, true, extended);
                self.keys_down.retain(|k| *k != vk);
            }
        }

        /// 十字键 → 方向键，按住时模拟键盘自动重复
        fn arrows(&mut self, buttons: u16, now: Instant) {
            let current = if btn_down(buttons, BTN_DPAD_UP) {
                Some(VK_UP.0)
            } else if btn_down(buttons, BTN_DPAD_DOWN) {
                Some(VK_DOWN.0)
            } else if btn_down(buttons, BTN_DPAD_LEFT) {
                Some(VK_LEFT.0)
            } else if btn_down(buttons, BTN_DPAD_RIGHT) {
                Some(VK_RIGHT.0)
            } else {
                None
            };
            if current != self.arrow {
                if let Some(old) = self.arrow.take() {
                    self.key(old, true, true);
                    self.keys_down.retain(|k| *k != old);
                }
                self.arrow = current;
                self.arrow_since = current.map(|_| now);
                self.arrow_repeat_at = None;
                if let Some(vk) = current {
                    self.key(vk, false, true);
                    self.keys_down.push(vk);
                }
                return;
            }
            let Some(vk) = self.arrow else { return };
            let since = self.arrow_since.unwrap_or(now);
            if now - since >= KEY_REPEAT_DELAY && now >= self.arrow_repeat_at.unwrap_or(now) {
                // 系统对注入的按键不会自动重复，这里手动补一对按下 / 松开
                self.key(vk, true, true);
                self.key(vk, false, true);
                self.arrow_repeat_at = Some(now + KEY_REPEAT_INTERVAL);
            }
        }

        /// 左摇杆 → 鼠标移动；LT 按住最多减速 70%，RT 按住最多加速一倍
        fn move_cursor(&mut self, pad: &XINPUT_GAMEPAD, dt: f64, sensitivity: f64, deadzone: f64) {
            let (x, y) = apply_deadzone(
                f64::from(pad.sThumbLX) / 32767.0,
                f64::from(pad.sThumbLY) / 32767.0,
                deadzone,
            );
            if x == 0.0 && y == 0.0 {
                self.fx = 0.0;
                self.fy = 0.0;
                return;
            }
            let lt = f64::from(pad.bLeftTrigger) / 255.0;
            let rt = f64::from(pad.bRightTrigger) / 255.0;
            let speed = BASE_SPEED_PX * sensitivity * (1.0 + rt) * (1.0 - 0.7 * lt);
            // 平方曲线：小偏移更精细，大偏移更快；手柄 Y 轴向上为正，屏幕 Y 向下为正
            self.fx += x * x.abs() * speed * dt;
            self.fy -= y * y.abs() * speed * dt;
            let ix = self.fx.trunc() as i32;
            let iy = self.fy.trunc() as i32;
            if ix == 0 && iy == 0 {
                return;
            }
            self.fx -= f64::from(ix);
            self.fy -= f64::from(iy);
            let mut pos = POINT { x: 0, y: 0 };
            if unsafe { GetCursorPos(&mut pos) }.is_ok() {
                unsafe {
                    let _ = SetCursorPos(pos.x + ix, pos.y + iy);
                }
            }
        }

        /// 右摇杆 → 滚轮，满偏移每秒 4 格，按格发送以兼容所有程序
        fn scroll(&mut self, pad: &XINPUT_GAMEPAD, dt: f64, sensitivity: f64, deadzone: f64) {
            let (x, y) = apply_deadzone(
                f64::from(pad.sThumbRX) / 32767.0,
                f64::from(pad.sThumbRY) / 32767.0,
                deadzone,
            );
            self.wheel_v += y * BASE_WHEEL_NOTCHES * sensitivity * dt * WHEEL_DELTA;
            self.wheel_h += x * BASE_WHEEL_NOTCHES * sensitivity * dt * WHEEL_DELTA;
            let notches_v = (self.wheel_v / WHEEL_DELTA).trunc() as i32;
            let notches_h = (self.wheel_h / WHEEL_DELTA).trunc() as i32;
            self.wheel_v -= f64::from(notches_v) * WHEEL_DELTA;
            self.wheel_h -= f64::from(notches_h) * WHEEL_DELTA;
            if notches_v != 0 {
                // 每格单独发一条 120，兼容所有程序；delta 是有符号数，经 mouseData 的 u32 透传
                let per = (WHEEL_DELTA as i32 * notches_v.signum()) as u32;
                for _ in 0..notches_v.unsigned_abs() {
                    self.mouse(MOUSEEVENTF_WHEEL.0, per);
                }
            }
            if notches_h != 0 {
                let per = (WHEEL_DELTA as i32 * notches_h.signum()) as u32;
                for _ in 0..notches_h.unsigned_abs() {
                    self.mouse(MOUSEEVENTF_HWHEEL.0, per);
                }
            }
        }

        /// 暂停 / 断开时释放所有还按着的鼠标键与键盘键
        fn release_all(&mut self) {
            for (down, up) in [
                (MOUSEEVENTF_LEFTDOWN.0, MOUSEEVENTF_LEFTUP.0),
                (MOUSEEVENTF_RIGHTDOWN.0, MOUSEEVENTF_RIGHTUP.0),
                (MOUSEEVENTF_MIDDLEDOWN.0, MOUSEEVENTF_MIDDLEUP.0),
            ] {
                if self.mouse_down & down != 0 {
                    self.mouse(up, 0);
                }
            }
            if self.mouse_down & MOUSEEVENTF_XDOWN.0 != 0 {
                self.mouse(MOUSEEVENTF_XUP.0, self.x_down);
            }
            let keys = std::mem::take(&mut self.keys_down);
            for vk in keys {
                self.key(vk, true, is_arrow(vk));
            }
            self.mouse_down = 0;
            self.x_down = 0;
            self.arrow = None;
            self.arrow_since = None;
            self.arrow_repeat_at = None;
            self.fx = 0.0;
            self.fy = 0.0;
            self.wheel_v = 0.0;
            self.wheel_h = 0.0;
        }
    }

    fn is_arrow(vk: u16) -> bool {
        matches!(vk, v if v == VK_UP.0 || v == VK_DOWN.0 || v == VK_LEFT.0 || v == VK_RIGHT.0)
    }

    // ---------------- 注入输入 ----------------

    fn send(inputs: &[INPUT]) {
        unsafe {
            SendInput(inputs, std::mem::size_of::<INPUT>() as i32);
        }
    }

    fn mouse_input(flags: u32, data: u32) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: data,
                    dwFlags: MOUSE_EVENT_FLAGS(flags),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn key_input(vk: u16, up: bool, extended: bool) -> INPUT {
        let mut flags = 0u32;
        if up {
            flags |= KEYEVENTF_KEYUP.0;
        }
        if extended {
            flags |= KEYEVENTF_EXTENDEDKEY.0;
        }
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: 0,
                    dwFlags: KEYBD_EVENT_FLAGS(flags),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    /// 读取第一个已连接的手柄，返回状态与序号（0 起）
    fn read_pad() -> Option<(XINPUT_STATE, u32)> {
        for idx in 0..MAX_PADS {
            // XINPUT_STATE 是纯 POD，直接清零即可
            let mut state: XINPUT_STATE = unsafe { std::mem::zeroed() };
            let rc = unsafe { XInputGetState(idx, &mut state) };
            if rc == 0 {
                return Some((state, idx));
            }
        }
        None
    }

    fn rumble(idx: u32, left: u16, right: u16) {
        let vibration = XINPUT_VIBRATION {
            wLeftMotorSpeed: left,
            wRightMotorSpeed: right,
        };
        unsafe {
            XInputSetState(idx, &vibration);
        }
    }

    /// 手动开关生效时满功率震两下（各 180 ms），比震一下更容易察觉
    fn queue_rumble_twice(queue: &mut Vec<(Instant, u32, u16)>, idx: u32, now: Instant) {
        const ON: Duration = Duration::from_millis(180);
        const GAP: Duration = Duration::from_millis(80);
        queue.push((now, idx, u16::MAX));
        queue.push((now + ON, idx, 0));
        queue.push((now + ON + GAP, idx, u16::MAX));
        queue.push((now + ON + GAP + ON, idx, 0));
    }

    // ---------------- 前台窗口 ----------------

    struct Foreground {
        hwnd: HWND,
        pid: u32,
        path: String,
        path_at: Option<Instant>,
        fullscreen: bool,
    }

    impl Foreground {
        fn new() -> Self {
            Self {
                hwnd: HWND::default(),
                pid: 0,
                path: String::new(),
                path_at: None,
                fullscreen: false,
            }
        }

        /// 刷新前台窗口信息：窗口变了才重新取 PID，PID 可能被复用所以路径每 10 秒重解析一次
        fn refresh(&mut self) {
            let hwnd = unsafe { GetForegroundWindow() };
            if hwnd.0 != self.hwnd.0 {
                self.hwnd = hwnd;
                self.pid = 0;
                self.path.clear();
                self.path_at = None;
                if !hwnd.0.is_null() {
                    let mut pid = 0u32;
                    unsafe {
                        GetWindowThreadProcessId(hwnd, Some(&mut pid));
                    }
                    self.pid = pid;
                }
            }
            let stale = self
                .path_at
                .map(|t| t.elapsed() > Duration::from_secs(10))
                .unwrap_or(true);
            if stale && self.pid != 0 {
                if let Some(p) = process_path(self.pid) {
                    self.path = p;
                }
                self.path_at = Some(Instant::now());
            }
            self.fullscreen = !hwnd.0.is_null() && is_fullscreen(hwnd);
        }
    }

    fn process_path(pid: u32) -> Option<String> {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = unsafe {
            QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
        }
        .is_ok();
        unsafe {
            let _ = CloseHandle(handle);
        }
        if ok {
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        } else {
            None
        }
    }

    /// 窗口是否铺满所在显示器（独占全屏、无边框全屏、浏览器 F11 等）。
    /// 桌面（Progman / WorkerW）本身也是全屏尺寸，必须排除，否则回到桌面时手柄会一直暂停。
    /// 带标题栏的最大化普通窗口（终端、资源管理器等，任务栏自动隐藏时也会铺满屏幕）同样不算。
    fn is_fullscreen(hwnd: HWND) -> bool {
        let mut class = [0u16; 64];
        let n = unsafe { GetClassNameW(hwnd, &mut class) };
        if n > 0 {
            let class = String::from_utf16_lossy(&class[..n as usize]);
            if matches!(
                class.as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            ) {
                return false;
            }
        }
        if unsafe { IsZoomed(hwnd) }.as_bool() {
            let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
            if style & WS_CAPTION.0 != 0 {
                return false;
            }
        }
        let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() || rect.right <= rect.left {
            return false;
        }
        let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        if monitor.0.is_null() {
            return false;
        }
        let zero = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            rcMonitor: zero,
            rcWork: zero,
            dwFlags: 0,
        };
        if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            return false;
        }
        let m = info.rcMonitor;
        let near = |a: i32, b: i32| (a - b).abs() <= 2;
        near(rect.left, m.left)
            && near(rect.top, m.top)
            && near(rect.right, m.right)
            && near(rect.bottom, m.bottom)
    }

    // ---------------- 主循环 ----------------

    fn toggle_manual<R: Runtime>(app: &AppHandle<R>) {
        // 切到当前状态的反面：被自动规则暂停时也能用手动方式强制开启
        if let Ok(mut status) = app.state::<AppState>().gamepad.lock() {
            status.manual = Some(!status.active);
        }
    }

    /// 把捕获到的前台程序路径写进游戏名单并持久化；已在名单里则不重复添加
    fn add_game_to_config<R: Runtime>(app: &AppHandle<R>, path: &str) -> Option<Config> {
        let state = app.state::<AppState>();
        let cfg = {
            let Ok(mut guard) = state.cfg.lock() else {
                return None;
            };
            if !guard.gamepad_game_list.iter().any(|g| g.eq_ignore_ascii_case(path)) {
                guard.gamepad_game_list.push(path.to_string());
            }
            guard.clone()
        };
        crate::persist(app, &cfg).ok()?;
        Some(cfg)
    }

    fn run<R: Runtime>(app: AppHandle<R>) {
        let mut prev_buttons = 0u16;
        let mut fg = Foreground::new();
        let mut last_fg_check = Instant::now();
        let mut hold_since: Option<Instant> = None;
        let mut hold_latched = false;
        let mut rumble_queue: Vec<(Instant, u32, u16)> = Vec::new();
        let mut out = Output::default();
        let mut was_active = false;
        let mut last_tick = Instant::now();
        let mut last_status = GamepadStatus::default();

        loop {
            thread::sleep(TICK);
            let now = Instant::now();
            let dt = (now - last_tick).as_secs_f64().min(0.1);
            last_tick = now;

            let pad = read_pad();
            let buttons = pad.as_ref().map(|p| p.0.Gamepad.wButtons.0).unwrap_or(0);
            let connected = pad.is_some();
            let cfg: Config = app
                .state::<AppState>()
                .cfg
                .lock()
                .map(|c| c.clone())
                .unwrap_or_default();

            if now - last_fg_check >= FG_CHECK_EVERY {
                last_fg_check = now;
                fg.refresh();
                // 「添加当前游戏」：等用户从设置页切到目标程序后，记下它的 exe 路径；
                // 终端 / 资源管理器等系统窗口跳过（用户可能是从命令行启动游戏的），继续等真正的游戏窗口
                let capture = app.state::<AppState>().gamepad_capture.lock().ok().and_then(|g| *g);
                if let Some(deadline) = capture {
                    let mut done = false;
                    if now >= deadline {
                        done = true;
                        let _ = app.emit("game-capture-timeout", ());
                    } else if fg.pid != 0
                        && fg.pid != std::process::id()
                        && !fg.path.is_empty()
                        && !is_shell_program(&fg.path)
                    {
                        done = true;
                        if let Some(cfg) = add_game_to_config(&app, &fg.path) {
                            let _ = app.emit("game-captured", fg.path.clone());
                            let _ = app.emit("config-changed", cfg);
                        }
                    }
                    if done {
                        if let Ok(mut slot) = app.state::<AppState>().gamepad_capture.lock() {
                            *slot = None;
                        }
                    }
                }
            }

            // Back + Start 长按：手动开关，震动一下作为反馈
            if btn_down(buttons, BTN_BACK) && btn_down(buttons, BTN_START) {
                if !hold_latched {
                    let since = *hold_since.get_or_insert(now);
                    if now - since >= TOGGLE_HOLD {
                        hold_latched = true;
                        hold_since = None;
                        toggle_manual(&app);
                        if let Some((_, idx)) = &pad {
                            queue_rumble_twice(&mut rumble_queue, *idx, now);
                        }
                    }
                }
            } else {
                hold_since = None;
                hold_latched = false;
            }
            // 按时间顺序执行排队的震动步骤
            let mut i = 0;
            while i < rumble_queue.len() {
                if now >= rumble_queue[i].0 {
                    let (_, idx, speed) = rumble_queue.remove(i);
                    rumble(idx, speed, speed);
                } else {
                    i += 1;
                }
            }

            let manual = app
                .state::<AppState>()
                .gamepad
                .lock()
                .ok()
                .and_then(|g| g.manual);

            // 自动规则：总开关 → 已连接 → 不在游戏名单 → 不是全屏
            let mut reason = "ok";
            let mut detail = String::new();
            let auto_active = if !cfg.gamepad_enabled {
                reason = "disabled";
                false
            } else if !connected {
                reason = "no_device";
                false
            } else if let Some(game) = match_game_list(&fg.path, &cfg.gamepad_game_list) {
                reason = "game";
                detail = game;
                false
            } else if cfg.gamepad_fullscreen_rule && fg.fullscreen {
                reason = "fullscreen";
                false
            } else {
                true
            };
            let active = connected && manual.unwrap_or(auto_active);
            let shown_reason = if !connected {
                "no_device"
            } else if active {
                "ok"
            } else if manual == Some(false) {
                "disabled"
            } else {
                reason
            };

            if active {
                if let Some((state, _)) = &pad {
                    let pad = &state.Gamepad;
                    let pressed = buttons & !prev_buttons;
                    let released = !buttons & prev_buttons;
                    out.move_cursor(pad, dt, cfg.gamepad_sensitivity, cfg.gamepad_deadzone);
                    out.scroll(pad, dt, cfg.gamepad_sensitivity, cfg.gamepad_deadzone);
                    out.mouse_button(pressed, released, BTN_A, MOUSEEVENTF_LEFTDOWN.0, MOUSEEVENTF_LEFTUP.0, 0);
                    out.mouse_button(pressed, released, BTN_B, MOUSEEVENTF_RIGHTDOWN.0, MOUSEEVENTF_RIGHTUP.0, 0);
                    out.mouse_button(pressed, released, BTN_L3, MOUSEEVENTF_MIDDLEDOWN.0, MOUSEEVENTF_MIDDLEUP.0, 0);
                    out.mouse_button(pressed, released, BTN_LB, MOUSEEVENTF_XDOWN.0, MOUSEEVENTF_XUP.0, XBUTTON1);
                    out.mouse_button(pressed, released, BTN_RB, MOUSEEVENTF_XDOWN.0, MOUSEEVENTF_XUP.0, XBUTTON2);
                    out.key_button(pressed, released, BTN_X, VK_RETURN.0, false);
                    out.key_button(pressed, released, BTN_Y, VK_LWIN.0, false);
                    out.arrows(buttons, now);
                }
            } else if was_active {
                out.release_all();
            }
            prev_buttons = buttons;
            was_active = active;

            let status = GamepadStatus {
                supported: true,
                connected,
                enabled: cfg.gamepad_enabled,
                active,
                manual,
                reason: shown_reason.into(),
                detail,
            };
            if status != last_status {
                last_status = status.clone();
                if let Ok(mut g) = app.state::<AppState>().gamepad.lock() {
                    g.supported = status.supported;
                    g.connected = status.connected;
                    g.enabled = status.enabled;
                    g.active = status.active;
                    g.reason = status.reason.clone();
                    g.detail = status.detail.clone();
                }
                let _ = app.emit("gamepad-state", status);
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Runtime;
    use tauri::AppHandle;

    pub fn spawn<R: Runtime>(_app: AppHandle<R>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_programs_are_detected_by_file_name() {
        assert!(is_shell_program("C:\\Windows\\System32\\cmd.exe"));
        assert!(is_shell_program("C:\\WINDOWS\\system32\\conhost.exe"));
        assert!(is_shell_program(
            "C:\\Program Files\\WindowsApps\\Microsoft.WindowsTerminal_1.22_x64\\WindowsTerminal.exe"
        ));
        assert!(!is_shell_program("D:\\Games\\game.exe"));
        assert!(!is_shell_program("C:\\Windows\\System32\\notepad.exe"));
        assert!(!is_shell_program(""));
    }

    #[test]
    fn deadzone_zeroes_small_deflection_and_rescales_rest() {
        assert_eq!(apply_deadzone(0.1, 0.05, 0.15), (0.0, 0.0));
        let (x, y) = apply_deadzone(1.0, 0.0, 0.15);
        assert!((x - 1.0).abs() < 1e-9 && y.abs() < 1e-9);
        // 死区外一半处应被拉伸到 0.5 左右
        let (x, _) = apply_deadzone(0.575, 0.0, 0.15);
        assert!((x - 0.5).abs() < 1e-9);
    }

    #[test]
    fn game_list_matches_file_name_or_path_case_insensitively() {
        let list = vec![
            "Game.exe".to_string(),
            "D:/Games/Launcher/Client.exe".to_string(),
            "steamapps\\common\\Portal".to_string(),
            "  ".to_string(),
        ];
        assert_eq!(
            match_game_list(r"C:\Program Files\X\GAME.EXE", &list).as_deref(),
            Some("Game.exe")
        );
        assert_eq!(
            match_game_list(r"d:\games\launcher\client.exe", &list).as_deref(),
            Some("D:/Games/Launcher/Client.exe")
        );
        assert_eq!(
            match_game_list(r"D:\Steam\SteamApps\Common\Portal\bin\portal.exe", &list).as_deref(),
            Some("steamapps\\common\\Portal")
        );
        assert_eq!(match_game_list(r"C:\Windows\explorer.exe", &list), None);
        assert_eq!(match_game_list("", &list), None);
    }

    #[test]
    fn file_name_entry_does_not_match_other_exes() {
        let list = vec!["game.exe".to_string()];
        assert_eq!(match_game_list(r"C:\X\mygame.exe", &list), None);
        assert_eq!(match_game_list(r"C:\X\game.exe.bak\y.exe", &list), None);
    }
}
