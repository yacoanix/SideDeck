//! System tray icon and menu, and the editor window lifecycle.
//!
//! The editor window is created on demand and destroyed when closed, so an idle SideDeck is
//! just the Rust process (server, sensors, tray) without any WebView2 processes.

use crate::error::{AppError, Result};
use crate::state::{AppState, lock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Wry};
use tauri::{WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::ManagerExt;

/// Label of the editor window (the one the capability file grants access to).
pub const EDITOR_LABEL: &str = "main";
/// Event sent to an open editor when the tray asks for a pairing code.
pub const EVENT_PAIRING: &str = "pairing-requested";
/// Event sent to an open editor when the autostart setting changed from the tray.
pub const EVENT_AUTOSTART: &str = "autostart-changed";
/// Event sent to the editor when its window is closing.
const EVENT_CLOSING: &str = "editor-closing";
/// Longest wait for a closing editor to store what is pending.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);
/// Argument added to the autostart entry: start in the tray without opening the editor.
pub const MINIMIZED_ARG: &str = "--minimized";

const ID_OPEN: &str = "open";
const ID_PAIR: &str = "pair";
const ID_AUTOSTART: &str = "autostart";
const ID_QUIT: &str = "quit";
const ID_UPDATE: &str = "update";

/// Tray menu texts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Labels {
    pub open: &'static str,
    pub pair: &'static str,
    pub autostart: &'static str,
    pub quit: &'static str,
    pub tooltip: &'static str,
    /// Menu entry shown once a newer version is found; `{version}` is replaced.
    pub update: &'static str,
}

const EN: Labels = Labels {
    open: "Open editor",
    pair: "New pairing code",
    autostart: "Start with Windows",
    quit: "Quit",
    tooltip: "SideDeck",
    update: "Update to {version}\u{2026}",
};

const ES: Labels = Labels {
    open: "Abrir editor",
    pair: "Nuevo c\u{f3}digo de emparejamiento",
    autostart: "Iniciar con Windows",
    quit: "Salir",
    tooltip: "SideDeck",
    update: "Actualizar a {version}\u{2026}",
};

/// Texts for a locale name such as `es-ES` (Spanish locales get Spanish, the rest English).
pub fn labels_for(locale: &str) -> Labels {
    if locale.to_ascii_lowercase().starts_with("es") {
        ES
    } else {
        EN
    }
}

/// Tray state shared with the commands.
pub struct TrayState {
    autostart_item: CheckMenuItem<Wry>,
    menu: Menu<Wry>,
    /// Added to the menu when the first newer version is found.
    update_item: Mutex<Option<MenuItem<Wry>>>,
    /// The app is exiting and waits for the editor to store what is pending.
    quitting: AtomicBool,
    /// The editor was asked for a pairing code before its window existed.
    pending_pairing: AtomicBool,
}

impl TrayState {
    /// Consumes the "show a pairing code" request made while the window was closed.
    pub fn take_pending_pairing(&self) -> bool {
        self.pending_pairing.swap(false, Ordering::SeqCst)
    }

    /// Keeps the menu checkbox in step with the real setting.
    pub fn set_autostart_checked(&self, checked: bool) {
        let _ = self.autostart_item.set_checked(checked);
    }
}

/// Keeps the "update to `version`" entry at the top of the menu while there is a newer version. It
/// opens the editor, where the update is installed: the tray only offers it, without popups.
pub fn set_update(app: &AppHandle, version: Option<&str>) {
    let Some(tray) = app.try_state::<TrayState>() else {
        return;
    };
    let mut item = lock(&tray.update_item);
    let Some(version) = version else {
        if let Some(item) = item.take() {
            let _ = tray.menu.remove(&item);
        }
        return;
    };
    let text = labels_for(&user_locale())
        .update
        .replace("{version}", version);
    if let Some(item) = item.as_ref() {
        let _ = item.set_text(text);
        return;
    }
    match MenuItem::with_id(app, ID_UPDATE, text, true, None::<&str>) {
        Ok(new) => {
            if tray.menu.insert(&new, 0).is_ok() {
                *item = Some(new);
            }
        }
        Err(e) => eprintln!("sidedeck: cannot add the update entry: {e}"),
    }
}

/// Whether the taskbar uses the light theme (so the dark icon has to be shown).
fn taskbar_is_light() -> bool {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::w;
    let mut value: u32 = 0;
    let mut size = 4u32;
    // SAFETY: `value` is 4 bytes, matching `size`; the strings are static and NUL-terminated.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(std::ptr::from_mut(&mut value).cast()),
            Some(&mut size),
        )
    };
    status.is_ok() && value == 1
}

fn user_locale() -> String {
    use windows::Win32::Globalization::GetUserDefaultLocaleName;
    let mut buf = [0u16; 85];
    // SAFETY: the buffer length is passed implicitly by the slice.
    let len = unsafe { GetUserDefaultLocaleName(&mut buf) };
    let len = usize::try_from(len).unwrap_or(0).saturating_sub(1);
    String::from_utf16_lossy(&buf[..len.min(buf.len())])
}

fn tray_icon() -> Result<Image<'static>> {
    let bytes: &[u8] = if taskbar_is_light() {
        include_bytes!("../icons/tray/tray-dark.ico")
    } else {
        include_bytes!("../icons/tray/tray-light.ico")
    };
    Image::from_bytes(bytes)
        .map_err(|e| AppError::Config(format!("cannot load the tray icon: {e}")))
}

fn tauri_err(e: tauri::Error) -> AppError {
    AppError::Config(format!("tray error: {e}"))
}

/// Whether the autostart entry is currently registered.
pub fn autostart_enabled(app: &AppHandle) -> bool {
    app.autolaunch().is_enabled().unwrap_or(false)
}

/// Registers or removes the `HKCU\...\Run` entry (no admin rights needed).
pub fn set_autostart(app: &AppHandle, enabled: bool) -> Result<bool> {
    let launcher = app.autolaunch();
    let result = if enabled {
        launcher.enable()
    } else {
        launcher.disable()
    };
    result.map_err(|e| AppError::Config(format!("cannot change the autostart entry: {e}")))?;
    let actual = autostart_enabled(app);
    if let Some(tray) = app.try_state::<TrayState>() {
        tray.set_autostart_checked(actual);
    }
    Ok(actual)
}

/// Shows the editor, creating its window when it does not exist. With `pairing`, the editor
/// also shows a fresh pairing code.
pub fn open_editor(app: &AppHandle, pairing: bool) {
    if let Some(window) = app.get_webview_window(EDITOR_LABEL) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        if pairing {
            let _ = window.emit(EVENT_PAIRING, ());
        }
        return;
    }
    if pairing && let Some(tray) = app.try_state::<TrayState>() {
        tray.pending_pairing.store(true, Ordering::SeqCst);
    }
    let built = WebviewWindowBuilder::new(app, EDITOR_LABEL, WebviewUrl::App("index.html".into()))
        .title("SideDeck")
        .inner_size(1100.0, 740.0)
        .min_inner_size(800.0, 540.0)
        .build();
    match built {
        Ok(window) => store_before_closing(window),
        Err(e) => eprintln!("sidedeck: cannot open the editor window: {e}"),
    }
}

/// The editor saves by itself, some changes after a pause. On close the window disappears at once
/// but is only destroyed when its page says everything is stored, or after [`CLOSE_TIMEOUT`].
fn store_before_closing(window: WebviewWindow) {
    let target = window.clone();
    window.on_window_event(move |event| {
        let WindowEvent::CloseRequested { api, .. } = event else {
            return;
        };
        api.prevent_close();
        let _ = target.hide();
        let _ = target.emit(EVENT_CLOSING, ());
        let late = target.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(CLOSE_TIMEOUT).await;
            destroy_if_hidden(&late);
        });
    });
}

/// Exits once an editor, shown or being closed, has stored what is pending, or after
/// [`CLOSE_TIMEOUT`]. Without an editor there is nothing to wait for.
pub fn quit(app: &AppHandle) {
    let (Some(window), Some(tray)) = (
        app.get_webview_window(EDITOR_LABEL),
        app.try_state::<TrayState>(),
    ) else {
        app.exit(0);
        return;
    };
    tray.quitting.store(true, Ordering::SeqCst);
    let _ = window.hide();
    let _ = window.emit(EVENT_CLOSING, ());
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(CLOSE_TIMEOUT).await;
        app.exit(0);
    });
}

/// The editor has stored everything it had pending.
pub fn editor_stored(window: &WebviewWindow) {
    let app = window.app_handle();
    if app
        .try_state::<TrayState>()
        .is_some_and(|tray| tray.quitting.load(Ordering::SeqCst))
    {
        app.exit(0);
    } else {
        destroy_if_hidden(window);
    }
}

/// Destroys the closed editor; one shown again in the meantime stays.
fn destroy_if_hidden(window: &WebviewWindow) {
    if !window.is_visible().unwrap_or(false) {
        let _ = window.destroy();
    }
}

/// Opens the editor off the event-loop thread (window creation blocks on it).
fn open_editor_async(app: &AppHandle, pairing: bool) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || open_editor(&app, pairing));
}

fn on_menu(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        ID_OPEN | ID_UPDATE => open_editor_async(app, false),
        ID_PAIR => {
            if let Some(state) = app.try_state::<Arc<AppState>>() {
                // Issue the code right away so it is valid when the editor shows up.
                let _ = lock(&state.pairing).new_code(Instant::now());
            }
            open_editor_async(app, true);
        }
        ID_AUTOSTART => {
            let wanted = !autostart_enabled(app);
            if set_autostart(app, wanted).is_ok() {
                let _ = app.emit(EVENT_AUTOSTART, autostart_enabled(app));
            } else if let Some(tray) = app.try_state::<TrayState>() {
                tray.set_autostart_checked(autostart_enabled(app));
            }
        }
        ID_QUIT => quit(app),
        _ => {}
    }
}

/// Builds the tray icon and its menu.
pub fn setup(app: &AppHandle) -> Result<()> {
    let labels = labels_for(&user_locale());
    let open =
        MenuItem::with_id(app, ID_OPEN, labels.open, true, None::<&str>).map_err(tauri_err)?;
    let pair =
        MenuItem::with_id(app, ID_PAIR, labels.pair, true, None::<&str>).map_err(tauri_err)?;
    let autostart = CheckMenuItem::with_id(
        app,
        ID_AUTOSTART,
        labels.autostart,
        true,
        autostart_enabled(app),
        None::<&str>,
    )
    .map_err(tauri_err)?;
    let quit =
        MenuItem::with_id(app, ID_QUIT, labels.quit, true, None::<&str>).map_err(tauri_err)?;
    let separator = PredefinedMenuItem::separator(app).map_err(tauri_err)?;
    let menu =
        Menu::with_items(app, &[&open, &pair, &autostart, &separator, &quit]).map_err(tauri_err)?;

    TrayIconBuilder::with_id("main")
        .icon(tray_icon()?)
        .tooltip(labels.tooltip)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(on_menu)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                open_editor_async(tray.app_handle(), false);
            }
        })
        .build(app)
        .map_err(tauri_err)?;
    app.manage(TrayState {
        autostart_item: autostart,
        menu,
        update_item: Mutex::new(None),
        pending_pairing: AtomicBool::new(false),
        quitting: AtomicBool::new(false),
    });
    Ok(())
}

/// Whether this launch was made by the autostart entry (start in the tray, no window).
pub fn started_minimized() -> bool {
    std::env::args().any(|a| a == MINIMIZED_ARG)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spanish_locales_get_spanish_labels() {
        assert_eq!(labels_for("es-ES"), ES);
        assert_eq!(labels_for("ES-mx"), ES);
        assert_eq!(labels_for("en-US"), EN);
        assert_eq!(labels_for(""), EN);
    }

    #[test]
    fn every_label_is_filled_in_both_languages() {
        for l in [EN, ES] {
            for text in [l.open, l.pair, l.autostart, l.quit, l.tooltip, l.update] {
                assert!(!text.is_empty());
            }
        }
        assert_ne!(EN.open, ES.open);
    }

    #[test]
    fn only_the_autostart_argument_means_minimized() {
        assert_eq!(MINIMIZED_ARG, "--minimized");
    }
}
