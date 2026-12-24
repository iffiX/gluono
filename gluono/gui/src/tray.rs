//! The tray icon: a menu of **Open** and **Quit**, and a left click that
//! shows the window. Quit ends the window program and leaves the service
//! running.

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Runtime};

use crate::constants::{TRAY_ID, TRAY_OPEN_ID, TRAY_QUIT_ID, WINDOW_LABEL, WINDOW_TITLE};
use crate::window_words::WindowWords;

/// Shows the window and brings it to the front.
pub fn show_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(WINDOW_LABEL) {
        // A window the system refuses to show is shown at the next request.
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Puts the tray icon in the system's status area, worded in a language.
///
/// # Errors
///
/// Returns the [`tauri::Error`] of a menu or an icon the system refuses.
pub fn add_tray<R: Runtime>(app: &AppHandle<R>, words: &WindowWords) -> tauri::Result<()> {
    let open = MenuItem::with_id(
        app,
        TRAY_OPEN_ID,
        words.word("tray.open", &[]),
        true,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(
        app,
        TRAY_QUIT_ID,
        words.word("tray.quit", &[]),
        true,
        None::<&str>,
    )?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip(WINDOW_TITLE)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            if event.id() == TRAY_OPEN_ID {
                show_window(app);
            } else if event.id() == TRAY_QUIT_ID {
                app.exit(0);
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}
