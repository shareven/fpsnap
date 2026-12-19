// 阻止 Windows 发行版启动时弹出控制台
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    fpsnap_lib::run()
}
