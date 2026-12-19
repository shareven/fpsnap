//! Windows 开机自启：使用任务计划程序以最高权限启动。
//! 应用需要管理员权限读取 ETW 帧事件；注册表 Run 项在提权应用下会在登录时触发 UAC，
//! 而 `schtasks /RL HIGHEST` 创建的计划任务可以静默以管理员身份启动。

use std::os::windows::process::CommandExt;
use std::process::Command;

const TASK_NAME: &str = "FPSnap";
const LEGACY_RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const LEGACY_RUN_VALUE: &str = "FPSnap";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn hidden(mut cmd: Command) -> Command {
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

/// 返回任务是否存在；查询失败返回 None
pub fn is_enabled() -> Option<bool> {
    let output = hidden(Command::new("schtasks"))
        .arg("/Query")
        .arg("/TN")
        .arg(TASK_NAME)
        .output()
        .ok()?;
    Some(output.status.success())
}

/// 旧版本通过自启插件写入的注册表 Run 项是否存在
pub fn legacy_run_enabled() -> bool {
    hidden(Command::new("reg"))
        .args(["query", LEGACY_RUN_KEY, "/v", LEGACY_RUN_VALUE])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// 删除旧版本的注册表 Run 项
pub fn clear_legacy_run() {
    let _ = hidden(Command::new("reg"))
        .args(["delete", LEGACY_RUN_KEY, "/v", LEGACY_RUN_VALUE, "/f"])
        .output();
}

pub fn set(enable: bool) -> Result<(), String> {
    if enable {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let tr = format!("\"{}\" --autostart", exe.display());
        let output = hidden(Command::new("schtasks"))
            .args(["/Create", "/TN", TASK_NAME, "/TR"])
            .arg(&tr)
            .args(["/SC", "ONLOGON", "/RL", "HIGHEST", "/F"])
            .output()
            .map_err(|e| e.to_string())?;
        if !output.status.success() {
            let msg = String::from_utf8_lossy(&output.stderr);
            return Err(format!("创建开机自启任务失败: {}", msg.trim()));
        }
        clear_legacy_run();
    } else if is_enabled().unwrap_or(false) {
        let output = hidden(Command::new("schtasks"))
            .args(["/Delete", "/TN", TASK_NAME, "/F"])
            .output()
            .map_err(|e| e.to_string())?;
        if !output.status.success() {
            let msg = String::from_utf8_lossy(&output.stderr);
            return Err(format!("删除开机自启任务失败: {}", msg.trim()));
        }
    }
    Ok(())
}
