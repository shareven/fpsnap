//! CPU 温度采样（Windows）。
//!
//! Windows 没有通用的 CPU 温度 API，只能通过 WMI 读 ACPI 热区
//! （`root\WMI` 命名空间下的 `MSAcpi_ThermalZoneTemperature`），需要管理员权限——
//! 本应用启动时已提权，正好满足。
//!
//! 为什么不直接用 sysinfo 的 `Components`：它在 Windows 上要调用
//! `CoInitializeSecurity`，而该函数**每个进程只能成功调用一次**。Tauri / WebView2
//! 启动时已经调用过，sysinfo 再次调用会拿到 `RPC_E_TOO_LATE`，它把这种"已初始化"
//! 当成致命错误直接放弃，导致一个传感器都读不到（实测 `0 sensor(s)`）。
//! 这里自己实现查询，对"已初始化"的情况照常继续。
//!
//! 主板 / 笔记本不提供 ACPI 热区时返回 `None`，前端显示 `--`，不会显示成 0°C。

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use windows::core::{w, BSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::Wmi::{
    IEnumWbemClassObject, IWbemLocator, IWbemServices, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WbemLocator,
};

/// 读数低于该值视为传感器未上报有效数据
const TEMP_MIN: f32 = 1.0;
/// 读数高于该值视为异常
const TEMP_MAX: f32 = 150.0;
/// 单次 WMI 取值超时（毫秒）
const QUERY_TIMEOUT_MS: i32 = 3000;
/// 采样周期：ACPI 热区刷新很慢，没必要每秒查一次
const POLL_INTERVAL: Duration = Duration::from_secs(3);

/// CPU 温度探针。
///
/// WMI 查询较慢（几十毫秒），所以放到独立线程按固定周期刷新，
/// `sample()` 只读缓存，不会阻塞采样线程。
pub struct CpuTempProbe {
    latest: Arc<Mutex<Option<f32>>>,
    started: bool,
}

impl Default for CpuTempProbe {
    fn default() -> Self {
        Self::new()
    }
}

impl CpuTempProbe {
    pub fn new() -> Self {
        Self {
            latest: Arc::new(Mutex::new(None)),
            started: false,
        }
    }

    /// 读取最近一次采到的温度；首次调用会启动后台采样线程
    pub fn sample(&mut self) -> Option<f32> {
        if !self.started {
            self.started = true;
            let latest = self.latest.clone();
            thread::spawn(move || {
                // COM 必须在线程内初始化；已初始化时返回错误，忽略即可
                let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                let mut logged = false;
                loop {
                    let temp = query_cpu_temp();
                    let stop = temp.is_none();
                    if let Ok(mut guard) = latest.lock() {
                        *guard = temp;
                    }
                    // 首次查询的结果记进诊断日志，便于确认这台机器是否提供热区
                    if !logged {
                        logged = true;
                        crate::fps_win::diag_once(format!(
                            "cpu temp: first query -> {temp:?}"
                        ));
                    }
                    // 查不到传感器就结束线程，避免在不支持的机器上空转
                    if stop {
                        return;
                    }
                    thread::sleep(POLL_INTERVAL);
                }
            });
            // 给首次查询一点时间，避免启动后第一帧就显示 `--`
            thread::sleep(Duration::from_millis(120));
        }
        self.latest.lock().ok().and_then(|g| *g)
    }
}

/// 查询一次 ACPI 热区温度（℃）。多个热区时取最高温。
fn query_cpu_temp() -> Option<f32> {
    unsafe {
        let locator: IWbemLocator =
            CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
        let services: IWbemServices = locator
            .ConnectServer(
                &BSTR::from("root\\WMI"),
                &BSTR::new(),
                &BSTR::new(),
                &BSTR::new(),
                0,
                &BSTR::new(),
                None,
            )
            .ok()?;

        // 设置代理安全级别。进程内安全性已由 Tauri 初始化过时这里会失败，
        // 但那不影响查询，因此忽略错误继续。
        let _ = CoSetProxyBlanket(
            &services,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        );

        let enumerator: IEnumWbemClassObject = services
            .ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from("SELECT * FROM MSAcpi_ThermalZoneTemperature"),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )
            .ok()?;

        let mut best: Option<f32> = None;
        loop {
            let mut objects = [None; 1];
            let mut returned: u32 = 0;
            let hr = enumerator.Next(QUERY_TIMEOUT_MS, &mut objects, &mut returned);
            if returned == 0 || hr.is_err() {
                break;
            }
            let Some(obj) = objects[0].as_ref() else {
                break;
            };

            let mut variant = VARIANT::default();
            if obj
                .Get(w!("CurrentTemperature"), 0, &mut variant, None, None)
                .is_err()
            {
                continue;
            }
            // WMI 返回的单位是 0.1 开尔文
            let temp = (variant.Anonymous.decVal.Anonymous2.Lo64 as f64 / 10.0 - 273.15) as f32;
            if (TEMP_MIN..=TEMP_MAX).contains(&temp) {
                best = Some(best.map_or(temp, |b| b.max(temp)));
            }
        }
        best
    }
}
