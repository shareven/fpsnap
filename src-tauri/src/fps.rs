//! 原生帧率测量。
//!
//! macOS 的 WKWebView 会把 `requestAnimationFrame` 限制在 60Hz，无法反映 ProMotion 等
//! 高刷新率屏幕的真实刷新帧率，因此改用 CoreVideo 的 `CVDisplayLink`（随显示器垂直同步
//! 触发，每帧回调一次）在 Rust 侧计数。Windows / Linux 的 WebView 则直接使用前端 rAF。

#[cfg(target_os = "macos")]
mod platform {
    use std::ffi::{c_int, c_void};

    type CVOptionFlags = u64;
    type CVDisplayLinkOutputCallback = extern "C" fn(
        *mut c_void,
        *const c_void,
        *const c_void,
        CVOptionFlags,
        *mut CVOptionFlags,
        *mut c_void,
    ) -> c_int;

    #[link(name = "CoreVideo", kind = "framework")]
    extern "C" {
        fn CVDisplayLinkCreateWithActiveCGDisplays(link: *mut *mut c_void) -> c_int;
        fn CVDisplayLinkSetOutputCallback(
            link: *mut c_void,
            callback: CVDisplayLinkOutputCallback,
            user_info: *mut c_void,
        ) -> c_int;
        fn CVDisplayLinkStart(link: *mut c_void) -> c_int;
    }

    static FRAMES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    extern "C" fn on_frame(
        _: *mut c_void,
        _: *const c_void,
        _: *const c_void,
        _: CVOptionFlags,
        _: *mut CVOptionFlags,
        _: *mut c_void,
    ) -> c_int {
        FRAMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        0 // kCVReturnSuccess
    }

    /// 启动 DisplayLink；返回是否成功
    pub fn start() -> bool {
        unsafe {
            let mut link: *mut c_void = std::ptr::null_mut();
            if CVDisplayLinkCreateWithActiveCGDisplays(&mut link) != 0 || link.is_null() {
                return false;
            }
            if CVDisplayLinkSetOutputCallback(link, on_frame, std::ptr::null_mut()) != 0 {
                return false;
            }
            CVDisplayLinkStart(link) == 0
        }
    }

    pub fn frames() -> u64 {
        FRAMES.load(std::sync::atomic::Ordering::Relaxed)
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    pub fn start() -> bool {
        false
    }
    pub fn frames() -> u64 {
        0
    }
}

/// 当前平台是否使用原生帧率（否则由前端 rAF 统计）
pub fn is_native() -> bool {
    cfg!(target_os = "macos")
}

/// 启动原生帧率计数
pub fn start() -> bool {
    is_native() && platform::start()
}

pub fn frames() -> u64 {
    platform::frames()
}
