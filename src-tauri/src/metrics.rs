use serde::Serialize;
use sysinfo::{CpuRefreshKind, Gpu, Gpus, MemoryRefreshKind, RefreshKind, System};

#[derive(Clone, Serialize)]
pub struct GpuStat {
    pub name: String,
    pub usage: f32,
    pub vram_used: u64,
    pub vram_total: u64,
    /// 统一内存架构（如 Apple Silicon）：GPU 与系统共享内存，无法单独统计显存
    pub unified: bool,
}

/// 推送给前端的一帧监控数据
#[derive(Clone, Serialize)]
pub struct Metrics {
    pub cpu: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    pub gpus: Vec<GpuStat>,
    /// 悬浮窗所在显示器的物理分辨率与刷新率
    pub res_w: u32,
    pub res_h: u32,
    pub refresh: Option<u32>,
    pub scale: f64,
}

pub struct Collector {
    sys: Result<System, sysinfo::Error>,
    gpus: Option<Gpus>,
}

impl Default for Collector {
    fn default() -> Self {
        Self::new()
    }
}

impl Collector {
    pub fn new() -> Self {
        let sys = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::everything())
                .with_memory(MemoryRefreshKind::everything()),
        );
        Self {
            sys,
            gpus: Gpus::new().ok(),
        }
    }

    /// 采样一次 CPU / 内存 / GPU。首次采样后 CPU 占用率需要再采样一次才有意义。
    pub fn refresh(&mut self) -> Metrics {
        let (cpu, mem_used, mem_total) = match self.sys.as_mut() {
            Ok(sys) => {
                sys.refresh_cpu_usage();
                sys.refresh_memory();
                (sys.global_cpu_usage(), sys.used_memory(), sys.total_memory())
            }
            Err(_) => (0.0, 0, 0),
        };

        let mut gpus = Vec::new();
        if let Some(list) = self.gpus.as_mut() {
            list.refresh(false);
            gpus = list.iter().map(gpu_stat).collect();
        }

        Metrics {
            cpu,
            mem_used,
            mem_total,
            gpus,
            res_w: 0,
            res_h: 0,
            refresh: None,
            scale: 1.0,
        }
    }
}

fn gpu_stat(g: &Gpu) -> GpuStat {
    let vendor = g.vendor().map(str::trim);
    let model = g.model().map(str::trim);
    let name = match (vendor, model) {
        (Some(v), Some(m)) if m.contains(v) => m.to_string(),
        (Some(v), Some(m)) => format!("{v} {m}"),
        (Some(v), None) => v.to_string(),
        (None, Some(m)) => m.to_string(),
        (None, None) => "GPU".to_string(),
    };
    let vram_used = g.used_memory().unwrap_or(0);
    let vram_total = g.total_memory().unwrap_or(0);
    GpuStat {
        name,
        usage: g.usage().unwrap_or(0.0),
        vram_used,
        vram_total,
        unified: vram_total == 0,
    }
}
