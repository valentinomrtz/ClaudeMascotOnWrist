#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Modo status line: lo ejecuta Claude Code. Se sale antes de inicializar
    // Tauri (sin ventanas, sin WebView) y siempre con código 0.
    if std::env::args_os().skip(1).any(|a| a == "--statusline") {
        let paths = tow_core::paths::TowPaths::from_env();
        tow_core::capture::run(std::io::stdin().lock(), std::io::stdout().lock(), &paths);
        return;
    }
    tow_lib::run()
}
