use std::path::PathBuf;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_notification::NotificationExt;

use tow_core::paths;
use tow_core::statusline_config::{self, StatusLineState};

/// Tamaño máximo de usage.json que se devuelve al frontend.
const MAX_USAGE_BYTES: u64 = 64 * 1024;

const MENU_TOGGLE: &str = "toggle";
const MENU_SETTINGS: &str = "settings";
const MENU_QUIT: &str = "quit";

fn current_exe() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| format!("No se pudo determinar la ruta de tow.exe: {e}"))
}

// ---------------------------------------------------------------- comandos

/// Contenido de usage.json, o null si no existe o no se puede leer.
#[tauri::command]
async fn read_usage() -> Option<String> {
    let bytes = tow_core::fsutil::read_limited(&paths::usage_path(), MAX_USAGE_BYTES).ok()??;
    String::from_utf8(bytes).ok()
}

#[tauri::command]
async fn statusline_status() -> Result<StatusLineState, String> {
    let exe = current_exe()?;
    statusline_config::status(&paths::claude_settings_path(), &paths::chain_path(), &exe)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn statusline_install() -> Result<StatusLineState, String> {
    let exe = current_exe()?;
    statusline_config::install(&paths::claude_settings_path(), &paths::chain_path(), &exe)
        .map_err(|e| format!("No se pudo instalar la status line. {e}"))
}

#[tauri::command]
async fn statusline_uninstall() -> Result<StatusLineState, String> {
    let exe = current_exe()?;
    statusline_config::uninstall(&paths::claude_settings_path(), &paths::chain_path(), &exe)
        .map_err(|e| format!("No se pudo desinstalar la status line. {e}"))
}

#[tauri::command]
fn notify(app: AppHandle, title: String, body: String) -> Result<(), String> {
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(|e| format!("No se pudo mostrar la notificación: {e}"))
}

/// Async a propósito: crear ventanas desde un comando síncrono puede
/// bloquearse en Windows.
#[tauri::command]
async fn open_settings(app: AppHandle) -> Result<(), String> {
    show_settings(&app).map_err(|e| format!("No se pudo abrir Ajustes: {e}"))
}

// ---------------------------------------------------------------- ventanas

fn show_settings(app: &AppHandle) -> tauri::Result<()> {
    if let Some(w) = app.get_webview_window("settings") {
        let _ = w.unminimize();
        w.show()?;
        return w.set_focus();
    }
    let w = WebviewWindowBuilder::new(app, "settings", WebviewUrl::App("ui/settings.html".into()))
        .title("TOW · Ajustes")
        .inner_size(360.0, 560.0)
        .decorations(true)
        .always_on_top(false)
        .resizable(true)
        .build()?;
    w.set_focus()
}

fn toggle_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        if w.is_visible().unwrap_or(false) {
            let _ = w.hide();
        } else {
            let _ = w.show();
            let _ = w.set_focus();
        }
    }
}

fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    let toggle = MenuItem::with_id(
        app,
        MENU_TOGGLE,
        "Mostrar/ocultar widget",
        true,
        None::<&str>,
    )?;
    let settings = MenuItem::with_id(app, MENU_SETTINGS, "Ajustes…", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, MENU_QUIT, "Salir", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&toggle, &settings, &sep, &quit])?;

    let mut builder = TrayIconBuilder::with_id("tow")
        .tooltip("TOW")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            MENU_TOGGLE => toggle_main(app),
            MENU_SETTINGS => {
                let _ = show_settings(app);
            }
            MENU_QUIT => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            read_usage,
            statusline_status,
            statusline_install,
            statusline_uninstall,
            notify,
            open_settings
        ])
        .setup(|app| {
            setup_tray(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            // Cerrar `main` (p. ej. Alt+F4) solo la oculta: se recupera desde la bandeja.
            // Cerrar `settings` la cierra de verdad (comportamiento por defecto).
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("error al iniciar TOW")
        .run(|_app, event| {
            // La app vive en la bandeja: solo sale con "Salir" (exit con código).
            if let RunEvent::ExitRequested {
                api, code: None, ..
            } = event
            {
                api.prevent_exit();
            }
        });
}
