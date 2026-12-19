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
    pub gpu_index: usize,
    pub interval_ms: u64,
}

pub const KNOWN_ITEMS: [&str; 7] = ["fps", "frametime", "cpu", "ram", "gpu", "vram", "resolution"];

impl Default for Config {
    fn default() -> Self {
        Self {
            items: vec![
                "fps".into(),
                "cpu".into(),
                "ram".into(),
                "gpu".into(),
                "vram".into(),
                "resolution".into(),
            ],
            x: -1,
            y: -1,
            width: 520,
            height: 40,
            font_size: 14,
            text_color: "#4ade80".into(),
            bg_color: "#000000".into(),
            bg_opacity: 0.55,
            corner_radius: 8,
            padding: 10,
            align: "center".into(),
            layout: "horizontal".into(),
            display: "simple".into(),
            click_through: true,
            always_on_top: true,
            autostart: false,
            gpu_index: 0,
            interval_ms: 1000,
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
        self.width = self.width.clamp(80, 4000);
        self.height = self.height.clamp(40, 4000);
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
        self
    }

    /// 从配置目录读取，不存在或损坏时返回默认值
    pub fn load(dir: &Path) -> Config {
        let path = dir.join("config.json");
        fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<Config>(&s).ok())
            .map(Config::sanitized)
            .unwrap_or_default()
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
