//! Owned popup surface window for libmpv embedding (`wid`) and DPI-aware
//! viewport-to-screen coordinate conversion.
//!
//! The popup is a borderless, non-activating tool window owned by the main
//! Tauri window. libmpv creates its video child inside the popup, which avoids
//! WebView2 airspace and z-order conflicts with the DOM UI while keeping the
//! video visually inside the player dialog (ADR-0020).

use std::ffi::c_void;
use std::sync::OnceLock;
use std::time::Duration;

use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, ClientToScreen, GetStockObject, HBRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, HCURSOR,
    HICON, HTTRANSPARENT, IsWindow, MA_NOACTIVATE, RegisterClassW, SW_HIDE, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WM_ERASEBKGND,
    WM_MOUSEACTIVATE, WM_NCHITTEST, WNDCLASS_STYLES, WNDCLASSW, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use crate::MainThreadDispatch;
use crate::state::SurfaceRect;

/// Maximum time `load` waits for the UI thread to create the popup window.
const CREATE_TIMEOUT: Duration = Duration::from_secs(5);

/// Handle to one popup surface window created for a libmpv session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SurfaceWindow {
    /// Raw `HWND` value.
    pub hwnd: isize,
}

static CLASS_MODULE: OnceLock<Option<isize>> = OnceLock::new();

fn ensure_class() -> Option<HINSTANCE> {
    let module = CLASS_MODULE.get_or_init(|| {
        // SAFETY: requests the module handle of the current executable.
        let module = unsafe { GetModuleHandleW(None) }.ok()?;
        let instance = HINSTANCE(module.0);
        // SAFETY: stock GDI objects are process-wide and valid for the process
        // lifetime; the returned handle is only used as a class background.
        let brush = unsafe { GetStockObject(BLACK_BRUSH) };
        let class = WNDCLASSW {
            style: WNDCLASS_STYLES(CS_HREDRAW.0 | CS_VREDRAW.0),
            lpfnWndProc: Some(window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: HICON(std::ptr::null_mut()),
            hCursor: HCURSOR(std::ptr::null_mut()),
            hbrBackground: HBRUSH(brush.0),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: w!("SwarmLibmpvSurface"),
        };
        // SAFETY: `class` is fully initialized; the class name is a static
        // NUL-terminated UTF-16 literal that outlives the call.
        let atom = unsafe { RegisterClassW(&raw const class) };
        if atom == 0 {
            // SAFETY: reads the thread's last error immediately after
            // `RegisterClassW` failed.
            let error = unsafe { GetLastError() };
            if error != ERROR_CLASS_ALREADY_EXISTS {
                return None;
            }
        }
        Some(module.0 as isize)
    });
    module.map(|raw| HINSTANCE(raw as *mut c_void))
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        // Mouse input belongs to the WebView underneath the video surface.
        WM_NCHITTEST => LRESULT(isize::try_from(HTTRANSPARENT).unwrap_or(-1)),
        // Clicking the video must never pull activation away from the UI.
        WM_MOUSEACTIVATE => LRESULT(isize::try_from(MA_NOACTIVATE).unwrap_or(0)),
        // The class background brush already paints black.
        WM_ERASEBKGND => LRESULT(1),
        // SAFETY: `DefWindowProcW` is called with the arguments received from
        // the window manager for a window of the registered class.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn hwnd_from_raw(raw: isize) -> HWND {
    HWND(raw as *mut c_void)
}

fn hwnd_to_raw(hwnd: HWND) -> isize {
    hwnd.0 as isize
}

fn create_surface_on_main(main_hwnd: isize, rect: Option<SurfaceRect>) -> Option<SurfaceWindow> {
    let instance = ensure_class()?;
    let owner = hwnd_from_raw(main_hwnd);
    // SAFETY: `IsWindow` accepts any handle value and reports whether it names
    // an existing window.
    if owner.0.is_null() || !unsafe { IsWindow(Some(owner)).as_bool() } {
        return None;
    }
    // SAFETY: `CreateWindowExW` receives a registered class name, a live owner
    // window, and the module instance that registered the class. The window is
    // created hidden (no WS_VISIBLE) and owned by the main window.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0),
            w!("SwarmLibmpvSurface"),
            w!("Swarm playback surface"),
            WINDOW_STYLE(WS_POPUP.0 | WS_CLIPCHILDREN.0 | WS_CLIPSIBLINGS.0),
            0,
            0,
            1,
            1,
            Some(owner),
            None,
            Some(instance),
            None,
        )
    }
    .ok()?;
    let window = SurfaceWindow {
        hwnd: hwnd_to_raw(hwnd),
    };
    if rect.is_some() {
        apply_surface(main_hwnd, window.hwnd, rect);
    }
    Some(window)
}

/// Creates a hidden (or pre-positioned) popup surface on the UI thread.
///
/// Returns `None` when the UI thread is unavailable within [`CREATE_TIMEOUT`]
/// or the window cannot be created.
pub(crate) async fn create_surface_async(
    main_hwnd: isize,
    dispatch: MainThreadDispatch,
    rect: Option<SurfaceRect>,
) -> Option<SurfaceWindow> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let queued = dispatch(Box::new(move || {
        let created = create_surface_on_main(main_hwnd, rect);
        let _ = sender.send(created);
    }));
    if !queued {
        return None;
    }
    match tokio::time::timeout(CREATE_TIMEOUT, receiver).await {
        Ok(Ok(created)) => created,
        _ => None,
    }
}

/// Positions and shows (or hides) a popup surface from a viewport-relative
/// CSS-pixel rectangle. Must run on the UI thread.
pub(crate) fn apply_surface(main_hwnd: isize, window_hwnd: isize, rect: Option<SurfaceRect>) {
    let window = hwnd_from_raw(window_hwnd);
    // SAFETY: `IsWindow` validates the handle before any other call.
    if !unsafe { IsWindow(Some(window)).as_bool() } {
        return;
    }
    let Some(rect) = rect.and_then(SurfaceRect::sanitized) else {
        // SAFETY: `window` is a valid window handle checked above.
        let _ = unsafe { ShowWindow(window, SW_HIDE) };
        return;
    };
    let Some((x, y, width, height)) = screen_rect(main_hwnd, rect) else {
        return;
    };
    // SAFETY: `window` is valid; `HWND_TOP` plus an owned popup keeps the
    // surface above the main window without activating it.
    let _ = unsafe {
        SetWindowPos(
            window,
            Some(HWND(std::ptr::null_mut())),
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
    };
}

/// Hides a popup surface. Must run on the UI thread.
pub(crate) fn hide_surface(window_hwnd: isize) {
    let window = hwnd_from_raw(window_hwnd);
    // SAFETY: `IsWindow` validates the handle before `ShowWindow`.
    if unsafe { IsWindow(Some(window)).as_bool() } {
        // SAFETY: `window` is a valid window handle checked above.
        let _ = unsafe { ShowWindow(window, SW_HIDE) };
    }
}

/// Destroys a popup surface. Must run on the UI thread.
pub(crate) fn destroy_surface(window_hwnd: isize) {
    let window = hwnd_from_raw(window_hwnd);
    // SAFETY: `IsWindow` validates the handle before `DestroyWindow`.
    if unsafe { IsWindow(Some(window)).as_bool() } {
        // SAFETY: `window` is a valid window created by this module.
        let _ = unsafe { DestroyWindow(window) };
    }
}

/// Converts a viewport-relative CSS-pixel rectangle into physical screen
/// pixels for the main window's client area.
pub(crate) fn screen_rect(main_hwnd: isize, rect: SurfaceRect) -> Option<(i32, i32, i32, i32)> {
    let main = hwnd_from_raw(main_hwnd);
    // SAFETY: `IsWindow` validates the main window handle before use.
    if !unsafe { IsWindow(Some(main)).as_bool() } {
        return None;
    }
    let mut client = RECT::default();
    // SAFETY: `client` is a valid output `RECT` and `main` is a live window.
    unsafe { GetClientRect(main, &raw mut client) }.ok()?;
    let mut origin = POINT {
        x: client.left,
        y: client.top,
    };
    // SAFETY: `origin` is a valid point and `main` is a live window.
    if !unsafe { ClientToScreen(main, &raw mut origin) }.as_bool() {
        return None;
    }
    // SAFETY: `main` is a live window; per-monitor-v1 aware processes receive
    // the physical DPI of the window.
    let dpi = unsafe { GetDpiForWindow(main) };
    let scale = if dpi == 0 { 1.0 } else { f64::from(dpi) / 96.0 };
    let x = scaled(origin.x, rect.left * scale, i32::MIN, i32::MAX);
    let y = scaled(origin.y, rect.top * scale, i32::MIN, i32::MAX);
    let width = scaled(0, rect.width * scale, 1, i32::MAX);
    let height = scaled(0, rect.height * scale, 1, i32::MAX);
    Some((x, y, width, height))
}

#[allow(clippy::cast_possible_truncation)]
fn scaled(base: i32, offset: f64, min: i32, max: i32) -> i32 {
    let value = f64::from(base) + offset.round();
    if !value.is_finite() {
        return min;
    }
    if value <= f64::from(min) {
        min
    } else if value >= f64::from(max) {
        max
    } else {
        value as i32
    }
}
