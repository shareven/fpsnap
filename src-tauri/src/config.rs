use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

/// 所有可持久化的用户配置，与前端 `src/shared.ts` 中的 `Config` 一一对应。
/// 位置与尺寸均使用逻辑像素，便于在不同 DPI 的显示器上保持观感一致。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// 显示的监控项，顺序即渲染顺序
    pub items: Vec<String>,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub font_size: u32,
    pub text_color: String,
    pub bg_color: String,
    pub bg_opacity: f64,
    pub corner_radius: u32,
    pub padding: u32,
    pub align: String,
    /// "horizontal"：所有项排成一排；"vertical"：每项一行
    pub layout: String,
    /// "simple"：短标签 + 紧凑数值；"detailed"：中文标签 + 完整数值
    pub display: String,
    pub click_through: bool,
    pub always_on_top: bool,
    pub autostart: bool,
    /// 监控项列表的版本号，用于给旧配置补上新监控项
    pub items_version: u32,
    pub interval_ms: u64,
    /// 手柄控制鼠标总开关（Xbox 手柄在非游戏时充当鼠标 / 键盘）
    pub gamepad_enabled: bool,
    /// 前台窗口是全屏（独占或无边框全屏）时自动暂停手柄控制
    pub gamepad_fullscreen_rule: bool,
    /// 手柄摇杆移鼠标的灵敏度倍率（1.0 为默认）
    pub gamepad_sensitivity: f64,
    /// 摇杆死区（0.0 – 0.5）
    pub gamepad_deadzone: f64,
    /// 游戏名单：前台进程路径命中其中任一项（exe 名或完整路径）时暂停手柄控制
    pub gamepad_game_list: Vec<String>,
    /// 配置结构版本：调整过「默认值」且需要迁移旧配置时 +1，见 `Config::migrate`
    pub schema_version: u32,
}

pub const KNOWN_ITEMS: [&str; 8] = [
    "fps",
    "frametime",
    "cpu",
    "ram",
    "gpu",
    "vram",
    "gputemp",
    "resolution",
];

/// 当前监控项列表版本：每次增删监控项时 +1，并在 `Config::load` 里给旧配置迁移
pub const ITEMS_VERSION: u32 = 3;

/// 当前配置结构版本
pub const SCHEMA_VERSION: u32 = 2;

/// 默认显示项：帧率、显卡占用率、显存、显卡温度
const DEFAULT_ITEMS: [&str; 4] = ["fps", "gpu", "vram", "gputemp"];

/// v1 版本的默认显示项；旧配置若仍与它完全一致，视为"用户没改过"，升级到新的默认组合
const V1_DEFAULT_ITEMS: [&str; 7] = [
    "fps",
    "cpu",
    "ram",
    "gpu",
    "vram",
    "gputemp",
    "resolution",
];

impl Default for Config {
    fn default() -> Self {
        Self {
            items: DEFAULT_ITEMS.iter().map(|s| s.to_string()).collect(),
            x: -1,
            y: -1,
            width: 520,
            height: 40,
            font_size: 14,
            text_color: "#4ade80".into(),
            bg_color: "#000000".into(),
            bg_opacity: 0.35,
            corner_radius: 8,
            padding: 10,
            align: "center".into(),
            layout: "horizontal".into(),
            display: "simple".into(),
            click_through: true,
            always_on_top: true,
            autostart: true,
            items_version: ITEMS_VERSION,
            interval_ms: 1000,
            gamepad_enabled: true,
            gamepad_fullscreen_rule: true,
            gamepad_sensitivity: 1.0,
            gamepad_deadzone: 0.15,
            gamepad_game_list: Vec::new(),
            schema_version: SCHEMA_VERSION,
        }
    }
}

impl Config {
    /// 修正来自前端或旧版本配置文件的非法值
    pub fn sanitized(mut self) -> Self {
        let mut items = Vec::new();
        for it in self.items.drain(..) {
            if KNOWN_ITEMS.contains(&it.as_str()) && !items.contains(&it) {
                items.push(it);
            }
        }
        if items.is_empty() {
            items.push("fps".into());
        }
        self.items = items;
        self.width = self.width.clamp(16, 4000);
        self.height = self.height.clamp(16, 4000);
        self.font_size = self.font_size.clamp(10, 32);
        self.bg_opacity = self.bg_opacity.clamp(0.0, 1.0);
        self.corner_radius = self.corner_radius.min(24);
        self.padding = self.padding.min(24);
        if !matches!(self.align.as_str(), "left" | "center" | "right") {
            self.align = "center".into();
        }
        if !matches!(self.layout.as_str(), "horizontal" | "vertical") {
            self.layout = "horizontal".into();
        }
        if !matches!(self.display.as_str(), "simple" | "detailed") {
            self.display = "simple".into();
        }
        if !is_hex_color(&self.text_color) {
            self.text_color = Self::default().text_color;
        }
        if !is_hex_color(&self.bg_color) {
            self.bg_color = Self::default().bg_color;
        }
        self.interval_ms = self.interval_ms.clamp(500, 5000);
        self.gamepad_sensitivity = sanitize_finite(self.gamepad_sensitivity, 1.0).clamp(0.3, 3.0);
        self.gamepad_deadzone = sanitize_finite(self.gamepad_deadzone, 0.15).clamp(0.0, 0.5);
        let mut games: Vec<String> = Vec::new();
        for g in self.gamepad_game_list.drain(..) {
            let g = g.trim().trim_matches('"').to_string();
            if !g.is_empty() && !games.iter().any(|x| x.as_str().eq_ignore_ascii_case(g.as_str())) {
                games.push(g);
            }
        }
        self.gamepad_game_list = games;
        self
    }

    /// 从配置目录读取，不存在或损坏时返回默认值
    pub fn load(dir: &Path) -> Config {
        let path = dir.join("config.json");
        fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<Config>(&s).ok())
            .map(Config::sanitized)
            .map(Config::migrate_items)
            .map(Config::migrate)
            .unwrap_or_default()
    }

    /// 迁移旧版本配置里的默认值变化：
    /// - v1：悬浮窗背景默认不透明度从 55% 降到 35%。仍是旧默认值的配置视为用户没改过，跟着降
    /// - v2：早期「添加当前游戏」会把切过去的终端 / 资源管理器记成游戏，导致一打开命令行手柄就暂停，
    ///   升级时把这些条目从游戏名单里清掉
    fn migrate(mut self) -> Self {
        if self.schema_version < 1 {
            if (self.bg_opacity - 0.55).abs() < 1e-6 {
                self.bg_opacity = Self::default().bg_opacity;
            }
            self.schema_version = 1;
        }
        if self.schema_version < 2 {
            self.gamepad_game_list
                .retain(|g| !crate::gamepad::is_shell_program(g));
            self.schema_version = SCHEMA_VERSION;
        }
        self
    }

    /// 给旧版本配置迁移监控项（只做一次，做过后写入 `items_version`）
    fn migrate_items(mut self) -> Self {
        if self.items_version >= ITEMS_VERSION {
            return self;
        }
        if self.items_version < 1 {
            // v1：新增显存与显卡温度，紧跟在 GPU 占用率后面（倒序插入保证最终顺序）
            for key in ["gputemp", "vram"] {
                if self.items.iter().any(|i| i == key) {
                    continue;
                }
                let pos = self
                    .items
                    .iter()
                    .position(|i| i == "gpu")
                    .map(|p| p + 1)
                    .unwrap_or(self.items.len());
                self.items.insert(pos, key.to_string());
            }
        }
        if self.items_version < 2 {
            // v2：若用户从未改过监控项（仍是 v1 默认组合），直接换成新的默认四项
            if same_set(&self.items, &V1_DEFAULT_ITEMS) {
                self.items = DEFAULT_ITEMS.iter().map(|s| s.to_string()).collect();
            }
        }
        if self.items_version < 3 {
            // v3：移除 CPU 温度（Windows 只能读 ACPI 热区，与硬件监控软件差异较大）
            self.items.retain(|i| i != "cputemp");
        }
        self.items_version = ITEMS_VERSION;
        self
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(dir.join("config.json"), json).map_err(|e| e.to_string())
    }
}

fn is_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// 来自前端 / 配置文件的浮点数可能是 NaN 或无穷，非法时退回默认值
fn sanitize_finite(v: f64, default: f64) -> f64 {
    if v.is_finite() {
        v
    } else {
        default
    }
}

/// 忽略顺序比较两个监控项列表是否一致
fn same_set(a: &[String], b: &[&str]) -> bool {
    a.len() == b.len() && b.iter().all(|x| a.iter().any(|y| y == x))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_items_are_the_four_requested() {
        let cfg = Config::default();
        assert_eq!(cfg.items, vec!["fps", "gpu", "vram", "gputemp"]);
        assert_eq!(cfg.items_version, ITEMS_VERSION);
    }

    #[test]
    fn untouched_v1_config_switches_to_new_defaults() {
        let mut cfg = Config::default();
        cfg.items = V1_DEFAULT_ITEMS.iter().map(|s| s.to_string()).collect();
        cfg.items_version = 1;
        let cfg = cfg.migrate_items();
        assert_eq!(cfg.items, vec!["fps", "gpu", "vram", "gputemp"]);
        assert_eq!(cfg.items_version, ITEMS_VERSION);
    }

    #[test]
    fn customized_config_keeps_items() {
        let mut cfg = Config::default();
        cfg.items = vec!["fps".into(), "cpu".into(), "ram".into()];
        cfg.items_version = 1;
        let cfg = cfg.migrate_items();
        assert_eq!(cfg.items, vec!["fps", "cpu", "ram"]);
    }

    #[test]
    fn cpu_temp_is_dropped_on_upgrade() {
        let mut cfg = Config::default();
        cfg.items = vec!["fps".into(), "cpu".into(), "cputemp".into(), "gpu".into()];
        cfg.items_version = 2;
        let cfg = cfg.migrate_items();
        assert_eq!(cfg.items, vec!["fps", "cpu", "gpu"]);
        assert_eq!(cfg.items_version, ITEMS_VERSION);
    }

    #[test]
    fn migration_is_idempotent() {
        let cfg = Config::default();
        let once = cfg.clone().migrate_items();
        let twice = once.clone().migrate_items();
        assert_eq!(once.items, twice.items);
    }

    #[test]
    fn v0_config_gets_vram_and_gpu_temp_then_new_defaults() {
        let mut cfg = Config::default();
        cfg.items = vec!["fps".into(), "cpu".into(), "ram".into(), "gpu".into(), "resolution".into()];
        cfg.items_version = 0;
        let cfg = cfg.migrate_items();
        assert_eq!(cfg.items, vec!["fps", "gpu", "vram", "gputemp"]);
    }

    #[test]
    fn unknown_items_are_dropped() {
        let mut cfg = Config::default();
        cfg.items = vec!["fps".into(), "bogus".into(), "cpu".into()];
        let cfg = cfg.sanitized();
        assert_eq!(cfg.items, vec!["fps", "cpu"]);
    }

    #[test]
    fn gamepad_defaults_are_on_and_sane() {
        let cfg = Config::default();
        assert!(cfg.gamepad_enabled);
        assert!(cfg.gamepad_fullscreen_rule);
        assert!((cfg.gamepad_deadzone - 0.15).abs() < 1e-9);
        assert!(cfg.gamepad_game_list.is_empty());
    }

    #[test]
    fn gamepad_settings_are_sanitized() {
        let mut cfg = Config::default();
        cfg.gamepad_sensitivity = f64::NAN;
        cfg.gamepad_deadzone = 9.0;
        cfg.gamepad_game_list = vec!["  ".into(), " Game.exe ".into(), "game.exe".into(), "\"D:\\G\\a.exe\"".into()];
        let cfg = cfg.sanitized();
        assert_eq!(cfg.gamepad_sensitivity, 1.0);
        assert_eq!(cfg.gamepad_deadzone, 0.5);
        assert_eq!(cfg.gamepad_game_list, vec!["Game.exe", "D:\\G\\a.exe"]);
    }

    #[test]
    fn untouched_old_bg_opacity_follows_new_default() {
        let mut cfg = Config::default();
        cfg.schema_version = 0;
        cfg.bg_opacity = 0.55;
        let cfg = cfg.migrate();
        assert!((cfg.bg_opacity - 0.35).abs() < 1e-9);
        assert_eq!(cfg.schema_version, SCHEMA_VERSION);
    }

    #[test]
    fn customized_bg_opacity_is_kept() {
        let mut cfg = Config::default();
        cfg.schema_version = 0;
        cfg.bg_opacity = 0.8;
        let cfg = cfg.migrate();
        assert!((cfg.bg_opacity - 0.8).abs() < 1e-9);
        assert_eq!(cfg.schema_version, SCHEMA_VERSION);
    }

    #[test]
    fn shell_programs_are_removed_from_game_list_on_upgrade() {
        let mut cfg = Config::default();
        cfg.schema_version = 1;
        cfg.gamepad_game_list = vec![
            "D:\\Games\\a.exe".into(),
            "C:\\Windows\\System32\\cmd.exe".into(),
            "C:\\Program Files\\PowerShell\\7\\pwsh.exe".into(),
        ];
        let cfg = cfg.migrate();
        assert_eq!(cfg.gamepad_game_list, vec!["D:\\Games\\a.exe"]);
        assert_eq!(cfg.schema_version, SCHEMA_VERSION);
    }

    #[test]
    fn game_list_is_untouched_once_migrated() {
        let mut cfg = Config::default();
        cfg.gamepad_game_list = vec!["cmd.exe".into()];
        let cfg = cfg.clone().migrate();
        assert_eq!(cfg.gamepad_game_list, vec!["cmd.exe"]);
    }
}
