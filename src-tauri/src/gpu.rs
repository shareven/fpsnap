//! 显卡采样：只上报"当前正在使用"的那一块显卡，不展示多显卡列表。
//!
//! 1. 机器上有 NVIDIA 显卡时，用 `nvidia-smi` 长驻子进程（`-l 1`）流式读取
//!    占用率 / 显存 / 温度，一次拿全，且占用率不会超过 100%；
//! 2. 否则回退到 sysinfo（只有占用率与显存，没有温度）。
//!
//! sysinfo 在 Windows 上把一块显卡的多个引擎占用率相加，结果可能超过 100%
//! （例如 107%），所以回退路径会把占用率钳制到 0–100%。

use std::cmp::Ordering;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use sysinfo::Gpus;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// 超过该时间没有新数据就认为 nvidia-smi 已经不可用
const NV_STALE: Duration = Duration::from_secs(4);
/// nvidia-smi 启动失败后的重试间隔
const NV_RETRY: Duration = Duration::from_secs(5);

/// 推送给前端的一块显卡数据
#[derive(Clone, Debug, Default, Serialize)]
pub struct GpuSample {
    pub name: String,
    /// 占用率 0–100
    pub usage: f32,
    /// 已用显存（字节）
    pub mem_used: u64,
    /// 显存总量（字节）
    pub mem_total: u64,
    /// 核心温度（℃），拿不到时为 None
    pub temp: Option<f32>,
}

#[derive(Clone)]
struct NvRow {
    index: u32,
    at: Instant,
    sample: GpuSample,
}

struct NvSmi {
    child: Child,
    rows: Arc<Mutex<Vec<NvRow>>>,
}

pub struct GpuProbe {
    nv_path: Option<PathBuf>,
    nv: Option<NvSmi>,
    nv_last_try: Option<Instant>,
    sysinfo: Option<Gpus>,
}

impl Default for GpuProbe {
    fn default() -> Self {
        Self::new()
    }
}

impl GpuProbe {
    pub fn new() -> Self {
        Self {
            nv_path: locate_nvidia_smi(),
            nv: None,
            nv_last_try: None,
            sysinfo: None,
        }
    }

    /// 采样一次。优先 nvidia-smi（占用率 / 显存 / 温度），不可用时回退 sysinfo。
    pub fn sample(&mut self) -> Option<GpuSample> {
        if self.nv_path.is_some() {
            self.ensure_nv();
            if let Some(nv) = self.nv.as_mut() {
                if let Some(sample) = read_nv(nv) {
                    return Some(sample);
                }
            }
            // nvidia-smi 存在但暂时没有数据（例如刚启动）：本轮先不报，避免闪烁
            if self.nv.is_some() {
                return None;
            }
        }
        self.sample_sysinfo()
    }

    /// 确保 nvidia-smi 子进程在跑；异常退出时按间隔重试
    fn ensure_nv(&mut self) {
        if let Some(nv) = self.nv.as_mut() {
            if matches!(nv.child.try_wait(), Ok(Some(_)) | Err(_)) {
                self.nv = None;
            } else {
                return;
            }
        }
        let retry_ok = self
            .nv_last_try
            .map(|t| t.elapsed() >= NV_RETRY)
            .unwrap_or(true);
        if !retry_ok {
            return;
        }
        self.nv_last_try = Some(Instant::now());
        if let Some(path) = self.nv_path.clone() {
            self.nv = spawn_nv(&path);
        }
    }

    fn sample_sysinfo(&mut self) -> Option<GpuSample> {
        if self.sysinfo.is_none() {
            self.sysinfo = Gpus::new().ok();
        }
        let list = self.sysinfo.as_mut()?;
        list.refresh(false);

        let mut best: Option<GpuSample> = None;
        for g in list.iter() {
            let usage = g.usage().unwrap_or(0.0).clamp(0.0, 100.0);
            let sample = GpuSample {
                name: gpu_name(g),
                usage,
                mem_used: g.used_memory().unwrap_or(0),
                mem_total: g.total_memory().unwrap_or(0),
                temp: None,
            };
            let better = match &best {
                None => true,
                Some(b) => usage > b.usage,
            };
            if better {
                best = Some(sample);
            }
        }
        best
    }
}

// ---------------- nvidia-smi ----------------

fn locate_nvidia_smi() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(root) = std::env::var_os("SystemRoot") {
        candidates.push(PathBuf::from(&root).join("System32").join("nvidia-smi.exe"));
    }
    candidates.push(PathBuf::from(r"C:\Windows\System32\nvidia-smi.exe"));
    candidates.push(PathBuf::from(
        r"C:\Program Files\NVIDIA Corporation\NVSMI\nvidia-smi.exe",
    ));
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            candidates.push(dir.join("nvidia-smi.exe"));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

fn spawn_nv(path: &PathBuf) -> Option<NvSmi> {
    let mut cmd = Command::new(path);
    cmd.args([
        "-l",
        "1",
        "--query-gpu=index,name,utilization.gpu,memory.used,memory.total,temperature.gpu",
        "--format=csv,noheader,nounits",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let rows = Arc::new(Mutex::new(Vec::new()));
    let sink = rows.clone();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some((index, sample)) = parse_nv_line(&line) {
                if let Ok(mut guard) = sink.lock() {
                    guard.retain(|r: &NvRow| r.index != index);
                    guard.push(NvRow {
                        index,
                        at: Instant::now(),
                        sample,
                    });
                }
            }
        }
    });
    Some(NvSmi { child, rows })
}

/// 解析一行 `index, name, utilization, mem.used, mem.total, temperature`
fn parse_nv_line(line: &str) -> Option<(u32, GpuSample)> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    let parts: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
    if parts.len() < 6 {
        return None;
    }
    let index = parts[0].parse::<u32>().ok()?;
    let tail = parts.len() - 4;
    let name = parts[1..tail].join(", ").trim().to_string();
    let usage = parse_f32(parts[tail]).unwrap_or(0.0).clamp(0.0, 100.0);
    let mem_used = parse_f32(parts[tail + 1]).unwrap_or(0.0);
    let mem_total = parse_f32(parts[tail + 2]).unwrap_or(0.0);
    let temp = parse_f32(parts[tail + 3]);

    Some((
        index,
        GpuSample {
            name: if name.is_empty() {
                "NVIDIA GPU".into()
            } else {
                name
            },
            usage,
            mem_used: mib_to_bytes(mem_used),
            mem_total: mib_to_bytes(mem_total),
            temp,
        },
    ))
}

fn parse_f32(s: &str) -> Option<f32> {
    let v = s.trim().parse::<f32>().ok()?;
    if v.is_finite() {
        Some(v)
    } else {
        None
    }
}

fn mib_to_bytes(mib: f32) -> u64 {
    if mib <= 0.0 {
        return 0;
    }
    (mib as f64 * 1024.0 * 1024.0) as u64
}

/// 取最新的一批数据里占用率最高的那块显卡（并列时取显存占用更高的）
fn read_nv(nv: &mut NvSmi) -> Option<GpuSample> {
    let rows = nv.rows.lock().ok()?;
    let mut latest: HashMap<u32, &NvRow> = HashMap::new();
    for row in rows.iter() {
        if row.at.elapsed() <= NV_STALE {
            latest.insert(row.index, row);
        }
    }
    let best = latest.values().cloned().max_by(|a, b| {
        a.sample
            .usage
            .partial_cmp(&b.sample.usage)
            .unwrap_or(Ordering::Equal)
            .then(
                a.sample
                    .mem_used
                    .partial_cmp(&b.sample.mem_used)
                    .unwrap_or(Ordering::Equal),
            )
            .then(b.index.cmp(&a.index))
    })?;
    Some(best.sample.clone())
}

// ---------------- sysinfo 回退 ----------------

fn gpu_name(g: &sysinfo::Gpu) -> String {
    let vendor = g.vendor().map(str::trim);
    let model = g.model().map(str::trim);
    match (vendor, model) {
        (Some(v), Some(m)) if m.contains(v) => m.to_string(),
        (Some(v), Some(m)) => format!("{v} {m}"),
        (Some(v), None) => v.to_string(),
        (None, Some(m)) => m.to_string(),
        (None, None) => "GPU".to_string(),
    }
}
