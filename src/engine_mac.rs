use std::io::Read;
use std::num::NonZeroU32;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use core_graphics::display::CGDisplay;
use objc::{msg_send, sel, sel_impl};
use softbuffer::{Context, Surface};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event_loop::EventLoopWindowTarget;
use tao::platform::macos::WindowExtMacOS;
use tao::window::WindowBuilder;

use crate::config::{list_folder_media, save_config, ScaleMode, VelaConfig};

pub struct SharedState {
    pub cfg: Mutex<VelaConfig>,
    pub reload_needed: AtomicBool,
    pub manual_pause: AtomicBool,
    pub running: AtomicBool,
    pub pause_reason: Mutex<&'static str>,
    pub gui_hwnd: Mutex<isize>,
}

pub fn ordered_playlist(cfg: &VelaConfig) -> Vec<String> {
    let mut disk = list_folder_media(&cfg.video_path);
    if cfg.sequence.is_empty() {
        return disk;
    }
    let mut ordered = Vec::new();
    for s in &cfg.sequence {
        if let Some(pos) = disk.iter().position(|d| d.eq_ignore_ascii_case(s)) {
            ordered.push(disk.remove(pos));
        }
    }
    ordered.extend(disk);
    ordered
}

pub fn step_playlist(state: &SharedState, delta: isize) {
    let mut cfg = state.cfg.lock().unwrap();
    let items = ordered_playlist(&cfg);
    if items.len() > 1 {
        let next = if cfg.shuffle {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos() as usize)
                .unwrap_or(1);
            let cur = items.iter().position(|x| x.eq_ignore_ascii_case(&cfg.video_path)).unwrap_or(0);
            let mut idx = nanos % items.len();
            if idx == cur {
                idx = (idx + 1) % items.len();
            }
            idx
        } else {
            let cur = items.iter().position(|x| x.eq_ignore_ascii_case(&cfg.video_path)).unwrap_or(0) as isize;
            let len = items.len() as isize;
            ((((cur + delta) % len) + len) % len) as usize
        };
        cfg.video_path = items[next].clone();
        save_config(&cfg);
        state.reload_needed.store(true, Ordering::Relaxed);
    }
}

pub fn advance_playlist(state: &SharedState) {
    step_playlist(state, 1);
}

fn is_on_battery() -> bool {
    let Ok(out) = Command::new("pmset").args(["-g", "batt"]).output() else {
        return false;
    };
    let s = String::from_utf8_lossy(&out.stdout);
    s.contains("Battery Power")
}

fn is_blacklisted_running(blacklist: &[String]) -> bool {
    for app in blacklist {
        let name = app.trim_end_matches(".exe");
        if let Ok(out) = Command::new("pgrep").args(["-ix", name]).output() {
            if out.status.success() {
                return true;
            }
        }
    }
    false
}

fn build_filter(cfg: &VelaConfig, w: u32, h: u32) -> String {
    let mut parts = Vec::new();
    if cfg.half_speed {
        parts.push("setpts=2.0*PTS".to_string());
    }
    parts.push(format!("fps={}", cfg.fps));
    let scale = match cfg.scale_mode {
        ScaleMode::Fill => format!(
            "scale={w}:{h}:force_original_aspect_ratio=increase:flags=fast_bilinear,crop={w}:{h}"
        ),
        ScaleMode::Fit => format!(
            "scale={w}:{h}:force_original_aspect_ratio=decrease:flags=fast_bilinear,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:black"
        ),
        ScaleMode::Stretch => format!("scale={w}:{h}:flags=fast_bilinear"),
        ScaleMode::Center => format!("pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:black,crop={w}:{h}"),
    };
    parts.push(scale);
    if cfg.dim_pct > 0 {
        let dark = -(cfg.dim_pct as f32 / 200.0);
        parts.push(format!("eq=brightness={dark:.2}"));
    }
    parts.join(",")
}

fn is_static_image(path: &str) -> bool {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp")
}

fn ffmpeg_bin() -> &'static str {
    for p in ["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg", "ffmpeg"] {
        if p == "ffmpeg" || Path::new(p).exists() {
            return p;
        }
    }
    "ffmpeg"
}

fn spawn_ffmpeg(cfg: &VelaConfig, w: u32, h: u32, use_hw: bool) -> std::io::Result<Child> {
    let vf = build_filter(cfg, w, h);
    let mut cmd = Command::new(ffmpeg_bin());
    if is_static_image(&cfg.video_path) {
        cmd.args(["-loop", "1", "-re", "-i", &cfg.video_path]);
    } else {
        if use_hw {
            cmd.args(["-hwaccel", "videotoolbox"]);
        }
        cmd.args(["-stream_loop", "-1", "-re", "-i", &cfg.video_path]);
    }
    cmd.args(["-an", "-vf", &vf, "-pix_fmt", "bgra", "-f", "rawvideo", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
}

pub fn start_render_thread<T>(state: Arc<SharedState>, target: &EventLoopWindowTarget<T>) {
    let main_display = CGDisplay::main();
    let w = main_display.pixels_wide() as u32;
    let h = main_display.pixels_high() as u32;

    let wall_win = Arc::new(
        WindowBuilder::new()
            .with_title("VelaWall")
            .with_decorations(false)
            .with_position(LogicalPosition::new(0.0, 0.0))
            .with_inner_size(LogicalSize::new(w as f64, h as f64))
            .build(target)
            .expect("Failed to create macOS wallpaper window"),
    );

    unsafe {
        let ns_win = wall_win.ns_window() as *mut objc::runtime::Object;
        // kCGDesktopWindowLevelKey (-2147483623) sits directly behind desktop icons
        let desktop_level: isize = -2147483623;
        let _: () = msg_send![ns_win, setLevel: desktop_level];
        let _: () = msg_send![ns_win, setIgnoresMouseEvents: true];
        // CanJoinAllSpaces (1) | Stationary (16) | IgnoresCycle (64)
        let behavior: usize = 1 | 16 | 64;
        let _: () = msg_send![ns_win, setCollectionBehavior: behavior];
    }

    thread::spawn(move || {
        let ctx = Context::new(wall_win.clone()).expect("softbuffer context");
        let mut surface = Surface::new(&ctx, wall_win.clone()).expect("softbuffer surface");
        let _ = surface.resize(
            NonZeroU32::new(w.max(1)).unwrap(),
            NonZeroU32::new(h.max(1)).unwrap(),
        );

        let frame_bytes = (w as usize) * (h as usize) * 4;
        let mut read_buf = vec![0u8; frame_bytes];
        let mut cfg = state.cfg.lock().unwrap().clone();
        let mut use_hw = true;
        let mut child: Option<Child> = spawn_ffmpeg(&cfg, w, h, use_hw).ok();
        let mut paused = false;
        let mut last_check = Instant::now();
        let mut last_rotate = Instant::now();

        while state.running.load(Ordering::Relaxed) {
            if state.reload_needed.swap(false, Ordering::Relaxed) {
                if let Some(mut c) = child.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                cfg = state.cfg.lock().unwrap().clone();
                use_hw = true;
                paused = false;
                child = spawn_ffmpeg(&cfg, w, h, use_hw).ok();
            }

            if cfg.rotate_mins > 0 && last_rotate.elapsed() >= Duration::from_secs(cfg.rotate_mins as u64 * 60) {
                last_rotate = Instant::now();
                advance_playlist(&state);
            }

            if last_check.elapsed() >= Duration::from_millis(700) {
                let reason = if state.manual_pause.load(Ordering::Relaxed) {
                    Some("Paused")
                } else if cfg.battery_pause && is_on_battery() {
                    Some("Paused (Battery)")
                } else if is_blacklisted_running(&cfg.blacklist) {
                    Some("Paused (App)")
                } else {
                    None
                };
                *state.pause_reason.lock().unwrap() = reason.unwrap_or("Active");
                let should_pause = reason.is_some();
                if should_pause && !paused {
                    paused = true;
                    if let Some(mut c) = child.take() {
                        let _ = c.kill();
                        let _ = c.wait();
                    }
                } else if !should_pause && paused {
                    paused = false;
                    child = spawn_ffmpeg(&cfg, w, h, use_hw).ok();
                }
                last_check = Instant::now();
            }

            if paused || child.is_none() {
                thread::sleep(Duration::from_millis(150));
                continue;
            }

            let ok = if let Some(ref mut c) = child {
                c.stdout.as_mut().map(|out| out.read_exact(&mut read_buf).is_ok()).unwrap_or(false)
            } else {
                false
            };

            if !ok {
                if let Some(mut c) = child.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                use_hw = false;
                thread::sleep(Duration::from_millis(150));
                child = spawn_ffmpeg(&cfg, w, h, use_hw).ok();
                continue;
            }

            if let Ok(mut buf) = surface.buffer_mut() {
                for (dst, src) in buf.iter_mut().zip(read_buf.chunks_exact(4)) {
                    // BGRA -> 0RGB u32 for softbuffer
                    *dst = ((src[2] as u32) << 16) | ((src[1] as u32) << 8) | (src[0] as u32);
                }
                let _ = buf.present();
            }
        }

        if let Some(mut c) = child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    });
}
