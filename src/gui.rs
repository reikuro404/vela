use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, FillRect, RoundRect,
    SelectObject, SetBkMode, SetTextColor, DT_CENTER, DT_SINGLELINE, DT_VCENTER, HBRUSH, HDC,
    HFONT, PS_SOLID, TRANSPARENT,
};
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_SELECTED};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, GetClientRect,
    GetCursorPos, PostQuitMessage, RegisterClassW, SendMessageW, SetForegroundWindow,
    SetWindowTextW, ShowWindow, TrackPopupMenu, BS_OWNERDRAW, CS_HREDRAW, CS_VREDRAW, HMENU,
    MF_STRING, SW_HIDE, SW_SHOW, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, WM_APP, WM_CLOSE,
    WM_COMMAND, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DRAWITEM, WM_ERASEBKGND, WM_LBUTTONDBLCLK,
    WM_LBUTTONUP, WM_RBUTTONUP, WM_SETFONT, WNDCLASSW, WS_CAPTION, WS_CHILD, WS_MINIMIZEBOX,
    WS_OVERLAPPED, WS_SYSMENU, WS_VISIBLE,
};

use crate::config::save_config;
use crate::engine::{advance_playlist, to_wide, SharedState};

pub const WM_TRAY: u32 = WM_APP + 1;

const ID_TRAY_OPEN: usize = 1001;
const ID_TRAY_NEXT: usize = 1002;
const ID_TRAY_TOGGLE: usize = 1003;
const ID_TRAY_EXIT: usize = 1004;

const ID_BROWSE: usize = 2001;
const ID_NEXT: usize = 2002;
const ID_TOGGLE: usize = 2003;
const ID_FPS: usize = 2004;
const ID_SCALE: usize = 2005;
const ID_DIM: usize = 2006;
const ID_SPEED: usize = 2007;
const ID_AUTOPAUSE: usize = 2008;
const ID_BATPAUSE: usize = 2009;
const ID_ROTATE: usize = 2010;
const ID_SPAN: usize = 2011;
const ID_GUI_EXIT: usize = 2012;

pub static mut UI_STATE: Option<Arc<SharedState>> = None;
static mut DARK_BG_BRUSH: isize = 0;
static mut CTL_HANDLES: Option<UiHandles> = None;

struct UiHandles {
    path_lbl: isize,
    status_lbl: isize,
    btn_toggle: isize,
    btn_fps: isize,
    btn_scale: isize,
    btn_dim: isize,
    btn_speed: isize,
    btn_autopause: isize,
    btn_batpause: isize,
    btn_rotate: isize,
    btn_span: isize,
}

unsafe fn pick_media_file(owner: HWND) -> Option<String> {
    let mut buf = [0u16; 520];
    let filter: Vec<u16> = "Media (*.mp4;*.mkv;*.webm;*.mov;*.avi;*.gif;*.webp;*.png;*.jpg)\0*.mp4;*.mkv;*.webm;*.mov;*.avi;*.gif;*.webp;*.png;*.jpg\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title = to_wide("Select Wallpaper Video / GIF / Image");
    let mut ofn: OPENFILENAMEW = std::mem::zeroed();
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = buf.as_mut_ptr();
    ofn.nMaxFile = buf.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;
    if GetOpenFileNameW(&mut ofn) != 0 {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let path = std::ffi::OsString::from_wide(&buf[..end]).to_string_lossy().into_owned();
        if !path.is_empty() {
            return Some(path);
        }
    }
    None
}

pub unsafe fn refresh_ui(state: &SharedState) {
    let Some(ref h) = CTL_HANDLES else { return };
    let cfg = state.cfg.lock().unwrap();
    let name = PathBuf::from(&cfg.video_path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| cfg.video_path.clone());
    let reason = *state.pause_reason.lock().unwrap();
    let paused = state.manual_pause.load(Ordering::Relaxed);

    SetWindowTextW(h.path_lbl as HWND, to_wide(&format!("Media:  {name}")).as_ptr());
    SetWindowTextW(h.status_lbl as HWND, to_wide(&format!("Status: {reason}  •  HW Decode (D3D11VA)")).as_ptr());
    SetWindowTextW(h.btn_toggle as HWND, to_wide(if paused { "Resume" } else { "Pause" }).as_ptr());
    SetWindowTextW(h.btn_fps as HWND, to_wide(&format!("FPS: {}", cfg.fps)).as_ptr());
    SetWindowTextW(h.btn_scale as HWND, to_wide(&format!("Scale: {}", cfg.scale_mode.as_str())).as_ptr());
    SetWindowTextW(h.btn_dim as HWND, to_wide(&format!("Dim: {}%", cfg.dim_pct)).as_ptr());
    SetWindowTextW(h.btn_speed as HWND, to_wide(if cfg.half_speed { "Speed: 0.5x" } else { "Speed: 1.0x" }).as_ptr());
    SetWindowTextW(h.btn_autopause as HWND, to_wide(if cfg.auto_pause { "Max Pause: ON" } else { "Max Pause: OFF" }).as_ptr());
    SetWindowTextW(h.btn_batpause as HWND, to_wide(if cfg.battery_pause { "Battery Pause: ON" } else { "Battery Pause: OFF" }).as_ptr());
    SetWindowTextW(
        h.btn_rotate as HWND,
        to_wide(&if cfg.rotate_mins == 0 { "Rotate: OFF".into() } else { format!("Rotate: {}m", cfg.rotate_mins) }).as_ptr(),
    );
    SetWindowTextW(h.btn_span as HWND, to_wide(if cfg.span_monitors { "Monitors: Span" } else { "Monitors: Main" }).as_ptr());
}

unsafe fn draw_dark_button(dis: &DRAWITEMSTRUCT) {
    let hdc = dis.hDC;
    let rc = dis.rcItem;
    let id = dis.CtlID as usize;
    let pressed = (dis.itemState & ODS_SELECTED) != 0;

    // BGR colors
    let bg_color: COLORREF = if id == ID_BROWSE {
        if pressed { 0x00B89E15 } else { 0x00EED322 } // Cyan #22D3EE -> BGR 0xEED322
    } else if pressed {
        0x0038281E
    } else {
        0x00261B15 // #151B26
    };
    let border_color: COLORREF = if id == ID_BROWSE { 0x00EED322 } else { 0x004D3528 };
    let txt_color: COLORREF = if id == ID_BROWSE { 0x0017100D } else { 0x00FCF8F8 };

    let bg_brush = CreateSolidBrush(0x0017100D);
    FillRect(hdc, &rc, bg_brush);
    DeleteObject(bg_brush as _);

    let fill = CreateSolidBrush(bg_color);
    let pen = CreatePen(PS_SOLID as i32, 1, border_color);
    let old_b = SelectObject(hdc, fill as _);
    let old_p = SelectObject(hdc, pen as _);
    RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, 10, 10);
    SelectObject(hdc, old_b);
    SelectObject(hdc, old_p);
    DeleteObject(fill as _);
    DeleteObject(pen as _);

    let mut text = [0u16; 128];
    let len = windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW(dis.hwndItem, text.as_mut_ptr(), 128);
    SetBkMode(hdc, TRANSPARENT as i32);
    SetTextColor(hdc, txt_color);
    let mut r = rc;
    DrawTextW(hdc, text.as_ptr(), len, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
}

unsafe extern "system" fn gui_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => {
            let hdc = wparam as HDC;
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut rc);
            FillRect(hdc, &rc, DARK_BG_BRUSH as HBRUSH);
            return 1;
        }
        WM_CTLCOLORSTATIC => {
            let hdc = wparam as HDC;
            SetBkMode(hdc, TRANSPARENT as i32);
            SetTextColor(hdc, 0x00FCF8F8 as COLORREF);
            return DARK_BG_BRUSH as LRESULT;
        }
        WM_DRAWITEM => {
            let dis = &*(lparam as *const DRAWITEMSTRUCT);
            draw_dark_button(dis);
            return 1;
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as usize;
            if let Some(state) = UI_STATE.as_ref() {
                match id {
                    ID_BROWSE => {
                        if let Some(new_path) = pick_media_file(hwnd) {
                            let mut cfg = state.cfg.lock().unwrap();
                            cfg.video_path = new_path;
                            save_config(&cfg);
                            drop(cfg);
                            state.manual_pause.store(false, Ordering::Relaxed);
                            state.reload_needed.store(true, Ordering::Relaxed);
                        }
                    }
                    ID_NEXT => advance_playlist(state),
                    ID_TOGGLE => {
                        let next = !state.manual_pause.load(Ordering::Relaxed);
                        state.manual_pause.store(next, Ordering::Relaxed);
                    }
                    ID_FPS => {
                        let mut cfg = state.cfg.lock().unwrap();
                        cfg.fps = match cfg.fps { 15 => 24, 24 => 30, _ => 15 };
                        save_config(&cfg);
                        state.reload_needed.store(true, Ordering::Relaxed);
                    }
                    ID_SCALE => {
                        let mut cfg = state.cfg.lock().unwrap();
                        cfg.scale_mode = cfg.scale_mode.next();
                        save_config(&cfg);
                        state.reload_needed.store(true, Ordering::Relaxed);
                    }
                    ID_DIM => {
                        let mut cfg = state.cfg.lock().unwrap();
                        cfg.dim_pct = match cfg.dim_pct { 0 => 20, 20 => 40, _ => 0 };
                        save_config(&cfg);
                        state.reload_needed.store(true, Ordering::Relaxed);
                    }
                    ID_SPEED => {
                        let mut cfg = state.cfg.lock().unwrap();
                        cfg.half_speed = !cfg.half_speed;
                        save_config(&cfg);
                        state.reload_needed.store(true, Ordering::Relaxed);
                    }
                    ID_AUTOPAUSE => {
                        let mut cfg = state.cfg.lock().unwrap();
                        cfg.auto_pause = !cfg.auto_pause;
                        save_config(&cfg);
                    }
                    ID_BATPAUSE => {
                        let mut cfg = state.cfg.lock().unwrap();
                        cfg.battery_pause = !cfg.battery_pause;
                        save_config(&cfg);
                    }
                    ID_ROTATE => {
                        let mut cfg = state.cfg.lock().unwrap();
                        cfg.rotate_mins = match cfg.rotate_mins { 0 => 5, 5 => 15, 15 => 30, _ => 0 };
                        save_config(&cfg);
                    }
                    ID_SPAN => {
                        let mut cfg = state.cfg.lock().unwrap();
                        cfg.span_monitors = !cfg.span_monitors;
                        save_config(&cfg);
                        state.reload_needed.store(true, Ordering::Relaxed);
                    }
                    ID_GUI_EXIT => {
                        state.running.store(false, Ordering::Relaxed);
                        PostQuitMessage(0);
                    }
                    _ => {}
                }
                refresh_ui(state);
            }
            return 0;
        }
        WM_CLOSE => {
            ShowWindow(hwnd, SW_HIDE);
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn tray_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_TRAY {
        let ev = (lparam & 0xFFFF) as u32;
        if ev == WM_LBUTTONDBLCLK {
            let state = UI_STATE.as_ref().unwrap();
            let gui = *state.gui_hwnd.lock().unwrap() as HWND;
            refresh_ui(state);
            ShowWindow(gui, SW_SHOW);
            SetForegroundWindow(gui);
            return 0;
        }
        if ev == WM_RBUTTONUP || ev == WM_LBUTTONUP {
            let mut pt: POINT = std::mem::zeroed();
            GetCursorPos(&mut pt);
            let hmenu = CreatePopupMenu();
            let state = UI_STATE.as_ref().unwrap();
            let is_paused = state.manual_pause.load(Ordering::Relaxed);

            AppendMenuW(hmenu, MF_STRING, ID_TRAY_OPEN, to_wide("Open Vela Studio").as_ptr());
            AppendMenuW(hmenu, MF_STRING, ID_TRAY_NEXT, to_wide("Next Wallpaper").as_ptr());
            AppendMenuW(
                hmenu,
                MF_STRING,
                ID_TRAY_TOGGLE,
                to_wide(if is_paused { "Resume Wallpaper" } else { "Pause Wallpaper" }).as_ptr(),
            );
            AppendMenuW(hmenu, MF_STRING, ID_TRAY_EXIT, to_wide("Exit Vela").as_ptr());

            SetForegroundWindow(hwnd);
            let cmd = TrackPopupMenu(
                hmenu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD,
                pt.x, pt.y, 0, hwnd, ptr::null(),
            );
            DestroyMenu(hmenu);

            match cmd as usize {
                ID_TRAY_OPEN => {
                    let gui = *state.gui_hwnd.lock().unwrap() as HWND;
                    refresh_ui(state);
                    ShowWindow(gui, SW_SHOW);
                    SetForegroundWindow(gui);
                }
                ID_TRAY_NEXT => {
                    advance_playlist(state);
                    refresh_ui(state);
                }
                ID_TRAY_TOGGLE => {
                    state.manual_pause.store(!is_paused, Ordering::Relaxed);
                    refresh_ui(state);
                }
                ID_TRAY_EXIT => {
                    state.running.store(false, Ordering::Relaxed);
                    PostQuitMessage(0);
                }
                _ => {}
            }
            return 0;
        }
    } else if msg == WM_DESTROY {
        PostQuitMessage(0);
        return 0;
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn make_ctl(
    parent: HWND,
    cls: &str,
    text: &str,
    style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: usize,
    hinstance: *mut core::ffi::c_void,
    font: HFONT,
) -> HWND {
    let hwnd = CreateWindowExW(
        0, to_wide(cls).as_ptr(), to_wide(text).as_ptr(),
        WS_CHILD | WS_VISIBLE | style,
        x, y, w, h, parent, id as HMENU, hinstance, ptr::null(),
    );
    SendMessageW(hwnd, WM_SETFONT, font as WPARAM, 1);
    hwnd
}

pub unsafe fn init_gui_and_tray(
    state: Arc<SharedState>,
    hinstance: *mut core::ffi::c_void,
    icon: windows_sys::Win32::UI::WindowsAndMessaging::HICON,
    show_on_start: bool,
) -> NOTIFYICONDATAW {
    UI_STATE = Some(state.clone());
    DARK_BG_BRUSH = CreateSolidBrush(0x0017100D) as isize;

    let tray_cls = to_wide("VelaTrayClass");
    let wc_tray = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(tray_wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinstance,
        hIcon: icon,
        hCursor: ptr::null_mut(),
        hbrBackground: ptr::null_mut(),
        lpszMenuName: ptr::null(),
        lpszClassName: tray_cls.as_ptr(),
    };
    RegisterClassW(&wc_tray);
    let tray_hwnd = CreateWindowExW(
        0, tray_cls.as_ptr(), to_wide("VelaTray").as_ptr(), WS_OVERLAPPED,
        0, 0, 0, 0, ptr::null_mut(), ptr::null_mut(), hinstance, ptr::null(),
    );

    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = tray_hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = icon;
    let tip = to_wide("Vela — Weightless Live Wallpaper");
    let n = tip.len().min(nid.szTip.len());
    nid.szTip[..n].copy_from_slice(&tip[..n]);
    Shell_NotifyIconW(NIM_ADD, &nid);

    let gui_cls = to_wide("VelaGuiClass");
    let wc_gui = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(gui_wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinstance,
        hIcon: icon,
        hCursor: ptr::null_mut(),
        hbrBackground: DARK_BG_BRUSH as HBRUSH,
        lpszMenuName: ptr::null(),
        lpszClassName: gui_cls.as_ptr(),
    };
    RegisterClassW(&wc_gui);
    let gui_hwnd = CreateWindowExW(
        0, gui_cls.as_ptr(), to_wide("Vela — Live Wallpaper Studio").as_ptr(),
        WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
        220, 140, 470, 395, ptr::null_mut(), ptr::null_mut(), hinstance, ptr::null(),
    );

    let font = CreateFontW(17, 0, 0, 0, 500, 0, 0, 0, 1, 0, 0, 5, 0, to_wide("Segoe UI").as_ptr());
    let title_font = CreateFontW(24, 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 5, 0, to_wide("Segoe UI").as_ptr());

    make_ctl(gui_hwnd, "STATIC", "Vela Wallpaper Engine", 0, 22, 16, 410, 30, 0, hinstance, title_font);
    let path_lbl = make_ctl(gui_hwnd, "STATIC", "Media:", 0, 22, 52, 410, 22, 0, hinstance, font);
    let status_lbl = make_ctl(gui_hwnd, "STATIC", "Status:", 0, 22, 76, 410, 22, 0, hinstance, font);

    make_ctl(gui_hwnd, "BUTTON", "Choose Video / Image...", BS_OWNERDRAW as u32, 22, 112, 200, 36, ID_BROWSE, hinstance, font);
    make_ctl(gui_hwnd, "BUTTON", "Next", BS_OWNERDRAW as u32, 232, 112, 95, 36, ID_NEXT, hinstance, font);
    let btn_toggle = make_ctl(gui_hwnd, "BUTTON", "Pause", BS_OWNERDRAW as u32, 337, 112, 95, 36, ID_TOGGLE, hinstance, font);

    let btn_fps = make_ctl(gui_hwnd, "BUTTON", "FPS: 24", BS_OWNERDRAW as u32, 22, 162, 130, 34, ID_FPS, hinstance, font);
    let btn_scale = make_ctl(gui_hwnd, "BUTTON", "Scale: Fill", BS_OWNERDRAW as u32, 162, 162, 130, 34, ID_SCALE, hinstance, font);
    let btn_dim = make_ctl(gui_hwnd, "BUTTON", "Dim: 0%", BS_OWNERDRAW as u32, 302, 162, 130, 34, ID_DIM, hinstance, font);

    let btn_speed = make_ctl(gui_hwnd, "BUTTON", "Speed: 1.0x", BS_OWNERDRAW as u32, 22, 206, 130, 34, ID_SPEED, hinstance, font);
    let btn_rotate = make_ctl(gui_hwnd, "BUTTON", "Rotate: OFF", BS_OWNERDRAW as u32, 162, 206, 130, 34, ID_ROTATE, hinstance, font);
    let btn_span = make_ctl(gui_hwnd, "BUTTON", "Monitors: Main", BS_OWNERDRAW as u32, 302, 206, 130, 34, ID_SPAN, hinstance, font);

    let btn_autopause = make_ctl(gui_hwnd, "BUTTON", "Max Pause: ON", BS_OWNERDRAW as u32, 22, 252, 200, 34, ID_AUTOPAUSE, hinstance, font);
    let btn_batpause = make_ctl(gui_hwnd, "BUTTON", "Battery Pause: ON", BS_OWNERDRAW as u32, 232, 252, 200, 34, ID_BATPAUSE, hinstance, font);
    make_ctl(gui_hwnd, "BUTTON", "Exit Vela Completely", BS_OWNERDRAW as u32, 22, 298, 410, 34, ID_GUI_EXIT, hinstance, font);

    *state.gui_hwnd.lock().unwrap() = gui_hwnd as isize;
    CTL_HANDLES = Some(UiHandles {
        path_lbl: path_lbl as isize,
        status_lbl: status_lbl as isize,
        btn_toggle: btn_toggle as isize,
        btn_fps: btn_fps as isize,
        btn_scale: btn_scale as isize,
        btn_dim: btn_dim as isize,
        btn_speed: btn_speed as isize,
        btn_autopause: btn_autopause as isize,
        btn_batpause: btn_batpause as isize,
        btn_rotate: btn_rotate as isize,
        btn_span: btn_span as isize,
    });
    refresh_ui(&state);

    if show_on_start {
        ShowWindow(gui_hwnd, SW_SHOW);
    }
    nid
}
