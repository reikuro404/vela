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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TaskbarAlign {
    Center,
    Left,
    Right,
}

impl TaskbarAlign {
    pub fn as_str(&self) -> &'static str {
        match self {
            TaskbarAlign::Center => "Center",
            TaskbarAlign::Left => "Left",
            TaskbarAlign::Right => "Right",
        }
    }
    pub fn from_str(s: &str) -> Self {
        match s.trim() {
            "Left" => TaskbarAlign::Left,
            "Right" => TaskbarAlign::Right,
            _ => TaskbarAlign::Center,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TaskbarEasing {
    None,
    Linear,
    Cubic,
    Sine,
    Quint,
    Back,
    Bounce,
    Elastic,
    Expo,
}

impl TaskbarEasing {
    pub fn as_str(&self) -> &'static str {
        match self {
            TaskbarEasing::None => "None",
            TaskbarEasing::Linear => "Linear",
            TaskbarEasing::Cubic => "Cubic",
            TaskbarEasing::Sine => "Sine",
            TaskbarEasing::Quint => "Quint",
            TaskbarEasing::Back => "Back",
            TaskbarEasing::Bounce => "Bounce",
            TaskbarEasing::Elastic => "Elastic",
            TaskbarEasing::Expo => "Expo",
        }
    }
    pub fn from_str(s: &str) -> Self {
        match s.trim() {
            "None" => TaskbarEasing::None,
            "Linear" => TaskbarEasing::Linear,
            "Sine" => TaskbarEasing::Sine,
            "Quint" => TaskbarEasing::Quint,
            "Back" => TaskbarEasing::Back,
            "Bounce" => TaskbarEasing::Bounce,
            "Elastic" => TaskbarEasing::Elastic,
            "Expo" => TaskbarEasing::Expo,
            _ => TaskbarEasing::Cubic,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TaskbarStyle {
    Default,
    Transparent,
}

impl TaskbarStyle {
    pub fn as_str(&self) -> &'static str {
        match self {
            TaskbarStyle::Default => "Default",
            TaskbarStyle::Transparent => "Transparent",
        }
    }
    pub fn from_str(s: &str) -> Self {
        match s.trim() {
            "Default" => TaskbarStyle::Default,
            _ => TaskbarStyle::Transparent,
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
    pub rotate_mins: u32, // 0 = off, 1, 5, 15, 30
    pub shuffle: bool,
    pub span_monitors: bool,
    pub sequence: Vec<String>,
    pub blacklist: Vec<String>,
    pub tb_enabled: bool,
    pub tb_align: TaskbarAlign,
    pub tb_center_primary: bool,
    pub tb_center_secondary: bool,
    pub tb_center_screen: bool,
    pub tb_offset_x: i32,
    pub tb_animation: TaskbarEasing,
    pub tb_anim_ms: u32,
    pub tb_style: TaskbarStyle,
    pub tb_color: String,
    pub tb_opacity: u8,
    pub tb_revert_on_exit: bool,
    pub tb_revert_on_max: bool,
}

impl Default for VelaConfig {
    fn default() -> Self {
        let default_vid = wallpapers_dir().join("wavy-grass.mp4").to_string_lossy().into_owned();
        Self {
            video_path: default_vid,
            fps: 24,
            scale_mode: ScaleMode::Fill,
            dim_pct: 0,
            half_speed: false,
            auto_pause: true,
            battery_pause: false,
            rotate_mins: 0,
            shuffle: false,
            span_monitors: false,
            sequence: Vec::new(),
            blacklist: vec!["javaw.exe".into(), "cs2.exe".into(), "valorant.exe".into()],
            tb_enabled: true,
            tb_align: TaskbarAlign::Center,
            tb_center_primary: true,
            tb_center_secondary: true,
            tb_center_screen: true,
            tb_offset_x: 0,
            tb_animation: TaskbarEasing::Cubic,
            tb_anim_ms: 300,
            tb_style: TaskbarStyle::Transparent,
            tb_color: "#0b0e14".into(),
            tb_opacity: 60,
            tb_revert_on_exit: true,
            tb_revert_on_max: false,
        }
    }
}

pub fn wallpapers_dir() -> PathBuf {
    #[cfg(windows)]
    let home = env::var("USERPROFILE").unwrap_or_else(|_| ".".into());
    #[cfg(not(windows))]
    let home = env::var("HOME").unwrap_or_else(|_| ".".into());
    let dir = PathBuf::from(home).join("Pictures").join("Wallpapers");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn config_path() -> PathBuf {
    #[cfg(windows)]
    {
        let appdata = env::var("APPDATA").unwrap_or_else(|_| ".".into());
        PathBuf::from(appdata).join("vela").join("config.txt")
    }
    #[cfg(target_os = "macos")]
    {
        let home = env::var("HOME").unwrap_or_else(|_| ".".into());
        PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("vela")
            .join("config.txt")
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let home = env::var("HOME").unwrap_or_else(|_| ".".into());
        PathBuf::from(home).join(".config").join("vela").join("config.txt")
    }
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
            "shuffle" => cfg.shuffle = val == "true",
            "span_monitors" => cfg.span_monitors = val == "true",
            "sequence" => {
                cfg.sequence = val
                    .split('|')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
            }
            "blacklist" => {
                cfg.blacklist = val
                    .split(',')
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect();
            }
            "tb_enabled" => cfg.tb_enabled = val != "false",
            "tb_align" => cfg.tb_align = TaskbarAlign::from_str(val),
            "tb_center_primary" => cfg.tb_center_primary = val != "false",
            "tb_center_secondary" => cfg.tb_center_secondary = val != "false",
            "tb_center_screen" => cfg.tb_center_screen = val != "false",
            "tb_offset_x" => cfg.tb_offset_x = val.parse().unwrap_or(0).clamp(-500, 500),
            "tb_animation" => cfg.tb_animation = TaskbarEasing::from_str(val),
            "tb_anim_ms" => cfg.tb_anim_ms = val.parse().unwrap_or(300).min(2000),
            "tb_style" => cfg.tb_style = TaskbarStyle::from_str(val),
            "tb_color" if !val.is_empty() => cfg.tb_color = val.to_string(),
            "tb_opacity" => cfg.tb_opacity = val.parse().unwrap_or(60).min(100),
            "tb_revert_on_exit" => cfg.tb_revert_on_exit = val != "false",
            "tb_revert_on_max" => cfg.tb_revert_on_max = val == "true",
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
        "video_path={}\nfps={}\nscale_mode={}\ndim_pct={}\nhalf_speed={}\nauto_pause={}\nbattery_pause={}\nrotate_mins={}\nshuffle={}\nspan_monitors={}\nsequence={}\nblacklist={}\ntb_enabled={}\ntb_align={}\ntb_center_primary={}\ntb_center_secondary={}\ntb_center_screen={}\ntb_offset_x={}\ntb_animation={}\ntb_anim_ms={}\ntb_style={}\ntb_color={}\ntb_opacity={}\ntb_revert_on_exit={}\ntb_revert_on_max={}\n",
        cfg.video_path,
        cfg.fps,
        cfg.scale_mode.as_str(),
        cfg.dim_pct,
        cfg.half_speed,
        cfg.auto_pause,
        cfg.battery_pause,
        cfg.rotate_mins,
        cfg.shuffle,
        cfg.span_monitors,
        cfg.sequence.join("|"),
        cfg.blacklist.join(","),
        cfg.tb_enabled,
        cfg.tb_align.as_str(),
        cfg.tb_center_primary,
        cfg.tb_center_secondary,
        cfg.tb_center_screen,
        cfg.tb_offset_x,
        cfg.tb_animation.as_str(),
        cfg.tb_anim_ms,
        cfg.tb_style.as_str(),
        cfg.tb_color,
        cfg.tb_opacity,
        cfg.tb_revert_on_exit,
        cfg.tb_revert_on_max,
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
