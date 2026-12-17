use std::ffi::OsStr;
use std::io::Read;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{BOOL, CloseHandle, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, InvalidateRect, SetDIBitsToDevice, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, PAINTSTRUCT,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, EnumWindows, FindWindowExW, FindWindowW,
    GetClassNameW, GetForegroundWindow, GetSystemMetrics, GetWindowRect, IsZoomed, PeekMessageW,
    RegisterClassW, SendMessageTimeoutW, SetParent, SetWindowPos, ShowWindow, TranslateMessage,
    CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, HTTRANSPARENT, HWND_BOTTOM, MSG, PM_REMOVE,
    SMTO_NORMAL, SM_CXSCREEN, SM_CXVIRTUALSCREEN, SM_CYSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOW,
    WM_DESTROY, WM_ERASEBKGND, WM_NCHITTEST, WM_PAINT, WNDCLASSW, WS_CHILD, WS_DISABLED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_VISIBLE,
};

const CREATE_NO_WINDOW: u32 = 0x08000000;

pub fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub struct SharedState {
    pub cfg: Mutex<VelaConfig>,
    pub reload_needed: AtomicBool,
    pub manual_pause: AtomicBool,
    pub running: AtomicBool,
    pub pause_reason: Mutex<&'static str>,
    pub gui_hwnd: Mutex<isize>,
}

struct PaintData {
    width: i32,
    height: i32,
    bmi: BITMAPINFO,
    frame: Vec<u8>,
}

static mut PAINT_BUF: Option<Mutex<PaintData>> = None;

use crate::config::{list_folder_media, save_config, ScaleMode, VelaConfig};

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let shell_view_name = to_wide("SHELLDLL_DefView");
    let worker_name = to_wide("WorkerW");
    let def_view = FindWindowExW(hwnd, ptr::null_mut(), shell_view_name.as_ptr(), ptr::null());
    if !def_view.is_null() {
        let worker = FindWindowExW(ptr::null_mut(), hwnd, worker_name.as_ptr(), ptr::null());
        if !worker.is_null() {
            *(lparam as *mut HWND) = worker;
            return 0;
        }
    }
    1
}

unsafe fn get_worker_w() -> Option<HWND> {
    let progman = FindWindowW(to_wide("Progman").as_ptr(), ptr::null());
    if progman.is_null() {
        return None;
    }
    let mut result: usize = 0;
    SendMessageTimeoutW(progman, 0x052C, 0xD, 0x1, SMTO_NORMAL, 1000, &mut result);
    let mut worker: HWND = ptr::null_mut();
    EnumWindows(Some(enum_windows_proc), &mut worker as *mut HWND as LPARAM);
    if worker.is_null() { None } else { Some(worker) }
}

unsafe fn is_on_battery() -> bool {
    let mut sps: SYSTEM_POWER_STATUS = std::mem::zeroed();
    if GetSystemPowerStatus(&mut sps) != 0 {
        return sps.ACLineStatus == 0;
    }
    false
}

unsafe fn is_foreground_maximized(screen_w: i32, screen_h: i32) -> bool {
    let fg = GetForegroundWindow();
    if fg.is_null() {
        return false;
    }
    let mut cls = [0u16; 64];
    let len = GetClassNameW(fg, cls.as_mut_ptr(), cls.len() as i32) as usize;
    let class_name = String::from_utf16_lossy(&cls[..len]);
    if matches!(class_name.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") {
        return false;
    }
    if IsZoomed(fg) != 0 {
        return true;
    }
    let mut rect: RECT = std::mem::zeroed();
    if GetWindowRect(fg, &mut rect) != 0 {
        if (rect.right - rect.left) >= screen_w && (rect.bottom - rect.top) >= screen_h {
            return true;
        }
    }
    false
}

unsafe fn is_blacklisted_running(blacklist: &[String]) -> bool {
    if blacklist.is_empty() {
        return false;
    }
    let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    if snap == -1isize as _ || snap.is_null() {
        return false;
    }
    let mut entry: PROCESSENTRY32W = std::mem::zeroed();
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut found = false;
    if Process32FirstW(snap, &mut entry) != 0 {
        loop {
            let end = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_ascii_lowercase();
            if blacklist.iter().any(|b| b == &name) {
                found = true;
                break;
            }
            if Process32NextW(snap, &mut entry) == 0 {
                break;
            }
        }
    }
    CloseHandle(snap);
    found
}

unsafe extern "system" fn wall_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            if let Some(mtx) = PAINT_BUF.as_ref() {
                if let Ok(data) = mtx.try_lock() {
                    if !data.frame.is_empty() {
                        SetDIBitsToDevice(
                            hdc,
                            0,
                            0,
                            data.width as u32,
                            data.height as u32,
                            0,
                            0,
                            0,
                            data.height as u32,
                            data.frame.as_ptr() as *const _,
                            &data.bmi,
                            DIB_RGB_COLORS,
                        );
                    }
                }
            }
            EndPaint(hwnd, &mut ps);
            0
        }
        WM_DESTROY => 0,
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn build_filter(cfg: &VelaConfig, w: i32, h: i32) -> String {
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

fn spawn_ffmpeg(cfg: &VelaConfig, w: i32, h: i32, use_hw: bool) -> std::io::Result<Child> {
    let vf = build_filter(cfg, w, h);
    let mut cmd = Command::new("ffmpeg");
    if is_static_image(&cfg.video_path) {
        cmd.args(["-loop", "1", "-re", "-i", &cfg.video_path]);
    } else {
        if use_hw {
            cmd.args(["-hwaccel", "d3d11va"]);
        }
        cmd.args(["-stream_loop", "-1", "-re", "-i", &cfg.video_path]);
    }
    cmd.args(["-an", "-vf", &vf, "-pix_fmt", "bgra", "-f", "rawvideo", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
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

pub fn start_render_thread(state: Arc<SharedState>) {
    thread::spawn(move || unsafe {
        let hinst = GetModuleHandleW(ptr::null());
        let Some(worker) = get_worker_w() else { return };

        let (vx, vy, mut screen_w, mut screen_h) = {
            let cfg = state.cfg.lock().unwrap();
            if cfg.span_monitors {
                (
                    GetSystemMetrics(SM_XVIRTUALSCREEN),
                    GetSystemMetrics(SM_YVIRTUALSCREEN),
                    GetSystemMetrics(SM_CXVIRTUALSCREEN),
                    GetSystemMetrics(SM_CYVIRTUALSCREEN),
                )
            } else {
                (0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN))
            }
        };

        let mut frame_bytes = (screen_w as usize) * (screen_h as usize) * 4;
        PAINT_BUF = Some(Mutex::new(PaintData {
            width: screen_w,
            height: screen_h,
            bmi: BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: screen_w,
                    biHeight: -screen_h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: frame_bytes as u32,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [std::mem::zeroed(); 1],
            },
            frame: vec![0u8; frame_bytes],
        }));

        let wall_cls = to_wide("VelaWallClass");
        let wc_wall = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wall_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: ptr::null_mut(),
            hCursor: ptr::null_mut(),
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: wall_cls.as_ptr(),
        };
        RegisterClassW(&wc_wall);

        let hwnd = CreateWindowExW(
            WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            wall_cls.as_ptr(),
            to_wide("VelaWall").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_DISABLED,
            vx, vy, screen_w, screen_h,
            worker, ptr::null_mut(), hinst, ptr::null::<CREATESTRUCTW>() as *const _,
        );
        if hwnd.is_null() {
            return;
        }
        SetParent(hwnd, worker);
        SetWindowPos(hwnd, HWND_BOTTOM, vx, vy, screen_w, screen_h, SWP_NOACTIVATE);
        ShowWindow(hwnd, SW_SHOW);

        let mut cfg = state.cfg.lock().unwrap().clone();
        let mut use_hw = true;
        let mut child: Option<Child> = spawn_ffmpeg(&cfg, screen_w, screen_h, use_hw).ok();
        let mut paused = false;
        let mut last_check = Instant::now();
        let mut last_rotate = Instant::now();
        let mut fade_frame: u32 = 0;
        let mut read_buf = vec![0u8; frame_bytes];
        let mut msg: MSG = std::mem::zeroed();

        while state.running.load(Ordering::Relaxed) {
            while PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            if state.reload_needed.swap(false, Ordering::Relaxed) {
                if let Some(mut c) = child.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                cfg = state.cfg.lock().unwrap().clone();
                let (nx, ny, nw, nh) = if cfg.span_monitors {
                    (
                        GetSystemMetrics(SM_XVIRTUALSCREEN),
                        GetSystemMetrics(SM_YVIRTUALSCREEN),
                        GetSystemMetrics(SM_CXVIRTUALSCREEN),
                        GetSystemMetrics(SM_CYVIRTUALSCREEN),
                    )
                } else {
                    (0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN))
                };
                if nw != screen_w || nh != screen_h {
                    screen_w = nw;
                    screen_h = nh;
                    frame_bytes = (screen_w as usize) * (screen_h as usize) * 4;
                    read_buf.resize(frame_bytes, 0);
                    if let Some(mtx) = PAINT_BUF.as_ref() {
                        let mut d = mtx.lock().unwrap();
                        d.width = screen_w;
                        d.height = screen_h;
                        d.bmi.bmiHeader.biWidth = screen_w;
                        d.bmi.bmiHeader.biHeight = -screen_h;
                        d.bmi.bmiHeader.biSizeImage = frame_bytes as u32;
                        d.frame.resize(frame_bytes, 0);
                    }
                    SetWindowPos(hwnd, HWND_BOTTOM, nx, ny, screen_w, screen_h, SWP_NOACTIVATE);
                }
                use_hw = true;
                paused = false;
                fade_frame = 0;
                child = spawn_ffmpeg(&cfg, screen_w, screen_h, use_hw).ok();
            }

            if cfg.rotate_mins > 0 && last_rotate.elapsed() >= Duration::from_secs(cfg.rotate_mins as u64 * 60) {
                last_rotate = Instant::now();
                advance_playlist(&state);
            }

            if last_check.elapsed() >= Duration::from_millis(500) {
                let prim_w = GetSystemMetrics(SM_CXSCREEN);
                let prim_h = GetSystemMetrics(SM_CYSCREEN);
                let reason = if state.manual_pause.load(Ordering::Relaxed) {
                    Some("Paused")
                } else if cfg.battery_pause && is_on_battery() {
                    Some("Paused (Battery)")
                } else if cfg.auto_pause && is_foreground_maximized(prim_w, prim_h) {
                    Some("Paused (Maximized)")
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
                    fade_frame = 0;
                    child = spawn_ffmpeg(&cfg, screen_w, screen_h, use_hw).ok();
                }
                last_check = Instant::now();
            }

            if paused || child.is_none() {
                thread::sleep(Duration::from_millis(120));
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
                thread::sleep(Duration::from_millis(120));
                child = spawn_ffmpeg(&cfg, screen_w, screen_h, use_hw).ok();
                continue;
            }

            if fade_frame < 10 {
                fade_frame += 1;
                let mult = (fade_frame * 25) as u32;
                for px in read_buf.chunks_exact_mut(4) {
                    px[0] = ((px[0] as u32 * mult) >> 8) as u8;
                    px[1] = ((px[1] as u32 * mult) >> 8) as u8;
                    px[2] = ((px[2] as u32 * mult) >> 8) as u8;
                }
            }

            if let Some(mtx) = PAINT_BUF.as_ref() {
                if let Ok(mut d) = mtx.lock() {
                    d.frame.copy_from_slice(&read_buf);
                }
            }
            InvalidateRect(hwnd, ptr::null(), 0);
        }

        if let Some(mut c) = child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        let _ = (SWP_NOMOVE, SWP_NOSIZE);
    });
}
