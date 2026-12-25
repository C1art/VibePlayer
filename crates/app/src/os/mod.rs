//! Operating system integration: file dialogs and media keys.

use std::path::PathBuf;

use crossbeam::channel::{Receiver, TryRecvError};

use crate::actions::Action;

// Drawn for the Windows taskbar; tested everywhere.
#[cfg(windows)]
mod app_icon;
#[cfg_attr(not(windows), allow(dead_code))]
mod glyphs;
pub mod single_instance;
#[cfg(windows)]
mod taskbar;
#[cfg(windows)]
mod windows;

/// A native dialog running on its own thread; poll for the user's choice.
pub struct PendingDialog {
    result: Receiver<Option<PathBuf>>,
}

impl PendingDialog {
    /// `Some(choice)` once the dialog closed; the choice is `None` if cancelled.
    pub fn poll(&self) -> Option<Option<PathBuf>> {
        match self.result.try_recv() {
            Ok(choice) => Some(choice),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(None),
        }
    }
}

/// Opens the system "Open file" dialog without blocking the UI. `None` if unsupported.
pub fn open_file_dialog() -> Option<PendingDialog> {
    #[cfg(windows)]
    {
        windows::open_file_dialog().map(|result| PendingDialog { result })
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Opens the system "Save as" dialog, starting from `suggested`, or from the same name in
/// `fallback_folder` if `suggested`'s folder is gone. `None` if unsupported.
pub fn save_file_dialog(
    suggested: &std::path::Path,
    fallback_folder: &std::path::Path,
) -> Option<PendingDialog> {
    #[cfg(windows)]
    {
        windows::save_file_dialog(suggested, fallback_folder).map(|result| PendingDialog { result })
    }
    #[cfg(not(windows))]
    {
        let _ = (suggested, fallback_folder);
        None
    }
}

/// Opens the system folder picker, starting in `current`. `None` if unsupported.
pub fn folder_dialog(current: Option<&std::path::Path>) -> Option<PendingDialog> {
    #[cfg(windows)]
    {
        windows::folder_dialog(current).map(|result| PendingDialog { result })
    }
    #[cfg(not(windows))]
    {
        let _ = current;
        None
    }
}

/// `suggested`, or the same file name in `fallback_folder` when `suggested`'s folder doesn't
/// exist (a removed drive, a deleted folder). Touches the disk: not for the UI thread.
pub fn in_existing_folder(
    suggested: &std::path::Path,
    fallback_folder: &std::path::Path,
) -> PathBuf {
    match (suggested.parent(), suggested.file_name()) {
        (Some(folder), _) if folder.is_dir() => suggested.to_path_buf(),
        (_, Some(name)) => fallback_folder.join(name),
        _ => suggested.to_path_buf(),
    }
}

/// System media controls (play/pause keys, the volume flyout's media panel).
pub struct MediaControls {
    #[cfg(windows)]
    inner: Option<windows::MediaControls>,
}

/// What the taskbar button should show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TaskbarState {
    /// `Some(playing)` while a file is open, for the thumbnail buttons.
    pub playing: Option<bool>,
    /// Export or download progress, 0–1.
    pub progress: Option<f32>,
}

/// The taskbar button's thumbnail toolbar and progress bar (Windows only).
pub struct Taskbar {
    #[cfg(windows)]
    inner: taskbar::Taskbar,
}

impl Taskbar {
    pub fn new(repaint: &eframe::egui::Context) -> Taskbar {
        #[cfg(windows)]
        {
            Taskbar {
                inner: taskbar::Taskbar::new(repaint.clone()),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = repaint;
            Taskbar {}
        }
    }

    /// Thumbnail button presses since the last call.
    pub fn poll(&mut self) -> Vec<Action> {
        #[cfg(windows)]
        {
            self.inner.poll()
        }
        #[cfg(not(windows))]
        {
            Vec::new()
        }
    }

    pub fn update(&mut self, state: TaskbarState) {
        #[cfg(windows)]
        self.inner.update(state);
        #[cfg(not(windows))]
        let _ = state;
    }
}

/// What the media controls should currently display.
#[cfg_attr(not(windows), allow(dead_code))]
pub struct NowPlaying<'a> {
    pub title: &'a str,
    pub playing: bool,
}

impl MediaControls {
    pub fn new(creation: &eframe::CreationContext<'_>) -> MediaControls {
        #[cfg(windows)]
        {
            MediaControls {
                inner: windows::MediaControls::new(creation),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = creation;
            MediaControls {}
        }
    }

    /// Media key presses since the last call.
    pub fn poll(&mut self) -> Vec<Action> {
        #[cfg(windows)]
        if let Some(inner) = &mut self.inner {
            return inner.poll();
        }
        Vec::new()
    }

    pub fn update(&mut self, now_playing: Option<NowPlaying<'_>>) {
        #[cfg(windows)]
        if let Some(inner) = &mut self.inner {
            inner.update(now_playing);
        }
        #[cfg(not(windows))]
        let _ = now_playing;
    }
}

/// The app's top-level window, as the operating system knows it (a Windows `HWND`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeWindow(#[cfg_attr(not(windows), allow(dead_code))] isize);

impl NativeWindow {
    /// The window eframe created, on Windows.
    pub fn of(creation: &eframe::CreationContext<'_>) -> Option<NativeWindow> {
        use eframe::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
        match creation.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(NativeWindow(handle.hwnd.get())),
            _ => None,
        }
    }
}

/// Shows the app icon in `theme`'s colors on the window and, on Windows, wherever the shell
/// shows VibePlayer's icon (its shortcuts and the videos it opens).
pub fn show_app_icon(window: NativeWindow, theme: style::ColorTheme) {
    #[cfg(windows)]
    app_icon::show(window.0, theme);
    #[cfg(not(windows))]
    let _ = (window, theme);
}

/// Moves and sizes `window` to `placement` (pixels, outer rectangle) if that rectangle is on a
/// monitor. Returns whether it did.
pub fn place_window(window: NativeWindow, placement: library::WindowPlacement) -> bool {
    #[cfg(windows)]
    {
        windows::place_window(window.0, placement)
    }
    #[cfg(not(windows))]
    {
        let _ = (window, placement);
        false
    }
}

/// `window`'s normal rectangle in pixels and whether it's maximized; while maximized, the
/// rectangle stays `previous`'s.
pub fn window_placement(
    window: NativeWindow,
    previous: Option<library::WindowPlacement>,
) -> Option<library::WindowPlacement> {
    #[cfg(windows)]
    {
        windows::window_placement(window.0, previous)
    }
    #[cfg(not(windows))]
    {
        let _ = (window, previous);
        None
    }
}

/// What playback keeps from switching itself off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StayAwake {
    #[default]
    No,
    /// The computer: sound alone is playing.
    System,
    /// The computer and its screen.
    Display,
}

/// Call from the UI thread when `wanted` changes.
pub fn stay_awake(wanted: StayAwake) {
    #[cfg(windows)]
    windows::stay_awake(wanted);
    #[cfg(not(windows))]
    let _ = wanted;
}

/// Opens the file manager with `path` selected. Never blocks.
pub fn show_in_folder(path: &std::path::Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Explorer wants only the path quoted, not the whole argument; it can't hold quotes.
        let mut argument = std::ffi::OsString::from("/select,\"");
        argument.push(path);
        argument.push("\"");
        let _ = std::process::Command::new("explorer.exe")
            .raw_arg(argument)
            .spawn();
    }
    #[cfg(not(windows))]
    if let Some(folder) = path.parent() {
        let _ = std::process::Command::new("xdg-open").arg(folder).spawn();
    }
}
