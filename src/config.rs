use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ScaleMode {
    Fill,
    Fit,
    Stretch,
    Center,
}

impl ScaleMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            ScaleMode::Fill => "Fill",
            ScaleMode::Fit => "Fit",
            ScaleMode::Stretch => "Stretch",
            ScaleMode::Center => "Center",
        }
    }
    pub fn next(&self) -> Self {
        match self {
            ScaleMode::Fill => ScaleMode::Fit,
            ScaleMode::Fit => ScaleMode::Stretch,
            ScaleMode::Stretch => ScaleMode::Center,
            ScaleMode::Center => ScaleMode::Fill,
        }
    }
    pub fn from_str(s: &str) -> Self {
        match s.trim() {
            "Fit" => ScaleMode::Fit,
            "Stretch" => ScaleMode::Stretch,
            "Center" => ScaleMode::Center,
            _ => ScaleMode::Fill,
        }
    }
}

#[derive(Clone)]
pub struct VelaConfig {
    pub video_path: String,
    pub fps: u32,
    pub scale_mode: ScaleMode,
    pub dim_pct: u32,     // 0, 20, 40
    pub half_speed: bool, // false = 1.0x, true = 0.5x
    pub auto_pause: bool,
    pub battery_pause: bool,
    pub rotate_mins: u32, // 0 = off, 5, 15, 30
    pub span_monitors: bool,
    pub blacklist: Vec<String>,
}

impl Default for VelaConfig {
    fn default() -> Self {
        Self {
            video_path: r"C:\Users\rdxwa\Pictures\Wallpapers\wavy-grass.mp4".into(),
            fps: 24,
            scale_mode: ScaleMode::Fill,
            dim_pct: 0,
            half_speed: false,
            auto_pause: true,
            battery_pause: true,
            rotate_mins: 0,
            span_monitors: false,
            blacklist: vec!["javaw.exe".into(), "cs2.exe".into(), "valorant.exe".into()],
        }
    }
}

pub fn config_path() -> PathBuf {
    let appdata = env::var("APPDATA").unwrap_or_else(|_| ".".into());
    PathBuf::from(appdata).join("vela").join("config.txt")
}

pub fn load_config() -> VelaConfig {
    let mut cfg = VelaConfig::default();
    let Ok(raw) = fs::read_to_string(config_path()) else {
        return cfg;
    };
    let trimmed = raw.trim();
    if !trimmed.contains('=') && !trimmed.is_empty() {
        cfg.video_path = trimmed.to_string();
        return cfg;
    }
    for line in raw.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let val = v.trim();
        match k.trim() {
            "video_path" if !val.is_empty() => cfg.video_path = val.to_string(),
            "fps" => cfg.fps = val.parse().unwrap_or(24).clamp(10, 60),
            "scale_mode" => cfg.scale_mode = ScaleMode::from_str(val),
            "dim_pct" => cfg.dim_pct = val.parse().unwrap_or(0).min(60),
            "half_speed" => cfg.half_speed = val == "true",
            "auto_pause" => cfg.auto_pause = val != "false",
            "battery_pause" => cfg.battery_pause = val != "false",
            "rotate_mins" => cfg.rotate_mins = val.parse().unwrap_or(0),
            "span_monitors" => cfg.span_monitors = val == "true",
            "blacklist" => {
                cfg.blacklist = val
                    .split(',')
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect();
            }
            _ => {}
        }
    }
    cfg
}

pub fn save_config(cfg: &VelaConfig) {
    let p = config_path();
    if let Some(parent) = p.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let body = format!(
        "video_path={}\nfps={}\nscale_mode={}\ndim_pct={}\nhalf_speed={}\nauto_pause={}\nbattery_pause={}\nrotate_mins={}\nspan_monitors={}\nblacklist={}\n",
        cfg.video_path,
        cfg.fps,
        cfg.scale_mode.as_str(),
        cfg.dim_pct,
        cfg.half_speed,
        cfg.auto_pause,
        cfg.battery_pause,
        cfg.rotate_mins,
        cfg.span_monitors,
        cfg.blacklist.join(","),
    );
    let _ = fs::write(p, body);
}

pub fn is_supported_media(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "gif" | "webp" | "png" | "jpg" | "jpeg"
    )
}

pub fn list_folder_media(current: &str) -> Vec<String> {
    let p = Path::new(current);
    let dir = if p.is_dir() { p } else { p.parent().unwrap_or_else(|| Path::new(".")) };
    let mut items: Vec<String> = fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|path| path.is_file() && is_supported_media(path))
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    items.sort();
    items
}
