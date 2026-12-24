//! Windows-only integration.

mod dialogs;
mod media_controls;
mod placement;
pub(super) mod single_instance;

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, GetWindowTextLengthW, IsWindowVisible,
};
use windows::core::BOOL;

pub use dialogs::{folder_dialog, open_file_dialog, save_file_dialog};
pub use media_controls::MediaControls;
pub use placement::{place_window, window_placement};

use super::StayAwake;

/// The app's own top-level window, found among this thread's windows (winit creates it on
/// the main thread, which is the one calling this).
pub(super) fn main_window() -> Option<HWND> {
    unsafe extern "system" fn visit(window: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `found` is the address of the `Option<HWND>` below, alive for the whole
        // enumeration; the window handle comes from the system.
        unsafe {
            if IsWindowVisible(window).as_bool() && GetWindowTextLengthW(window) > 0 {
                *(found.0 as *mut Option<HWND>) = Some(window);
                return BOOL(0);
            }
        }
        BOOL(1)
    }
    let mut found: Option<HWND> = None;
    // SAFETY: the callback only writes through the pointer to `found`, which outlives the call.
    unsafe {
        let _ = EnumThreadWindows(
            GetCurrentThreadId(),
            Some(visit),
            LPARAM(&mut found as *mut Option<HWND> as isize),
        );
    }
    found
}

/// Holds until changed, or until the calling thread (the UI's) ends.
pub fn stay_awake(wanted: StayAwake) {
    let state = match wanted {
        StayAwake::No => ES_CONTINUOUS,
        StayAwake::System => ES_CONTINUOUS | ES_SYSTEM_REQUIRED,
        StayAwake::Display => ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED,
    };
    // SAFETY: only sets flags on this thread.
    unsafe { SetThreadExecutionState(state) };
}
