//! The system's file and folder dialogs.

use std::path::{Path, PathBuf};
use std::thread;

use crossbeam::channel::{self, Receiver};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileDialog,
    IFileOpenDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::core::{HSTRING, PCWSTR, w};

const MEDIA_PATTERNS: &str = "*.mp4;*.m4v;*.mkv;*.webm;*.mov;*.avi;*.wmv;*.ts;*.m2ts;*.mts;\
*.flv;*.mpg;*.mpeg;*.3gp;*.ogv;*.vob;*.mp3;*.m4a;*.aac;*.flac;*.wav;*.ogg;*.opus;*.wma";

/// Runs a file dialog on its own thread so the UI keeps drawing.
fn spawn_dialog(
    run: impl FnOnce(Option<isize>) -> Option<PathBuf> + Send + 'static,
) -> Option<Receiver<Option<PathBuf>>> {
    let owner = super::main_window().map(|window| window.0 as isize);
    let (sender, receiver) = channel::bounded(1);
    thread::Builder::new()
        .name("file dialog".into())
        .spawn(move || {
            // SAFETY: COM is initialized for this thread only and uninitialized below.
            let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
            let choice = run(owner);
            if initialized {
                // SAFETY: balances the successful CoInitializeEx above on the same thread.
                unsafe { CoUninitialize() };
            }
            let _ = sender.send(choice);
        })
        .ok()?;
    Some(receiver)
}

pub fn open_file_dialog() -> Option<Receiver<Option<PathBuf>>> {
    spawn_dialog(|owner| {
        // SAFETY: COM is initialized on this thread; the dialog lives within this closure.
        unsafe {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let patterns = HSTRING::from(MEDIA_PATTERNS);
            let filters = [
                COMDLG_FILTERSPEC {
                    pszName: w!("Video and audio"),
                    pszSpec: PCWSTR(patterns.as_ptr()),
                },
                COMDLG_FILTERSPEC {
                    pszName: w!("All files"),
                    pszSpec: w!("*.*"),
                },
            ];
            dialog.SetFileTypes(&filters).ok()?;
            dialog.SetTitle(w!("Open video or audio")).ok()?;
            show(&dialog.cast_dialog()?, owner)
        }
    })
}

pub fn save_file_dialog(
    suggested: &Path,
    fallback_folder: &Path,
) -> Option<Receiver<Option<PathBuf>>> {
    let suggested = suggested.to_path_buf();
    let fallback_folder = fallback_folder.to_path_buf();
    spawn_dialog(move |owner| {
        let suggested = crate::os::in_existing_folder(&suggested, &fallback_folder);
        let suggested = export::unique_path(&suggested, Path::exists);
        let name = HSTRING::from(suggested.file_name()?.to_string_lossy().as_ref());
        let extension = suggested
            .extension()
            .map(|e| e.to_string_lossy().into_owned())
            .unwrap_or_default();
        let pattern = HSTRING::from(format!("*.{extension}"));
        let label = HSTRING::from(format!("{} file", extension.to_uppercase()));
        // SAFETY: COM is initialized on this thread; the dialog lives within this closure.
        unsafe {
            let dialog: IFileSaveDialog =
                CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let filters = [COMDLG_FILTERSPEC {
                pszName: PCWSTR(label.as_ptr()),
                pszSpec: PCWSTR(pattern.as_ptr()),
            }];
            dialog.SetFileTypes(&filters).ok()?;
            dialog
                .SetDefaultExtension(&HSTRING::from(extension.as_str()))
                .ok()?;
            dialog.SetFileName(&name).ok()?;
            dialog.SetTitle(w!("Export")).ok()?;
            if let Some(folder) = suggested.parent() {
                let folder = HSTRING::from(folder.as_os_str());
                if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&folder, None) {
                    let _ = dialog.SetFolder(&item);
                }
            }
            show(&dialog.cast_dialog()?, owner)
        }
    })
}

pub fn folder_dialog(current: Option<&Path>) -> Option<Receiver<Option<PathBuf>>> {
    let current = current.map(Path::to_path_buf);
    spawn_dialog(move |owner| {
        // SAFETY: COM is initialized on this thread; the dialog lives within this closure.
        unsafe {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let options = dialog.GetOptions().ok()?;
            dialog
                .SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)
                .ok()?;
            dialog.SetTitle(w!("Choose a folder")).ok()?;
            if let Some(folder) = current.filter(|folder| folder.is_dir()) {
                let folder = HSTRING::from(folder.as_os_str());
                if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&folder, None) {
                    let _ = dialog.SetFolder(&item);
                }
            }
            show(&dialog.cast_dialog()?, owner)
        }
    })
}

trait CastDialog {
    fn cast_dialog(&self) -> Option<IFileDialog>;
}

impl<T: windows::core::Interface> CastDialog for T {
    fn cast_dialog(&self) -> Option<IFileDialog> {
        self.cast().ok()
    }
}

/// Shows the dialog modally over `owner` and returns the chosen path.
///
/// # Safety
/// COM must be initialized on the calling thread.
unsafe fn show(dialog: &IFileDialog, owner: Option<isize>) -> Option<PathBuf> {
    let owner = owner.map(|handle| HWND(handle as *mut core::ffi::c_void));
    // SAFETY: the dialog is a valid COM object; the owner is our window or none. The returned
    // display name is CoTaskMemAlloc'd and freed after copying.
    unsafe {
        dialog.Show(owner).ok()?;
        let item = dialog.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(name.0 as *const core::ffi::c_void));
        path
    }
}
