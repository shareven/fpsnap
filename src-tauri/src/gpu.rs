//! 显卡采样：只上报"当前正在使用"的那一块显卡，不展示多显卡列表。
//!
//! 1. 机器上有 NVIDIA 显卡时，用 `nvidia-smi` 长驻子进程（`-l 1`）流式读取
//!    占用率 / 显存 / 温度，一次拿全，且占用率不会超过 100%；
//! 2. 否则回退到 sysinfo（只有占用率与显存，没有温度）。
//!
//! sysinfo 在 Windows 上把一块显卡的多个引擎占用率相加，结果可能超过 100%
//! （例如 107%），所以回退路径会把占用率钳制到 0–100%。
//!
//! sysinfo 在 Windows 上的已用显存来自 DXGI `QueryVideoMemoryInfo`，AMD / Intel
//! 驱动对它返回 0（显示 N/A/16GB）。回退路径改用性能计数器
//! `\GPU Adapter Memory(*)\Dedicated Usage`（任务管理器同源，各厂商通用）。

use std::cmp::Ordering;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use self::adapter_mem::AdapterMem;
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
    adapter_mem: AdapterMem,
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
            adapter_mem: AdapterMem::new(),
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
        self.adapter_mem.refresh();

        let mut best: Option<GpuSample> = None;
        for g in list.iter() {
            let usage = g.usage().unwrap_or(0.0).clamp(0.0, 100.0);
            let sample = GpuSample {
                name: gpu_name(g),
                usage,
                // 性能计数器拿不到时（无计数器 / 名称对不上）回退 sysinfo 的值
                mem_used: self
                    .adapter_mem
                    .used_memory(g.model())
                    .unwrap_or_else(|| g.used_memory().unwrap_or(0)),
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

// ---------------- 已用显存（Windows 性能计数器） ----------------

#[cfg(windows)]
mod adapter_mem {
    use std::collections::HashMap;

    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    use windows::Win32::System::Performance::{
        PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
        PdhOpenQueryW, PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE_ITEM_W,
        PDH_FMT_LARGE, PDH_HCOUNTER, PDH_HQUERY,
    };

    /// 显卡 LUID（HighPart, LowPart），性能计数器实例名里带的就是它
    type Luid = (i32, u32);

    const COUNTER: &str = r"\GPU Adapter Memory(*)\Dedicated Usage";

    pub struct AdapterMem {
        /// DXGI 枚举到的显卡：描述（即 sysinfo 的 model）→ LUID
        luids: Vec<(String, Luid)>,
        query: Option<(PDH_HQUERY, PDH_HCOUNTER)>,
        used: HashMap<Luid, u64>,
    }

    impl AdapterMem {
        pub fn new() -> Self {
            let query = open_counter();
            // 先收一次，避免首轮采样的原始计数器还没有值
            if let Some((q, _)) = query {
                unsafe { PdhCollectQueryData(q) };
            }
            Self {
                luids: enum_adapter_luids(),
                query,
                used: HashMap::new(),
            }
        }

        /// 采集一次，按 LUID 汇总
        pub fn refresh(&mut self) {
            self.used.clear();
            let Some((query, counter)) = self.query else {
                return;
            };
            unsafe {
                if PdhCollectQueryData(query) != 0 {
                    return;
                }
                let mut size = 0u32;
                let mut count = 0u32;
                // 先问缓冲区大小
                PdhGetFormattedCounterArrayW(counter, PDH_FMT_LARGE, &mut size, &mut count, None);
                if size == 0 || count == 0 {
                    return;
                }
                let mut buf = vec![0u8; size as usize];
                let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
                if PdhGetFormattedCounterArrayW(
                    counter,
                    PDH_FMT_LARGE,
                    &mut size,
                    &mut count,
                    Some(items),
                ) != 0
                {
                    return;
                }
                for item in std::slice::from_raw_parts(items, count as usize) {
                    // 实例名形如 luid_0x00000000_0x0000c9ab_phys_0，同一块卡可能有多段，累加
                    let Some(luid) = parse_luid(&item.szName.to_string().unwrap_or_default())
                    else {
                        continue;
                    };
                    if !matches!(
                        item.FmtValue.CStatus,
                        PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA
                    ) {
                        continue;
                    }
                    *self.used.entry(luid).or_insert(0) +=
                        item.FmtValue.Anonymous.largeValue.max(0) as u64;
                }
            }
        }

        /// 按显卡描述取已用显存，拿不到返回 None
        pub fn used_memory(&self, model: Option<&str>) -> Option<u64> {
            let model = model?.trim();
            let luid = self
                .luids
                .iter()
                .find(|(desc, _)| desc.as_str() == model)
                .map(|(_, l)| *l)?;
            self.used.get(&luid).copied()
        }
    }

    impl Drop for AdapterMem {
        fn drop(&mut self) {
            if let Some((query, _)) = self.query {
                unsafe { PdhCloseQuery(query) };
            }
        }
    }

    fn open_counter() -> Option<(PDH_HQUERY, PDH_HCOUNTER)> {
        let path: Vec<u16> = COUNTER.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let mut query = PDH_HQUERY::default();
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            let mut counter = PDH_HCOUNTER::default();
            if PdhAddEnglishCounterW(query, PCWSTR::from_raw(path.as_ptr()), 0, &mut counter) != 0 {
                PdhCloseQuery(query);
                return None;
            }
            Some((query, counter))
        }
    }

    /// DXGI 枚举显卡，取描述与 LUID
    fn enum_adapter_luids() -> Vec<(String, Luid)> {
        let mut out = Vec::new();
        unsafe {
            let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
                return out;
            };
            let mut i = 0;
            while let Ok(adapter) = factory.EnumAdapters1(i) {
                i += 1;
                let Ok(desc) = adapter.GetDesc1() else {
                    continue;
                };
                let len = desc
                    .Description
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(desc.Description.len());
                let name = String::from_utf16_lossy(&desc.Description[..len])
                    .trim()
                    .to_string();
                out.push((name, (desc.AdapterLuid.HighPart, desc.AdapterLuid.LowPart)));
            }
        }
        out
    }

    /// 从实例名 `luid_0x00000000_0x0000c9ab_phys_0` 取 LUID
    fn parse_luid(name: &str) -> Option<Luid> {
        let rest = &name[name.find("luid_0x")? + 7..];
        let mut parts = rest.split('_');
        let high = u32::from_str_radix(parts.next()?, 16).ok()? as i32;
        let low = u32::from_str_radix(parts.next()?.strip_prefix("0x")?, 16).ok()?;
        Some((high, low))
    }
}

#[cfg(not(windows))]
mod adapter_mem {
    /// 非 Windows 平台没有该性能计数器，直接回退 sysinfo
    pub struct AdapterMem;

    impl AdapterMem {
        pub fn new() -> Self {
            Self
        }

        pub fn refresh(&mut self) {}

        pub fn used_memory(&self, _model: Option<&str>) -> Option<u64> {
            None
        }
    }
}
