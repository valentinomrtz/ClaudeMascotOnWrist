//! Núcleo de TOW sin dependencia de Tauri: rutas, captura de status line,
//! encadenado e install/uninstall en `settings.json` de Claude Code.

pub mod capture; // stdin de Claude Code -> usage.json (+ encadenado)
pub mod fsutil; // escritura atómica
pub mod paths; // rutas de datos y de settings.json
pub mod share; // servidor HTTP LAN para el reloj
pub mod statusline_config; // install/uninstall/status en settings.json

#[cfg(test)]
pub(crate) mod testutil;
