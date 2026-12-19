//! Windows 真实游戏帧率：通过 PresentMon（ETW）统计前台窗口所属进程实际 Present 的帧。
//!
//! 前端 `requestAnimationFrame` 统计的是悬浮窗 WebView 自己的渲染频率（基本等于显示器刷新率），
//! 与游戏实际帧率无关。这里跟踪前台窗口 PID，为该进程启动 PresentMon 实时输出 CSV，解析
//! `MsBetweenPresents` / `TimeInSeconds` 计算最近约 1 秒的平均帧率与帧时间。
//!
//! PresentMon 需要管理员权限才能读取 ETW 会话；应用启动时会请求提权。

use std::collections::{HashMap, VecDeque};
use std::ffi::{c_void, OsStr};
use std::io::{BufRead, BufReader, Read};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, Runtime};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SESSION_NAME: &str = "FPSnap";
const FPS_WINDOW_SECS: f64 = 1.0;

#[link(name = "kernel32")]
extern "system" {
    fn CloseHandle(handle: *mut c_void) -> i32;
}

#[derive(Default)]
struct FpsShared {
    fps: f64,
    frame_ms: f64,
    last_update: Option<Instant>,
}

/// 持有 PresentMon 子进程以及一个 KILL_ON_JOB_CLOSE 的 Job 对象，防止应用异常退出后留下孤儿进程。
struct ActiveCapture {
    child: Child,
    _job: JobGuard,
}

impl Drop for ActiveCapture {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct JobGuard(*mut c_void);

// Job 句柄只是内核对象句柄，可在跨线程 drop 时安全关闭
unsafe impl Send for JobGuard {}

impl Drop for JobGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

// ---------------- 对外接口 ----------------

pub fn spawn<R: Runtime>(app: AppHandle<R>) {
    thread::spawn(move || run(app));
}

/// 当前进程是否已获得管理员权限
pub fn is_elevated() -> bool {
    #[repr(C)]
    struct TokenElevation {
        token_is_elevated: u32,
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
        fn GetTokenInformation(
            token: *mut c_void,
            class: i32,
            info: *mut c_void,
            len: u32,
            ret_len: *mut u32,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
    }

    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_ELEVATION_CLASS: i32 = 20;

    unsafe {
        let mut token: *mut c_void = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation: TokenElevation = std::mem::zeroed();
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TOKEN_ELEVATION_CLASS,
            &mut elevation as *mut _ as *mut c_void,
            std::mem::size_of::<TokenElevation>() as u32,
            &mut len,
        ) != 0;
        CloseHandle(token);
        ok && elevation.token_is_elevated != 0
    }
}

/// 以管理员身份重新启动自身（触发 UAC）。返回 true 表示新进程已启动。
pub fn relaunch_elevated() -> bool {
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: *mut c_void,
            verb: *const u16,
            file: *const u16,
            params: *const u16,
            directory: *const u16,
            show_cmd: i32,
        ) -> *mut c_void;
    }

    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let mut args: Vec<String> = std::env::args()
        .skip(1)
        .filter(|a| a != "--elevated")
        .collect();
    args.push("--elevated".into());
    let params = args
        .iter()
        .map(|a| quote_arg(a))
        .collect::<Vec<_>>()
        .join(" ");

    let exe_w = to_wide(exe.as_os_str());
    let verb_w = to_wide(OsStr::new("runas"));
    let params_w = to_wide(OsStr::new(&params));
    const SW_SHOWNORMAL: i32 = 1;

    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb_w.as_ptr(),
            exe_w.as_ptr(),
            params_w.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    (result as isize) > 32
}

// ---------------- 主循环：跟踪前台窗口并管理 PresentMon ----------------

fn run<R: Runtime>(app: AppHandle<R>) {
    let presentmon = locate_presentmon(&app);
    if presentmon.is_none() {
        eprintln!("[fps] 未找到 presentmon.exe，Windows 游戏帧率将不可用");
    }
    let elevated = is_elevated();
    if !elevated {
        eprintln!("[fps] 当前没有管理员权限，无法读取 ETW 游戏帧率");
    }

    let mut shared = Arc::new(Mutex::new(FpsShared::default()));
    let mut active: Option<ActiveCapture> = None;
    let mut last_target: Option<u32> = None;

    loop {
        let target = if elevated {
            let pid = foreground_pid();
            // 焦点切到本应用设置窗口 / 悬浮窗时，保持继续统计上一个游戏进程
            if pid == std::process::id() {
                last_target.unwrap_or(0)
            } else {
                pid
            }
        } else {
            0
        };

        if last_target != Some(target) {
            active = None; // 先终止旧的 PresentMon
            shared = Arc::new(Mutex::new(FpsShared::default()));
            if target != 0 {
                if let Some(pm) = &presentmon {
                    match spawn_capture(pm, target, shared.clone()) {
                        Ok(cap) => active = Some(cap),
                        Err(e) => eprintln!("[fps] 启动 PresentMon 失败: {e}"),
                    }
                }
            }
            last_target = Some(target);
        }

        // PresentMon 意外退出时停止重试，等前台进程变化再重新启动
        let exited = active
            .as_mut()
            .map(|c| matches!(c.child.try_wait(), Ok(Some(_))))
            .unwrap_or(false);
        if exited {
            eprintln!("[fps] PresentMon 已退出");
            active = None;
        }

        let fps = {
            let mut s = shared.lock().unwrap();
            let stale = s
                .last_update
                .map(|t| t.elapsed() > Duration::from_millis(1200))
                .unwrap_or(true);
            if stale {
                s.fps = 0.0;
                s.frame_ms = 0.0;
            }
            s.fps
        };
        let _ = app.emit("fps", fps);
        thread::sleep(Duration::from_millis(500));
    }
}

fn locate_presentmon<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for name in [
                "presentmon.exe",
                "PresentMon.exe",
                "presentmon-x86_64-pc-windows-msvc.exe",
            ] {
                candidates.push(dir.join(name));
                candidates.push(dir.join("binaries").join(name));
            }
        }
    }
    if let Ok(res) = app.path().resource_dir() {
        for name in [
            "presentmon.exe",
            "presentmon-x86_64-pc-windows-msvc.exe",
            "binaries/presentmon.exe",
            "binaries/presentmon-x86_64-pc-windows-msvc.exe",
        ] {
            candidates.push(res.join(name));
        }
    }
    // 开发模式：直接使用源码目录下的 sidecar
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("binaries")
            .join("presentmon-x86_64-pc-windows-msvc.exe"),
    );
    candidates.into_iter().find(|p| p.is_file())
}

fn spawn_capture(
    presentmon: &PathBuf,
    pid: u32,
    shared: Arc<Mutex<FpsShared>>,
) -> Result<ActiveCapture, String> {
    let pid_arg = pid.to_string();
    let mut child = Command::new(presentmon)
        .args([
            "--process_id",
            &pid_arg,
            "--output_stdout",
            "--no_console_stats",
            "--v1_metrics",
            "--no_track_gpu",
            "--no_track_input",
            "--no_track_display",
            "--session_name",
            SESSION_NAME,
            "--stop_existing_session",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| e.to_string())?;

    let job = assign_kill_on_close_job(&child);

    if let Some(stdout) = child.stdout.take() {
        thread::spawn(move || read_presentmon(stdout, shared));
    }
    if let Some(stderr) = child.stderr.take() {
        thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines().map_while(Result::ok) {
                let line = line.trim();
                if !line.is_empty() {
                    eprintln!("[presentmon] {line}");
                }
            }
        });
    }

    Ok(ActiveCapture { child, _job: job })
}

// ---------------- 解析 PresentMon CSV ----------------

struct CsvCols {
    swapchain: usize,
    time: usize,
    ms_between: usize,
}

impl CsvCols {
    fn max_index(&self) -> usize {
        self.swapchain.max(self.time).max(self.ms_between)
    }
}

fn parse_header(line: &str) -> Option<CsvCols> {
    if !line.contains("msBetweenPresents") {
        return None;
    }
    let fields = split_csv(line);
    let index = |name: &str| fields.iter().position(|f| f == name);
    Some(CsvCols {
        swapchain: index("SwapChainAddress")?,
        time: index("TimeInSeconds")?,
        ms_between: index("msBetweenPresents")?,
    })
}

/// 简单 CSV 拆分，支持双引号包裹的字段（进程名可能包含逗号）
fn split_csv(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            in_quotes = true;
        } else if c == ',' {
            fields.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    fields.push(cur);
    fields
}

fn read_presentmon<R: Read>(stream: R, shared: Arc<Mutex<FpsShared>>) {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let mut header: Option<CsvCols> = None;
    let mut chains: HashMap<String, VecDeque<(f64, f64)>> = HashMap::new();

    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let text = line.trim_end_matches(['\r', '\n']);
        if text.is_empty() {
            continue;
        }
        if header.is_none() {
            header = parse_header(text);
            continue;
        }
        let cols = header.as_ref().unwrap();
        let fields = split_csv(text);
        if fields.len() <= cols.max_index() {
            continue;
        }
        let t = match fields[cols.time].trim().parse::<f64>() {
            Ok(v) if v.is_finite() => v,
            _ => continue,
        };
        let ms = match fields[cols.ms_between].trim().parse::<f64>() {
            Ok(v) if v.is_finite() && v > 0.0 && v < 10_000.0 => v,
            _ => continue,
        };

        let chain = chains.entry(fields[cols.swapchain].clone()).or_default();
        chain.push_back((t, ms));
        while chain
            .front()
            .map(|&(ft, _)| t - ft > FPS_WINDOW_SECS)
            .unwrap_or(false)
        {
            chain.pop_front();
        }

        let mut best_fps = 0.0f64;
        let mut best_ms = 0.0f64;
        let mut best_frames = 0usize;
        for c in chains.values_mut() {
            while c
                .front()
                .map(|&(ft, _)| t - ft > FPS_WINDOW_SECS)
                .unwrap_or(false)
            {
                c.pop_front();
            }
            if c.len() < 2 {
                continue;
            }
            let span = c.back().unwrap().0 - c.front().unwrap().0;
            if span < 0.05 {
                continue;
            }
            if c.len() >= best_frames {
                best_frames = c.len();
                best_fps = (c.len() - 1) as f64 / span;
                best_ms = c.iter().map(|&(_, ms)| ms).sum::<f64>() / c.len() as f64;
            }
        }
        chains.retain(|_, c| !c.is_empty());

        if best_fps > 0.0 {
            let mut s = shared.lock().unwrap();
            s.fps = best_fps;
            s.frame_ms = best_ms;
            s.last_update = Some(Instant::now());
        }
    }
}

// ---------------- Windows API ----------------

fn foreground_pid() -> u32 {
    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> *mut c_void;
        fn GetWindowThreadProcessId(hwnd: *mut c_void, pid: *mut u32) -> u32;
        fn GetClassNameW(hwnd: *mut c_void, buf: *mut u16, max_count: i32) -> i32;
    }

    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return 0;
        }
        let mut buf = [0u16; 64];
        let n = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if n > 0 {
            let class = String::from_utf16_lossy(&buf[..n as usize]);
            if matches!(
                class.as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            ) {
                return 0;
            }
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        pid
    }
}

#[repr(C)]
struct JobObjectBasicLimitInformation {
    per_process_user_time_limit: i64,
    per_job_user_time_limit: i64,
    limit_flags: u32,
    minimum_working_set_size: usize,
    maximum_working_set_size: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

#[repr(C)]
struct IoCounters {
    read_operation_count: u64,
    write_operation_count: u64,
    other_operation_count: u64,
    read_transfer_count: u64,
    write_transfer_count: u64,
    other_transfer_count: u64,
}

#[repr(C)]
struct JobObjectExtendedLimitInformation {
    basic_limit_information: JobObjectBasicLimitInformation,
    io_info: IoCounters,
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory_used: usize,
    peak_job_memory_used: usize,
}

fn assign_kill_on_close_job(child: &Child) -> JobGuard {
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(attrs: *mut c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(
            job: *mut c_void,
            info_class: i32,
            info: *const c_void,
            info_len: u32,
        ) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
    }

    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: i32 = 9;

    unsafe {
        let job = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
        if job.is_null() {
            return JobGuard(job);
        }
        let mut info: JobObjectExtendedLimitInformation = std::mem::zeroed();
        info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            job,
            JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
            &info as *const _ as *const c_void,
            std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
        ) != 0;
        if ok {
            AssignProcessToJobObject(job, child.as_raw_handle() as *mut c_void);
        }
        JobGuard(job)
    }
}

fn to_wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

fn quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| c.is_whitespace() || c == '"') {
        arg.to_string()
    } else {
        format!("\"{}\"", arg.replace('"', "\\\""))
    }
}
