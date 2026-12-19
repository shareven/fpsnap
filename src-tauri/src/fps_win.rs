//! Windows 真实游戏帧率：通过 PresentMon（ETW）统计进程实际 Present 的帧。
//!
//! 前端 `requestAnimationFrame` 统计的是悬浮窗 WebView 自己的渲染频率（基本等于显示器刷新率），
//! 与游戏实际帧率无关。这里启动一个长驻的 PresentMon 捕获**所有**进程的 Present 事件，
//! 解析 `msBetweenPresents` / `TimeInSeconds` 计算最近约 1 秒的平均帧率与帧时间，
//! 再挑选目标进程：优先前台窗口所属进程，它没有在渲染时退回"帧数最多的进程"
//! （游戏窗口可能属于启动器 / 覆盖层进程，只按 PID 过滤容易什么都抓不到）。
//!
//! PresentMon 需要管理员权限才能读取 ETW 会话；应用启动时会请求提权。

use std::collections::{HashMap, VecDeque};
use std::ffi::{c_void, OsStr};
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Read, Write};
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
/// 窗口内至少要跨过这么多秒才算有效帧率，避免 2~3 帧算出离谱的数值
const MIN_SPAN_SECS: f64 = 0.05;

// ---------------- 诊断日志 ----------------
//
// 悬浮窗只显示 "--" 时无法区分原因，所以把关键节点写进日志文件。
// 默认关闭，避免长期运行不断写文件；排查问题时设置环境变量 `FPSNAP_DEBUG=1` 开启。

fn diag_log_path() -> PathBuf {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
    PathBuf::from(base).join("com.fpsnap.app").join("fps-diag.log")
}

/// 是否已开启诊断日志（只读一次，避免每次写日志都查环境变量）
fn diag_enabled() -> bool {
    use std::sync::OnceLock;
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        // 单元测试会喂入伪造的 CSV，不能污染真实诊断日志
        !cfg!(test) && std::env::var("FPSNAP_DEBUG").is_ok_and(|v| v != "0")
    })
}

/// 追加一行诊断日志；失败时静默忽略，绝不影响主流程
pub(crate) fn diag(msg: impl AsRef<str>) {
    if !diag_enabled() {
        return;
    }
    write_diag(msg.as_ref());
}

/// 无条件记录一行（只用于整个进程生命周期里仅发生一次的关键结论）
pub(crate) fn diag_once(msg: impl AsRef<str>) {
    if cfg!(test) {
        return;
    }
    write_diag(msg.as_ref());
}

fn write_diag(msg: &str) {
    let path = diag_log_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{msg}");
    }
}

/// 这些进程本身就在持续出帧，但都不是游戏。
/// 尤其 `msedgewebview2.exe`：悬浮窗就是它渲染的，帧率等于显示器刷新率，
/// 只排除本应用自身 PID 挡不住它，必须按进程名排除，否则会把 60/144 当成游戏帧率。
const NON_GAME_PROCESSES: [&str; 6] = [
    "msedgewebview2.exe",
    "fpsnap.exe",
    "dwm.exe",
    "explorer.exe",
    "presentmon.exe",
    "windowsterminal.exe",
];

fn is_non_game(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    NON_GAME_PROCESSES.iter().any(|p| lower == *p)
        || lower.contains("webview")
        || lower.contains("cef")
}

#[link(name = "kernel32")]
extern "system" {
    fn CloseHandle(handle: *mut c_void) -> i32;
}

#[derive(Default)]
struct FpsShared {
    fps: f64,
    frame_ms: f64,
    last_update: Option<Instant>,
    /// 前台窗口所属进程（0 表示没有 / 是本应用自己）
    preferred_pid: u32,
    /// 是否已经解析到过 PresentMon 的数据行
    saw_rows: bool,
    /// 当前正在统计的进程（0 表示还没有）
    target_pid: u32,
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

// ---------------- 主循环：管理 PresentMon 并挑选"当前在渲染"的进程 ----------------

fn run<R: Runtime>(app: AppHandle<R>) {
    let presentmon = locate_presentmon(&app);
    if presentmon.is_none() {
        eprintln!("[fps] 未找到 presentmon.exe，Windows 游戏帧率将不可用");
    }
    let elevated = is_elevated();
    if !elevated {
        eprintln!("[fps] 当前没有管理员权限，无法读取 ETW 游戏帧率");
    }
    diag(format!(
        "=== start: elevated={} presentmon={} self_pid={} log={} ===",
        elevated,
        presentmon
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "<not found>".into()),
        std::process::id(),
        diag_log_path().display()
    ));

    let shared = Arc::new(Mutex::new(FpsShared::default()));
    let mut active: Option<ActiveCapture> = None;
    let mut last_try: Option<Instant> = None;
    let mut last_status = String::new();
    let mut last_diag = Instant::now();

    loop {
        // 前台进程只作为"优先目标"，PresentMon 始终捕获所有进程：
        // 游戏窗口可能属于启动器 / 外挂进程，按 PID 过滤容易什么都抓不到。
        let fg = if elevated { foreground_pid() } else { 0 };
        if let Ok(mut s) = shared.lock() {
            s.preferred_pid = if fg == std::process::id() { 0 } else { fg };
        }

        let want = elevated && presentmon.is_some();
        if want {
            let dead = active
                .as_mut()
                .map(|c| matches!(c.child.try_wait(), Ok(Some(_)) | Err(_)))
                .unwrap_or(true);
            if dead {
                active = None;
                let retry_ok = last_try
                    .map(|t| t.elapsed() >= Duration::from_secs(2))
                    .unwrap_or(true);
                if retry_ok {
                    last_try = Some(Instant::now());
                    if let Some(pm) = &presentmon {
                        match spawn_capture(pm, shared.clone()) {
                            Ok(cap) => {
                                diag(format!("spawned presentmon (child pid {})", cap.child.id()));
                                active = Some(cap);
                            }
                            Err(e) => {
                                eprintln!("[fps] 启动 PresentMon 失败: {e}");
                                diag(format!("spawn presentmon FAILED: {e}"));
                            }
                        }
                    }
                }
            }
        } else if active.is_some() {
            active = None;
        }

        let (fps, status, target, saw_rows) = {
            let mut s = shared.lock().unwrap();
            let stale = s
                .last_update
                .map(|t| t.elapsed() > Duration::from_millis(1500))
                .unwrap_or(true);
            if stale {
                s.fps = 0.0;
                s.frame_ms = 0.0;
            }
            let status = if !elevated {
                "not-elevated"
            } else if presentmon.is_none() {
                "no-presentmon"
            } else if active.is_none() {
                "starting"
            } else if s.fps > 0.0 {
                "ok"
            } else if s.saw_rows {
                "idle"
            } else {
                "waiting"
            };
            (s.fps, status, s.target_pid, s.saw_rows)
        };

        let _ = app.emit("fps", fps);
        if status != last_status {
            last_status = status.to_string();
            diag(format!(
                "status -> {last_status} (fps={fps:.1} target_pid={target} saw_rows={saw_rows} fg_pid={fg})"
            ));
            let _ = app.emit("fps-status", last_status.clone());
        }
        // 每 10 秒一条心跳，方便判断"到底有没有在抓"
        if last_diag.elapsed() >= Duration::from_secs(10) {
            last_diag = Instant::now();
            diag(format!(
                "heartbeat: status={last_status} fps={fps:.1} target_pid={target} saw_rows={saw_rows} fg_pid={fg} presentmon_alive={}",
                active.is_some()
            ));
        }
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
    shared: Arc<Mutex<FpsShared>>,
) -> Result<ActiveCapture, String> {
    // 不指定 --process_id：捕获所有进程的 Present 事件，再在 Rust 端挑选目标进程。
    let mut child = Command::new(presentmon)
        .args([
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
                    diag(format!("presentmon stderr: {line}"));
                }
            }
        });
    }

    Ok(ActiveCapture { child, _job: job })
}

// ---------------- 解析 PresentMon CSV ----------------

struct CsvCols {
    app: Option<usize>,
    pid: Option<usize>,
    swapchain: Option<usize>,
    time: usize,
    ms_between: usize,
}

impl CsvCols {
    fn max_index(&self) -> usize {
        self.time
            .max(self.ms_between)
            .max(self.app.unwrap_or(0))
            .max(self.pid.unwrap_or(0))
            .max(self.swapchain.unwrap_or(0))
    }
}

/// 表头列名大小写不敏感，并兼容 v1 / v2 两种指标集
fn parse_header(line: &str) -> Option<CsvCols> {
    let fields = split_csv(line);
    let find = |name: &str| {
        fields
            .iter()
            .position(|f| f.trim().eq_ignore_ascii_case(name))
    };
    let ms_between = find("msBetweenPresents")?;
    let time = find("TimeInSeconds").or_else(|| find("CPUStartTimeInSeconds"))?;
    Some(CsvCols {
        app: find("Application"),
        pid: find("ProcessID"),
        swapchain: find("SwapChainAddress"),
        time,
        ms_between,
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

/// 帧统计：按 (进程, 交换链) 维护最近 1 秒的帧，挑选"当前在渲染"的进程。
///
/// 抽成独立结构体是为了能脱离 PresentMon 做单元测试（见文件末尾的 tests）。
struct FrameTracker {
    chains: HashMap<(u32, String), VecDeque<(f64, f64)>>,
    /// pid -> 进程名（来自 CSV 的 Application 列）
    names: HashMap<u32, String>,
    /// 上一次选中的进程，用于粘性，避免在多个进程之间来回跳
    current: u32,
}

impl FrameTracker {
    fn new() -> Self {
        Self {
            chains: HashMap::new(),
            names: HashMap::new(),
            current: 0,
        }
    }

    /// 喂入一行帧数据；`t` 为秒，`ms` 为与上一帧的间隔
    fn push(&mut self, pid: u32, name: &str, chain_id: &str, t: f64, ms: f64) {
        if !name.is_empty() {
            self.names.insert(pid, name.to_string());
        }
        let chain = self
            .chains
            .entry((pid, chain_id.to_string()))
            .or_default();
        chain.push_back((t, ms));
        while chain
            .front()
            .map(|&(ft, _)| t - ft > FPS_WINDOW_SECS)
            .unwrap_or(false)
        {
            chain.pop_front();
        }
    }

    /// 汇总每个进程"帧数最多的那条交换链"，返回 pid -> (帧数, fps, 平均帧时间)
    fn summarize(&mut self, now: f64) -> HashMap<u32, (usize, f64, f64)> {
        let mut per_pid: HashMap<u32, (usize, f64, f64)> = HashMap::new();
        for ((p, _), c) in self.chains.iter_mut() {
            while c
                .front()
                .map(|&(ft, _)| now - ft > FPS_WINDOW_SECS)
                .unwrap_or(false)
            {
                c.pop_front();
            }
            if c.len() < 2 {
                continue;
            }
            let span = c.back().unwrap().0 - c.front().unwrap().0;
            if span < MIN_SPAN_SECS {
                continue;
            }
            let fps = (c.len() - 1) as f64 / span;
            let avg_ms = c.iter().map(|&(_, ms)| ms).sum::<f64>() / c.len() as f64;
            let entry = per_pid.entry(*p).or_insert((0, 0.0, 0.0));
            // 同一进程有多条交换链时只取帧数最多的那条，避免同一帧被重复计数
            if c.len() > entry.0 {
                *entry = (c.len(), fps, avg_ms);
            }
        }
        self.chains.retain(|_, c| !c.is_empty());
        // 名字表跟着 chains 一起清理，避免进程退出后长期堆积
        self.names
            .retain(|p, _| self.chains.keys().any(|(cp, _)| cp == p));
        per_pid
    }

    /// 选出要显示的进程：前台进程优先，其次保持上一次的选择，最后退回帧数最多的进程。
    /// 始终排除 pid 0、本应用自身，以及所有"本身就在出帧但不是游戏"的进程
    /// （WebView2 / DWM / 资源管理器等），否则会显示成显示器刷新率。
    fn select(
        &mut self,
        per_pid: &HashMap<u32, (usize, f64, f64)>,
        preferred: u32,
        self_pid: u32,
    ) -> Option<(u32, f64, f64)> {
        let usable = |p: u32| {
            p != 0
                && p != self_pid
                && !self
                    .names
                    .get(&p)
                    .map(|n| is_non_game(n))
                    .unwrap_or(false)
        };

        let chosen = if usable(preferred) && per_pid.contains_key(&preferred) {
            Some(preferred)
        } else if usable(self.current) && per_pid.contains_key(&self.current) {
            // 粘性：前台切到桌面 / 设置窗口时继续统计上一个进程
            Some(self.current)
        } else {
            per_pid
                .iter()
                .filter(|(p, _)| usable(**p))
                .max_by_key(|(_, (frames, _, _))| *frames)
                .map(|(p, _)| *p)
        }?;

        self.current = chosen;
        let (_, fps, avg_ms) = per_pid.get(&chosen)?;
        if *fps > 0.0 {
            Some((chosen, *fps, *avg_ms))
        } else {
            None
        }
    }
}

fn read_presentmon<R: Read>(stream: R, shared: Arc<Mutex<FpsShared>>) {
    let self_pid = std::process::id();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let mut header: Option<CsvCols> = None;
    let mut tracker = FrameTracker::new();
    let mut logged = 0usize;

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
        // 打印前几行原始输出，方便排查"抓不到帧"的问题
        if logged < 3 {
            logged += 1;
            eprintln!("[presentmon] {text}");
            diag(format!("presentmon stdout[{logged}]: {text}"));
        }
        // 表头是懒写的：PresentMon 收到第一帧时才输出表头。
        // 抓不到帧时连表头都不会有，所以这里逐行尝试而不是只试第一行。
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
        let pid = cols
            .pid
            .and_then(|i| fields.get(i))
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(0);
        let app = cols
            .app
            .and_then(|i| fields.get(i))
            .map(|s| s.trim())
            .unwrap_or("");
        let chain_id = cols
            .swapchain
            .and_then(|i| fields.get(i))
            .map(|s| s.as_str())
            .unwrap_or("");

        tracker.push(pid, app, chain_id, t, ms);
        let per_pid = tracker.summarize(t);

        let preferred = match shared.lock() {
            Ok(mut s) => {
                s.saw_rows = true;
                s.preferred_pid
            }
            Err(_) => 0,
        };

        if let Some((pid, fps, avg_ms)) = tracker.select(&per_pid, preferred, self_pid) {
            if let Ok(mut s) = shared.lock() {
                // 第一次成功锁定目标进程时记一条日志，这是"能显示真实游戏帧率"的直接证据
                if s.target_pid != pid {
                    diag(format!(
                        "target -> pid={pid} fps={fps:.1} frame_ms={avg_ms:.2} (preferred={preferred})"
                    ));
                }
                s.fps = fps;
                s.frame_ms = avg_ms;
                s.target_pid = pid;
                s.last_update = Some(Instant::now());
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// PresentMon 2.6.1 --v1_metrics 的真实表头（列顺序与源码 WriteCsvHeader<FrameMetrics1> 一致）
    const V1_HEADER: &str = "Application,ProcessID,SwapChainAddress,Runtime,SyncInterval,PresentFlags,Dropped,TimeInSeconds,msInPresentAPI,msBetweenPresents";

    fn v1_row(app: &str, pid: u32, chain: &str, t: f64, ms: f64) -> String {
        format!("{app},{pid},{chain},DXGI,1,0,0,{t:.6},{:.4},{ms:.4}", ms * 0.1)
    }

    fn feed(csv: &str, preferred: u32) -> FpsShared {
        let shared = Arc::new(Mutex::new(FpsShared {
            preferred_pid: preferred,
            ..Default::default()
        }));
        read_presentmon(Cursor::new(csv.as_bytes().to_vec()), shared.clone());
        let s = shared.lock().unwrap();
        FpsShared {
            fps: s.fps,
            frame_ms: s.frame_ms,
            last_update: s.last_update,
            preferred_pid: s.preferred_pid,
            saw_rows: s.saw_rows,
            target_pid: s.target_pid,
        }
    }

    /// 生成一段按时间排序、多个进程交错的真实帧序列
    /// `procs`: (进程名, pid, 交换链, 帧率)
    fn interleaved(procs: &[(&str, u32, &str, f64)], secs: f64) -> String {
        let mut events: Vec<(f64, String)> = Vec::new();
        for &(app, pid, chain, fps) in procs {
            let n = (fps * secs) as usize;
            for i in 0..n {
                let t = i as f64 / fps;
                events.push((t, v1_row(app, pid, chain, t, 1000.0 / fps)));
            }
        }
        events.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let mut csv = String::from(V1_HEADER);
        csv.push('\n');
        for (_, row) in events {
            csv.push_str(&row);
            csv.push('\n');
        }
        csv
    }

    #[test]
    fn parses_v1_header_case_insensitively() {
        let cols = parse_header(V1_HEADER).expect("应能解析 v1 表头");
        assert_eq!(cols.pid, Some(1));
        assert_eq!(cols.swapchain, Some(2));
        assert_eq!(cols.time, 7);
        assert_eq!(cols.ms_between, 9);
    }

    #[test]
    fn parses_v2_header_with_capital_m() {
        // PresentMon 2.x 的 v2 指标表头是大写 M，时间列也可能是 CPUStartTimeInSeconds
        let header = "Application,ProcessID,SwapChainAddress,Runtime,SyncInterval,PresentFlags,Dropped,CPUStartTimeInSeconds,MsBetweenPresents";
        let cols = parse_header(header).expect("应能解析 v2 表头");
        assert_eq!(cols.ms_between, 8);
        assert_eq!(cols.time, 7);
    }

    #[test]
    fn computes_fps_for_single_process() {
        // 100 fps：每 10ms 一帧，持续 1 秒
        let mut csv = String::from(V1_HEADER);
        csv.push('\n');
        for i in 0..100 {
            csv.push_str(&v1_row("game.exe", 4242, "0xA", i as f64 * 0.01, 10.0));
            csv.push('\n');
        }
        let s = feed(&csv, 4242);
        assert!(s.saw_rows, "应标记已读到数据行");
        assert_eq!(s.target_pid, 4242);
        assert!(
            (s.fps - 100.0).abs() < 3.0,
            "100fps 的帧序列应算出约 100，实际 {}",
            s.fps
        );
        assert!((s.frame_ms - 10.0).abs() < 0.5, "帧时间应约 10ms，实际 {}", s.frame_ms);
    }

    #[test]
    fn prefers_foreground_process_over_busier_one() {
        // 前台是 30fps 的游戏，后台有个 144fps 的浏览器
        let csv = interleaved(
            &[("game.exe", 111, "0xA", 30.0), ("chrome.exe", 222, "0xB", 144.0)],
            1.0,
        );
        let s = feed(&csv, 111);
        assert_eq!(s.target_pid, 111, "应优先前台进程");
        assert!(
            (s.fps - 30.0).abs() < 3.0,
            "应显示游戏帧率而非浏览器，实际 {}",
            s.fps
        );
    }

    #[test]
    fn falls_back_to_busiest_when_foreground_not_rendering() {
        // 前台是桌面（没有任何帧），应退回帧数最多的进程
        let csv = interleaved(
            &[("game.exe", 111, "0xA", 30.0), ("chrome.exe", 222, "0xB", 144.0)],
            1.0,
        );
        let s = feed(&csv, 9999);
        assert_eq!(s.target_pid, 222, "前台无帧时应退回帧数最多的进程");
        assert!((s.fps - 144.0).abs() < 10.0, "实际 {}", s.fps);
    }

    #[test]
    fn never_reports_own_process() {
        // 只有本应用自己在出帧（悬浮窗 WebView），必须忽略，否则会显示成显示器刷新率
        let self_pid = std::process::id();
        let mut csv = String::from(V1_HEADER);
        csv.push('\n');
        for i in 0..100 {
            csv.push_str(&v1_row("fpsnap.exe", self_pid, "0xA", i as f64 * 0.01, 6.94));
            csv.push('\n');
        }
        let s = feed(&csv, 0);
        assert_eq!(s.fps, 0.0, "本应用自身进程必须被排除");
        assert_eq!(s.target_pid, 0);
    }

    #[test]
    fn never_reports_webview2_child() {
        // 悬浮窗实际由 msedgewebview2.exe 子进程渲染，它的 PID 不是本应用 PID，
        // 只排除 std::process::id() 挡不住它 —— 必须按进程名排除。
        let mut csv = String::from(V1_HEADER);
        csv.push('\n');
        for i in 0..144 {
            csv.push_str(&v1_row(
                "msedgewebview2.exe",
                7777,
                "0xA",
                i as f64 / 144.0,
                6.94,
            ));
            csv.push('\n');
        }
        let s = feed(&csv, 0);
        assert_eq!(s.fps, 0.0, "WebView2 子进程必须被排除，否则会显示成刷新率");
        assert_eq!(s.target_pid, 0);
    }

    #[test]
    fn webview2_does_not_beat_real_game() {
        // 后台 WebView2 以 144fps 出帧，前台游戏只有 30fps：必须显示游戏的 30
        let csv = interleaved(
            &[
                ("msedgewebview2.exe", 7777, "0xA", 144.0),
                ("game.exe", 111, "0xB", 30.0),
            ],
            1.0,
        );
        let s = feed(&csv, 111);
        assert_eq!(s.target_pid, 111);
        assert!((s.fps - 30.0).abs() < 3.0, "实际 {}", s.fps);
    }

    #[test]
    fn non_game_name_matching() {
        assert!(is_non_game("msedgewebview2.exe"));
        assert!(is_non_game("MSEDGEWEBVIEW2.EXE"));
        assert!(is_non_game("dwm.exe"));
        assert!(is_non_game("somewebviewhost.exe"));
        assert!(!is_non_game("game.exe"));
        assert!(!is_non_game("PBZ.exe"));
    }

    #[test]
    fn does_not_double_count_multiple_swapchains() {
        // 同一进程两条交换链各 60fps，不能加成 120
        let csv = interleaved(&[("game.exe", 111, "0xA", 60.0), ("game.exe", 111, "0xB", 60.0)], 1.0);
        let s = feed(&csv, 111);
        assert!(
            (s.fps - 60.0).abs() < 6.0,
            "多条交换链不应重复计数，实际 {}",
            s.fps
        );
    }

    #[test]
    fn empty_stream_yields_no_fps() {
        // 抓不到帧时 PresentMon 连表头都不输出
        let s = feed("", 4242);
        assert_eq!(s.fps, 0.0);
        assert!(!s.saw_rows);
    }

    #[test]
    fn header_only_yields_no_fps() {
        let s = feed(&format!("{V1_HEADER}\n"), 4242);
        assert_eq!(s.fps, 0.0);
        assert!(!s.saw_rows, "只有表头不应算作读到数据行");
    }

    #[test]
    fn skips_malformed_rows() {
        let mut csv = String::from(V1_HEADER);
        csv.push('\n');
        csv.push_str("garbage,not,enough,fields\n");
        csv.push_str(&v1_row("game.exe", 111, "0xA", 0.0, 16.67));
        csv.push('\n');
        csv.push_str(&v1_row("game.exe", 111, "0xA", 0.01667, 16.67));
        csv.push('\n');
        csv.push_str(&v1_row("game.exe", 111, "0xA", 0.03334, 0.0)); // ms=0 非法
        csv.push('\n');
        csv.push_str(&v1_row("game.exe", 111, "0xA", 0.05, 16.67));
        csv.push('\n');
        csv.push_str(&v1_row("game.exe", 111, "0xA", 0.06667, 16.67));
        csv.push('\n');
        let s = feed(&csv, 111);
        assert!(s.saw_rows);
        assert!(s.fps > 30.0 && s.fps < 80.0, "应跳过坏行后正常计算，实际 {}", s.fps);
    }

    #[test]
    fn split_csv_handles_quoted_commas() {
        let fields = split_csv(r#"a,"b,c",d"#);
        assert_eq!(fields, vec!["a", "b,c", "d"]);
    }

    #[test]
    fn tracker_sticks_to_previous_process() {
        let mut tracker = FrameTracker::new();
        for i in 0..60 {
            let t = i as f64 / 60.0;
            tracker.push(111, "game.exe", "0xA", t, 16.67);
            tracker.push(222, "chrome.exe", "0xB", t, 6.94);
        }
        let now = 1.0;
        let per_pid = tracker.summarize(now);
        // 前台变成无关进程时，应继续统计上一个选中的进程
        let first = tracker.select(&per_pid, 111, 9999).expect("应选中 111");
        assert_eq!(first.0, 111);
        let second = tracker.select(&per_pid, 9999, 9999).expect("应保持 111");
        assert_eq!(second.0, 111, "前台无帧时应保持粘性");
    }

    #[test]
    fn window_drops_old_frames() {
        let mut tracker = FrameTracker::new();
        // 先喂 1 秒 60fps，再喂 2 秒后的 1 帧：旧帧应被裁掉
        for i in 0..60 {
            tracker.push(111, "game.exe", "0xA", i as f64 / 60.0, 16.67);
        }
        tracker.push(111, "game.exe", "0xA", 5.0, 16.67);
        let per_pid = tracker.summarize(5.0);
        assert!(
            !per_pid.contains_key(&111),
            "超出 1 秒窗口的旧帧应被丢弃，避免显示陈旧帧率"
        );
    }
}
