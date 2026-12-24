//! The system media controls: media keys and the volume flyout's panel.

use crossbeam::channel::{self, Receiver, Sender};
use windows::Foundation::TypedEventHandler;
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls,
    SystemMediaTransportControlsButton, SystemMediaTransportControlsButtonPressedEventArgs,
};
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows::core::{HSTRING, Ref};

use super::main_window;
use crate::actions::Action;
use crate::os::NowPlaying;

/// The system media transport controls bound to the app window.
pub struct MediaControls {
    controls: Option<SystemMediaTransportControls>,
    presses: Receiver<Action>,
    sender: Sender<Action>,
    /// Wakes the UI, which may be idle while paused, when a key is pressed.
    repaint: eframe::egui::Context,
    shown: Option<(String, bool)>,
    attempted: bool,
}

impl MediaControls {
    pub fn new(creation: &eframe::CreationContext<'_>) -> Option<MediaControls> {
        let (sender, presses) = channel::unbounded();
        Some(MediaControls {
            controls: None,
            presses,
            sender,
            repaint: creation.egui_ctx.clone(),
            shown: None,
            attempted: false,
        })
    }

    /// Binds to the window the first time it's visible; media keys then work system-wide.
    fn attach(&mut self) {
        if self.attempted {
            return;
        }
        let Some(window) = main_window() else {
            return;
        };
        self.attempted = true;
        let sender = self.sender.clone();
        let repaint = self.repaint.clone();
        let attached = (|| -> windows::core::Result<SystemMediaTransportControls> {
            let interop = windows::core::factory::<
                SystemMediaTransportControls,
                ISystemMediaTransportControlsInterop,
            >()?;
            // SAFETY: `window` is a live top-level window owned by this thread.
            let controls: SystemMediaTransportControls = unsafe { interop.GetForWindow(window)? };
            controls.SetIsPlayEnabled(true)?;
            controls.SetIsPauseEnabled(true)?;
            // Next and previous track step through chapters.
            controls.SetIsNextEnabled(true)?;
            controls.SetIsPreviousEnabled(true)?;
            controls.SetIsEnabled(true)?;
            controls.ButtonPressed(&TypedEventHandler::new(
                move |_: Ref<SystemMediaTransportControls>,
                      args: Ref<SystemMediaTransportControlsButtonPressedEventArgs>| {
                    if let Some(args) = args.as_ref() {
                        let action = match args.Button()? {
                            SystemMediaTransportControlsButton::Play => Some(Action::Play),
                            SystemMediaTransportControlsButton::Pause => Some(Action::Pause),
                            SystemMediaTransportControlsButton::Stop => Some(Action::Pause),
                            SystemMediaTransportControlsButton::FastForward => {
                                Some(Action::SeekBy { seconds: 10 })
                            }
                            SystemMediaTransportControlsButton::Rewind => {
                                Some(Action::SeekBy { seconds: -10 })
                            }
                            SystemMediaTransportControlsButton::Next => Some(Action::NextChapter),
                            SystemMediaTransportControlsButton::Previous => {
                                Some(Action::PreviousChapter)
                            }
                            _ => None,
                        };
                        if let Some(action) = action {
                            let _ = sender.send(action);
                            repaint.request_repaint();
                        }
                    }
                    Ok(())
                },
            ))?;
            Ok(controls)
        })();
        self.controls = attached.ok();
    }

    pub fn poll(&mut self) -> Vec<Action> {
        self.attach();
        self.presses.try_iter().collect()
    }

    pub fn update(&mut self, now_playing: Option<NowPlaying<'_>>) {
        let Some(controls) = &self.controls else {
            return;
        };
        let wanted = now_playing.map(|n| (n.title.to_owned(), n.playing));
        if wanted == self.shown {
            return;
        }
        let result = (|| -> windows::core::Result<()> {
            let updater = controls.DisplayUpdater()?;
            match &wanted {
                Some((title, playing)) => {
                    let status = if *playing {
                        MediaPlaybackStatus::Playing
                    } else {
                        MediaPlaybackStatus::Paused
                    };
                    controls.SetPlaybackStatus(status)?;
                    updater.SetType(MediaPlaybackType::Video)?;
                    updater
                        .VideoProperties()?
                        .SetTitle(&HSTRING::from(title.as_str()))?;
                }
                None => {
                    controls.SetPlaybackStatus(MediaPlaybackStatus::Closed)?;
                    updater.ClearAll()?;
                }
            }
            updater.Update()
        })();
        if result.is_ok() {
            self.shown = wanted;
        }
    }
}
