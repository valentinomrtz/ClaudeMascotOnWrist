use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent, Wry,
};
use tauri_plugin_notification::NotificationExt;

use serde::Serialize;
use tow_core::hooks_config;
use tow_core::paths::{self, TowPaths};
use tow_core::share::{self, ShareConfig, ShareHandle};
use tow_core::statusline_config::{self, StatusLineState};

/// Tamaño máximo de usage.json que se devuelve al frontend.
const MAX_USAGE_BYTES: u64 = 64 * 1024;

const MENU_TOGGLE: &str = "toggle";
const MENU_SETTINGS: &str = "settings";
const MENU_AWAY: &str = "away";
/// Evento para Ajustes: cambió el modo Fuera (desde el reloj o la bandeja).
const EVENT_REMOTE: &str = "tow://remote";
const NEED_SHARE: &str = "Activa antes Compartir con el reloj";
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

// ------------------------------------------------------ compartir con el reloj

/// Servidor LAN en marcha (si lo hay).
#[derive(Default)]
struct ShareState(Mutex<Option<ShareHandle>>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ShareStatus {
    enabled: bool,
    port: u16,
    token: String,
    addresses: Vec<String>,
}

fn share_view(cfg: &ShareConfig, running: bool) -> ShareStatus {
    ShareStatus {
        enabled: cfg.enabled && running,
        port: cfg.port,
        token: cfg.token.clone(),
        addresses: share::lan_addresses().iter().map(|a| a.to_string()).collect(),
    }
}

fn start_error(port: u16, e: &io::Error) -> String {
    if e.kind() == io::ErrorKind::AddrInUse {
        format!("El puerto {port} está en uso")
    } else {
        format!("No se pudo abrir el puerto {port}: {e}")
    }
}

/// Arranca el servidor; los cambios de modo Fuera desde el reloj se reflejan
/// en la bandeja y en Ajustes.
fn start_server(app: &AppHandle, cfg: &ShareConfig) -> Result<ShareHandle, String> {
    let handle = app.clone();
    let on_away: share::AwayCallback = Arc::new(move |away| sync_away(&handle, away));
    share::start(cfg, &TowPaths::from_env(), Some(on_away)).map_err(|e| start_error(cfg.port, &e))
}

fn save_err(e: io::Error) -> String {
    format!("No se pudo guardar la configuración: {e}")
}

fn lock(state: &ShareState) -> std::sync::MutexGuard<'_, Option<ShareHandle>> {
    state.0.lock().unwrap_or_else(|e| e.into_inner())
}

#[tauri::command]
fn share_status(state: tauri::State<ShareState>) -> ShareStatus {
    let cfg = share::load(&paths::share_path());
    let running = lock(&state).is_some();
    share_view(&cfg, running)
}

#[tauri::command]
fn share_enable(app: AppHandle, state: tauri::State<ShareState>) -> Result<ShareStatus, String> {
    let path = paths::share_path();
    let mut cfg = share::load(&path);
    if cfg.token.is_empty() {
        cfg.token = share::generate_token().map_err(|e| format!("No se pudo generar el código: {e}"))?;
    }
    let mut guard = lock(&state);
    if guard.is_none() {
        *guard = Some(start_server(&app, &cfg)?);
    }
    let token = cfg.token.clone();
    let cfg = share::update(&path, |c| {
        c.enabled = true;
        c.token = token;
    })
    .map_err(save_err)?;
    Ok(share_view(&cfg, true))
}

#[tauri::command]
fn share_disable(app: AppHandle, state: tauri::State<ShareState>) -> Result<ShareStatus, String> {
    if let Some(h) = lock(&state).take() {
        h.stop();
    }
    // Sin servidor el modo Fuera no tiene sentido: se apaga también.
    let cfg = share::update(&paths::share_path(), |c| {
        c.enabled = false;
        c.away = false;
    })
    .map_err(save_err)?;
    sync_away(&app, false);
    Ok(share_view(&cfg, false))
}

#[tauri::command]
fn share_regenerate_token(
    app: AppHandle,
    state: tauri::State<ShareState>,
) -> Result<ShareStatus, String> {
    let token = share::generate_token().map_err(|e| format!("No se pudo generar el código: {e}"))?;
    let cfg = share::update(&paths::share_path(), |c| c.token = token).map_err(save_err)?;
    let mut guard = lock(&state);
    let was_running = guard.take().map(ShareHandle::stop).is_some();
    if was_running {
        *guard = Some(start_server(&app, &cfg)?);
    }
    Ok(share_view(&cfg, was_running))
}

// ------------------------------------------- responder desde el reloj (§9)

/// Casilla «Modo fuera (reloj)» de la bandeja.
#[derive(Default)]
struct AwayItem(Mutex<Option<CheckMenuItem<Wry>>>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RemoteStatus {
    hooks_installed: bool,
    away: bool,
    away_timeout_sec: u32,
}

/// Refleja el modo Fuera en la bandeja y avisa a Ajustes.
fn sync_away(app: &AppHandle, away: bool) {
    let item = app
        .state::<AwayItem>()
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(item) = item {
        let _ = item.set_checked(away);
    }
    let _ = app.emit(EVENT_REMOTE, away);
}

fn remote_view(hooks_installed: bool) -> RemoteStatus {
    let cfg = share::load(&paths::share_path());
    RemoteStatus {
        hooks_installed,
        away: cfg.enabled && cfg.away,
        away_timeout_sec: cfg.away_timeout_sec,
    }
}

fn hooks_installed() -> bool {
    hooks_config::status(&paths::claude_settings_path()).unwrap_or(false)
}

/// Activa o desactiva el modo Fuera. Activarlo exige el servidor en marcha.
fn apply_away(app: &AppHandle, away: bool) -> Result<(), String> {
    if away && lock(&app.state::<ShareState>()).is_none() {
        return Err(NEED_SHARE.into());
    }
    share::update(&paths::share_path(), |c| c.away = away).map_err(save_err)?;
    sync_away(app, away);
    Ok(())
}

#[tauri::command]
async fn remote_status() -> RemoteStatus {
    remote_view(hooks_installed())
}

#[tauri::command]
async fn remote_install() -> Result<RemoteStatus, String> {
    let exe = current_exe()?;
    let ok = hooks_config::install(&paths::claude_settings_path(), &exe)
        .map_err(|e| format!("No se pudieron conectar los hooks. {e}"))?;
    Ok(remote_view(ok))
}

#[tauri::command]
async fn remote_uninstall() -> Result<RemoteStatus, String> {
    let ok = hooks_config::uninstall(&paths::claude_settings_path())
        .map_err(|e| format!("No se pudieron desconectar los hooks. {e}"))?;
    Ok(remote_view(ok))
}

#[tauri::command]
fn set_away(app: AppHandle, away: bool) -> Result<RemoteStatus, String> {
    apply_away(&app, away)?;
    Ok(remote_view(hooks_installed()))
}

/// Tiempo de espera del hook (s), acotado a 30–600.
#[tauri::command]
fn set_away_timeout(sec: u32) -> Result<RemoteStatus, String> {
    share::update(&paths::share_path(), |c| {
        c.away_timeout_sec = share::clamp_away_timeout(u64::from(sec));
    })
    .map_err(save_err)?;
    Ok(remote_view(hooks_installed()))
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
        .inner_size(360.0, 680.0)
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
    let cfg = share::load(&paths::share_path());
    let away = CheckMenuItem::with_id(
        app,
        MENU_AWAY,
        "Modo fuera (reloj)",
        true,
        cfg.enabled && cfg.away,
        None::<&str>,
    )?;
    *app.state::<AwayItem>().0.lock().unwrap_or_else(|e| e.into_inner()) = Some(away.clone());
    let sep = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, MENU_QUIT, "Salir", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&toggle, &settings, &away, &sep, &quit])?;

    let mut builder = TrayIconBuilder::with_id("tow")
        .tooltip("TOW")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            MENU_TOGGLE => toggle_main(app),
            MENU_SETTINGS => {
                let _ = show_settings(app);
            }
            MENU_AWAY => {
                // La casilla ya cambió al hacer clic: se aplica su nuevo valor
                // y, si no se puede, se revierte y se avisa.
                let cur = share::load(&paths::share_path());
                let want = !(cur.enabled && cur.away);
                if let Err(e) = apply_away(app, want) {
                    let cur = share::load(&paths::share_path());
                    sync_away(app, cur.enabled && cur.away);
                    let _ = app
                        .notification()
                        .builder()
                        .title("TOW")
                        .body(e)
                        .show();
                }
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
            open_settings,
            share_status,
            share_enable,
            share_disable,
            share_regenerate_token,
            remote_status,
            remote_install,
            remote_uninstall,
            set_away,
            set_away_timeout
        ])
        .manage(ShareState::default())
        .manage(AwayItem::default())
        .setup(|app| {
            let cfg = share::load(&paths::share_path());
            let mut running = false;
            if cfg.enabled && !cfg.token.is_empty() {
                // Si falla (p. ej. puerto ocupado) se sigue sin compartir;
                // Ajustes lo mostrará como desactivado.
                if let Ok(h) = start_server(app.handle(), &cfg) {
                    *lock(&app.state::<ShareState>()) = Some(h);
                    running = true;
                }
            }
            if cfg.away && !running {
                // Sin servidor nadie puede contestar: fuera de modo Fuera.
                let _ = share::update(&paths::share_path(), |c| c.away = false);
            }
            // Hooks ya conectados pero de una versión anterior (o tras mover
            // tow.exe): se actualizan solos, sin volver a pedir Conectar.
            if let Ok(exe) = current_exe() {
                let settings = paths::claude_settings_path();
                if hooks_config::needs_upgrade(&settings, &exe) {
                    let _ = hooks_config::install(&settings, &exe);
                }
            }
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
