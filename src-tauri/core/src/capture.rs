//! `tow.exe --statusline`: lee el JSON que Claude Code pasa por stdin,
//! guarda SOLO `rate_limits` en usage.json y encadena la status line previa
//! del usuario. Nunca hace panic ni devuelve error: los fallos se tragan
//! (como mucho, una línea a stderr).

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

use crate::fsutil::write_atomic;
use crate::paths::TowPaths;
use crate::statusline_config::{chained_previous, is_own_status_line};

/// Máximo de stdin aceptado (y de stdout reenviado del comando encadenado).
pub const MAX_STDIN: u64 = 1024 * 1024;
pub const CHAIN_TIMEOUT: Duration = Duration::from_secs(5);

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Intérprete con el que se ejecuta el comando encadenado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shell {
    pub program: PathBuf,
    pub flag: &'static str,
}

/// Elige shell: `CLAUDE_CODE_GIT_BASH_PATH` (si existe el fichero), luego
/// `$SHELL` (si existe), y si no `cmd /C` en Windows o `sh -c` en el resto.
pub fn select_shell(git_bash: Option<PathBuf>, shell: Option<PathBuf>) -> Shell {
    if let Some(p) = git_bash.filter(|p| p.is_file()) {
        return Shell {
            program: p,
            flag: "-c",
        };
    }
    if let Some(p) = shell.filter(|p| p.is_file()) {
        return Shell {
            program: p,
            flag: "-c",
        };
    }
    if cfg!(windows) {
        Shell {
            // %ComSpec% evita resolver "cmd" desde la carpeta de tow.exe.
            program: std::env::var_os("ComSpec")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| PathBuf::from(r"C:\Windows\System32\cmd.exe")),
            flag: "/C",
        }
    } else {
        Shell {
            program: PathBuf::from("sh"),
            flag: "-c",
        }
    }
}

fn shell_from_env() -> Shell {
    let var = |n: &str| {
        std::env::var_os(n)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    // Claude Code en Windows usa Git Bash aunque la variable no esté definida
    // (y `$SHELL` suele ser una ruta MSYS como `/usr/bin/bash`): se prueba la
    // ruta de instalación estándar antes de caer en `cmd`.
    let git_bash = var("CLAUDE_CODE_GIT_BASH_PATH")
        .filter(|p| p.is_file())
        .or_else(|| {
            if cfg!(windows) {
                var("ProgramFiles").map(|d| d.join("Git").join("bin").join("bash.exe"))
            } else {
                None
            }
        });
    select_shell(git_bash, var("SHELL"))
}

/// Punto de entrada de `--statusline`.
pub fn run(stdin: impl Read, stdout: impl Write, paths: &TowPaths) {
    run_with(stdin, stdout, paths, &shell_from_env(), CHAIN_TIMEOUT)
}

/// Igual que [`run`] con shell y timeout explícitos (tests).
pub fn run_with(
    stdin: impl Read,
    mut stdout: impl Write,
    paths: &TowPaths,
    shell: &Shell,
    timeout: Duration,
) {
    let input = match read_input(stdin) {
        Ok(b) => b,
        Err(e) => {
            log(&format!("stdin: {e}"));
            Vec::new()
        }
    };

    let limits = if input.len() as u64 <= MAX_STDIN {
        extract_rate_limits(&input)
    } else {
        None
    };
    if let Some(rl) = &limits {
        if let Err(e) = save_usage(&paths.usage, rl, now_secs()) {
            log(&format!("usage.json: {e}"));
        }
    }

    let out = match previous_command(&paths.chain) {
        Some(cmd) => run_chained(&cmd, &input, shell, timeout).unwrap_or_else(|e| {
            log(&format!("status line encadenada: {e}"));
            own_line(limits.as_ref()).into_bytes()
        }),
        None => own_line(limits.as_ref()).into_bytes(),
    };
    let _ = stdout.write_all(&out);
    let _ = stdout.flush();
}

fn log(msg: &str) {
    let _ = writeln!(io::stderr(), "tow: {msg}");
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn read_input(stdin: impl Read) -> io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    stdin.take(MAX_STDIN + 1).read_to_end(&mut buf)?;
    Ok(buf)
}

/// Extrae `rate_limits.{five_hour,seven_day}` validados. `None` si no hay
/// ninguna ventana válida. Solo se copian `used_percentage` y `resets_at`.
pub fn extract_rate_limits(input: &[u8]) -> Option<Map<String, Value>> {
    let v: Value = serde_json::from_slice(input).ok()?;
    let rl = v.get("rate_limits")?.as_object()?;
    let mut out = Map::new();
    for key in ["five_hour", "seven_day"] {
        if let Some(w) = rl.get(key).and_then(valid_window) {
            out.insert(key.to_string(), w);
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn valid_window(w: &Value) -> Option<Value> {
    let pct = w
        .get("used_percentage")?
        .as_f64()
        .filter(|p| p.is_finite())?;
    let resets = w.get("resets_at")?.as_u64()?;
    let mut m = Map::new();
    m.insert("used_percentage".into(), Value::from(pct));
    m.insert("resets_at".into(), Value::from(resets));
    Some(Value::Object(m))
}

fn save_usage(path: &Path, rate_limits: &Map<String, Value>, captured_at: u64) -> io::Result<()> {
    let mut m = Map::new();
    m.insert("v".into(), Value::from(1));
    m.insert("captured_at".into(), Value::from(captured_at));
    m.insert("rate_limits".into(), Value::Object(rate_limits.clone()));
    let data = serde_json::to_vec(&Value::Object(m)).map_err(io::Error::other)?;
    write_atomic(path, &data)
}

fn previous_command(chain_path: &Path) -> Option<String> {
    let prev = chained_previous(chain_path);
    if prev.get("type").and_then(Value::as_str) != Some("command") {
        return None;
    }
    // Protección contra bucles: nunca nos encadenamos a nosotros mismos.
    if is_own_status_line(&prev) {
        return None;
    }
    let cmd = prev.get("command").and_then(Value::as_str)?.trim();
    if cmd.is_empty() {
        None
    } else {
        Some(cmd.to_string())
    }
}

/// Línea propia, p. ej. `5h 23% · 7d 41%`.
pub fn own_line(limits: Option<&Map<String, Value>>) -> String {
    let pct = |k: &str| {
        limits
            .and_then(|l| l.get(k))
            .and_then(|w| w.get("used_percentage"))
            .and_then(Value::as_f64)
    };
    let mut parts = Vec::new();
    if let Some(p) = pct("five_hour") {
        parts.push(format!("5h {:.0}%", p));
    }
    if let Some(p) = pct("seven_day") {
        parts.push(format!("7d {:.0}%", p));
    }
    if parts.is_empty() {
        "TOW".to_string()
    } else {
        parts.join(" · ")
    }
}

fn run_chained(cmd: &str, input: &[u8], shell: &Shell, timeout: Duration) -> io::Result<Vec<u8>> {
    let mut command = Command::new(&shell.program);
    add_command_args(&mut command, shell, cmd);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn()?;

    // stdin y stdout en hilos para evitar bloqueos con salidas grandes.
    if let Some(mut sin) = child.stdin.take() {
        let data = input.to_vec();
        thread::spawn(move || {
            let _ = sin.write_all(&data);
            // `sin` se cierra al salir del hilo (EOF para el hijo).
        });
    }
    let (tx, rx) = mpsc::channel();
    if let Some(sout) = child.stdout.take() {
        thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = sout.take(MAX_STDIN).read_to_end(&mut buf);
            let _ = tx.send(buf);
        });
    } else {
        drop(tx);
    }

    let deadline = Instant::now() + timeout;
    if !wait_until(&mut child, deadline)? {
        let _ = child.kill();
        let _ = child.wait();
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "timeout; proceso terminado",
        ));
    }
    // Un nieto puede mantener el pipe abierto: no esperamos más del límite.
    let remaining = deadline
        .saturating_duration_since(Instant::now())
        .max(Duration::from_millis(200));
    rx.recv_timeout(remaining)
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "stdout no se cerró a tiempo"))
}

/// Argumento para `cmd /S /C`: la línea entre comillas. Con `/S`, cmd quita
/// solo la primera y la última comilla y deja intacto el resto, así que un
/// comando con varias rutas entre comillas (`"C:/a b/x.exe" "arg"`) no se rompe.
pub fn cmd_quoted(cmd: &str) -> String {
    format!("\"{cmd}\"")
}

/// `cmd /C` no entiende el escapado de comillas que hace `Command::arg`
/// (`\"`): en ese caso se pasa la línea tal cual con `raw_arg`.
#[cfg(windows)]
fn add_command_args(command: &mut Command, shell: &Shell, cmd: &str) {
    use std::os::windows::process::CommandExt;
    if shell.flag.eq_ignore_ascii_case("/C") {
        command.raw_arg("/D /S /C");
        command.raw_arg(cmd_quoted(cmd));
    } else {
        command.arg(shell.flag);
        command.arg(cmd);
    }
}

#[cfg(not(windows))]
fn add_command_args(command: &mut Command, shell: &Shell, cmd: &str) {
    command.arg(shell.flag);
    command.arg(cmd);
}

/// `true` si el proceso terminó antes de `deadline`.
fn wait_until(child: &mut Child, deadline: Instant) -> io::Result<bool> {
    loop {
        if child.try_wait()?.is_some() {
            return Ok(true);
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use serde_json::json;
    use std::fs;

    fn sh() -> Shell {
        Shell {
            program: PathBuf::from("sh"),
            flag: "-c",
        }
    }

    fn capture(paths: &TowPaths, input: &str) -> String {
        let mut out = Vec::new();
        run_with(
            input.as_bytes(),
            &mut out,
            paths,
            &sh(),
            Duration::from_secs(5),
        );
        String::from_utf8(out).unwrap()
    }

    fn full_input() -> String {
        json!({
            "session_id": "SECRET-SESSION-ID",
            "transcript_path": "/home/u/.claude/projects/secret/transcript.jsonl",
            "cwd": "/home/u/secret-project",
            "model": {"id": "claude-x", "display_name": "X"},
            "workspace": {"current_dir": "/home/u/secret-project"},
            "rate_limits": {
                "five_hour": {"used_percentage": 23.5, "resets_at": 1764600000u64, "extra": "secret-extra"},
                "seven_day": {"used_percentage": 41.2, "resets_at": 1765000000u64},
                "other": {"used_percentage": 1, "resets_at": 1}
            }
        })
        .to_string()
    }

    #[test]
    fn captures_only_rate_limits() {
        let t = TempDir::new();
        let p = TowPaths::in_dir(t.path().join("TOW"));
        let out = capture(&p, &full_input());
        assert_eq!(out, "5h 24% · 7d 41%");
        let raw = fs::read_to_string(&p.usage).unwrap();
        for secret in [
            "SECRET",
            "secret",
            "cwd",
            "session_id",
            "transcript",
            "workspace",
            "model",
            "other",
            "extra",
        ] {
            assert!(!raw.contains(secret), "{secret} en usage.json: {raw}");
        }
        let v: Value = serde_json::from_str(&raw).unwrap();
        let keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys, vec!["v", "captured_at", "rate_limits"]);
        assert_eq!(v["v"], 1);
        assert!(v["captured_at"].as_u64().unwrap() > 1_700_000_000);
        assert_eq!(
            v["rate_limits"],
            json!({"five_hour": {"used_percentage": 23.5, "resets_at": 1764600000u64},
                   "seven_day": {"used_percentage": 41.2, "resets_at": 1765000000u64}})
        );
        // Sin temporales sueltos.
        assert_eq!(fs::read_dir(t.path().join("TOW")).unwrap().count(), 1);
    }

    #[test]
    fn no_rate_limits_does_not_overwrite() {
        let t = TempDir::new();
        let p = TowPaths::in_dir(t.path());
        fs::write(&p.usage, "ULTIMO-DATO-BUENO").unwrap();
        for input in [
            r#"{"cwd":"/x"}"#,
            r#"{"rate_limits":null}"#,
            r#"{"rate_limits":{}}"#,
            r#"{"rate_limits":[1,2]}"#,
            "no es json",
            "",
        ] {
            let out = capture(&p, input);
            assert_eq!(out, "TOW", "{input}");
            assert_eq!(
                fs::read_to_string(&p.usage).unwrap(),
                "ULTIMO-DATO-BUENO",
                "{input}"
            );
        }
    }

    #[test]
    fn non_numeric_values_discarded() {
        let t = TempDir::new();
        let p = TowPaths::in_dir(t.path());
        fs::write(&p.usage, "PREVIO").unwrap();
        let bad = json!({"rate_limits": {
            "five_hour": {"used_percentage": "23", "resets_at": 1},
            "seven_day": {"used_percentage": 10, "resets_at": -5}
        }});
        assert_eq!(capture(&p, &bad.to_string()), "TOW");
        assert_eq!(fs::read_to_string(&p.usage).unwrap(), "PREVIO");

        let bad2 = json!({"rate_limits": {
            "five_hour": {"used_percentage": null, "resets_at": 1},
            "seven_day": {"used_percentage": 10, "resets_at": 1.5}
        }});
        assert_eq!(capture(&p, &bad2.to_string()), "TOW");
        assert_eq!(fs::read_to_string(&p.usage).unwrap(), "PREVIO");

        // Una ventana válida y otra no: solo se guarda la válida.
        let mixed = json!({"rate_limits": {
            "five_hour": {"used_percentage": [1], "resets_at": 1},
            "seven_day": {"used_percentage": 7, "resets_at": 99}
        }});
        assert_eq!(capture(&p, &mixed.to_string()), "7d 7%");
        let v: Value = serde_json::from_str(&fs::read_to_string(&p.usage).unwrap()).unwrap();
        assert_eq!(
            v["rate_limits"],
            json!({"seven_day": {"used_percentage": 7.0, "resets_at": 99}})
        );
    }

    #[test]
    fn oversized_stdin_is_ignored() {
        let t = TempDir::new();
        let p = TowPaths::in_dir(t.path());
        let mut input = full_input();
        input.push_str(&" ".repeat(MAX_STDIN as usize));
        capture(&p, &input);
        assert!(!p.usage.exists());
    }

    #[cfg(unix)]
    #[test]
    fn chains_previous_command_with_same_bytes() {
        let t = TempDir::new();
        let p = TowPaths::in_dir(t.path());
        fs::write(
            &p.chain,
            r#"{"v":1,"previous":{"type":"command","command":"cat"}}"#,
        )
        .unwrap();
        let input = full_input();
        let out = capture(&p, &input);
        assert_eq!(out, input);
        assert!(p.usage.exists());
    }

    #[cfg(unix)]
    #[test]
    fn chained_shell_features_work() {
        let t = TempDir::new();
        let p = TowPaths::in_dir(t.path());
        fs::write(
            &p.chain,
            r#"{"v":1,"previous":{"type":"command","command":"wc -c | tr -d ' '; echo -n fin"}}"#,
        )
        .unwrap();
        let out = capture(&p, "12345");
        assert_eq!(out, "5\nfin");
    }

    #[cfg(unix)]
    #[test]
    fn chained_timeout_kills_and_falls_back() {
        let t = TempDir::new();
        let p = TowPaths::in_dir(t.path());
        fs::write(
            &p.chain,
            r#"{"v":1,"previous":{"type":"command","command":"sleep 30"}}"#,
        )
        .unwrap();
        let start = Instant::now();
        let mut out = Vec::new();
        run_with(
            full_input().as_bytes(),
            &mut out,
            &p,
            &sh(),
            Duration::from_millis(300),
        );
        assert!(start.elapsed() < Duration::from_secs(5));
        assert_eq!(String::from_utf8(out).unwrap(), "5h 24% · 7d 41%");
    }

    #[test]
    fn chain_ignored_when_not_command_or_ours() {
        let t = TempDir::new();
        let p = TowPaths::in_dir(t.path());
        for chain in [
            r#"{"v":1,"previous":null}"#,
            r#"{"v":1,"previous":{"type":"static","command":"cat"}}"#,
            r#"{"v":1,"previous":{"type":"command","command":"\"C:/x/tow.exe\" --statusline"}}"#,
            r#"{"v":1,"previous":{"type":"command","command":"  "}}"#,
            "corrupto",
        ] {
            fs::write(&p.chain, chain).unwrap();
            assert_eq!(capture(&p, &full_input()), "5h 24% · 7d 41%", "{chain}");
        }
    }

    #[test]
    fn missing_shell_falls_back_to_own_line() {
        let t = TempDir::new();
        let p = TowPaths::in_dir(t.path());
        fs::write(
            &p.chain,
            r#"{"v":1,"previous":{"type":"command","command":"cat"}}"#,
        )
        .unwrap();
        let bogus = Shell {
            program: PathBuf::from("/no/existe/shell"),
            flag: "-c",
        };
        let mut out = Vec::new();
        run_with(
            full_input().as_bytes(),
            &mut out,
            &p,
            &bogus,
            Duration::from_secs(1),
        );
        assert_eq!(String::from_utf8(out).unwrap(), "5h 24% · 7d 41%");
    }

    #[test]
    fn unwritable_usage_does_not_panic() {
        let t = TempDir::new();
        // El "directorio" de datos es un fichero: la escritura falla.
        let blocker = t.path().join("blocker");
        fs::write(&blocker, "x").unwrap();
        let p = TowPaths::in_dir(blocker.join("TOW"));
        assert_eq!(capture(&p, &full_input()), "5h 24% · 7d 41%");
    }

    #[test]
    fn select_shell_order() {
        let t = TempDir::new();
        let bash = t.path().join("bash.exe");
        fs::write(&bash, "").unwrap();
        let shell = t.path().join("zsh");
        fs::write(&shell, "").unwrap();
        let missing = t.path().join("nope");
        assert_eq!(
            select_shell(Some(bash.clone()), Some(shell.clone())).program,
            bash
        );
        assert_eq!(
            select_shell(Some(missing.clone()), Some(shell.clone())).program,
            shell
        );
        let fb = select_shell(Some(missing.clone()), Some(missing));
        if cfg!(windows) {
            assert_eq!(fb.flag, "/C");
            assert!(fb.program.is_absolute(), "{:?}", fb.program);
            assert!(fb
                .program
                .to_string_lossy()
                .to_ascii_lowercase()
                .ends_with("cmd.exe"));
        } else {
            assert_eq!(
                fb,
                Shell {
                    program: "sh".into(),
                    flag: "-c"
                }
            );
        }
        assert_eq!(select_shell(None, None), fb);
    }

    #[test]
    fn cmd_quoting_keeps_inner_quotes() {
        // `cmd /S /C` quita solo la comilla exterior: el interior llega intacto.
        let c = r#""C:/Users/Nombre Apellido/sl.exe" "--x""#;
        assert_eq!(cmd_quoted(c), format!("\"{c}\""));
        let q = cmd_quoted(c);
        assert_eq!(&q[1..q.len() - 1], c);
    }

    #[test]
    fn own_line_variants() {
        assert_eq!(own_line(None), "TOW");
        let only5 = extract_rate_limits(
            br#"{"rate_limits":{"five_hour":{"used_percentage":99.6,"resets_at":0}}}"#,
        );
        assert_eq!(own_line(only5.as_ref()), "5h 100%");
    }
}
