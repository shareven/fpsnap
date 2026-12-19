use serde::Serialize;
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};

use crate::cpu_temp::CpuTempProbe;
use crate::gpu::{GpuProbe, GpuSample};

/// 推送给前端的一帧监控数据
#[derive(Clone, Serialize)]
pub struct Metrics {
    pub cpu: f32,
    /// CPU 温度（℃），拿不到时为 None
    pub cpu_temp: Option<f32>,
    pub mem_used: u64,
    pub mem_total: u64,
    /// 当前正在使用的显卡（只上报一块）
    pub gpu: Option<GpuSample>,
    /// 悬浮窗所在显示器的物理分辨率与刷新率
    pub res_w: u32,
    pub res_h: u32,
    pub refresh: Option<u32>,
    pub scale: f64,
}

pub struct Collector {
    sys: Result<System, sysinfo::Error>,
    gpu: GpuProbe,
    cpu_temp: CpuTempProbe,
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
            gpu: GpuProbe::new(),
            cpu_temp: CpuTempProbe::new(),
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

        Metrics {
            cpu,
            cpu_temp: self.cpu_temp.sample(),
            mem_used,
            mem_total,
            gpu: self.gpu.sample(),
            res_w: 0,
            res_h: 0,
            refresh: None,
            scale: 1.0,
        }
    }
}
