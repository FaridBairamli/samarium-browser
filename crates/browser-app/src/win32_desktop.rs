use browser_storage::WindowPlacement;
use std::path::Path;
use std::sync::atomic::{AtomicI32, AtomicIsize, Ordering};

#[cfg(target_os = "windows")]
mod native {
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct RECT {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct POINT {
        pub x: i32,
        pub y: i32,
    }

    #[repr(C)]
    pub struct MONITORINFO {
        pub cb_size: u32,
        pub rc_monitor: RECT,
        pub rc_work: RECT,
        pub dw_flags: u32,
    }

    #[repr(C)]
    pub struct NOTIFYICONDATAW {
        pub cb_size: u32,
        pub h_wnd: isize,
        pub u_id: u32,
        pub u_flags: u32,
        pub u_callback_message: u32,
        pub h_icon: isize,
        pub sz_tip: [u16; 128],
    }

    pub const GWL_EXSTYLE: i32 = -20;
    pub const GWLP_WNDPROC: i32 = -4;
    pub const WS_EX_LAYERED: isize = 0x0008_0000;
    pub const LWA_ALPHA: u32 = 0x02;
    pub const WM_NCHITTEST: u32 = 0x0084;
    pub const WM_NCMOUSEMOVE: u32 = 0x00A0;
    pub const WM_NCLBUTTONDOWN: u32 = 0x00A1;
    pub const WM_NCLBUTTONUP: u32 = 0x00A2;
    pub const WM_MOUSEMOVE: u32 = 0x0200;
    pub const WM_LBUTTONUP_MSG: u32 = 0x0202;
    pub const WM_NCMOUSELEAVE: u32 = 0x02A2;
    pub const HTMAXBUTTON: isize = 9;
    pub const MONITOR_DEFAULTTONEAREST: u32 = 2;
    pub const SWP_NOZORDER: u32 = 0x0004;
    pub const SWP_SHOWWINDOW: u32 = 0x0040;
    pub const SW_HIDE: i32 = 0;
    pub const SW_MAXIMIZE: i32 = 3;
    pub const SW_RESTORE: i32 = 9;
    pub const NIF_MESSAGE: u32 = 0x01;
    pub const NIF_ICON: u32 = 0x02;
    pub const NIF_TIP: u32 = 0x04;
    pub const NIM_ADD: u32 = 0x00;
    pub const NIM_DELETE: u32 = 0x02;
    pub const WM_APP_TRAY: u32 = 0x8000 + 42;
    pub const WM_LBUTTONUP: isize = 0x0202;
    pub const WM_LBUTTONDBLCLK: isize = 0x0203;
    pub const VK_LWIN: i32 = 0x5B;
    pub const VK_RWIN: i32 = 0x5C;
    pub const VK_MENU: i32 = 0x12;
    pub const VK_SPACE: i32 = 0x20;
    pub const HKEY_CURRENT_USER: isize = 0x8000_0001u32 as isize;
    pub const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
    pub const IDI_APPLICATION: *const u16 = 32512 as *const u16;
    pub const HORZSIZE: i32 = 4;
    pub const HORZRES: i32 = 8;
    pub const DESKTOPHORZRES: i32 = 118;

    #[link(name = "gdi32")]
    extern "system" {
        pub fn GetDeviceCaps(hdc: isize, index: i32) -> i32;
    }

    extern "system" {
        pub fn GetDC(hwnd: isize) -> isize;
        pub fn ReleaseDC(hwnd: isize, hdc: isize) -> i32;
        pub fn GetWindowRect(hwnd: isize, lp_rect: *mut RECT) -> i32;
        pub fn IsZoomed(hwnd: isize) -> i32;
        pub fn MonitorFromPoint(pt: POINT, dw_flags: u32) -> isize;
        pub fn GetMonitorInfoW(hmonitor: isize, lpmi: *mut MONITORINFO) -> i32;
        pub fn SetWindowPos(
            hwnd: isize,
            hwnd_insert_after: isize,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            uflags: u32,
        ) -> i32;
        pub fn ShowWindow(hwnd: isize, n_cmd_show: i32) -> i32;
        pub fn SetForegroundWindow(hwnd: isize) -> i32;
        pub fn GetWindowLongPtrW(hwnd: isize, n_index: i32) -> isize;
        pub fn SetWindowLongPtrW(hwnd: isize, n_index: i32, dw_new_long: isize) -> isize;
        pub fn CallWindowProcW(
            lp_prev_wnd_func: isize,
            hwnd: isize,
            msg: u32,
            wparam: usize,
            lparam: isize,
        ) -> isize;
        pub fn SetLayeredWindowAttributes(hwnd: isize, cr_key: u32, b_alpha: u8, dw_flags: u32) -> i32;
        pub fn GetDpiForWindow(hwnd: isize) -> u32;
        pub fn GetAsyncKeyState(vkey: i32) -> i16;
        pub fn ScreenToClient(hwnd: isize, lp_point: *mut POINT) -> i32;
        pub fn LoadIconW(h_instance: isize, lp_icon_name: *const u16) -> isize;
        pub fn Shell_NotifyIconW(dw_message: u32, lp_data: *const NOTIFYICONDATAW) -> i32;
        pub fn RegGetValueW(
            hkey: isize,
            lp_sub_key: *const u16,
            lp_value: *const u16,
            dw_flags: u32,
            pdw_type: *mut u32,
            pv_data: *mut c_void,
            pcb_data: *mut u32,
        ) -> i32;
    }
}

static ORIG_WNDPROC: AtomicIsize = AtomicIsize::new(0);
static MAX_BTN_L: AtomicI32 = AtomicI32::new(0);
static MAX_BTN_T: AtomicI32 = AtomicI32::new(0);
static MAX_BTN_R: AtomicI32 = AtomicI32::new(0);
static MAX_BTN_B: AtomicI32 = AtomicI32::new(0);
static MAX_BTN_PRESSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static MAX_BTN_HOVERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static TRAY_RESTORE_REQUESTED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// #122 Windows 11 Snap Layouts Hover Support:
/// Subclasses the frameless HWND so `WM_NCHITTEST` returns `HTMAXBUTTON` over our custom maximize button,
/// enabling Windows 11 native Snap Layouts flyout on hover while keeping all other messages untouched.
#[cfg(target_os = "windows")]
pub fn install_snap_layout_hook(hwnd: isize) {
    if ORIG_WNDPROC.load(Ordering::Relaxed) != 0 {
        return;
    }
    unsafe {
        let prev = native::SetWindowLongPtrW(
            hwnd,
            native::GWLP_WNDPROC,
            snap_layout_wndproc as *const () as isize,
        );
        if prev != 0 {
            ORIG_WNDPROC.store(prev, Ordering::Relaxed);
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn install_snap_layout_hook(_hwnd: isize) {}

pub fn update_max_button_client_rect(left: i32, top: i32, right: i32, bottom: i32) {
    MAX_BTN_L.store(left, Ordering::Relaxed);
    MAX_BTN_T.store(top, Ordering::Relaxed);
    MAX_BTN_R.store(right, Ordering::Relaxed);
    MAX_BTN_B.store(bottom, Ordering::Relaxed);
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn snap_layout_wndproc(
    hwnd: isize,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    match msg {
        native::WM_NCHITTEST => {
            let sx = (lparam & 0xFFFF) as i16 as i32;
            let sy = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let mut pt = native::POINT { x: sx, y: sy };
            if native::ScreenToClient(hwnd, &mut pt) != 0 {
                let l = MAX_BTN_L.load(Ordering::Relaxed);
                let t = MAX_BTN_T.load(Ordering::Relaxed);
                let r = MAX_BTN_R.load(Ordering::Relaxed);
                let b = MAX_BTN_B.load(Ordering::Relaxed);
                if r > l && b > t && pt.x >= l && pt.x <= r && pt.y >= t && pt.y <= b {
                    return native::HTMAXBUTTON;
                }
            }
        }
        native::WM_NCMOUSEMOVE => {
            MAX_BTN_HOVERED.store(wparam as isize == native::HTMAXBUTTON, Ordering::Relaxed);
        }
        native::WM_MOUSEMOVE | native::WM_NCMOUSELEAVE => {
            MAX_BTN_HOVERED.store(false, Ordering::Relaxed);
        }
        native::WM_NCLBUTTONDOWN if wparam as isize == native::HTMAXBUTTON => {
            MAX_BTN_PRESSED.store(true, Ordering::Relaxed);
            MAX_BTN_HOVERED.store(true, Ordering::Relaxed);
            return 0;
        }
        native::WM_NCLBUTTONUP if wparam as isize == native::HTMAXBUTTON => {
            MAX_BTN_PRESSED.store(false, Ordering::Relaxed);
            MAX_BTN_HOVERED.store(false, Ordering::Relaxed);
            if native::IsZoomed(hwnd) != 0 {
                native::ShowWindow(hwnd, native::SW_RESTORE);
            } else {
                native::ShowWindow(hwnd, native::SW_MAXIMIZE);
            }
            return 0;
        }
        native::WM_NCLBUTTONUP | native::WM_LBUTTONUP_MSG => {
            MAX_BTN_PRESSED.store(false, Ordering::Relaxed);
        }
        native::WM_APP_TRAY => {
            if lparam == native::WM_LBUTTONUP || lparam == native::WM_LBUTTONDBLCLK {
                TRAY_RESTORE_REQUESTED.store(true, Ordering::Relaxed);
                native::ShowWindow(hwnd, native::SW_RESTORE);
                native::SetForegroundWindow(hwnd);
            }
        }
        _ => {}
    }
    let prev = ORIG_WNDPROC.load(Ordering::Relaxed);
    if prev != 0 {
        native::CallWindowProcW(prev, hwnd, msg, wparam, lparam)
    } else {
        0
    }
}

pub fn is_max_button_hovered() -> bool {
    MAX_BTN_HOVERED.load(Ordering::Relaxed)
}

#[cfg(target_os = "windows")]
pub fn is_window_maximized(hwnd: isize) -> bool {
    unsafe { native::IsZoomed(hwnd) != 0 }
}

#[cfg(not(target_os = "windows"))]
pub fn is_window_maximized(_hwnd: isize) -> bool {
    false
}

pub fn take_tray_restore_request() -> bool {
    TRAY_RESTORE_REQUESTED.swap(false, Ordering::Relaxed)
}

/// #121 Per-Monitor Window Position & Maximize Memory
#[cfg(target_os = "windows")]
pub fn capture_window_placement(hwnd: isize) -> Option<WindowPlacement> {
    unsafe {
        let mut r = native::RECT::default();
        if native::GetWindowRect(hwnd, &mut r) == 0 {
            return None;
        }
        let w = (r.right - r.left).max(800);
        let h = (r.bottom - r.top).max(520);
        Some(WindowPlacement {
            x: r.left,
            y: r.top,
            width: w,
            height: h,
            maximized: native::IsZoomed(hwnd) != 0,
        })
    }
}

#[cfg(not(target_os = "windows"))]
pub fn capture_window_placement(_hwnd: isize) -> Option<WindowPlacement> {
    None
}

#[cfg(target_os = "windows")]
pub fn restore_window_placement(hwnd: isize, p: &WindowPlacement) {
    unsafe {
        let pt = native::POINT {
            x: p.x + p.width / 2,
            y: p.y + p.height / 2,
        };
        let mon = native::MonitorFromPoint(pt, native::MONITOR_DEFAULTTONEAREST);
        let mut mi = native::MONITORINFO {
            cb_size: std::mem::size_of::<native::MONITORINFO>() as u32,
            rc_monitor: native::RECT::default(),
            rc_work: native::RECT::default(),
            dw_flags: 0,
        };
        let (x, y, w, h) = if native::GetMonitorInfoW(mon, &mut mi) != 0 {
            let max_w = (mi.rc_work.right - mi.rc_work.left).max(800);
            let max_h = (mi.rc_work.bottom - mi.rc_work.top).max(520);
            let cw = p.width.clamp(800, max_w);
            let ch = p.height.clamp(520, max_h);
            let cx = p.x.clamp(mi.rc_work.left, mi.rc_work.right - cw);
            let cy = p.y.clamp(mi.rc_work.top, mi.rc_work.bottom - ch);
            (cx, cy, cw, ch)
        } else {
            (p.x, p.y, p.width.max(800), p.height.max(520))
        };
        native::SetWindowPos(
            hwnd,
            0,
            x,
            y,
            w,
            h,
            native::SWP_NOZORDER | native::SWP_SHOWWINDOW,
        );
        if p.maximized {
            native::ShowWindow(hwnd, native::SW_MAXIMIZE);
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn restore_window_placement(_hwnd: isize, _p: &WindowPlacement) {}

/// #123 Global System-Wide Quick-Search Hotkey check (`Win+Alt+Space`) + Foreground Activation
#[cfg(target_os = "windows")]
pub fn poll_global_quick_search_chord() -> bool {
    unsafe {
        let win = (native::GetAsyncKeyState(native::VK_LWIN) as u16 & 0x8000) != 0
            || (native::GetAsyncKeyState(native::VK_RWIN) as u16 & 0x8000) != 0;
        let alt = (native::GetAsyncKeyState(native::VK_MENU) as u16 & 0x8000) != 0;
        let space = (native::GetAsyncKeyState(native::VK_SPACE) as u16 & 0x8000) != 0;
        win && alt && space
    }
}

#[cfg(not(target_os = "windows"))]
pub fn poll_global_quick_search_chord() -> bool {
    false
}

#[cfg(target_os = "windows")]
pub fn bring_window_to_front(hwnd: isize) {
    unsafe {
        native::ShowWindow(hwnd, native::SW_RESTORE);
        native::SetForegroundWindow(hwnd);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn bring_window_to_front(_hwnd: isize) {}

/// #124 System Tray Icon & Background Keep-Alive
#[cfg(target_os = "windows")]
pub fn set_tray_icon(hwnd: isize, enabled: bool) {
    unsafe {
        let mut tip = [0u16; 128];
        for (i, ch) in "Samarium Browser (Click to restore)".encode_utf16().take(127).enumerate() {
            tip[i] = ch;
        }
        let nid = native::NOTIFYICONDATAW {
            cb_size: std::mem::size_of::<native::NOTIFYICONDATAW>() as u32,
            h_wnd: hwnd,
            u_id: 1,
            u_flags: native::NIF_MESSAGE | native::NIF_ICON | native::NIF_TIP,
            u_callback_message: native::WM_APP_TRAY,
            h_icon: native::LoadIconW(0, native::IDI_APPLICATION),
            sz_tip: tip,
        };
        let cmd = if enabled { native::NIM_ADD } else { native::NIM_DELETE };
        native::Shell_NotifyIconW(cmd, &nid);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn set_tray_icon(_hwnd: isize, _enabled: bool) {}

#[cfg(target_os = "windows")]
pub fn hide_window_to_tray(hwnd: isize) {
    set_tray_icon(hwnd, true);
    unsafe {
        native::ShowWindow(hwnd, native::SW_HIDE);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn hide_window_to_tray(_hwnd: isize) {}

/// #130 Window Opacity Slider (Dev Overlay Mode)
#[cfg(target_os = "windows")]
pub fn set_window_opacity(hwnd: isize, percent: u8) {
    let clamped = percent.clamp(35, 100);
    let alpha = ((clamped as f32 / 100.0) * 255.0).round().clamp(90.0, 255.0) as u8;
    unsafe {
        let ex = native::GetWindowLongPtrW(hwnd, native::GWL_EXSTYLE);
        if clamped < 100 {
            if (ex & native::WS_EX_LAYERED) == 0 {
                native::SetWindowLongPtrW(hwnd, native::GWL_EXSTYLE, ex | native::WS_EX_LAYERED);
            }
            native::SetLayeredWindowAttributes(hwnd, 0, alpha, native::LWA_ALPHA);
        } else if (ex & native::WS_EX_LAYERED) != 0 {
            native::SetLayeredWindowAttributes(hwnd, 0, 255, native::LWA_ALPHA);
            native::SetWindowLongPtrW(hwnd, native::GWL_EXSTYLE, ex & !native::WS_EX_LAYERED);
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn set_window_opacity(_hwnd: isize, _percent: u8) {}

/// #137 Live Windows Light/Dark System Theme Sync
#[cfg(target_os = "windows")]
pub fn is_windows_dark_theme() -> Option<bool> {
    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
        .encode_utf16()
        .collect();
    let value: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
    let mut data: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        native::RegGetValueW(
            native::HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value.as_ptr(),
            native::RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut data as *mut u32).cast(),
            &mut size,
        )
    };
    if status == 0 {
        Some(data == 0)
    } else {
        None
    }
}

#[cfg(not(target_os = "windows"))]
pub fn is_windows_dark_theme() -> Option<bool> {
    None
}

/// #138 Dynamic Per-Monitor DPI Rescaling
#[cfg(target_os = "windows")]
pub fn get_window_dpi(hwnd: isize) -> u32 {
    unsafe {
        let dpi = native::GetDpiForWindow(hwnd);
        if dpi == 0 { 96 } else { dpi }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn get_window_dpi(_hwnd: isize) -> u32 {
    96
}

/// Measure physical screen Pixels-Per-Inch (PPI) from Win32 GDI display metrics.
#[cfg(target_os = "windows")]
pub fn get_physical_monitor_ppi(hwnd: isize) -> Option<f32> {
    unsafe {
        let hdc = native::GetDC(hwnd);
        if hdc == 0 {
            return None;
        }
        let mm_w = native::GetDeviceCaps(hdc, native::HORZSIZE);
        let desk_px_w = native::GetDeviceCaps(hdc, native::DESKTOPHORZRES);
        let horz_px_w = native::GetDeviceCaps(hdc, native::HORZRES);
        native::ReleaseDC(hwnd, hdc);

        let px_w = if desk_px_w > 0 { desk_px_w } else { horz_px_w };
        if mm_w <= 80 || px_w <= 320 {
            return None;
        }
        let inches_w = mm_w as f32 / 25.4;
        let ppi = px_w as f32 / inches_w;
        if (72.0..=360.0).contains(&ppi) {
            Some(ppi)
        } else {
            None
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn get_physical_monitor_ppi(_hwnd: isize) -> Option<f32> {
    None
}

/// Pure helper that converts physical PPI + OS logical DPI + user preference into an egui `zoom_factor`.
pub fn calc_dynamic_ui_zoom(
    physical_ppi: Option<f32>,
    os_dpi: u32,
    native_ppp: f32,
    auto_ppi: bool,
    user_percent: u32,
) -> (f32, f32) {
    let effective_os_dpi = (96.0 * native_ppp.max(0.5)).max(os_dpi.max(96) as f32);
    let detected_ppi = physical_ppi.unwrap_or(effective_os_dpi);
    let auto_factor = if auto_ppi {
        if let Some(ppi) = physical_ppi {
            (ppi / effective_os_dpi).clamp(1.10, 1.38) * 0.85
        } else {
            1.12 * 0.85
        }
    } else {
        1.0
    };
    let user_mult = user_percent.clamp(80, 150) as f32 / 100.0;
    let zoom = (auto_factor * user_mult).clamp(0.80, 1.65);
    // Round to 0.02 steps so egui glyph atlas never thrashes on tiny float jitter
    let snapped = (zoom * 50.0).round() / 50.0;
    (snapped, detected_ppi)
}

/// Compute live `egui::Context::set_zoom_factor` value for the current monitor's physical PPI & DPI.
pub fn compute_dynamic_ui_scale(
    hwnd: isize,
    native_ppp: f32,
    auto_ppi: bool,
    user_percent: u32,
) -> (f32, f32) {
    let os_dpi = get_window_dpi(hwnd);
    let ppi = get_physical_monitor_ppi(hwnd);
    calc_dynamic_ui_zoom(ppi, os_dpi, native_ppp, auto_ppi, user_percent)
}

/// #131 Parse a dropped `.url` Windows shortcut file or convert a local path into a `file:///` URL.
pub fn resolve_dropped_path_to_url(path: &Path) -> Option<String> {
    if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("url"))
    {
        if let Ok(text) = std::fs::read_to_string(path) {
            for line in text.lines() {
                if let Some(rest) = line.trim().strip_prefix("URL=") {
                    if rest.starts_with("http://") || rest.starts_with("https://") {
                        return Some(rest.to_string());
                    }
                }
            }
        }
    }
    url::Url::from_file_path(path).ok().map(|u| u.to_string())
}

/// #132 Windows Native Share Sheet / Quick Share launcher
pub fn trigger_windows_share(title: &str, url: &str) -> Result<(), String> {
    let encoded_sub: String = title
        .bytes()
        .map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect();
    let encoded_body: String = url
        .bytes()
        .map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect();
    let mailto = format!("mailto:?subject={encoded_sub}&body={encoded_body}");
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", &mailto])
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// #125 Windows Taskbar Jump List Quick-Task Shortcuts (per-user Start Menu / JumpList folder)
pub fn install_taskbar_jumplist_tasks() -> Result<usize, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_str = exe.to_string_lossy();
    let dir = directories::ProjectDirs::from("dev", "Samarium", "SamariumBrowser")
        .map(|p| p.data_dir().join("JumpList"))
        .ok_or_else(|| "Unable to locate data dir".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tasks = [
        ("New Tab.lnk", "--detached --url samarium://newtab"),
        ("Open Settings.lnk", "--detached --url samarium://settings"),
        ("Open Bookmarks.lnk", "--detached --url samarium://bookmarks"),
        ("Open Downloads.lnk", "--detached --url samarium://downloads"),
    ];
    let mut created = 0usize;
    #[cfg(target_os = "windows")]
    {
        for (name, args) in tasks {
            let lnk = dir.join(name);
            let script = format!(
                "$ws = New-Object -ComObject WScript.Shell; $s = $ws.CreateShortcut('{}'); $s.TargetPath = '{}'; $s.Arguments = '{}'; $s.Save()",
                lnk.to_string_lossy().replace('\'', "''"),
                exe_str.replace('\'', "''"),
                args.replace('\'', "''"),
            );
            if std::process::Command::new("powershell")
                .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
                .status()
                .is_ok_and(|s| s.success())
            {
                created += 1;
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = (&exe_str, &tasks);
    Ok(created)
}

/// #139 Explorer "Open with Samarium" Per-User Context Menu Registration (no Admin required!)
pub fn register_explorer_context_menu(enable: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let cmd_val = format!("\"{}\" --detached --url \"%1\"", exe.to_string_lossy());
        let keys = [
            "HKCU\\Software\\Classes\\*\\shell\\OpenWithSamarium",
            "HKCU\\Software\\Classes\\SystemFileAssociations\\.html\\shell\\OpenWithSamarium",
            "HKCU\\Software\\Classes\\SystemFileAssociations\\.htm\\shell\\OpenWithSamarium",
        ];
        for key in keys {
            if enable {
                let _ = std::process::Command::new("reg")
                    .args(["add", key, "/ve", "/d", "Open with Samarium", "/f"])
                    .status();
                let _ = std::process::Command::new("reg")
                    .args(["add", key, "/v", "Icon", "/d", &exe.to_string_lossy(), "/f"])
                    .status();
                let _ = std::process::Command::new("reg")
                    .args(["add", &format!("{key}\\command"), "/ve", "/d", &cmd_val, "/f"])
                    .status();
            } else {
                let _ = std::process::Command::new("reg")
                    .args(["delete", key, "/f"])
                    .status();
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = enable;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_dropped_url_shortcut_and_local_file() {
        let tmp_url = std::env::temp_dir().join("samarium_drop_test.url");
        std::fs::write(&tmp_url, "[InternetShortcut]\nURL=https://rust-lang.org/\n").unwrap();
        assert_eq!(
            resolve_dropped_path_to_url(&tmp_url).as_deref(),
            Some("https://rust-lang.org/")
        );
        let _ = std::fs::remove_file(tmp_url);
    }

    #[test]
    fn computes_dynamic_ppi_ui_scale() {
        // 15.6" 1080p laptop (~141 PPI) at 100% OS scale maps to calibrated 1.18x ideal default
        let (z_laptop, ppi) = calc_dynamic_ui_zoom(Some(141.0), 96, 1.0, true, 100);
        assert!((ppi - 141.0).abs() < 0.1);
        assert!(z_laptop >= 1.14 && z_laptop <= 1.22);

        // 24" 1080p desktop (~92 PPI) at 100% OS scale maps to calibrated ~0.94x default
        let (z_desk, _) = calc_dynamic_ui_zoom(Some(92.0), 96, 1.0, true, 100);
        assert!(z_desk >= 0.90 && z_desk <= 0.98);

        // Manual override when auto_ppi = false respects exact user multiplier
        let (z_manual, _) = calc_dynamic_ui_zoom(Some(141.0), 96, 1.0, false, 120);
        assert!((z_manual - 1.20).abs() < 0.03);
    }
}
