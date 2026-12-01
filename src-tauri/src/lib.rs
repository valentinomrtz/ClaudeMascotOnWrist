pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        // commands: ver docs/contracts.md §4
        .invoke_handler(tauri::generate_handler![])
        .run(tauri::generate_context!())
        .expect("error while running TOW");
}
