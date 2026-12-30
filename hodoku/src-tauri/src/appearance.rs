//! Keep the native window theme in sync with the interface.
use hodoku_core::settings::Theme;
use tauri::WebviewWindow;

pub fn apply_theme(window: &WebviewWindow, theme: Theme) -> tauri::Result<()> {
    window.set_theme(match theme {
        Theme::Auto => None,
        Theme::Light => Some(tauri::Theme::Light),
        Theme::Dark => Some(tauri::Theme::Dark),
    })
}
