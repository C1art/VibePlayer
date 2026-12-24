//! Where the window sits on the desktop, in pixels.

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromRect};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsIconic, IsZoomed, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos,
};

pub fn place_window(window: isize, placement: library::WindowPlacement) -> bool {
    let (Ok(width), Ok(height)) = (
        i32::try_from(placement.width),
        i32::try_from(placement.height),
    ) else {
        return false;
    };
    let rect = RECT {
        left: placement.x,
        top: placement.y,
        right: placement.x.saturating_add(width),
        bottom: placement.y.saturating_add(height),
    };
    // SAFETY: MonitorFromRect only reads the rectangle; `window` is our own top-level window,
    // and SetWindowPos neither shows nor activates it.
    unsafe {
        if MonitorFromRect(&rect, MONITOR_DEFAULTTONULL).is_invalid() {
            return false;
        }
        let place = || {
            SetWindowPos(
                HWND(window as *mut core::ffi::c_void),
                None,
                rect.left,
                rect.top,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
        // Arriving on a monitor with another scale factor makes the window keep its size in
        // logical units; placing it again there sets the saved size in pixels.
        place().is_ok() && place().is_ok()
    }
}

pub fn window_placement(
    window: isize,
    previous: Option<library::WindowPlacement>,
) -> Option<library::WindowPlacement> {
    let window = HWND(window as *mut core::ffi::c_void);
    // SAFETY: plain queries of our own window.
    unsafe {
        if IsIconic(window).as_bool() {
            return previous;
        }
        if IsZoomed(window).as_bool() {
            return previous.map(|placement| library::WindowPlacement {
                maximized: true,
                ..placement
            });
        }
        let mut rect = RECT::default();
        GetWindowRect(window, &mut rect).ok()?;
        Some(library::WindowPlacement {
            x: rect.left,
            y: rect.top,
            width: u32::try_from(rect.right - rect.left).ok()?,
            height: u32::try_from(rect.bottom - rect.top).ok()?,
            maximized: false,
        })
    }
}
