use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_SZ,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, FindWindowExW, FindWindowW, GetClassNameW, GetForegroundWindow,
    GetWindowRect, IsZoomed, SendMessageTimeoutW, SetWindowPos, HWND_BROADCAST, SMTO_ABORTIFHUNG,
    SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, WM_SETTINGCHANGE,
};

use crate::config::{TaskbarAlign, TaskbarEasing, TaskbarStyle, VelaConfig};
use crate::engine::{to_wide, SharedState};

const OBJID_CLIENT: u32 = 0xFFFFFFFC;
const VT_I4: u16 = 3;
const VT_DISPATCH: u16 = 9;
const STATE_SYSTEM_INVISIBLE: i32 = 0x8000;

const IID_IACCESSIBLE: GUID = GUID {
    data1: 0x618736E0,
    data2: 0x3C3D,
    data3: 0x11CF,
    data4: [0x81, 0x0C, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
};

#[repr(C)]
#[derive(Clone, Copy)]
struct Variant {
    vt: u16,
    r1: u16,
    r2: u16,
    r3: u16,
    data: [usize; 2],
}

impl Variant {
    fn empty() -> Self {
        Self {
            vt: 0,
            r1: 0,
            r2: 0,
            r3: 0,
            data: [0, 0],
        }
    }

    fn child_id(id: i32) -> Self {
        Self {
            vt: VT_I4,
            r1: 0,
            r2: 0,
            r3: 0,
            data: [id as isize as usize, 0],
        }
    }
}

#[repr(C)]
struct IAccessibleVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    get_type_info_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    get_type_info: unsafe extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void) -> i32,
    get_ids_of_names: unsafe extern "system" fn(
        *mut c_void,
        *const GUID,
        *const *const u16,
        u32,
        u32,
        *mut i32,
    ) -> i32,
    invoke: unsafe extern "system" fn(
        *mut c_void,
        i32,
        *const GUID,
        u32,
        u16,
        *mut c_void,
        *mut Variant,
        *mut c_void,
        *mut u32,
    ) -> i32,
    get_acc_parent: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32,
    get_acc_child_count: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32,
    get_acc_child: unsafe extern "system" fn(*mut c_void, Variant, *mut *mut c_void) -> i32,
    get_acc_name: unsafe extern "system" fn(*mut c_void, Variant, *mut *mut u16) -> i32,
    get_acc_value: unsafe extern "system" fn(*mut c_void, Variant, *mut *mut u16) -> i32,
    get_acc_description: unsafe extern "system" fn(*mut c_void, Variant, *mut *mut u16) -> i32,
    get_acc_role: unsafe extern "system" fn(*mut c_void, Variant, *mut Variant) -> i32,
    get_acc_state: unsafe extern "system" fn(*mut c_void, Variant, *mut Variant) -> i32,
    get_acc_help: unsafe extern "system" fn(*mut c_void, Variant, *mut *mut u16) -> i32,
    get_acc_help_topic:
        unsafe extern "system" fn(*mut c_void, *mut *mut u16, Variant, *mut i32) -> i32,
    get_acc_keyboard_shortcut:
        unsafe extern "system" fn(*mut c_void, Variant, *mut *mut u16) -> i32,
    get_acc_focus: unsafe extern "system" fn(*mut c_void, *mut Variant) -> i32,
    get_acc_selection: unsafe extern "system" fn(*mut c_void, *mut Variant) -> i32,
    get_acc_default_action: unsafe extern "system" fn(*mut c_void, Variant, *mut *mut u16) -> i32,
    acc_select: unsafe extern "system" fn(*mut c_void, i32, Variant) -> i32,
    acc_location: unsafe extern "system" fn(
        *mut c_void,
        *mut i32,
        *mut i32,
        *mut i32,
        *mut i32,
        Variant,
    ) -> i32,
}

#[repr(C)]
struct IAccessibleObj {
    vtbl: *const IAccessibleVtbl,
}

#[link(name = "oleacc")]
extern "system" {
    fn AccessibleObjectFromWindow(
        hwnd: HWND,
        dw_id: u32,
        riid: *const GUID,
        ppv_object: *mut *mut c_void,
    ) -> i32;

    fn AccessibleChildren(
        pacc_container: *mut c_void,
        i_child_start: i32,
        c_children: i32,
        rgvar_children: *mut Variant,
        pc_obtained: *mut i32,
    ) -> i32;
}

#[link(name = "oleaut32")]
extern "system" {
    fn VariantClear(pvarg: *mut Variant) -> i32;
}

#[repr(C)]
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

#[repr(C)]
struct WindowCompositionAttribData {
    attrib: u32,
    pv_data: *mut AccentPolicy,
    cb_data: usize,
}

type SetWindowCompositionAttributeFn =
    unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> BOOL;

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const STARTUP_VAL: &str = "Vela";
const PERSONALIZE_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";

unsafe fn ensure_windows_transparency_enabled() {
    let mut hkey: HKEY = ptr::null_mut();
    let subkey = to_wide(PERSONALIZE_KEY);
    if RegOpenKeyExW(
        HKEY_CURRENT_USER,
        subkey.as_ptr(),
        0,
        KEY_READ | KEY_WRITE,
        &mut hkey,
    ) != 0
    {
        return;
    }
    let val_name = to_wide("EnableTransparency");
    let mut kind = 0u32;
    let mut cur_val = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let ok = RegQueryValueExW(
        hkey,
        val_name.as_ptr(),
        ptr::null_mut(),
        &mut kind,
        &mut cur_val as *mut u32 as *mut u8,
        &mut size,
    ) == 0;
    if !ok || cur_val == 0 {
        let one: u32 = 1;
        RegSetValueExW(
            hkey,
            val_name.as_ptr(),
            0,
            REG_DWORD,
            &one as *const u32 as *const u8,
            std::mem::size_of::<u32>() as u32,
        );
        RegCloseKey(hkey);
        let param = to_wide("ImmersiveColorSet");
        let mut res = 0usize;
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            param.as_ptr() as LPARAM,
            SMTO_ABORTIFHUNG,
            250,
            &mut res,
        );
    } else {
        RegCloseKey(hkey);
    }
}

pub fn is_startup_enabled() -> bool {
    unsafe {
        let mut hkey: HKEY = ptr::null_mut();
        let subkey = to_wide(RUN_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return false;
        }
        let val_name = to_wide(STARTUP_VAL);
        let mut kind = 0u32;
        let mut size = 0u32;
        let ok = RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            ptr::null_mut(),
            &mut kind,
            ptr::null_mut(),
            &mut size,
        ) == 0;
        RegCloseKey(hkey);
        ok && size > 0
    }
}

pub fn set_startup_enabled(enable: bool) {
    unsafe {
        let mut hkey: HKEY = ptr::null_mut();
        let subkey = to_wide(RUN_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_WRITE, &mut hkey) != 0 {
            return;
        }
        let val_name = to_wide(STARTUP_VAL);
        if enable {
            if let Ok(exe) = std::env::current_exe() {
                let cmd = format!("\"{}\" --minimized", exe.to_string_lossy());
                let wide = to_wide(&cmd);
                let byte_len = (wide.len() * 2) as u32;
                RegSetValueExW(
                    hkey,
                    val_name.as_ptr(),
                    0,
                    REG_SZ,
                    wide.as_ptr() as *const u8,
                    byte_len,
                );
            }
        } else {
            RegDeleteValueW(hkey, val_name.as_ptr());
        }
        RegCloseKey(hkey);
    }
}

unsafe fn get_swca_fn() -> Option<SetWindowCompositionAttributeFn> {
    let user32 = GetModuleHandleW(to_wide("user32.dll").as_ptr());
    if user32.is_null() {
        return None;
    }
    let proc = GetProcAddress(user32, b"SetWindowCompositionAttribute\0".as_ptr());
    proc.map(|p| std::mem::transmute(p))
}

fn parse_abgr(hex: &str, opacity_pct: u8, force_min_alpha: bool) -> u32 {
    let cleaned = hex.trim().trim_start_matches('#');
    let (r, g, b) = if cleaned.len() >= 6 {
        let r = u8::from_str_radix(&cleaned[0..2], 16).unwrap_or(11);
        let g = u8::from_str_radix(&cleaned[2..4], 16).unwrap_or(14);
        let b = u8::from_str_radix(&cleaned[4..6], 16).unwrap_or(20);
        (r, g, b)
    } else {
        (11, 14, 20)
    };
    let mut a = ((opacity_pct.min(100) as u32 * 255) / 100) as u8;
    if force_min_alpha && a == 0 {
        a = 1;
    }
    ((a as u32) << 24) | ((b as u32) << 16) | ((g as u32) << 8) | (r as u32)
}

unsafe fn apply_taskbar_style(
    swca: SetWindowCompositionAttributeFn,
    tray_hwnd: HWND,
    style: TaskbarStyle,
    color: &str,
    opacity: u8,
) {
    let (state, flags, abgr) = match style {
        TaskbarStyle::Default => (0u32, 0u32, 0u32),
        TaskbarStyle::Transparent => (2u32, 2u32, 0x01000000u32),
    };
    let mut policy = AccentPolicy {
        accent_state: state,
        accent_flags: flags,
        gradient_color: abgr,
        animation_id: 0,
    };
    let mut data = WindowCompositionAttribData {
        attrib: 19, // WCA_ACCENT_POLICY
        pv_data: &mut policy,
        cb_data: std::mem::size_of::<AccentPolicy>(),
    };
    swca(tray_hwnd, &mut data);
}

struct TaskbarTarget {
    tray: HWND,
    container: HWND,
    tasklist: HWND,
    is_primary: bool,
}

unsafe extern "system" fn enum_find_tasklist(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let mut cls = [0u16; 64];
    let len = GetClassNameW(hwnd, cls.as_mut_ptr(), cls.len() as i32) as usize;
    let name = String::from_utf16_lossy(&cls[..len]);
    if name == "MSTaskListWClass" {
        *(lparam as *mut HWND) = hwnd;
        return 0;
    }
    1
}

unsafe extern "system" fn enum_secondary_trays(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let mut cls = [0u16; 64];
    let len = GetClassNameW(hwnd, cls.as_mut_ptr(), cls.len() as i32) as usize;
    let name = String::from_utf16_lossy(&cls[..len]);
    if name == "Shell_SecondaryTrayWnd" {
        let vec = &mut *(lparam as *mut Vec<HWND>);
        vec.push(hwnd);
    }
    1
}

unsafe fn find_taskbars(include_primary: bool, include_secondary: bool) -> Vec<TaskbarTarget> {
    let mut out = Vec::new();
    if include_primary {
        let tray = FindWindowW(to_wide("Shell_TrayWnd").as_ptr(), ptr::null());
        if !tray.is_null() {
            let rebar = FindWindowExW(tray, ptr::null_mut(), to_wide("ReBarWindow32").as_ptr(), ptr::null());
            let tasksw = if !rebar.is_null() {
                FindWindowExW(rebar, ptr::null_mut(), to_wide("MSTaskSwWClass").as_ptr(), ptr::null())
            } else {
                ptr::null_mut()
            };
            let tasklist = if !tasksw.is_null() {
                FindWindowExW(tasksw, ptr::null_mut(), to_wide("MSTaskListWClass").as_ptr(), ptr::null())
            } else {
                let mut found: HWND = ptr::null_mut();
                EnumChildWindows(tray, Some(enum_find_tasklist), &mut found as *mut HWND as LPARAM);
                found
            };
            if !tasklist.is_null() {
                let container = if !tasksw.is_null() { tasksw } else { rebar };
                if !container.is_null() {
                    out.push(TaskbarTarget {
                        tray,
                        container,
                        tasklist,
                        is_primary: true,
                    });
                }
            }
        }
    }

    if include_secondary {
        let mut secs: Vec<HWND> = Vec::new();
        EnumWindows(Some(enum_secondary_trays), &mut secs as *mut Vec<HWND> as LPARAM);
        for tray in secs {
            let mut tasklist: HWND = ptr::null_mut();
            EnumChildWindows(tray, Some(enum_find_tasklist), &mut tasklist as *mut HWND as LPARAM);
            if !tasklist.is_null() {
                let worker = FindWindowExW(tray, ptr::null_mut(), to_wide("WorkerW").as_ptr(), ptr::null());
                let container = if !worker.is_null() { worker } else { tray };
                out.push(TaskbarTarget {
                    tray,
                    container,
                    tasklist,
                    is_primary: false,
                });
            }
        }
    }
    out
}

/// Returns (min_x, max_x, min_y, max_y) of visible taskbar icon buttons in screen coordinates.
unsafe fn measure_icons_bounds(tasklist: HWND) -> Option<(i32, i32, i32, i32)> {
    let mut acc_ptr: *mut c_void = ptr::null_mut();
    let hr = AccessibleObjectFromWindow(tasklist, OBJID_CLIENT, &IID_IACCESSIBLE, &mut acc_ptr);
    if hr != 0 || acc_ptr.is_null() {
        return None;
    }
    let acc = &*(acc_ptr as *const IAccessibleObj);
    let vtbl = &*acc.vtbl;

    let mut count = 0i32;
    if (vtbl.get_acc_child_count)(acc_ptr, &mut count) != 0 || count <= 0 {
        (vtbl.release)(acc_ptr);
        return None;
    }

    let mut children = vec![Variant::empty(); count as usize];
    let mut obtained = 0i32;
    let hr_ch = AccessibleChildren(acc_ptr, 0, count, children.as_mut_ptr(), &mut obtained);
    if hr_ch < 0 || obtained <= 0 {
        for c in &mut children {
            VariantClear(c);
        }
        (vtbl.release)(acc_ptr);
        return None;
    }

    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;
    let mut found = false;

    for child in children.iter_mut().take(obtained as usize) {
        let mut left = 0i32;
        let mut top = 0i32;
        let mut width = 0i32;
        let mut height = 0i32;
        let mut invisible = false;

        if child.vt == VT_I4 {
            let mut st_var = Variant::empty();
            if (vtbl.get_acc_state)(acc_ptr, *child, &mut st_var) == 0 && st_var.vt == VT_I4 {
                if (st_var.data[0] as i32) & STATE_SYSTEM_INVISIBLE != 0 {
                    invisible = true;
                }
            }
            VariantClear(&mut st_var);
            if !invisible {
                let _ = (vtbl.acc_location)(
                    acc_ptr,
                    &mut left,
                    &mut top,
                    &mut width,
                    &mut height,
                    *child,
                );
            }
        } else if child.vt == VT_DISPATCH && child.data[0] != 0 {
            let disp = child.data[0] as *mut c_void;
            let disp_vtbl = &*(*(disp as *const IAccessibleObj)).vtbl;
            let mut sub_acc: *mut c_void = ptr::null_mut();
            if (disp_vtbl.query_interface)(disp, &IID_IACCESSIBLE, &mut sub_acc) == 0
                && !sub_acc.is_null()
            {
                let sub = &*(*(sub_acc as *const IAccessibleObj)).vtbl;
                let self_id = Variant::child_id(0);
                let mut st_var = Variant::empty();
                if (sub.get_acc_state)(sub_acc, self_id, &mut st_var) == 0 && st_var.vt == VT_I4 {
                    if (st_var.data[0] as i32) & STATE_SYSTEM_INVISIBLE != 0 {
                        invisible = true;
                    }
                }
                VariantClear(&mut st_var);
                if !invisible {
                    let _ = (sub.acc_location)(
                        sub_acc,
                        &mut left,
                        &mut top,
                        &mut width,
                        &mut height,
                        self_id,
                    );
                }
                (sub.release)(sub_acc);
            }
        }

        VariantClear(child);

        if !invisible && width > 0 && height > 0 {
            min_x = min_x.min(left);
            max_x = max_x.max(left + width);
            min_y = min_y.min(top);
            max_y = max_y.max(top + height);
            found = true;
        }
    }

    (vtbl.release)(acc_ptr);
    if found {
        Some((min_x, max_x, min_y, max_y))
    } else {
        None
    }
}

fn ease(kind: TaskbarEasing, t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    match kind {
        TaskbarEasing::None => 1.0,
        TaskbarEasing::Linear => t,
        TaskbarEasing::Cubic => {
            let p = t - 1.0;
            p * p * p + 1.0
        }
        TaskbarEasing::Sine => (t * std::f64::consts::FRAC_PI_2).sin(),
        TaskbarEasing::Quint => {
            let p = t - 1.0;
            1.0 + p * p * p * p * p
        }
        TaskbarEasing::Back => {
            let c1 = 1.70158;
            let c3 = c1 + 1.0;
            1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
        }
        TaskbarEasing::Bounce => {
            let n1 = 7.5625;
            let d1 = 2.75;
            if t < 1.0 / d1 {
                n1 * t * t
            } else if t < 2.0 / d1 {
                let x = t - 1.5 / d1;
                n1 * x * x + 0.75
            } else if t < 2.5 / d1 {
                let x = t - 2.25 / d1;
                n1 * x * x + 0.9375
            } else {
                let x = t - 2.625 / d1;
                n1 * x * x + 0.984375
            }
        }
        TaskbarEasing::Elastic => {
            if t == 0.0 || t == 1.0 {
                t
            } else {
                let c4 = (2.0 * std::f64::consts::PI) / 3.0;
                2.0f64.powf(-10.0 * t) * ((t * 10.0 - 0.75) * c4).sin() + 1.0
            }
        }
        TaskbarEasing::Expo => {
            if t >= 1.0 {
                1.0
            } else {
                1.0 - 2.0f64.powf(-10.0 * t)
            }
        }
    }
}

struct AnimState {
    current: f64,
    start: f64,
    target: i32,
    started_at: Instant,
    animating: bool,
    horizontal: bool,
    last_raw_target: i32,
    last_measured: Instant,
}

unsafe fn is_any_maximized_on_monitor(tray: HWND) -> bool {
    let fg = GetForegroundWindow();
    if fg.is_null() {
        return false;
    }
    let mut cls = [0u16; 64];
    let len = GetClassNameW(fg, cls.as_mut_ptr(), cls.len() as i32) as usize;
    let name = String::from_utf16_lossy(&cls[..len]);
    if matches!(
        name.as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    ) {
        return false;
    }
    if IsZoomed(fg) == 0 {
        return false;
    }
    let fg_mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
    let tray_mon = MonitorFromWindow(tray, MONITOR_DEFAULTTONEAREST);
    fg_mon == tray_mon
}

unsafe fn compute_target_offset(target: &TaskbarTarget, cfg: &VelaConfig) -> Option<(bool, i32)> {
    let mut tray_rect: RECT = std::mem::zeroed();
    let mut cont_rect: RECT = std::mem::zeroed();
    let mut list_rect: RECT = std::mem::zeroed();
    if GetWindowRect(target.tray, &mut tray_rect) == 0
        || GetWindowRect(target.container, &mut cont_rect) == 0
        || GetWindowRect(target.tasklist, &mut list_rect) == 0
    {
        return None;
    }

    let horizontal = (tray_rect.right - tray_rect.left) >= (tray_rect.bottom - tray_rect.top);
    let (min_x, max_x, min_y, max_y) = measure_icons_bounds(target.tasklist)?;

    let mut mi: MONITORINFO = std::mem::zeroed();
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    let mon = MonitorFromWindow(target.tray, MONITOR_DEFAULTTONEAREST);
    let mon_rect = if GetMonitorInfoW(mon, &mut mi) != 0 {
        mi.rcMonitor
    } else {
        tray_rect
    };

    if horizontal {
        let icons_w = (max_x - min_x).max(0);
        let first_icon_pad = (min_x - list_rect.left).max(0);
        let cont_w = (cont_rect.right - cont_rect.left).max(0);
        let max_rel = (cont_w - first_icon_pad - icons_w).max(0);

        let desired_rel = match cfg.tb_align {
            TaskbarAlign::Left => 0,
            TaskbarAlign::Right => max_rel + cfg.tb_offset_x,
            TaskbarAlign::Center => {
                if cfg.tb_center_screen {
                    let screen_center = (mon_rect.left + mon_rect.right) / 2;
                    let desired_icons_left = screen_center - (icons_w / 2) + cfg.tb_offset_x;
                    let desired_list_left = desired_icons_left - first_icon_pad;
                    desired_list_left - cont_rect.left
                } else {
                    (cont_w - icons_w) / 2 - first_icon_pad + cfg.tb_offset_x
                }
            }
        };
        Some((true, desired_rel.clamp(0, max_rel)))
    } else {
        let icons_h = (max_y - min_y).max(0);
        let first_icon_pad = (min_y - list_rect.top).max(0);
        let cont_h = (cont_rect.bottom - cont_rect.top).max(0);
        let max_rel = (cont_h - first_icon_pad - icons_h).max(0);

        let desired_rel = match cfg.tb_align {
            TaskbarAlign::Left => 0,
            TaskbarAlign::Right => max_rel + cfg.tb_offset_x,
            TaskbarAlign::Center => {
                if cfg.tb_center_screen {
                    let screen_center = (mon_rect.top + mon_rect.bottom) / 2;
                    let desired_icons_top = screen_center - (icons_h / 2) + cfg.tb_offset_x;
                    let desired_list_top = desired_icons_top - first_icon_pad;
                    desired_list_top - cont_rect.top
                } else {
                    (cont_h - icons_h) / 2 - first_icon_pad + cfg.tb_offset_x
                }
            }
        };
        Some((false, desired_rel.clamp(0, max_rel)))
    }
}

pub fn revert_all_taskbars() {
    unsafe {
        let swca = get_swca_fn();
        let targets = find_taskbars(true, true);
        for t in targets {
            SetWindowPos(
                t.tasklist,
                ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            if let Some(f) = swca {
                apply_taskbar_style(f, t.tray, TaskbarStyle::Default, "#000000", 0);
            }
        }
    }
}

pub fn start_taskbar_thread(state: Arc<SharedState>) {
    thread::spawn(move || unsafe {
        let _ = CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let swca = get_swca_fn();
        let mut anims: HashMap<isize, AnimState> = HashMap::new();
        let mut last_style_tick = Instant::now() - Duration::from_secs(1);
        let mut was_enabled = false;
        let mut ensured_transparency = false;

        while state.running.load(Ordering::Relaxed) {
            let cfg = state.cfg.lock().unwrap().clone();

            if !cfg.tb_enabled {
                if was_enabled {
                    revert_all_taskbars();
                    anims.clear();
                    was_enabled = false;
                    ensured_transparency = false;
                }
                thread::sleep(Duration::from_millis(200));
                continue;
            }
            was_enabled = true;

            if !ensured_transparency && cfg.tb_style == TaskbarStyle::Transparent {
                ensure_windows_transparency_enabled();
                ensured_transparency = true;
            }

            let targets = find_taskbars(cfg.tb_center_primary, cfg.tb_center_secondary);
            let mut any_animating = false;
            let do_style = last_style_tick.elapsed() >= Duration::from_millis(120);
            if do_style {
                last_style_tick = Instant::now();
            }

            for t in &targets {
                let maxed = cfg.tb_revert_on_max && is_any_maximized_on_monitor(t.tray);

                if do_style {
                    if let Some(f) = swca {
                        let style = if maxed { TaskbarStyle::Default } else { cfg.tb_style };
                        apply_taskbar_style(f, t.tray, style, &cfg.tb_color, cfg.tb_opacity);
                    }
                }

                let mut lr: RECT = std::mem::zeroed();
                let mut cr: RECT = std::mem::zeroed();
                if GetWindowRect(t.tasklist, &mut lr) == 0
                    || GetWindowRect(t.container, &mut cr) == 0
                {
                    continue;
                }

                let key = t.tasklist as isize;
                let need_measure = anims
                    .get(&key)
                    .map(|a| !a.animating || a.last_measured.elapsed() >= Duration::from_millis(80))
                    .unwrap_or(true);

                if need_measure {
                    if let Some((horizontal, raw_target)) = compute_target_offset(t, &cfg) {
                        let entry = anims.entry(key).or_insert_with(|| {
                            let cur = if horizontal {
                                lr.left - cr.left
                            } else {
                                lr.top - cr.top
                            };
                            AnimState {
                                current: cur as f64,
                                start: cur as f64,
                                target: cur,
                                started_at: Instant::now(),
                                animating: false,
                                horizontal,
                                last_raw_target: raw_target,
                                last_measured: Instant::now(),
                            }
                        });
                        entry.horizontal = horizontal;
                        entry.last_raw_target = raw_target;
                        entry.last_measured = Instant::now();
                    }
                }

                let Some(entry) = anims.get_mut(&key) else {
                    continue;
                };

                let horizontal = entry.horizontal;
                let actual_pos = if horizontal {
                    lr.left - cr.left
                } else {
                    lr.top - cr.top
                };
                let target_pos = if maxed { 0 } else { entry.last_raw_target };

                if (entry.target - target_pos).abs() > 1 {
                    entry.start = entry.current;
                    entry.target = target_pos;
                    entry.started_at = Instant::now();
                    entry.animating = cfg.tb_animation != TaskbarEasing::None && cfg.tb_anim_ms > 0;
                    if !entry.animating {
                        entry.current = target_pos as f64;
                        let (x, y) = if horizontal { (target_pos, 0) } else { (0, target_pos) };
                        SetWindowPos(
                            t.tasklist,
                            ptr::null_mut(),
                            x,
                            y,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                        );
                    }
                } else if !entry.animating && (actual_pos - target_pos).abs() > 1 {
                    // Explorer reset the taskbar layout; snap right back to target.
                    entry.current = target_pos as f64;
                    let (x, y) = if horizontal { (target_pos, 0) } else { (0, target_pos) };
                    SetWindowPos(
                        t.tasklist,
                        ptr::null_mut(),
                        x,
                        y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                    );
                }

                if entry.animating {
                    let dur = cfg.tb_anim_ms.max(1) as f64;
                    let elapsed = entry.started_at.elapsed().as_secs_f64() * 1000.0;
                    let progress = (elapsed / dur).clamp(0.0, 1.0);
                    let eased = ease(cfg.tb_animation, progress);
                    entry.current = entry.start + (entry.target as f64 - entry.start) * eased;
                    let pos = entry.current.round() as i32;
                    let (x, y) = if horizontal { (pos, 0) } else { (0, pos) };
                    SetWindowPos(
                        t.tasklist,
                        ptr::null_mut(),
                        x,
                        y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                    );
                    if progress >= 1.0 {
                        entry.current = entry.target as f64;
                        entry.animating = false;
                    } else {
                        any_animating = true;
                    }
                }
            }

            if any_animating {
                thread::sleep(Duration::from_millis(7));
            } else {
                thread::sleep(Duration::from_millis(80));
            }
        }

        let revert = state.cfg.lock().unwrap().tb_revert_on_exit;
        if revert {
            revert_all_taskbars();
        }
        CoUninitialize();
    });
}
