//! OS integration. Windows gets rounded corners, a dark frame and a fix for
//! dragging between monitors of different scale; other platforms use no-ops.

#[cfg(not(windows))]
use raw_window_handle::HasWindowHandle;

#[cfg(windows)]
pub use win::*;

#[cfg(not(windows))]
pub fn init(_window: &impl HasWindowHandle) {}

/// The usable area (minus the taskbar) of the monitor the window is on, in
/// physical pixels. `None` where it isn't known.
#[cfg(not(windows))]
pub fn work_area() -> Option<egui::Rect> {
    None
}

/// Whether this executable is what opens `.mp4` files. `None` where the
/// question doesn't apply (not Windows).
#[cfg(not(windows))]
pub fn is_default_video_player() -> Option<bool> {
    None
}

/// Opens the system's default-apps page for this app.
#[cfg(not(windows))]
pub fn open_default_apps_settings() {}

/// What playback needs kept awake: nothing, the system (audio), or the
/// system and the display (video).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Awake {
    No = 0,
    System = 1,
    Display = 2,
}

#[cfg(not(windows))]
pub fn keep_awake(_awake: Awake) {}

#[cfg(windows)]
mod win {
    use std::cell::Cell;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU8, Ordering};

    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
    };
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow};
    use windows::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
    use windows::Win32::UI::Shell::{
        ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR_EXECUTABLE, AssocQueryStringW, DefSubclassProc, SetWindowSubclass, ShellExecuteW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        SW_SHOWNORMAL, SWP_NOMOVE, WINDOWPOS, WM_DPICHANGED, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE,
        WM_WINDOWPOSCHANGING,
    };
    use windows::core::{PWSTR, w};

    static HWND_PTR: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    /// Between `WM_ENTERSIZEMOVE` and `WM_EXITSIZEMOVE`: the user is dragging
    /// or resizing the window.
    static IN_SIZE_MOVE: AtomicBool = AtomicBool::new(false);

    thread_local! {
        /// Where Windows wants the window during a scale change mid-drag; see
        /// `subclass_proc`.
        static DPI_RECT: Cell<Option<RECT>> = const { Cell::new(None) };
    }

    /// The main window, once `init` has seen it.
    pub fn hwnd() -> Option<HWND> {
        let hwnd = HWND(HWND_PTR.load(Ordering::Relaxed));
        (!hwnd.is_invalid()).then_some(hwnd)
    }

    pub fn init(window: &impl HasWindowHandle) {
        let Ok(handle) = window.window_handle() else { return };
        let RawWindowHandle::Win32(h) = handle.as_raw() else { return };
        let hwnd = HWND(h.hwnd.get() as *mut c_void);
        HWND_PTR.store(hwnd.0, Ordering::Relaxed);
        unsafe {
            // Windows 11: rounded corners and a dark frame for the borderless window.
            let corner = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const _ as *const c_void,
                size_of_val(&corner) as u32,
            );
            let dark: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const _ as *const c_void,
                size_of_val(&dark) as u32,
            );
            let _ = SetWindowSubclass(hwnd, Some(subclass_proc), 0x4C55, 0);
        }
    }

    /// Asks the shell which program opens `.mp4` and compares it with us.
    /// Windows doesn't let an app make itself the default; it can only ask.
    pub fn is_default_video_player() -> Option<bool> {
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let hr = unsafe {
            AssocQueryStringW(ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR_EXECUTABLE, w!(".mp4"), w!("open"), Some(PWSTR(buf.as_mut_ptr())), &mut len)
        };
        if hr.is_err() {
            return Some(false);
        }
        let handler = String::from_utf16_lossy(&buf[..len.saturating_sub(1) as usize]);
        let me = std::env::current_exe().ok()?;
        Some(handler.eq_ignore_ascii_case(&me.to_string_lossy()))
    }

    /// Windows' own Default apps page for Open Preview, where one "Set
    /// default" covers every video type the installer registered. Falls back
    /// to the main Default apps page on older builds.
    pub fn open_default_apps_settings() {
        unsafe {
            ShellExecuteW(None, w!("open"), w!("ms-settings:defaultapps?registeredAppMachine=Open%20Preview"), None, None, SW_SHOWNORMAL);
        }
    }

    /// mpv's `stop-screensaver` only works when mpv owns the window, so with
    /// the render API it's up to us: while video plays, keep the screen from
    /// dimming and turning off; while audio plays, keep the system from
    /// sleeping but let the screen go. Called every pass, hidden or not;
    /// only a change reaches Windows. The state belongs to the calling
    /// thread, which is always the UI thread, and lapses on its own when the
    /// process exits.
    pub fn keep_awake(awake: super::Awake) {
        static LAST: AtomicU8 = AtomicU8::new(super::Awake::No as u8);
        if LAST.load(Ordering::Relaxed) == awake as u8 {
            return;
        }
        let flags = match awake {
            super::Awake::No => ES_CONTINUOUS,
            super::Awake::System => ES_CONTINUOUS | ES_SYSTEM_REQUIRED,
            super::Awake::Display => ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED,
        };
        // Remembered only once Windows accepts it, so a failure is retried.
        if unsafe { SetThreadExecutionState(flags) }.0 != 0 {
            LAST.store(awake as u8, Ordering::Relaxed);
        }
    }

    pub fn work_area() -> Option<egui::Rect> {
        let hwnd = HWND(HWND_PTR.load(Ordering::Relaxed));
        if hwnd.is_invalid() {
            return None;
        }
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let ok = unsafe {
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL);
            !monitor.is_invalid() && GetMonitorInfoW(monitor, &mut info).as_bool()
        };
        let r = info.rcWork;
        ok.then(|| egui::Rect::from_min_max(egui::pos2(r.left as f32, r.top as f32), egui::pos2(r.right as f32, r.bottom as f32)))
    }

    unsafe extern "system" fn subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        match msg {
            WM_ENTERSIZEMOVE => IN_SIZE_MOVE.store(true, Ordering::Relaxed),
            WM_EXITSIZEMOVE => IN_SIZE_MOVE.store(false, Ordering::Relaxed),
            // Dragged onto a monitor with a different scale. winit 0.30 checks
            // the new rect against `MonitorFromWindow`, which mid-drag still
            // names the monitor being left, so it shoves the window back onto
            // it. That changes the scale back, which rescales and shoves it
            // again: the window balloons and never crosses over
            // (rust-windowing/winit#4041). Let winit handle the message, since
            // it updates the scale factor egui draws with, but put its
            // `SetWindowPos` where Windows suggests, as Microsoft documents.
            WM_DPICHANGED if IN_SIZE_MOVE.load(Ordering::Relaxed) => {
                let suggested = unsafe { *(lparam.0 as *const RECT) };
                DPI_RECT.set(Some(suggested));
                let result = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
                DPI_RECT.set(None);
                return result;
            }
            WM_WINDOWPOSCHANGING => {
                if let Some(r) = DPI_RECT.get() {
                    let pos = unsafe { &mut *(lparam.0 as *mut WINDOWPOS) };
                    if !pos.flags.contains(SWP_NOMOVE) {
                        // Keep winit's size: it holds the window's size in
                        // points steady across the scale change.
                        pos.x = r.left;
                        pos.y = r.top;
                    }
                }
            }
            _ => {}
        }
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }
}
