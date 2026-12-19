//! 获取主显示器刷新率。Tauri 的 `Monitor` 没有暴露刷新率，这里直接调用系统 API。

#[cfg(target_os = "macos")]
fn platform_refresh_rate() -> Option<u32> {
    use std::ffi::{c_double, c_void};

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGMainDisplayID() -> u32;
        fn CGDisplayCopyDisplayMode(display: u32) -> *mut c_void;
        fn CGDisplayModeGetRefreshRate(mode: *mut c_void) -> c_double;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: *mut c_void);
    }

    unsafe {
        let mode = CGDisplayCopyDisplayMode(CGMainDisplayID());
        if mode.is_null() {
            return None;
        }
        let hz = CGDisplayModeGetRefreshRate(mode);
        CFRelease(mode);
        if hz > 1.0 {
            Some(hz.round() as u32)
        } else {
            None
        }
    }
}

#[cfg(target_os = "windows")]
fn platform_refresh_rate() -> Option<u32> {
    #[repr(C)]
    struct DEVMODEW {
        dm_device_name: [u16; 32],
        dm_spec_version: u16,
        dm_driver_version: u16,
        dm_size: u16,
        dm_driver_extra: u16,
        dm_fields: u32,
        dm_position_x: i32,
        dm_position_y: i32,
        dm_display_orientation: u32,
        dm_display_fixed_output: u32,
        dm_color: i16,
        dm_duplex: i16,
        dm_y_resolution: i16,
        dm_tt_option: i16,
        dm_collate: i16,
        dm_form_name: [u16; 32],
        dm_log_pixels: u16,
        dm_bits_per_pel: u32,
        dm_pels_width: u32,
        dm_pels_height: u32,
        dm_display_flags: u32,
        dm_display_frequency: u32,
        dm_icm_method: u32,
        dm_icm_intent: u32,
        dm_media_type: u32,
        dm_dither_type: u32,
        dm_reserved1: u32,
        dm_reserved2: u32,
        dm_panning_width: u32,
        dm_panning_height: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn EnumDisplaySettingsW(device_name: *const u16, mode_num: u32, dev_mode: *mut DEVMODEW) -> i32;
    }

    const ENUM_CURRENT_SETTINGS: u32 = 0xFFFF_FFFF;
    const DM_DISPLAYFREQUENCY: u32 = 0x40_0000;

    unsafe {
        let mut dm: DEVMODEW = std::mem::zeroed();
        dm.dm_size = std::mem::size_of::<DEVMODEW>() as u16;
        if EnumDisplaySettingsW(std::ptr::null(), ENUM_CURRENT_SETTINGS, &mut dm) == 0 {
            return None;
        }
        // 0 / 1 表示驱动未报告有效刷新率
        if dm.dm_fields & DM_DISPLAYFREQUENCY != 0 && dm.dm_display_frequency > 1 {
            Some(dm.dm_display_frequency)
        } else {
            None
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn platform_refresh_rate() -> Option<u32> {
    None
}

pub fn primary_refresh_rate() -> Option<u32> {
    platform_refresh_rate()
}
