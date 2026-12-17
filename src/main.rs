#![windows_subsystem = "windows"]

mod config;
mod engine;
mod gui;

use std::env;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{Shell_NotifyIconW, NIM_DELETE};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, FindWindowW, LoadIconW, PeekMessageW, SetForegroundWindow, ShowWindow,
    TranslateMessage, IDI_APPLICATION, MSG, PM_REMOVE, SW_SHOW,
};

use config::{load_config, save_config};
use engine::{start_render_thread, SharedState};
use gui::init_gui_and_tray;

fn main() {
    unsafe {
        if !FindWindowW(engine::to_wide("VelaTrayClass").as_ptr(), ptr::null()).is_null() {
            let existing = FindWindowW(engine::to_wide("VelaGuiClass").as_ptr(), ptr::null());
            if !existing.is_null() {
                ShowWindow(existing, SW_SHOW);
                SetForegroundWindow(existing);
            }
            return;
        }
    }

    let args: Vec<String> = env::args().collect();
    let mut cfg = load_config();
    if let Some(arg_path) = args.get(1) {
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

    unsafe {
        let hinstance = GetModuleHandleW(ptr::null());
        let app_icon = LoadIconW(hinstance, 1 as *const u16);
        let icon = if !app_icon.is_null() {
            app_icon
        } else {
            LoadIconW(ptr::null_mut(), IDI_APPLICATION)
        };

        let nid = init_gui_and_tray(state.clone(), hinstance, icon, args.len() == 1);
        start_render_thread(state.clone());

        let mut msg: MSG = std::mem::zeroed();
        while state.running.load(Ordering::Relaxed) {
            while PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            thread::sleep(Duration::from_millis(30));
        }
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}
