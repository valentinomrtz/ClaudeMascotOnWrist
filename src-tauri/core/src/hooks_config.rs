//! Instalación de los hooks del modo «Fuera» (§9.3) y de actividad (§10.1) en
//! `settings.json` de Claude Code: `hooks.PermissionRequest` y `hooks.Stop`
//! (síncronos) reciben una entrada
//! `{"hooks":[{"type":"command","command":"\"<exe>\" --hook","timeout":N}]}`
//! `SessionStart` y `UserPromptSubmit` la misma con `"async":true,"timeout":5`
//! y `PreToolUse` síncrono con `"timeout":10` (para poder parar a Claude desde
//! el reloj, §11.2); sin `matcher`. Instalar completa o corrige lo que falte
//! (migración desde versiones anteriores).
//!
//! Mismas garantías que la status line (reutiliza sus utilidades): JSON
//! inválido o con forma inesperada → error sin tocar nada; copia de seguridad
//! `settings.json.tow-backup` antes de la primera modificación; resto de
//! claves y su orden intactos; escritura atómica; enlaces simbólicos respetados.

use std::path::Path;

use serde_json::{json, Map, Value};

use crate::fsutil::write_atomic;
use crate::share::MAX_AWAY_TIMEOUT;
use crate::statusline_config::{
    ensure_backup, io_err, is_tow_exe, quoted_exe, read_settings, resolve_target,
    serialize_settings, ConfigError,
};

pub const HOOK_EVENTS: [&str; 5] = [
    "PermissionRequest",
    "Stop",
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
];
/// Eventos que solo actualizan la actividad: asíncronos, sin salida.
pub const ACTIVITY_EVENTS: [&str; 2] = ["SessionStart", "UserPromptSubmit"];
pub const ACTIVITY_TIMEOUT_SECS: u64 = 5;
/// `PreToolUse`: síncrono pero corto (solo mira si hay que parar).
pub const PRETOOL_TIMEOUT_SECS: u64 = 10;
const HOOKS_KEY: &str = "hooks";
/// Plazo que Claude Code concede al hook: la espera máxima configurable
/// (`awayTimeoutSec` ≤ 600 s) más margen, para que el hook termine siempre
/// por sí mismo (y limpie la cola) antes de que Claude Code lo mate.
pub const HOOK_TIMEOUT_SECS: u64 = MAX_AWAY_TIMEOUT as u64 + 30;

/// `"C:/ruta/a/tow.exe" --hook`
pub fn own_hook_command(exe: &Path) -> String {
    format!("{} --hook", quoted_exe(exe))
}

/// ¿Es un hook de TOW? Ejecutable `tow.exe`/`tow` con el argumento `--hook`.
pub fn is_own_hook_command(command: &str) -> bool {
    is_tow_exe(command) && command.split_whitespace().any(|t| t == "--hook")
}

fn is_own_handler(h: &Value) -> bool {
    h.get("command")
        .and_then(Value::as_str)
        .is_some_and(is_own_hook_command)
}

fn own_group(exe: &Path, ev: &str) -> Value {
    if ACTIVITY_EVENTS.contains(&ev) {
        return json!({"hooks": [{
            "type": "command",
            "command": own_hook_command(exe),
            "async": true,
            "timeout": ACTIVITY_TIMEOUT_SECS,
        }]});
    }
    if ev == "PreToolUse" {
        return json!({"hooks": [{
            "type": "command",
            "command": own_hook_command(exe),
            "timeout": PRETOOL_TIMEOUT_SECS,
        }]});
    }
    json!({"hooks": [{
        "type": "command",
        "command": own_hook_command(exe),
        "timeout": HOOK_TIMEOUT_SECS,
    }]})
}

/// `hooks` debe ser un objeto (o no existir) y `hooks.<evento>`, un array.
fn check_shape(root: &Map<String, Value>, path: &Path) -> Result<(), ConfigError> {
    let shape_err = |key: String| ConfigError::UnexpectedShape {
        path: path.to_path_buf(),
        key,
    };
    let hooks = match root.get(HOOKS_KEY) {
        None => return Ok(()),
        Some(Value::Object(h)) => h,
        Some(_) => return Err(shape_err(HOOKS_KEY.into())),
    };
    for ev in HOOK_EVENTS {
        match hooks.get(ev) {
            None | Some(Value::Array(_)) => {}
            Some(_) => return Err(shape_err(format!("{HOOKS_KEY}.{ev}"))),
        }
    }
    Ok(())
}

fn event_groups<'a>(root: &'a Map<String, Value>, ev: &str) -> &'a [Value] {
    root.get(HOOKS_KEY)
        .and_then(|h| h.get(ev))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn group_handlers(g: &Value) -> &[Value] {
    g.get("hooks")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// Instalado = hay un hook nuestro en los dos eventos.
fn installed_in(root: &Map<String, Value>) -> bool {
    HOOK_EVENTS.iter().all(|ev| {
        event_groups(root, ev)
            .iter()
            .any(|g| group_handlers(g).iter().any(is_own_handler))
    })
}

/// Ya está exactamente como lo dejaría `install` (para no reescribir).
fn is_canonical(root: &Map<String, Value>, exe: &Path) -> bool {
    HOOK_EVENTS.iter().all(|ev| {
        let want = own_group(exe, ev);
        let groups = event_groups(root, ev);
        let own: usize = groups
            .iter()
            .map(|g| group_handlers(g).iter().filter(|h| is_own_handler(h)).count())
            .sum();
        own == 1 && groups.contains(&want)
    })
}

/// Quita nuestros hooks; elimina grupos, arrays y el objeto `hooks` que
/// queden vacíos por ello. Devuelve si cambió algo.
fn strip_own(root: &mut Map<String, Value>) -> bool {
    let Some(Value::Object(hooks)) = root.get_mut(HOOKS_KEY) else {
        return false;
    };
    let mut changed = false;
    for ev in HOOK_EVENTS {
        let Some(Value::Array(groups)) = hooks.get_mut(ev) else {
            continue;
        };
        let mut ev_changed = false;
        groups.retain_mut(|g| {
            let Some(Value::Array(hs)) = g.get_mut("hooks") else {
                return true;
            };
            let before = hs.len();
            hs.retain(|h| !is_own_handler(h));
            if hs.len() == before {
                return true;
            }
            changed = true;
            ev_changed = true;
            !hs.is_empty()
        });
        if ev_changed && groups.is_empty() {
            hooks.shift_remove(ev);
        }
    }
    if changed && hooks.is_empty() {
        root.shift_remove(HOOKS_KEY);
    }
    changed
}

/// ¿Están instalados? No modifica nada. Forma inesperada: no instalados.
pub fn status(settings_path: &Path) -> Result<bool, ConfigError> {
    Ok(match read_settings(settings_path)? {
        None => false,
        Some((_, root)) => check_shape(&root, settings_path).is_ok() && installed_in(&root),
    })
}

/// ¿Instalados pero con una forma antigua (otra ruta, versión anterior)?
/// TOW lo usa al arrancar para actualizarlos sin pedir otra vez Conectar.
pub fn needs_upgrade(settings_path: &Path, exe: &Path) -> bool {
    match read_settings(settings_path) {
        Ok(Some((_, root))) => {
            check_shape(&root, settings_path).is_ok()
                && HOOK_EVENTS.iter().any(|ev| {
                    event_groups(&root, ev)
                        .iter()
                        .any(|g| group_handlers(g).iter().any(is_own_handler))
                })
                && !is_canonical(&root, exe)
        }
        _ => false,
    }
}

/// Añade nuestros hooks conservando los ajenos. Idempotente.
pub fn install(settings_path: &Path, exe: &Path) -> Result<bool, ConfigError> {
    let target = resolve_target(settings_path);
    let (raw, mut root) = match read_settings(&target)? {
        Some((raw, root)) => (Some(raw), root),
        None => (None, Map::new()),
    };
    check_shape(&root, &target)?;
    if is_canonical(&root, exe) {
        return Ok(true);
    }
    // Rutas antiguas o duplicados: se quitan y se añade la entrada actual.
    strip_own(&mut root);
    let hooks = root
        .entry(HOOKS_KEY)
        .or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(hooks) = hooks else {
        return Err(ConfigError::UnexpectedShape {
            path: target,
            key: HOOKS_KEY.into(),
        });
    };
    for ev in HOOK_EVENTS {
        if let Value::Array(groups) = hooks
            .entry(ev)
            .or_insert_with(|| Value::Array(Vec::new()))
        {
            groups.push(own_group(exe, ev));
        }
    }
    if let Some(raw) = &raw {
        ensure_backup(&target, raw)?;
    }
    write_atomic(&target, &serialize_settings(&root)).map_err(|e| io_err(&target, e))?;
    Ok(true)
}

/// Quita solo nuestros hooks. Si no hay ninguno, no escribe nada.
pub fn uninstall(settings_path: &Path) -> Result<bool, ConfigError> {
    let target = resolve_target(settings_path);
    let Some((raw, mut root)) = read_settings(&target)? else {
        return Ok(false);
    };
    if check_shape(&root, &target).is_err() || !strip_own(&mut root) {
        return Ok(false);
    }
    ensure_backup(&target, &raw)?;
    write_atomic(&target, &serialize_settings(&root)).map_err(|e| io_err(&target, e))?;
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::fs;
    use std::path::PathBuf;

    const EXE: &str = r"C:\Program Files\TOW\tow.exe";

    fn exe() -> PathBuf {
        PathBuf::from(EXE)
    }

    fn settings(t: &TempDir) -> PathBuf {
        t.path().join(".claude").join("settings.json")
    }

    fn write(p: &Path, s: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, s).unwrap();
    }

    fn read_json(p: &Path) -> Value {
        serde_json::from_slice(&fs::read(p).unwrap()).unwrap()
    }

    fn ours() -> Value {
        json!({"hooks": [{"type": "command",
            "command": "\"C:/Program Files/TOW/tow.exe\" --hook", "timeout": HOOK_TIMEOUT_SECS}]})
    }

    fn ours_pre() -> Value {
        json!({"hooks": [{"type": "command",
            "command": "\"C:/Program Files/TOW/tow.exe\" --hook", "timeout": 10}]})
    }

    #[test]
    fn old_async_pretooluse_needs_upgrade_and_install_fixes_it() {
        let t = TempDir::new();
        let p = settings(&t);
        write(&p, &json!({"hooks": {"PermissionRequest": [ours()], "Stop": [ours()],
            "SessionStart": [ours_async()], "UserPromptSubmit": [ours_async()],
            "PreToolUse": [ours_async()]}}).to_string());
        assert!(needs_upgrade(&p, &exe()));
        install(&p, &exe()).unwrap();
        assert!(!needs_upgrade(&p, &exe()));
        assert_eq!(read_json(&p)["hooks"]["PreToolUse"], json!([ours_pre()]));
    }

    #[test]
    fn not_installed_does_not_need_upgrade() {
        let t = TempDir::new();
        let p = settings(&t);
        assert!(!needs_upgrade(&p, &exe()));
        write(&p, "{}");
        assert!(!needs_upgrade(&p, &exe()));
    }

    fn ours_async() -> Value {
        json!({"hooks": [{"type": "command",
            "command": "\"C:/Program Files/TOW/tow.exe\" --hook", "async": true, "timeout": 5}]})
    }

    fn all_ours() -> Value {
        json!({
            "PermissionRequest": [ours()], "Stop": [ours()],
            "SessionStart": [ours_async()], "UserPromptSubmit": [ours_async()], "PreToolUse": [ours_pre()]
        })
    }

    fn foreign() -> Value {
        json!({
            "model": "opus",
            "hooks": {
                "PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "check.sh"}]}],
                "Stop": [{"hooks": [{"type": "command", "command": "notify-send listo"}]}]
            },
            "statusLine": {"type": "command", "command": "x"}
        })
    }

    #[test]
    fn command_format_and_detection() {
        assert_eq!(own_hook_command(&exe()), "\"C:/Program Files/TOW/tow.exe\" --hook");
        assert!(is_own_hook_command("\"D:/x/TOW.EXE\" --hook"));
        assert!(is_own_hook_command("tow --hook"));
        assert!(!is_own_hook_command("\"C:/x/tow.exe\" --statusline"));
        assert!(!is_own_hook_command("\"C:/x/tow.exe\" --hooks"));
        assert!(!is_own_hook_command("mytow.exe --hook"));
        assert!(!is_own_hook_command("bash hook.sh --hook"));
    }

    #[test]
    fn install_on_missing_file() {
        let t = TempDir::new();
        let p = settings(&t);
        assert!(!status(&p).unwrap());
        assert!(install(&p, &exe()).unwrap());
        assert_eq!(read_json(&p), json!({"hooks": all_ours()}));
        assert!(status(&p).unwrap());
        // sin fichero previo no hay backup
        assert!(!p.with_file_name("settings.json.tow-backup").exists());
    }

    #[test]
    fn install_keeps_foreign_hooks_order_and_backup() {
        let t = TempDir::new();
        let p = settings(&t);
        let original = serde_json::to_string_pretty(&foreign()).unwrap();
        write(&p, &original);
        install(&p, &exe()).unwrap();
        let v = read_json(&p);
        let keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys, ["model", "hooks", "statusLine"]);
        assert_eq!(v["hooks"]["PreToolUse"][0], foreign()["hooks"]["PreToolUse"][0]);
        assert_eq!(v["hooks"]["Stop"], json!([foreign()["hooks"]["Stop"][0], ours()]));
        assert_eq!(v["hooks"]["PermissionRequest"], json!([ours()]));
        assert_eq!(
            v["hooks"]["PreToolUse"],
            json!([foreign()["hooks"]["PreToolUse"][0], ours_pre()])
        );
        assert_eq!(v["hooks"]["SessionStart"], json!([ours_async()]));
        let bak = p.with_file_name("settings.json.tow-backup");
        assert_eq!(fs::read_to_string(bak).unwrap(), original);
    }

    #[test]
    fn install_is_idempotent() {
        let t = TempDir::new();
        let p = settings(&t);
        write(&p, &foreign().to_string());
        install(&p, &exe()).unwrap();
        let first = fs::read(&p).unwrap();
        let m1 = fs::metadata(&p).unwrap().modified().unwrap();
        install(&p, &exe()).unwrap();
        install(&p, &exe()).unwrap();
        assert_eq!(fs::read(&p).unwrap(), first);
        assert_eq!(fs::metadata(&p).unwrap().modified().unwrap(), m1);
    }

    #[test]
    fn install_replaces_old_path_and_duplicates() {
        let t = TempDir::new();
        let p = settings(&t);
        write(
            &p,
            &json!({"hooks": {"Stop": [
                {"hooks": [{"type": "command", "command": "\"D:/viejo/tow.exe\" --hook", "timeout": 180}]},
                {"hooks": [{"type": "command", "command": "\"D:/viejo/tow.exe\" --hook"},
                           {"type": "command", "command": "ajeno.sh"}]}
            ]}})
            .to_string(),
        );
        install(&p, &exe()).unwrap();
        assert_eq!(
            read_json(&p),
            json!({"hooks": {"Stop": [
                {"hooks": [{"type": "command", "command": "ajeno.sh"}]},
                ours()
            ], "PermissionRequest": [ours()], "SessionStart": [ours_async()],
            "UserPromptSubmit": [ours_async()], "PreToolUse": [ours_pre()]}})
        );
    }

    #[test]
    fn async_entries_have_async_and_timeout_5() {
        let t = TempDir::new();
        let p = settings(&t);
        install(&p, &exe()).unwrap();
        let v = read_json(&p);
        for ev in ACTIVITY_EVENTS {
            let h = &v["hooks"][ev][0]["hooks"][0];
            assert_eq!(h["async"], true, "{ev}");
            assert_eq!(h["timeout"], 5, "{ev}");
        }
        for ev in ["PermissionRequest", "Stop"] {
            let h = &v["hooks"][ev][0]["hooks"][0];
            assert!(h.get("async").is_none(), "{ev}");
            assert_eq!(h["timeout"], HOOK_TIMEOUT_SECS);
        }
    }

    #[test]
    fn install_migrates_previous_two_event_version() {
        let t = TempDir::new();
        let p = settings(&t);
        let mut old = foreign();
        old["hooks"]["PermissionRequest"] = json!([ours()]);
        old["hooks"]["Stop"] = json!([foreign()["hooks"]["Stop"][0], ours()]);
        write(&p, &old.to_string());
        // la versión anterior no está «completa»: se ofrece Conectar
        assert!(!status(&p).unwrap());
        assert!(install(&p, &exe()).unwrap());
        assert!(status(&p).unwrap());
        let v = read_json(&p);
        assert_eq!(v["hooks"]["PermissionRequest"], json!([ours()]));
        assert_eq!(v["hooks"]["Stop"], json!([foreign()["hooks"]["Stop"][0], ours()]));
        assert_eq!(v["hooks"]["SessionStart"], json!([ours_async()]));
        assert_eq!(v["hooks"]["UserPromptSubmit"], json!([ours_async()]));
        assert_eq!(v["hooks"]["PreToolUse"][1], ours_pre());
        // sin duplicados al repetir
        let first = fs::read(&p).unwrap();
        install(&p, &exe()).unwrap();
        assert_eq!(fs::read(&p).unwrap(), first);
        uninstall(&p).unwrap();
        assert_eq!(read_json(&p), foreign());
    }

    #[test]
    fn uninstall_is_exact() {
        let t = TempDir::new();
        let p = settings(&t);
        write(&p, &foreign().to_string());
        install(&p, &exe()).unwrap();
        assert!(!uninstall(&p).unwrap());
        assert_eq!(read_json(&p), foreign());
        assert!(!status(&p).unwrap());
        // nada que quitar: no escribe
        let before = fs::read(&p).unwrap();
        uninstall(&p).unwrap();
        assert_eq!(fs::read(&p).unwrap(), before);
    }

    #[test]
    fn uninstall_removes_empty_containers() {
        let t = TempDir::new();
        let p = settings(&t);
        write(&p, r#"{"model":"opus"}"#);
        install(&p, &exe()).unwrap();
        uninstall(&p).unwrap();
        assert_eq!(read_json(&p), json!({"model": "opus"}));
        // un `hooks: {}` previo y ajeno no se toca
        write(&p, r#"{"hooks":{}}"#);
        uninstall(&p).unwrap();
        assert_eq!(read_json(&p), json!({"hooks": {}}));
    }

    #[test]
    fn invalid_json_or_shape_untouched() {
        let t = TempDir::new();
        let p = settings(&t);
        for bad in [
            "{ no json",
            "[]",
            r#"{"hooks":[]}"#,
            r#"{"hooks":{"Stop":{"x":1}}}"#,
        ] {
            write(&p, bad);
            assert!(install(&p, &exe()).is_err(), "{bad}");
            assert_eq!(fs::read_to_string(&p).unwrap(), bad);
            let _ = uninstall(&p);
            assert_eq!(fs::read_to_string(&p).unwrap(), bad);
        }
        assert!(!p.with_file_name("settings.json.tow-backup").exists());
    }

    #[test]
    fn statusline_coexists() {
        let t = TempDir::new();
        let p = settings(&t);
        let chain = t.path().join("chain.json");
        crate::statusline_config::install(&p, &chain, &exe()).unwrap();
        install(&p, &exe()).unwrap();
        assert!(crate::statusline_config::status(&p, &chain, &exe()).unwrap().installed);
        uninstall(&p).unwrap();
        assert!(crate::statusline_config::status(&p, &chain, &exe()).unwrap().installed);
        assert!(read_json(&p).get("hooks").is_none());
    }
}
