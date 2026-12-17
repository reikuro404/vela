#![cfg_attr(windows, windows_subsystem = "windows")]

mod config;
#[cfg(windows)]
mod engine;
#[cfg(target_os = "macos")]
#[path = "engine_mac.rs"]
mod engine;

use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::{Icon, WindowBuilder, WindowId},
};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow, ShowWindow, SW_SHOW};
use wry::WebViewBuilder;

use config::{is_supported_media, load_config, save_config, wallpapers_dir, ScaleMode};
use engine::{advance_playlist, ordered_playlist, start_render_thread, step_playlist, SharedState};

enum UserEvent {
    ShowDashboard,
    OpenPortal(String),
    ExitApp,
}

#[derive(Serialize)]
struct LibraryItem {
    name: String,
    path: String,
    active: bool,
}

#[derive(Serialize)]
struct StateResponse {
    fps: u32,
    scale_mode: String,
    dim_pct: u32,
    half_speed: bool,
    auto_pause: bool,
    battery_pause: bool,
    rotate_mins: u32,
    shuffle: bool,
    span_monitors: bool,
    manual_pause: bool,
    pause_reason: String,
    library: Vec<LibraryItem>,
}

#[derive(Deserialize)]
struct ConfigPatch {
    fps: Option<u32>,
    scale_mode: Option<String>,
    dim_pct: Option<u32>,
    half_speed: Option<bool>,
    auto_pause: Option<bool>,
    battery_pause: Option<bool>,
    rotate_mins: Option<u32>,
    shuffle: Option<bool>,
    span_monitors: Option<bool>,
    path: Option<String>,
    paths: Option<Vec<String>>,
    sequence: Option<Vec<String>>,
    url: Option<String>,
}

fn make_window_icon() -> Option<Icon> {
    let sz = 64u32;
    let mut rgba = vec![0u8; (sz * sz * 4) as usize];
    for y in 0..sz {
        for x in 0..sz {
            let fx = x as f32 / sz as f32;
            let fy = y as f32 / sz as f32;
            let dx = (fx - 0.5).abs() - 0.30;
            let dy = (fy - 0.5).abs() - 0.30;
            let dist = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt() + dx.max(dy).min(0.0);
            if dist <= 0.16 {
                let idx = ((y * sz + x) * 4) as usize;
                let on_left = (fy - (0.30 + (fx - 0.28) * 1.90)).abs() < 0.08 && fx >= 0.25 && fx <= 0.52 && fy >= 0.28 && fy <= 0.74;
                let on_right = (fy - (0.72 - (fx - 0.50) * 1.90)).abs() < 0.08 && fx >= 0.48 && fx <= 0.75 && fy >= 0.28 && fy <= 0.74;
                if on_left || on_right {
                    rgba[idx..idx + 4].copy_from_slice(&[255, 255, 255, 255]);
                } else {
                    rgba[idx..idx + 4].copy_from_slice(&[34, 211, 238, 255]);
                }
            }
        }
    }
    Icon::from_rgba(rgba, sz, sz).ok()
}

fn url_decode(s: &str) -> String {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn start_dashboard_server(state: Arc<SharedState>, proxy: EventLoopProxy<UserEvent>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("Failed to bind local port");
    let port = listener.local_addr().unwrap().port();

    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let st = state.clone();
            let px = proxy.clone();
            thread::spawn(move || {
                let mut stream = stream;
                let mut buf = [0u8; 65536];
                let Ok(n) = stream.read(&mut buf) else { return };
                if n == 0 { return; }
                let req_str = String::from_utf8_lossy(&buf[..n]);
                let first_line = req_str.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("GET");
                let path = parts.next().unwrap_or("/");
                let body = req_str.split("\r\n\r\n").nth(1).unwrap_or("");

                if method == "GET" && path.starts_with("/media/") {
                    let fname = url_decode(&path[7..]);
                    let full = wallpapers_dir().join(&fname);
                    if let Ok(bytes) = fs::read(&full) {
                        let ext = full.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                        let ctype = match ext.as_str() {
                            "mp4" => "video/mp4",
                            "webm" => "video/webm",
                            "png" => "image/png",
                            "jpg" | "jpeg" => "image/jpeg",
                            "gif" => "image/gif",
                            _ => "application/octet-stream",
                        };
                        let hdr = format!("HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len());
                        let _ = stream.write_all(hdr.as_bytes());
                        let _ = stream.write_all(&bytes);
                        return;
                    }
                }

                let (ctype, resp_body): (&str, Vec<u8>) = match (method, path) {
                    ("GET", "/") => ("text/html; charset=utf-8", include_str!("dashboard.html").as_bytes().to_vec()),
                    ("GET", "/api/state") => {
                        let cfg = st.cfg.lock().unwrap().clone();
                        let reason = (*st.pause_reason.lock().unwrap()).to_string();
                        let mut library = Vec::new();
                        let wdir = wallpapers_dir();
                        let mut disk_items = Vec::new();
                        if let Ok(rd) = fs::read_dir(&wdir) {
                            for e in rd.flatten() {
                                let p = e.path();
                                if p.is_file() && is_supported_media(&p) {
                                    disk_items.push(p.to_string_lossy().into_owned());
                                }
                            }
                        }
                        disk_items.sort();
                        let ordered = if cfg.sequence.is_empty() {
                            disk_items
                        } else {
                            let mut out = Vec::new();
                            for s in &cfg.sequence {
                                if let Some(pos) = disk_items.iter().position(|d| d.eq_ignore_ascii_case(s)) {
                                    out.push(disk_items.remove(pos));
                                }
                            }
                            out.extend(disk_items);
                            out
                        };
                        for p_str in ordered {
                            let p = Path::new(&p_str);
                            let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                            library.push(LibraryItem {
                                active: p_str.eq_ignore_ascii_case(&cfg.video_path),
                                name,
                                path: p_str,
                            });
                        }
                        let resp = StateResponse {
                            fps: cfg.fps,
                            scale_mode: cfg.scale_mode.as_str().to_string(),
                            dim_pct: cfg.dim_pct,
                            half_speed: cfg.half_speed,
                            auto_pause: cfg.auto_pause,
                            battery_pause: cfg.battery_pause,
                            rotate_mins: cfg.rotate_mins,
                            shuffle: cfg.shuffle,
                            span_monitors: cfg.span_monitors,
                            manual_pause: st.manual_pause.load(Ordering::Relaxed),
                            pause_reason: reason,
                            library,
                        };
                        ("application/json", serde_json::to_vec(&resp).unwrap())
                    }
                    ("POST", "/api/apply") => {
                        if let Ok(p) = serde_json::from_str::<ConfigPatch>(body) {
                            if let Some(new_path) = p.path {
                                let mut cfg = st.cfg.lock().unwrap();
                                cfg.video_path = new_path;
                                save_config(&cfg);
                                st.manual_pause.store(false, Ordering::Relaxed);
                                st.reload_needed.store(true, Ordering::Relaxed);
                            }
                        }
                        ("application/json", b"{\"ok\":true}".to_vec())
                    }
                    ("POST", "/api/pick") => {
                        if let Some(picked) = rfd::FileDialog::new().pick_file() {
                            let fname = picked.file_name().unwrap_or_default().to_string_lossy().into_owned();
                            let dest = wallpapers_dir().join(&fname);
                            if picked != dest {
                                let _ = fs::copy(&picked, &dest);
                            }
                            let mut cfg = st.cfg.lock().unwrap();
                            cfg.video_path = dest.to_string_lossy().into_owned();
                            save_config(&cfg);
                            st.manual_pause.store(false, Ordering::Relaxed);
                            st.reload_needed.store(true, Ordering::Relaxed);
                        }
                        ("application/json", b"{\"ok\":true}".to_vec())
                    }
                    ("POST", "/api/config") => {
                        if let Ok(p) = serde_json::from_str::<ConfigPatch>(body) {
                            let mut cfg = st.cfg.lock().unwrap();
                            if let Some(v) = p.fps { cfg.fps = v.clamp(10, 60); }
                            if let Some(v) = p.scale_mode { cfg.scale_mode = ScaleMode::from_str(&v); }
                            if let Some(v) = p.dim_pct { cfg.dim_pct = v.min(60); }
                            if let Some(v) = p.half_speed { cfg.half_speed = v; }
                            if let Some(v) = p.auto_pause { cfg.auto_pause = v; }
                            if let Some(v) = p.battery_pause { cfg.battery_pause = v; }
                            if let Some(v) = p.rotate_mins { cfg.rotate_mins = v; }
                            if let Some(v) = p.shuffle { cfg.shuffle = v; }
                            if let Some(v) = p.span_monitors { cfg.span_monitors = v; }
                            save_config(&cfg);
                            st.reload_needed.store(true, Ordering::Relaxed);
                        }
                        ("application/json", b"{\"ok\":true}".to_vec())
                    }
                    ("POST", "/api/sequence") => {
                        if let Ok(p) = serde_json::from_str::<ConfigPatch>(body) {
                            if let Some(seq) = p.sequence {
                                let mut cfg = st.cfg.lock().unwrap();
                                cfg.sequence = seq;
                                save_config(&cfg);
                            }
                        }
                        ("application/json", b"{\"ok\":true}".to_vec())
                    }
                    ("POST", "/api/delete") => {
                        if let Ok(p) = serde_json::from_str::<ConfigPatch>(body) {
                            let mut targets = p.paths.unwrap_or_default();
                            if let Some(single) = p.path { targets.push(single); }
                            let mut deleted_active = false;
                            {
                                let mut cfg = st.cfg.lock().unwrap();
                                for t in &targets {
                                    if t.eq_ignore_ascii_case(&cfg.video_path) {
                                        deleted_active = true;
                                    }
                                    cfg.sequence.retain(|s| !s.eq_ignore_ascii_case(t));
                                }
                                if deleted_active {
                                    let rem: Vec<String> = ordered_playlist(&cfg)
                                        .into_iter()
                                        .filter(|x| !targets.iter().any(|t| t.eq_ignore_ascii_case(x)))
                                        .collect();
                                    cfg.video_path = rem.first().cloned().unwrap_or_default();
                                    if cfg.video_path.is_empty() {
                                        cfg.rotate_mins = 0;
                                        st.manual_pause.store(true, Ordering::Relaxed);
                                    }
                                }
                                save_config(&cfg);
                            }
                            if deleted_active {
                                st.reload_needed.store(true, Ordering::Relaxed);
                                thread::sleep(std::time::Duration::from_millis(250));
                            }
                            for t in &targets {
                                for _ in 0..5 {
                                    if !Path::new(t).exists() || fs::remove_file(t).is_ok() {
                                        break;
                                    }
                                    thread::sleep(std::time::Duration::from_millis(100));
                                }
                            }
                        }
                        ("application/json", b"{\"ok\":true}".to_vec())
                    }
                    ("POST", "/api/prev") => {
                        step_playlist(&st, -1);
                        ("application/json", b"{\"ok\":true}".to_vec())
                    }
                    ("POST", "/api/open-folder") => {
                        let wdir = wallpapers_dir();
                        #[cfg(windows)]
                        let _ = std::process::Command::new("explorer").arg(&wdir).spawn();
                        #[cfg(target_os = "macos")]
                        let _ = std::process::Command::new("open").arg(&wdir).spawn();
                        ("application/json", b"{\"ok\":true}".to_vec())
                    }
                    ("POST", "/api/toggle") => {
                        let next = !st.manual_pause.load(Ordering::Relaxed);
                        st.manual_pause.store(next, Ordering::Relaxed);
                        ("application/json", b"{\"ok\":true}".to_vec())
                    }
                    ("POST", "/api/next") => {
                        advance_playlist(&st);
                        ("application/json", b"{\"ok\":true}".to_vec())
                    }
                    ("POST", "/api/open-site") => {
                        if let Ok(p) = serde_json::from_str::<ConfigPatch>(body) {
                            if let Some(u) = p.url {
                                let _ = px.send_event(UserEvent::OpenPortal(u));
                            }
                        }
                        ("application/json", b"{\"ok\":true}".to_vec())
                    }
                    ("POST", "/api/exit") => {
                        let _ = px.send_event(UserEvent::ExitApp);
                        ("application/json", b"{\"ok\":true}".to_vec())
                    }
                    _ => ("text/plain", b"Not Found".to_vec()),
                };

                let hdr = format!("HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", resp_body.len());
                let _ = stream.write_all(hdr.as_bytes());
                let _ = stream.write_all(&resp_body);
            });
        }
    });

    port
}

fn main() {
    #[cfg(windows)]
    unsafe {
        let existing = FindWindowW(std::ptr::null(), engine::to_wide("Vela — Live Wallpaper Dashboard").as_ptr());
        if !existing.is_null() {
            ShowWindow(existing, SW_SHOW);
            SetForegroundWindow(existing);
            return;
        }
    }

    let args: Vec<String> = env::args().collect();
    let minimized = args.iter().any(|a| a == "--minimized");
    let mut cfg = load_config();
    if let Some(arg_path) = args.get(1).filter(|a| *a != "--minimized" && Path::new(a.as_str()).exists()) {
        cfg.video_path = arg_path.clone();
    }
    if let Some(arg_fps) = args.get(2).and_then(|s| s.parse::<u32>().ok()) {
        cfg.fps = arg_fps.clamp(10, 60);
    }
    save_config(&cfg);

    let state = Arc::new(SharedState {
        cfg: Mutex::new(cfg),
        reload_needed: AtomicBool::new(false),
        manual_pause: AtomicBool::new(false),
        running: AtomicBool::new(true),
        pause_reason: Mutex::new("Active"),
        gui_hwnd: Mutex::new(0),
    });

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let port = start_dashboard_server(state.clone(), proxy.clone());
    #[cfg(windows)]
    start_render_thread(state.clone());
    #[cfg(target_os = "macos")]
    start_render_thread(state.clone(), &event_loop);

    let window = WindowBuilder::new()
        .with_title("Vela — Live Wallpaper Dashboard")
        .with_inner_size(LogicalSize::new(1040.0, 680.0))
        .with_visible(!minimized)
        .with_window_icon(make_window_icon())
        .build(&event_loop)
        .unwrap();

    let main_id = window.id();
    let _webview = WebViewBuilder::new()
        .with_url(&format!("http://127.0.0.1:{port}/"))
        .build(&window)
        .unwrap();

    let mut portal_win: Option<(WindowId, tao::window::Window, wry::WebView)> = None;

    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(UserEvent::ShowDashboard) => {
                window.set_visible(true);
                window.set_focus();
            }
            Event::UserEvent(UserEvent::OpenPortal(url)) => {
                let pw = WindowBuilder::new()
                    .with_title("Vela Discover — Click Download to Auto-Apply")
                    .with_inner_size(LogicalSize::new(1120.0, 720.0))
                    .with_window_icon(make_window_icon())
                    .build(target)
                    .unwrap();
                let pid = pw.id();
                let st_dl = state.clone();
                let wdir = wallpapers_dir();
                let wv = WebViewBuilder::new()
                    .with_url(&url)
                    .with_download_started_handler(move |url_str, dest| {
                        let fname = url_str
                            .split('/')
                            .last()
                            .unwrap_or("wallpaper.mp4")
                            .split('?')
                            .next()
                            .unwrap_or("wallpaper.mp4")
                            .to_string();
                        let safe_name = if fname.contains('.') { fname } else { format!("{fname}.mp4") };
                        *dest = wdir.join(safe_name);
                        true
                    })
                    .with_download_completed_handler(move |_url, path, success| {
                        if success {
                            if let Some(p) = path {
                                if is_supported_media(&p) {
                                    let mut cfg = st_dl.cfg.lock().unwrap();
                                    cfg.video_path = p.to_string_lossy().into_owned();
                                    save_config(&cfg);
                                    st_dl.manual_pause.store(false, Ordering::Relaxed);
                                    st_dl.reload_needed.store(true, Ordering::Relaxed);
                                }
                            }
                        }
                    })
                    .build(&pw)
                    .unwrap();
                portal_win = Some((pid, pw, wv));
            }
            Event::UserEvent(UserEvent::ExitApp) => {
                state.running.store(false, Ordering::Relaxed);
                *control_flow = ControlFlow::Exit;
            }
            Event::WindowEvent {
                window_id,
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if window_id == main_id {
                    // Hide to background instead of killing wallpaper
                    window.set_visible(false);
                } else if let Some((pid, _, _)) = portal_win {
                    if window_id == pid {
                        portal_win = None;
                    }
                }
            }
            _ => {}
        }
    });
}
