//! Instalación/desinstalación de la status line de TOW en `settings.json`
//! de Claude Code. Prioridad: no perder ni corromper nunca la configuración
//! del usuario.
//!
//! - JSON inválido o raíz que no es objeto: error y no se toca nada.
//! - Antes de la primera modificación se crea `settings.json.tow-backup`
//!   (solo si no existe ya).
//! - Se conserva el resto de claves y su orden (`serde_json/preserve_order`).
//! - Escritura atómica (temp + rename). Si `settings.json` es un enlace
//!   simbólico, se escribe en su destino para no romper el enlace.

use std::ffi::OsString;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value};

use crate::fsutil::{read_limited, write_atomic};

/// Límite de tamaño de `settings.json` y `chain.json` (protección ante ficheros absurdos).
const MAX_SETTINGS_BYTES: u64 = 8 * 1024 * 1024;
const STATUS_LINE_KEY: &str = "statusLine";

/// Respuesta de los comandos `statusline_*` (contrato §4).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusLineState {
    pub installed: bool,
    pub settings_path: String,
    pub previous: Option<Value>,
}

#[derive(Debug)]
pub enum ConfigError {
    Io { path: PathBuf, source: io::Error },
    InvalidJson { path: PathBuf, detail: String },
    NotAnObject { path: PathBuf },
    /// Una clave existente no tiene la forma esperada (p. ej. `hooks` no es un objeto).
    UnexpectedShape { path: PathBuf, key: String },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Io { path, source } => {
                write!(f, "No se pudo acceder a {}: {}", path.display(), source)
            }
            ConfigError::InvalidJson { path, detail } => write!(
                f,
                "{} no es un JSON válido ({}). No se ha modificado nada; corrígelo y vuelve a intentarlo.",
                path.display(),
                detail
            ),
            ConfigError::NotAnObject { path } => write!(
                f,
                "{} no contiene un objeto JSON en la raíz. No se ha modificado nada.",
                path.display()
            ),
            ConfigError::UnexpectedShape { path, key } => write!(
                f,
                "En {} la clave \"{}\" no tiene el formato esperado. No se ha modificado nada.",
                path.display(),
                key
            ),
        }
    }
}

impl std::error::Error for ConfigError {}

pub(crate) fn io_err(path: &Path, source: io::Error) -> ConfigError {
    ConfigError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Ruta de tow.exe entre comillas y con barras `/`: `"C:/ruta/a/tow.exe"`.
pub(crate) fn quoted_exe(exe: &Path) -> String {
    let mut s = exe.to_string_lossy().into_owned();
    // Prefijo de ruta extendida de Windows: no lo entienden ni cmd ni Git Bash.
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        s = rest.to_string();
    }
    format!("\"{}\"", s.replace('\\', "/"))
}

/// Comando que se instala: `"C:/ruta/a/tow.exe" --statusline`.
pub fn own_command(exe: &Path) -> String {
    format!("{} --statusline", quoted_exe(exe))
}

/// ¿Es un comando de TOW? Contiene `--statusline` y el ejecutable acaba en
/// `tow.exe` o `tow` (sin distinguir mayúsculas), con cualquier ruta.
pub fn is_own_command(command: &str) -> bool {
    command.contains("--statusline") && is_tow_exe(command)
}

/// ¿El ejecutable del comando (primer elemento, con o sin comillas) es
/// `tow.exe` o `tow`, sin distinguir mayúsculas y con cualquier ruta?
pub(crate) fn is_tow_exe(command: &str) -> bool {
    let cmd = command.trim_start();
    let exe = if let Some(rest) = cmd.strip_prefix('"') {
        rest.split('"').next().unwrap_or("")
    } else if let Some(rest) = cmd.strip_prefix('\'') {
        rest.split('\'').next().unwrap_or("")
    } else {
        cmd.split_whitespace().next().unwrap_or("")
    };
    let exe = exe.replace('\\', "/");
    let name = exe.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
    name == "tow.exe" || name == "tow"
}

/// ¿Es nuestro este valor de `statusLine`?
pub fn is_own_status_line(v: &Value) -> bool {
    v.get("command")
        .and_then(Value::as_str)
        .map(is_own_command)
        .unwrap_or(false)
}

/// Si `settings.json` es un enlace simbólico, devuelve su destino real.
pub(crate) fn resolve_target(path: &Path) -> PathBuf {
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => {
            fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
        }
        _ => path.to_path_buf(),
    }
}

/// Lee `settings.json`. `Ok(None)` si no existe. Errores si no es un objeto JSON.
/// Bytes originales (para el backup) y objeto raíz.
pub(crate) type Settings = (Vec<u8>, Map<String, Value>);

pub(crate) fn read_settings(path: &Path) -> Result<Option<Settings>, ConfigError> {
    let raw = match read_limited(path, MAX_SETTINGS_BYTES).map_err(|e| io_err(path, e))? {
        None => return Ok(None),
        Some(r) => r,
    };
    // Tolera BOM UTF-8 al leer (algunos editores de Windows lo añaden).
    let body = raw.strip_prefix(b"\xEF\xBB\xBF".as_slice()).unwrap_or(&raw);
    let v: Value = serde_json::from_slice(body).map_err(|e| ConfigError::InvalidJson {
        path: path.to_path_buf(),
        detail: e.to_string(),
    })?;
    match v {
        Value::Object(m) => Ok(Some((raw, m))),
        _ => Err(ConfigError::NotAnObject {
            path: path.to_path_buf(),
        }),
    }
}

pub(crate) fn serialize_settings(root: &Map<String, Value>) -> Vec<u8> {
    // to_string_pretty usa 2 espacios de indentación.
    let mut s = serde_json::to_string_pretty(root).unwrap_or_else(|_| "{}".into());
    s.push('\n');
    s.into_bytes()
}

fn backup_path(settings: &Path) -> PathBuf {
    let mut name: OsString = settings
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| "settings.json".into());
    name.push(".tow-backup");
    settings.with_file_name(name)
}

/// Crea la copia de seguridad solo si no existe (nunca sobrescribe una anterior).
pub(crate) fn ensure_backup(settings: &Path, raw: &[u8]) -> Result<(), ConfigError> {
    let bak = backup_path(settings);
    match OpenOptions::new().write(true).create_new(true).open(&bak) {
        Ok(mut f) => {
            let r = f.write_all(raw).and_then(|_| f.sync_all());
            if let Err(e) = r {
                drop(f);
                let _ = fs::remove_file(&bak);
                return Err(io_err(&bak, e));
            }
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(io_err(&bak, e)),
    }
}

/// Lee `previous` de chain.json. `None` si no existe o no es válido.
fn read_chain(chain_path: &Path) -> Option<Value> {
    let raw = read_limited(chain_path, MAX_SETTINGS_BYTES).ok()??;
    let v: Value = serde_json::from_slice(&raw).ok()?;
    v.get("previous").cloned()
}

/// Valor de `previous` guardado en chain.json, o null.
pub fn chained_previous(chain_path: &Path) -> Value {
    read_chain(chain_path).unwrap_or(Value::Null)
}

fn write_chain(chain_path: &Path, previous: &Value) -> Result<(), ConfigError> {
    let mut m = Map::new();
    m.insert("v".into(), Value::from(1));
    m.insert("previous".into(), previous.clone());
    let data = serde_json::to_vec_pretty(&Value::Object(m)).unwrap_or_default();
    write_atomic(chain_path, &data).map_err(|e| io_err(chain_path, e))
}

fn state(settings_path: &Path, installed: bool, previous: Value) -> StatusLineState {
    StatusLineState {
        installed,
        settings_path: settings_path.to_string_lossy().into_owned(),
        previous: if previous.is_null() {
            None
        } else {
            Some(previous)
        },
    }
}

/// Estado actual. No modifica nada. `exe` no se usa para decidir (cualquier
/// tow.exe cuenta como nuestro) pero se mantiene por simetría.
pub fn status(
    settings_path: &Path,
    chain_path: &Path,
    _exe: &Path,
) -> Result<StatusLineState, ConfigError> {
    let installed = match read_settings(settings_path)? {
        None => false,
        Some((_, root)) => root
            .get(STATUS_LINE_KEY)
            .map(is_own_status_line)
            .unwrap_or(false),
    };
    let previous = if installed {
        chained_previous(chain_path)
    } else {
        Value::Null
    };
    Ok(state(settings_path, installed, previous))
}

/// Instala la status line de TOW encadenando la anterior.
pub fn install(
    settings_path: &Path,
    chain_path: &Path,
    exe: &Path,
) -> Result<StatusLineState, ConfigError> {
    let target = resolve_target(settings_path);
    let existing = read_settings(&target)?;
    let (raw, mut root) = match existing {
        Some((raw, root)) => (Some(raw), root),
        None => (None, Map::new()),
    };

    let command = own_command(exe);
    let current = root.get(STATUS_LINE_KEY).cloned();
    let already_ours = current.as_ref().map(is_own_status_line).unwrap_or(false);

    if already_ours {
        let cur = current.as_ref().unwrap();
        let same = cur.get("command").and_then(Value::as_str) == Some(command.as_str())
            && cur.get("type").and_then(Value::as_str) == Some("command");
        if same {
            // Idempotente: nada que escribir.
            return Ok(state(settings_path, true, chained_previous(chain_path)));
        }
    }

    // 1) Copia de seguridad antes de la primera modificación.
    if let Some(raw) = &raw {
        ensure_backup(&target, raw)?;
    }

    // 2) Guardar la status line previa (nunca la nuestra: no se encadena a sí misma).
    if !already_ours {
        write_chain(chain_path, current.as_ref().unwrap_or(&Value::Null))?;
    }

    // 3) Nueva statusLine: claves del previo + type + command.
    let mut sl = match &current {
        Some(Value::Object(m)) => m.clone(),
        _ => Map::new(),
    };
    sl.insert("type".into(), Value::from("command"));
    sl.insert("command".into(), Value::from(command));
    root.insert(STATUS_LINE_KEY.into(), Value::Object(sl));

    write_atomic(&target, &serialize_settings(&root)).map_err(|e| io_err(&target, e))?;
    Ok(state(settings_path, true, chained_previous(chain_path)))
}

/// Desinstala: solo si la status line actual es nuestra, restaura la previa
/// (o elimina la clave si era null) y borra chain.json.
pub fn uninstall(
    settings_path: &Path,
    chain_path: &Path,
    exe: &Path,
) -> Result<StatusLineState, ConfigError> {
    let target = resolve_target(settings_path);
    let (raw, mut root) = match read_settings(&target)? {
        None => return status(settings_path, chain_path, exe),
        Some(x) => x,
    };
    let ours = root
        .get(STATUS_LINE_KEY)
        .map(is_own_status_line)
        .unwrap_or(false);
    if !ours {
        return status(settings_path, chain_path, exe);
    }

    // Si chain.json falta, se elimina la clave: mejor sin status line que
    // apuntando a un tow.exe que quizá se va a desinstalar.
    let mut previous = chained_previous(chain_path);
    if is_own_status_line(&previous) {
        previous = Value::Null;
    }

    ensure_backup(&target, &raw)?;
    if previous.is_null() {
        root.shift_remove(STATUS_LINE_KEY);
    } else {
        root.insert(STATUS_LINE_KEY.into(), previous.clone());
    }
    write_atomic(&target, &serialize_settings(&root)).map_err(|e| io_err(&target, e))?;

    match fs::remove_file(chain_path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(io_err(chain_path, e)),
    }
    Ok(state(settings_path, false, previous))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use serde_json::json;

    const EXE: &str = r"C:\Program Files\TOW\tow.exe";

    struct Env {
        _t: TempDir,
        settings: PathBuf,
        chain: PathBuf,
        exe: PathBuf,
    }

    fn env() -> Env {
        let t = TempDir::new();
        let settings = t.path().join(".claude").join("settings.json");
        let chain = t.path().join("TOW").join("chain.json");
        Env {
            _t: t,
            settings,
            chain,
            exe: PathBuf::from(EXE),
        }
    }

    fn write(p: &Path, s: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, s).unwrap();
    }

    fn read_json(p: &Path) -> Value {
        serde_json::from_slice(&fs::read(p).unwrap()).unwrap()
    }

    fn keys(v: &Value) -> Vec<String> {
        v.as_object().unwrap().keys().cloned().collect()
    }

    #[test]
    fn own_command_format() {
        assert_eq!(
            own_command(Path::new(EXE)),
            "\"C:/Program Files/TOW/tow.exe\" --statusline"
        );
        assert_eq!(
            own_command(Path::new(r"\\?\C:\x\tow.exe")),
            "\"C:/x/tow.exe\" --statusline"
        );
    }

    #[test]
    fn ours_detection() {
        assert!(is_own_command(
            "\"C:/Program Files/TOW/tow.exe\" --statusline"
        ));
        assert!(is_own_command("\"D:/otra/ruta/TOW.EXE\" --statusline"));
        assert!(is_own_command(r"C:\x\tow.exe --statusline"));
        assert!(is_own_command("/usr/local/bin/tow --statusline"));
        assert!(is_own_command("tow --statusline"));
        assert!(!is_own_command("\"C:/x/tow.exe\""));
        assert!(!is_own_command("\"C:/x/mytow.exe\" --statusline"));
        assert!(!is_own_command("bash ~/.claude/statusline.sh --statusline"));
        assert!(!is_own_command("npx ccusage statusline"));
        assert!(!is_own_status_line(&json!({"type": "command"})));
        assert!(!is_own_status_line(&json!("tow --statusline")));
    }

    #[test]
    fn status_missing_file() {
        let e = env();
        let s = status(&e.settings, &e.chain, &e.exe).unwrap();
        assert!(!s.installed);
        assert!(s.previous.is_none());
        assert!(!e.settings.exists());
    }

    #[test]
    fn serializes_camel_case() {
        let e = env();
        let s = status(&e.settings, &e.chain, &e.exe).unwrap();
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(keys(&v), vec!["installed", "settingsPath", "previous"]);
        assert!(v["previous"].is_null());
    }

    #[test]
    fn install_creates_missing_file_and_dir() {
        let e = env();
        let s = install(&e.settings, &e.chain, &e.exe).unwrap();
        assert!(s.installed);
        assert!(s.previous.is_none());
        let v = read_json(&e.settings);
        assert_eq!(
            v,
            json!({"statusLine": {"type": "command", "command": "\"C:/Program Files/TOW/tow.exe\" --statusline"}})
        );
        assert_eq!(read_json(&e.chain), json!({"v": 1, "previous": null}));
        // No había fichero: no hay backup.
        assert!(!backup_path(&e.settings).exists());
        let raw = fs::read_to_string(&e.settings).unwrap();
        assert!(
            raw.contains("\n  \"statusLine\""),
            "indentación de 2 espacios: {raw}"
        );
    }

    #[test]
    fn invalid_json_left_untouched() {
        let e = env();
        let bad = "{ \"model\": \"opus\", // comentario\n }";
        write(&e.settings, bad);
        let err = install(&e.settings, &e.chain, &e.exe).unwrap_err();
        assert!(matches!(err, ConfigError::InvalidJson { .. }));
        assert!(err.to_string().contains("no es un JSON válido"));
        assert_eq!(fs::read_to_string(&e.settings).unwrap(), bad);
        assert!(!backup_path(&e.settings).exists());
        assert!(!e.chain.exists());
        assert!(status(&e.settings, &e.chain, &e.exe).is_err());
        assert!(uninstall(&e.settings, &e.chain, &e.exe).is_err());
        assert_eq!(fs::read_to_string(&e.settings).unwrap(), bad);
    }

    #[test]
    fn non_object_root_left_untouched() {
        for bad in ["[1,2]", "\"x\"", "null", "42", ""] {
            let e = env();
            write(&e.settings, bad);
            let err = install(&e.settings, &e.chain, &e.exe).unwrap_err();
            if !bad.is_empty() {
                assert!(matches!(err, ConfigError::NotAnObject { .. }), "{bad}");
            }
            assert_eq!(fs::read_to_string(&e.settings).unwrap(), bad);
            assert!(!e.chain.exists());
            assert!(!backup_path(&e.settings).exists());
        }
    }

    #[test]
    fn preserves_other_keys_and_order() {
        let e = env();
        let orig = r#"{
  "zeta": 1,
  "model": "opus",
  "permissions": {"allow": ["Bash(ls:*)"], "deny": []},
  "alpha": [1, 2.5, "x", null, true],
  "env": {"Z": "1", "A": "2"}
}"#;
        write(&e.settings, orig);
        install(&e.settings, &e.chain, &e.exe).unwrap();
        let v = read_json(&e.settings);
        assert_eq!(
            keys(&v),
            vec!["zeta", "model", "permissions", "alpha", "env", "statusLine"]
        );
        assert_eq!(keys(&v["env"]), vec!["Z", "A"]);
        assert_eq!(
            v["permissions"],
            json!({"allow": ["Bash(ls:*)"], "deny": []})
        );
        assert_eq!(v["alpha"], json!([1, 2.5, "x", null, true]));
        // Backup idéntico byte a byte al original.
        assert_eq!(fs::read_to_string(backup_path(&e.settings)).unwrap(), orig);
    }

    #[test]
    fn previous_status_line_is_chained_and_keys_copied() {
        let e = env();
        write(
            &e.settings,
            r#"{"a":1,"statusLine":{"type":"command","command":"bash ~/.claude/sl.sh","padding":2,"refreshInterval":5},"b":2}"#,
        );
        let s = install(&e.settings, &e.chain, &e.exe).unwrap();
        let prev = json!({"type":"command","command":"bash ~/.claude/sl.sh","padding":2,"refreshInterval":5});
        assert_eq!(s.previous, Some(prev.clone()));
        assert_eq!(read_json(&e.chain), json!({"v": 1, "previous": prev}));
        let v = read_json(&e.settings);
        assert_eq!(keys(&v), vec!["a", "statusLine", "b"]);
        assert_eq!(
            keys(&v["statusLine"]),
            vec!["type", "command", "padding", "refreshInterval"]
        );
        assert_eq!(v["statusLine"]["padding"], 2);
        assert_eq!(v["statusLine"]["refreshInterval"], 5);
        assert!(is_own_status_line(&v["statusLine"]));
    }

    #[test]
    fn install_is_idempotent() {
        let e = env();
        write(
            &e.settings,
            r#"{"statusLine":{"type":"command","command":"echo hi"}}"#,
        );
        install(&e.settings, &e.chain, &e.exe).unwrap();
        let after1 = fs::read(&e.settings).unwrap();
        let chain1 = fs::read(&e.chain).unwrap();
        let s = install(&e.settings, &e.chain, &e.exe).unwrap();
        assert!(s.installed);
        assert_eq!(fs::read(&e.settings).unwrap(), after1);
        assert_eq!(fs::read(&e.chain).unwrap(), chain1);
        assert_eq!(read_json(&e.chain)["previous"]["command"], "echo hi");
    }

    #[test]
    fn reinstall_from_new_path_updates_command_but_keeps_chain() {
        let e = env();
        write(
            &e.settings,
            r#"{"statusLine":{"type":"command","command":"echo hi"}}"#,
        );
        install(&e.settings, &e.chain, Path::new(r"C:\old\tow.exe")).unwrap();
        install(&e.settings, &e.chain, &e.exe).unwrap();
        let v = read_json(&e.settings);
        assert_eq!(
            v["statusLine"]["command"],
            "\"C:/Program Files/TOW/tow.exe\" --statusline"
        );
        assert_eq!(read_json(&e.chain)["previous"]["command"], "echo hi");
    }

    #[test]
    fn backup_is_never_overwritten() {
        let e = env();
        write(&e.settings, r#"{"v":"original"}"#);
        install(&e.settings, &e.chain, &e.exe).unwrap();
        uninstall(&e.settings, &e.chain, &e.exe).unwrap();
        install(&e.settings, &e.chain, &e.exe).unwrap();
        assert_eq!(
            fs::read_to_string(backup_path(&e.settings)).unwrap(),
            r#"{"v":"original"}"#
        );
    }

    #[test]
    fn uninstall_restores_exactly() {
        let e = env();
        let orig = json!({
            "model": "sonnet",
            "statusLine": {"type": "command", "command": "~/sl.sh", "padding": 0},
            "hooks": {"Stop": []}
        });
        write(&e.settings, &serde_json::to_string_pretty(&orig).unwrap());
        install(&e.settings, &e.chain, &e.exe).unwrap();
        let s = uninstall(&e.settings, &e.chain, &e.exe).unwrap();
        assert!(!s.installed);
        assert_eq!(s.previous, Some(orig["statusLine"].clone()));
        // Mismo contenido y mismo orden (comparación de texto serializado).
        let after = fs::read_to_string(&e.settings).unwrap();
        assert_eq!(after, serde_json::to_string_pretty(&orig).unwrap() + "\n");
        assert!(!e.chain.exists());
    }

    #[test]
    fn uninstall_removes_key_when_previous_null() {
        let e = env();
        write(&e.settings, r#"{"a":1,"b":2}"#);
        install(&e.settings, &e.chain, &e.exe).unwrap();
        let s = uninstall(&e.settings, &e.chain, &e.exe).unwrap();
        assert!(!s.installed);
        let v = read_json(&e.settings);
        assert_eq!(keys(&v), vec!["a", "b"]);
        assert!(!e.chain.exists());
    }

    #[test]
    fn uninstall_not_ours_touches_nothing() {
        let e = env();
        let orig = r#"{"statusLine": {"type":"command","command":"echo otro"}}"#;
        write(&e.settings, orig);
        write(&e.chain, r#"{"v":1,"previous":null}"#);
        let s = uninstall(&e.settings, &e.chain, &e.exe).unwrap();
        assert!(!s.installed);
        assert_eq!(fs::read_to_string(&e.settings).unwrap(), orig);
        assert!(e.chain.exists());
        assert!(!backup_path(&e.settings).exists());
    }

    #[test]
    fn uninstall_missing_file_is_noop() {
        let e = env();
        let s = uninstall(&e.settings, &e.chain, &e.exe).unwrap();
        assert!(!s.installed);
        assert!(!e.settings.exists());
    }

    #[test]
    fn uninstall_without_chain_removes_key() {
        let e = env();
        write(
            &e.settings,
            r#"{"x":true,"statusLine":{"type":"command","command":"\"C:/a/tow.exe\" --statusline"}}"#,
        );
        uninstall(&e.settings, &e.chain, &e.exe).unwrap();
        assert_eq!(read_json(&e.settings), json!({"x": true}));
    }

    #[test]
    fn status_reports_installed_and_previous() {
        let e = env();
        write(
            &e.settings,
            r#"{"statusLine":{"type":"command","command":"echo hi"}}"#,
        );
        assert!(!status(&e.settings, &e.chain, &e.exe).unwrap().installed);
        install(&e.settings, &e.chain, &e.exe).unwrap();
        let s = status(&e.settings, &e.chain, &e.exe).unwrap();
        assert!(s.installed);
        assert_eq!(
            s.previous,
            Some(json!({"type":"command","command":"echo hi"}))
        );
        assert_eq!(s.settings_path, e.settings.to_string_lossy());
    }

    #[test]
    fn bom_is_tolerated() {
        let e = env();
        fs::create_dir_all(e.settings.parent().unwrap()).unwrap();
        fs::write(&e.settings, b"\xEF\xBB\xBF{\"a\":1}").unwrap();
        install(&e.settings, &e.chain, &e.exe).unwrap();
        assert_eq!(keys(&read_json(&e.settings)), vec!["a", "statusLine"]);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_settings_keeps_link() {
        let e = env();
        let real = e._t.path().join("dotfiles").join("settings.json");
        write(&real, r#"{"a":1}"#);
        fs::create_dir_all(e.settings.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&real, &e.settings).unwrap();
        install(&e.settings, &e.chain, &e.exe).unwrap();
        assert!(fs::symlink_metadata(&e.settings)
            .unwrap()
            .file_type()
            .is_symlink());
        assert!(is_own_status_line(&read_json(&real)["statusLine"]));
    }
}
