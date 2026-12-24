//! What differs between Linux, macOS and Windows in the window program: the
//! address of its own screens, and the reopen of a hidden window from the
//! Dock.

use tauri::RunEvent;

use crate::constants::SCREEN_SCHEME;

/// Returns the address of a screen of the window program's scheme. WebView2
/// serves a scheme of the program's own at `http://<scheme>.localhost`.
#[cfg(target_os = "windows")]
pub fn screen_address(path: &str) -> String {
    format!("http://{SCREEN_SCHEME}.localhost{path}")
}

/// Returns the address of a screen of the window program's scheme.
#[cfg(not(target_os = "windows"))]
pub fn screen_address(path: &str) -> String {
    format!("{SCREEN_SCHEME}://localhost{path}")
}

/// Returns whether an event asks to show the window again: a click on the
/// Dock icon of macOS.
#[cfg(target_os = "macos")]
pub fn is_reopen(event: &RunEvent) -> bool {
    matches!(event, RunEvent::Reopen { .. })
}

/// Returns whether an event asks to show the window again. No event does
/// on Linux and Windows.
#[cfg(not(target_os = "macos"))]
pub fn is_reopen(_event: &RunEvent) -> bool {
    false
}
