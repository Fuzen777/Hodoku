//! Applies Hodoku's theme and Windows DWM backdrop effects (`Off`, `Mica`, `MicaAlt`, `Acrylic`,
//! `AcrylicAlt`).

use std::sync::Mutex;

use hodoku_core::settings::{Theme, WindowBackdrop};
use hodoku_core::system;
use serde::Serialize;
use tauri::WebviewWindow;

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackdropSupport {
    pub mica: bool,
    pub mica_alt: bool,
    pub acrylic: bool,
}

pub(crate) struct BackdropState {
    support: BackdropSupport,
    active: Mutex<WindowBackdrop>,
}

impl BackdropState {
    pub(crate) fn detect() -> Self {
        let build = system::windows_build();
        Self {
            support: BackdropSupport {
                mica: system::supports_mica(build),
                mica_alt: system::supports_mica_alt(build),
                acrylic: system::supports_acrylic(build),
            },
            active: Mutex::new(WindowBackdrop::Off),
        }
    }

    pub(crate) fn support(&self) -> BackdropSupport {
        self.support
    }

    pub(crate) fn apply(
        &self,
        window: &WebviewWindow,
        requested: WindowBackdrop,
    ) -> WindowBackdrop {
        let target = match requested {
            WindowBackdrop::Off => WindowBackdrop::Off,
            WindowBackdrop::Mica if self.support.mica => WindowBackdrop::Mica,
            WindowBackdrop::MicaAlt if self.support.mica_alt => WindowBackdrop::MicaAlt,
            WindowBackdrop::Acrylic if self.support.acrylic => WindowBackdrop::Acrylic,
            WindowBackdrop::AcrylicAlt if self.support.acrylic => WindowBackdrop::AcrylicAlt,
            _ => WindowBackdrop::Off,
        };

        let mut active = self
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *active == target {
            return *active;
        }

        match *active {
            WindowBackdrop::Off => {}
            WindowBackdrop::Mica => {
                let _ = window_vibrancy::clear_mica(window);
            }
            WindowBackdrop::MicaAlt => {
                let _ = window_vibrancy::clear_tabbed(window);
            }
            WindowBackdrop::Acrylic | WindowBackdrop::AcrylicAlt => {
                let _ = window_vibrancy::clear_acrylic(window);
            }
        }

        let applied = match target {
            WindowBackdrop::Off => WindowBackdrop::Off,
            WindowBackdrop::Mica => {
                if window_vibrancy::apply_mica(window, None).is_ok() {
                    WindowBackdrop::Mica
                } else {
                    let _ = window_vibrancy::clear_mica(window);
                    WindowBackdrop::Off
                }
            }
            WindowBackdrop::MicaAlt => {
                if window_vibrancy::apply_tabbed(window, None).is_ok() {
                    WindowBackdrop::MicaAlt
                } else {
                    let _ = window_vibrancy::clear_tabbed(window);
                    WindowBackdrop::Off
                }
            }
            WindowBackdrop::Acrylic => {
                if window_vibrancy::apply_acrylic(window, None).is_ok() {
                    WindowBackdrop::Acrylic
                } else {
                    let _ = window_vibrancy::clear_acrylic(window);
                    WindowBackdrop::Off
                }
            }
            WindowBackdrop::AcrylicAlt => {
                if window_vibrancy::apply_acrylic(window, Some((18, 18, 18, 165))).is_ok() {
                    WindowBackdrop::AcrylicAlt
                } else {
                    let _ = window_vibrancy::clear_acrylic(window);
                    WindowBackdrop::Off
                }
            }
        };

        *active = applied;
        applied
    }
}

pub fn apply_theme(window: &WebviewWindow, theme: Theme) -> tauri::Result<()> {
    window.set_theme(match theme {
        Theme::Auto => None,
        Theme::Light => Some(tauri::Theme::Light),
        Theme::Dark => Some(tauri::Theme::Dark),
    })
}
