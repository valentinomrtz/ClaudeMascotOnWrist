//! `tow.exe --hook` (contrato §9.1): modo «Fuera». Claude Code ejecuta este
//! hook en `PermissionRequest` y `Stop` (y, solo para la actividad de la
//! mascota de §10.1, en `SessionStart`, `UserPromptSubmit` y `PreToolUse`). Si el modo Fuera está activo, el
//! evento se deja en `pending/<id>.json` para que el reloj lo vea y conteste
//! (`pending/<id>.answer.json`, que escribe el servidor de `share.rs`).
//!
//! Principio: fallar de forma cerrada. Ante cualquier duda (configuración,
//! entrada o respuesta inválidas, tiempo agotado, error de E/S) el hook sale
//! con código 0 y SIN salida, y Claude Code muestra su diálogo normal.
//! Nunca hace panic.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

use crate::activity::{self, clip, one_line};
use crate::fsutil::{read_limited, write_atomic};
use crate::paths::TowPaths;
use crate::share;

/// Máximo de stdin aceptado.
pub const MAX_STDIN: u64 = 1024 * 1024;
/// Intervalo de sondeo de la respuesta.
pub const POLL: Duration = Duration::from_millis(300);
/// Los eventos (y en particular los `done`) caducan a la hora.
pub const EVENT_TTL_SECS: u64 = 3600;
/// Máximo de eventos `done` que se conservan.
pub const MAX_DONE: usize = 20;
/// Margen tras `awayTimeoutSec` en el que un `perm`/`ask` aún se muestra.
pub const LIVE_MARGIN_SECS: u64 = 15;
pub const DENY_MESSAGE: &str = "Denegado desde el reloj.";

const ID_LEN: usize = 12;
const MAX_EVENT_BYTES: u64 = 64 * 1024;
const MAX_ANSWER_BYTES: u64 = 8 * 1024;
const SUMMARY_MAX: usize = 2000;
const DONE_SUMMARY_MAX: usize = 240;
const NAME_MAX: usize = 100;
const MAX_QUESTIONS: usize = 4;
const MAX_OPTIONS: usize = 10;
const QUESTION_MAX: usize = 500;
const LABEL_MAX: usize = 200;
/// Cada cuántos sondeos se vuelve a leer share.json (≈ 0,9 s).
const CONFIG_EVERY: u32 = 3;
/// Máximo de caracteres de una respuesta a «terminado» (§11.1).
pub const REPLY_MAX: usize = 300;
/// Una petición de «Parar» caduca a los 10 minutos (§11.2).
pub const STOP_TTL_SECS: u64 = 600;
pub const STOP_REASON: &str = "Parado desde el reloj.";
const REPLY_PREFIX: &str = "Mensaje del usuario desde el reloj: ";

// ------------------------------------------------------------ entorno

/// Reloj, espera y comprobación del servidor, inyectables para los tests.
pub trait HookEnv {
    /// Milisegundos desde la época Unix.
    fn now_ms(&self) -> u64;
    fn sleep(&self, d: Duration);
    /// ¿Hay algo escuchando en `127.0.0.1:<port>` (TOW abierto)?
    fn server_up(&self, port: u16) -> bool;
}

/// Entorno real.
pub struct RealEnv;

impl HookEnv for RealEnv {
    fn now_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
    fn sleep(&self, d: Duration) {
        thread::sleep(d);
    }
    fn server_up(&self, port: u16) -> bool {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        // Se cierra al momento: el servidor responde 400 a una conexión vacía.
        TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok()
    }
}

// ------------------------------------------------------------ cola en disco

/// `^[0-9a-f]{12}$`
pub fn is_valid_id(id: &str) -> bool {
    id.len() == ID_LEN && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn event_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.json"))
}

pub fn answer_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.answer.json"))
}

fn new_id() -> Option<String> {
    let mut b = [0u8; ID_LEN / 2];
    getrandom::fill(&mut b).ok()?;
    Some(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// Lee y valida la forma de un evento. `None` si no existe o no es válido.
pub fn read_event(dir: &Path, id: &str) -> Option<Value> {
    if !is_valid_id(id) {
        return None;
    }
    let raw = read_limited(&event_path(dir, id), MAX_EVENT_BYTES).ok()??;
    let v: Value = serde_json::from_slice(&raw).ok()?;
    let ok = v.get("v").and_then(Value::as_u64) == Some(1)
        && v.get("id").and_then(Value::as_str) == Some(id)
        && matches!(
            v.get("kind").and_then(Value::as_str),
            Some("perm" | "ask" | "done")
        )
        && v.get("ts").and_then(Value::as_u64).is_some();
    ok.then_some(v)
}

/// ¿Sigue vigente? `done`: menos de una hora. `perm`/`ask`: mientras el hook
/// puede estar esperando (`awayTimeoutSec` + margen).
pub fn is_live(ev: &Value, now: u64, away_timeout_sec: u32) -> bool {
    let Some(ts) = ev.get("ts").and_then(Value::as_u64) else {
        return false;
    };
    if ts > now + 60 {
        return false; // del futuro: reloj cambiado o fichero manipulado
    }
    let age = now.saturating_sub(ts);
    match ev.get("kind").and_then(Value::as_str) {
        Some("done") => age < EVENT_TTL_SECS,
        Some("perm" | "ask") => age <= u64::from(away_timeout_sec) + LIVE_MARGIN_SECS,
        _ => false,
    }
}

/// Ids de eventos y de respuestas presentes en `dir` (nombres estrictos).
fn scan(dir: &Path) -> (Vec<String>, HashSet<String>, Vec<PathBuf>) {
    let (mut events, mut answers, mut temps) = (Vec::new(), HashSet::new(), Vec::new());
    let Ok(rd) = fs::read_dir(dir) else {
        return (events, answers, temps);
    };
    for entry in rd.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if let Some(id) = name.strip_suffix(".answer.json") {
            if is_valid_id(id) {
                answers.insert(id.to_string());
            }
        } else if let Some(id) = name.strip_suffix(".json") {
            if is_valid_id(id) {
                events.push(id.to_string());
            }
        } else if name.contains(".tow-tmp-") {
            temps.push(entry.path());
        }
    }
    (events, answers, temps)
}

/// Eventos pendientes sin respuesta, el más reciente primero (para `/v1/state`).
pub fn list_pending(dir: &Path, now: u64, away_timeout_sec: u32) -> Vec<Value> {
    let (ids, answers, _) = scan(dir);
    let mut out: Vec<Value> = ids
        .iter()
        .filter(|id| !answers.contains(*id))
        .filter_map(|id| read_event(dir, id))
        .filter(|ev| is_live(ev, now, away_timeout_sec))
        .collect();
    out.sort_by(|a, b| {
        let ts = |v: &Value| v.get("ts").and_then(Value::as_u64).unwrap_or(0);
        let id = |v: &Value| v.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        ts(b).cmp(&ts(a)).then_with(|| id(b).cmp(&id(a)))
    });
    out.truncate(50);
    out
}

fn remove(p: &Path) {
    let _ = fs::remove_file(p);
}

/// Borra eventos caducados (más de 1 h) o corruptos, respuestas huérfanas,
/// temporales viejos, y deja como máximo `MAX_DONE` eventos `done`.
pub fn cleanup(dir: &Path, now: u64) {
    let (ids, answers, temps) = scan(dir);
    let mut alive = HashSet::new();
    let mut done: Vec<(u64, String)> = Vec::new();
    for id in ids {
        match read_event(dir, &id) {
            Some(ev) => {
                let ts = ev.get("ts").and_then(Value::as_u64).unwrap_or(0);
                if ts > now + 60 || now.saturating_sub(ts) >= EVENT_TTL_SECS {
                    remove(&event_path(dir, &id));
                    continue;
                }
                if ev.get("kind").and_then(Value::as_str) == Some("done") {
                    done.push((ts, id.clone()));
                }
                alive.insert(id);
            }
            None => remove(&event_path(dir, &id)),
        }
    }
    done.sort_by(|a, b| b.cmp(a));
    for (_, id) in done.iter().skip(MAX_DONE) {
        remove(&event_path(dir, id));
        alive.remove(id);
    }
    for id in answers {
        if !alive.contains(&id) {
            remove(&answer_path(dir, &id));
        }
    }
    for t in temps {
        let old = fs::metadata(&t)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
            .map(|d| now.saturating_sub(d.as_secs()) >= EVENT_TTL_SECS)
            .unwrap_or(false);
        if old {
            remove(&t);
        }
    }
}

// ------------------------------------------------------------ respuestas

/// Respuesta validada contra su evento.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Allow,
    Deny,
    AllowAlways,
    /// pregunta → label
    Answers(Map<String, Value>),
    Dismiss,
    /// Orden para que Claude siga (respuesta a `done` con `canReply`).
    Reply(String),
}

impl Answer {
    /// Forma canónica que se escribe en `<id>.answer.json`.
    pub fn to_json(&self, id: &str) -> Value {
        match self {
            Answer::Allow => json!({"id": id, "decision": "allow"}),
            Answer::Deny => json!({"id": id, "decision": "deny"}),
            Answer::AllowAlways => json!({"id": id, "decision": "allow_always"}),
            Answer::Answers(m) => json!({"id": id, "answers": m}),
            Answer::Dismiss => json!({"id": id, "dismiss": true}),
            Answer::Reply(t) => json!({"id": id, "reply": t}),
        }
    }
}

/// Validación estricta: exactamente `{id, decision}`, `{id, answers}` o
/// `{id, dismiss:true}`, coherente con el `kind` del evento. `Err` = inválida.
pub fn validate_answer(event: &Value, answer: &Value) -> Option<Answer> {
    let obj = answer.as_object()?;
    let ev_id = event.get("id").and_then(Value::as_str)?;
    if obj.len() != 2 || obj.get("id").and_then(Value::as_str) != Some(ev_id) {
        return None;
    }
    let kind = event.get("kind").and_then(Value::as_str)?;
    if let Some(d) = obj.get("decision") {
        if kind != "perm" {
            return None;
        }
        let can_always = event.get("canAlways").and_then(Value::as_bool) == Some(true);
        return match d.as_str() {
            Some("allow") => Some(Answer::Allow),
            Some("deny") => Some(Answer::Deny),
            Some("allow_always") if can_always => Some(Answer::AllowAlways),
            _ => None,
        };
    }
    if let Some(a) = obj.get("answers") {
        if kind != "ask" {
            return None;
        }
        let answers = a.as_object()?;
        let questions = event.get("questions").and_then(Value::as_array)?;
        if questions.is_empty() || answers.len() != questions.len() {
            return None;
        }
        for q in questions {
            let text = q.get("question").and_then(Value::as_str)?;
            let label = answers.get(text).and_then(Value::as_str)?;
            let options = q.get("options").and_then(Value::as_array)?;
            if !options.iter().any(|o| o.as_str() == Some(label)) {
                return None;
            }
        }
        return Some(Answer::Answers(answers.clone()));
    }
    if let Some(r) = obj.get("reply") {
        if kind != "done" || event.get("canReply").and_then(Value::as_bool) != Some(true) {
            return None;
        }
        let t = r.as_str()?.trim();
        let n = t.chars().count();
        if n == 0 || n > REPLY_MAX || t.chars().any(char::is_control) {
            return None;
        }
        return Some(Answer::Reply(t.to_string()));
    }
    if obj.get("dismiss") == Some(&Value::Bool(true)) && kind == "done" {
        return Some(Answer::Dismiss);
    }
    None
}

fn permission_output(decision: Value) -> Value {
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PermissionRequest",
            "decision": decision
        }
    })
}

/// Sugerencias reducidas a reglas `addRules` de tipo allow, limitadas a la
/// sesión. Se descartan `setMode`, directorios y cualquier otro tipo: desde el
/// reloj no se cambia el modo de permisos ni se amplía el acceso a carpetas.
fn session_allow_rules(input: &Value) -> Vec<Value> {
    let Some(sugg) = input.get("permission_suggestions").and_then(Value::as_array) else {
        return Vec::new();
    };
    sugg.iter()
        .filter_map(Value::as_object)
        .filter(|m| m.get("type").and_then(Value::as_str) == Some("addRules"))
        .filter(|m| m.get("behavior").and_then(Value::as_str) == Some("allow"))
        .filter(|m| m.get("rules").is_some_and(Value::is_array))
        .map(|m| {
            let mut m = m.clone();
            m.insert("destination".into(), Value::from("session"));
            Value::Object(m)
        })
        .collect()
}

/// Salida del hook para una respuesta válida. `None`: sin salida.
fn build_output(answer: &Answer, input: &Value) -> Option<Value> {
    let decision = match answer {
        Answer::Allow => json!({"behavior": "allow"}),
        Answer::Deny => json!({"behavior": "deny", "message": DENY_MESSAGE}),
        Answer::AllowAlways => {
            let updated = session_allow_rules(input);
            if updated.is_empty() {
                return None;
            }
            json!({"behavior": "allow", "updatedPermissions": updated})
        }
        Answer::Answers(a) => {
            let mut ti = input.get("tool_input")?.as_object()?.clone();
            ti.insert("answers".into(), Value::Object(a.clone()));
            json!({"behavior": "allow", "updatedInput": ti})
        }
        Answer::Dismiss | Answer::Reply(_) => return None,
    };
    Some(permission_output(decision))
}

// ------------------------------------------------------------ eventos

/// Nombre de la carpeta de `cwd` (nunca la ruta completa).
pub fn project_name(cwd: &str) -> String {
    let trimmed = cwd.trim_end_matches(['/', '\\']);
    clip(trimmed.rsplit(['/', '\\']).next().unwrap_or(""), NAME_MAX)
}

/// `summary` de un evento `perm` (§9.1).
pub fn perm_summary(tool: &str, tool_input: &Value) -> String {
    let field = match tool {
        "Bash" => Some("command"),
        "Edit" | "Write" | "MultiEdit" | "Read" => Some("file_path"),
        "WebFetch" => Some("url"),
        _ => None,
    };
    let s = field
        .and_then(|f| tool_input.get(f))
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| serde_json::to_string(tool_input).unwrap_or_default());
    clip(&s, SUMMARY_MAX)
}

/// Preguntas de `AskUserQuestion` en formato de evento. `None` si alguna es
/// de opción múltiple, no tiene opciones o no cumple los límites.
fn ask_questions(tool_input: &Value) -> Option<Vec<Value>> {
    let qs = tool_input.get("questions")?.as_array()?;
    if qs.is_empty() || qs.len() > MAX_QUESTIONS {
        return None;
    }
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(qs.len());
    for q in qs {
        match q.get("multiSelect") {
            None | Some(Value::Bool(false)) | Some(Value::Null) => {}
            _ => return None,
        }
        let question = q.get("question")?.as_str()?;
        if question.trim().is_empty()
            || question.chars().count() > QUESTION_MAX
            || !seen.insert(question)
        {
            return None;
        }
        let header = match q.get("header") {
            None | Some(Value::Null) => "",
            Some(h) => h.as_str()?,
        };
        let opts = q.get("options")?.as_array()?;
        if opts.is_empty() || opts.len() > MAX_OPTIONS {
            return None;
        }
        let mut labels = Vec::with_capacity(opts.len());
        for o in opts {
            let label = o.get("label")?.as_str()?;
            if label.is_empty() || label.chars().count() > LABEL_MAX {
                return None;
            }
            labels.push(Value::from(label));
        }
        out.push(json!({
            "question": question,
            "header": clip(header, NAME_MAX),
            "options": labels,
        }));
    }
    Some(out)
}

fn base_event(id: &str, kind: &str, ts: u64, input: &Value) -> Map<String, Value> {
    let cwd = input.get("cwd").and_then(Value::as_str).unwrap_or("");
    let mut m = Map::new();
    m.insert("v".into(), Value::from(1));
    m.insert("id".into(), Value::from(id));
    m.insert("kind".into(), Value::from(kind));
    m.insert("ts".into(), Value::from(ts));
    m.insert("project".into(), Value::from(project_name(cwd)));
    m
}

/// Borra el evento y su respuesta al salir, pase lo que pase. Con `keep`,
/// en vez de borrar el evento lo deja con ese contenido (un `done` que ya no
/// espera respuesta sigue visible como aviso).
struct PendingGuard {
    event: PathBuf,
    answer: PathBuf,
    keep: Option<Vec<u8>>,
}

impl Drop for PendingGuard {
    fn drop(&mut self) {
        remove(&self.answer);
        match &self.keep {
            Some(data) if self.event.exists() => {
                let _ = write_atomic(&self.event, data);
            }
            _ => remove(&self.event),
        }
    }
}

// ------------------------------------------------------------ parar (§11.2)

/// ¿Hay una petición de «Parar» vigente? No la consume.
pub fn stop_pending(paths: &TowPaths, now: u64) -> bool {
    let Ok(Some(raw)) = read_limited(&paths.stop, 1024) else {
        return false;
    };
    let ts = serde_json::from_slice::<Value>(&raw)
        .ok()
        .and_then(|v| v.get("ts").and_then(Value::as_u64));
    matches!(ts, Some(ts) if ts <= now + 60 && now.saturating_sub(ts) <= STOP_TTL_SECS)
}

/// Consume la petición de «Parar»: la borra siempre y dice si estaba vigente.
fn take_stop(paths: &TowPaths, now: u64) -> bool {
    let pending = stop_pending(paths, now);
    remove(&paths.stop);
    pending
}

/// `POST /v1/stop`: deja la petición para el siguiente hook.
pub fn request_stop(paths: &TowPaths, now: u64) -> io::Result<()> {
    write_atomic(&paths.stop, json!({"ts": now}).to_string().as_bytes())
}

fn stop_output_pretool() -> Value {
    json!({"continue": false, "stopReason": STOP_REASON})
}

fn stop_output_permission() -> Value {
    permission_output(json!({"behavior": "deny", "message": STOP_REASON, "interrupt": true}))
}

fn away_active(paths: &TowPaths) -> Option<share::ShareConfig> {
    let cfg = share::load(&paths.share);
    (cfg.enabled && cfg.away && !cfg.token.is_empty()).then_some(cfg)
}

fn permission_request(input: &Value, paths: &TowPaths, env: &dyn HookEnv) -> Option<Value> {
    let cfg = away_active(paths)?;
    let tool = input.get("tool_name")?.as_str()?;
    let tool_input = input.get("tool_input")?;
    if !tool_input.is_object() || tool == "ExitPlanMode" {
        return None;
    }
    let questions = if tool == "AskUserQuestion" {
        Some(ask_questions(tool_input)?)
    } else {
        None
    };
    if !env.server_up(cfg.port) {
        return None; // TOW cerrado: nadie puede contestar
    }

    let now = env.now_ms() / 1000;
    let dir = &paths.pending;
    cleanup(dir, now);
    let id = new_id()?;
    let mut ev = base_event(&id, if questions.is_some() { "ask" } else { "perm" }, now, input);
    match questions {
        Some(q) => {
            ev.insert("questions".into(), Value::Array(q));
        }
        None => {
            let can_always = !session_allow_rules(input).is_empty();
            ev.insert("tool".into(), Value::from(clip(tool, NAME_MAX)));
            ev.insert("summary".into(), Value::from(perm_summary(tool, tool_input)));
            ev.insert("canAlways".into(), Value::from(can_always));
        }
    }
    let event = Value::Object(ev);

    let guard = PendingGuard {
        event: event_path(dir, &id),
        answer: answer_path(dir, &id),
        keep: None,
    };
    let data = serde_json::to_vec(&event).ok()?;
    write_atomic(&guard.event, &data).ok()?;

    let deadline = env
        .now_ms()
        .saturating_add(u64::from(cfg.away_timeout_sec) * 1000);
    let mut n: u32 = 0;
    loop {
        match read_limited(&guard.answer, MAX_ANSWER_BYTES) {
            Ok(Some(raw)) => {
                let ans: Value = serde_json::from_slice(&raw).ok()?;
                let answer = validate_answer(&event, &ans)?;
                return build_output(&answer, input);
            }
            Ok(None) => {}
            Err(_) => return None,
        }
        // Evento retirado (p. ej. limpieza) o modo Fuera desactivado: diálogo normal.
        if !guard.event.exists() {
            return None;
        }
        n = n.wrapping_add(1);
        if n.is_multiple_of(CONFIG_EVERY) && away_active(paths).is_none() {
            return None;
        }
        if env.now_ms() >= deadline {
            return None;
        }
        env.sleep(POLL);
    }
}

/// `Stop` (§9.1 y §11.1). En modo Fuera deja un `done` con `canReply` y
/// espera hasta `awayTimeoutSec` por si el reloj manda una orden; con ella,
/// Claude sigue (`decision:block`). Sin respuesta, el aviso queda como `done`
/// normal. Si había una petición de «Parar», no espera.
fn stop(input: &Value, paths: &TowPaths, env: &dyn HookEnv, stopped: bool) -> Option<Value> {
    let cfg = away_active(paths)?;
    let id = new_id()?;
    let now = env.now_ms() / 1000;
    let dir = &paths.pending;
    let msg = input
        .get("last_assistant_message")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut ev = base_event(&id, "done", now, input);
    ev.insert("summary".into(), Value::from(one_line(msg, DONE_SUMMARY_MAX)));
    let plain = serde_json::to_vec(&Value::Object(ev.clone())).ok()?;
    if stopped || !env.server_up(cfg.port) {
        let _ = write_atomic(&event_path(dir, &id), &plain);
        cleanup(dir, now);
        return None;
    }
    ev.insert("canReply".into(), Value::Bool(true));
    let event = Value::Object(ev);
    let mut guard = PendingGuard {
        event: event_path(dir, &id),
        answer: answer_path(dir, &id),
        keep: Some(plain),
    };
    write_atomic(&guard.event, &serde_json::to_vec(&event).ok()?).ok()?;
    cleanup(dir, now);

    let deadline = env
        .now_ms()
        .saturating_add(u64::from(cfg.away_timeout_sec) * 1000);
    let mut n: u32 = 0;
    loop {
        match read_limited(&guard.answer, MAX_ANSWER_BYTES) {
            Ok(Some(raw)) => {
                let ans: Value = serde_json::from_slice(&raw).ok()?;
                if let Some(Answer::Reply(t)) = validate_answer(&event, &ans) {
                    guard.keep = None;
                    return Some(json!({"decision": "block", "reason": format!("{REPLY_PREFIX}{t}")}));
                }
                return None;
            }
            Ok(None) => {}
            Err(_) => return None,
        }
        // Descartado desde el reloj: se borra y ya no se muestra.
        if !guard.event.exists() {
            guard.keep = None;
            return None;
        }
        n = n.wrapping_add(1);
        if n.is_multiple_of(CONFIG_EVERY)
            && (away_active(paths).is_none() || stop_pending(paths, env.now_ms() / 1000))
        {
            return None;
        }
        if env.now_ms() >= deadline {
            return None;
        }
        env.sleep(POLL);
    }
}

fn read_input(stdin: impl Read) -> io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    stdin.take(MAX_STDIN + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_STDIN {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "stdin demasiado grande"));
    }
    Ok(buf)
}

/// Punto de entrada de `tow.exe --hook`.
pub fn run_hook(stdin: impl Read, stdout: impl Write, paths: &TowPaths) {
    run_hook_with(stdin, stdout, paths, &RealEnv)
}

/// Como `run_hook`, con entorno inyectable. Solo escribe en `stdout` el
/// objeto JSON de la decisión, sin nada más.
pub fn run_hook_with(stdin: impl Read, mut stdout: impl Write, paths: &TowPaths, env: &dyn HookEnv) {
    let Ok(raw) = read_input(stdin) else { return };
    // Comprobación barata antes de parsear: sin compartir activado, nada.
    if !share::load(&paths.share).enabled {
        return;
    }
    let Ok(input) = serde_json::from_slice::<Value>(&raw) else {
        return;
    };
    let event = input.get("hook_event_name").and_then(Value::as_str);
    let now = env.now_ms() / 1000;
    // «Parar» desde el reloj (§11.2): lo atiende el primer hook que puede
    // cortar a Claude (`PreToolUse` o `PermissionRequest`).
    let stopped = match event {
        Some("PreToolUse" | "PermissionRequest" | "Stop") => take_stop(paths, now),
        Some("UserPromptSubmit") => {
            remove(&paths.stop); // nueva orden del usuario: la petición vieja sobra
            false
        }
        _ => false,
    };
    if stopped && event != Some("Stop") {
        let cwd = input.get("cwd").and_then(Value::as_str).unwrap_or("");
        let _ = activity::write_activity(paths, "idle", STOP_REASON, &project_name(cwd), now);
    } else {
        record_activity(event, &input, paths, env);
    }
    let out = match event {
        Some("PreToolUse") if stopped => Some(stop_output_pretool()),
        Some("PermissionRequest") if stopped => Some(stop_output_permission()),
        Some("PermissionRequest") => permission_request(&input, paths, env),
        Some("Stop") => stop(&input, paths, env, stopped),
        // El resto (actividad) nunca produce salida.
        _ => None,
    };
    if let Some(out) = out {
        if let Ok(bytes) = serde_json::to_vec(&out) {
            let _ = stdout.write_all(&bytes);
            let _ = stdout.flush();
        }
    }
}

/// §10.1: actualiza `activity.json` (solo con `share.enabled`, ya
/// comprobado). Los errores se ignoran.
fn record_activity(event: Option<&str>, input: &Value, paths: &TowPaths, env: &dyn HookEnv) {
    let (mood, label) = match event {
        Some("SessionStart") => ("idle", "Sesión iniciada".to_string()),
        Some("UserPromptSubmit") => ("think", "Pensando".to_string()),
        Some("PermissionRequest") => ("ask", "Esperando respuesta".to_string()),
        Some("Stop") => {
            let msg = input
                .get("last_assistant_message")
                .and_then(Value::as_str)
                .unwrap_or("");
            ("done", one_line(msg, activity::DONE_LABEL_MAX))
        }
        Some("PreToolUse") => {
            let Some(tool) = input.get("tool_name").and_then(Value::as_str) else {
                return;
            };
            let empty = Value::Null;
            activity::classify(tool, input.get("tool_input").unwrap_or(&empty))
        }
        _ => return,
    };
    let cwd = input.get("cwd").and_then(Value::as_str).unwrap_or("");
    let _ = activity::write_activity(paths, mood, &label, &project_name(cwd), env.now_ms() / 1000);
}

/// Para depurar: ¿qué ids hay en la cola? (solo tests)
#[cfg(test)]
fn ids_in(dir: &Path) -> Vec<String> {
    let mut v = scan(dir).0;
    v.sort();
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::share::ShareConfig;
    use crate::testutil::TempDir;
    use std::cell::{Cell, RefCell};

    /// Reloj falso: `sleep` avanza el tiempo y ejecuta `on_sleep` (que puede
    /// contestar al evento como lo haría el servidor).
    struct FakeEnv {
        now: Cell<u64>,
        up: bool,
        sleeps: Cell<u32>,
        on_sleep: RefCell<Box<dyn FnMut(u32)>>,
    }

    impl FakeEnv {
        fn new(on_sleep: impl FnMut(u32) + 'static) -> Self {
            FakeEnv {
                now: Cell::new(1_800_000_000_000),
                up: true,
                sleeps: Cell::new(0),
                on_sleep: RefCell::new(Box::new(on_sleep)),
            }
        }
    }

    impl HookEnv for FakeEnv {
        fn now_ms(&self) -> u64 {
            self.now.get()
        }
        fn sleep(&self, d: Duration) {
            self.now.set(self.now.get() + d.as_millis() as u64);
            let n = self.sleeps.get() + 1;
            self.sleeps.set(n);
            (self.on_sleep.borrow_mut())(n);
        }
        fn server_up(&self, _port: u16) -> bool {
            self.up
        }
    }

    fn setup(away: bool) -> (TempDir, TowPaths) {
        let d = TempDir::new();
        let p = TowPaths::in_dir(d.path());
        let cfg = ShareConfig {
            enabled: true,
            token: "ABCD2345".into(),
            away,
            ..ShareConfig::default()
        };
        share::save(&p.share, &cfg).unwrap();
        (d, p)
    }

    fn only_event(dir: &Path) -> Value {
        let ids = ids_in(dir);
        assert_eq!(ids.len(), 1, "{ids:?}");
        read_event(dir, &ids[0]).unwrap()
    }

    /// Ejecuta el hook; en el primer `sleep` comprueba el evento con `check`
    /// y contesta con `answer(id)` (si lo hay).
    fn run_answering(
        paths: &TowPaths,
        input: &Value,
        answer: impl Fn(&str) -> Option<Value> + 'static,
        check: impl Fn(&Value) + 'static,
    ) -> String {
        let dir = paths.pending.clone();
        let env = FakeEnv::new(move |n| {
            if n == 1 {
                let ev = only_event(&dir);
                check(&ev);
                let id = ev["id"].as_str().unwrap().to_string();
                if let Some(a) = answer(&id) {
                    write_atomic(&answer_path(&dir, &id), a.to_string().as_bytes()).unwrap();
                }
            }
        });
        let mut out = Vec::new();
        run_hook_with(input.to_string().as_bytes(), &mut out, paths, &env);
        // Al terminar no queda nada en la cola.
        assert!(ids_in(&paths.pending).is_empty());
        assert!(scan(&paths.pending).1.is_empty());
        String::from_utf8(out).unwrap()
    }

    fn bash_input() -> Value {
        json!({
            "session_id": "s",
            "cwd": "C:\\Users\\yo\\proyectos\\mi-app",
            "hook_event_name": "PermissionRequest",
            "tool_name": "Bash",
            "tool_input": {"command": "rm -rf node_modules", "description": "x"},
            "permission_suggestions": [
                {"type": "addRules", "rules": [{"toolName": "Bash", "ruleContent": "rm -rf node_modules"}],
                 "behavior": "allow", "destination": "localSettings"}
            ]
        })
    }

    fn ask_input() -> Value {
        json!({
            "cwd": "/home/yo/web",
            "hook_event_name": "PermissionRequest",
            "tool_name": "AskUserQuestion",
            "tool_input": {"questions": [
                {"question": "¿Qué framework?", "header": "Framework", "multiSelect": false,
                 "options": [{"label": "React", "description": "a"}, {"label": "Vue", "description": "b"}]},
                {"question": "¿Tests?", "header": "Tests",
                 "options": [{"label": "Sí"}, {"label": "No"}]}
            ]}
        })
    }

    fn decide(d: &'static str) -> impl Fn(&str) -> Option<Value> {
        move |id| Some(json!({"id": id, "decision": d}))
    }

    #[test]
    fn allow_exact_output() {
        let (_d, p) = setup(true);
        let out = run_answering(&p, &bash_input(), decide("allow"), |ev| {
            assert_eq!(ev["kind"], "perm");
            assert_eq!(ev["tool"], "Bash");
            assert_eq!(ev["summary"], "rm -rf node_modules");
            assert_eq!(ev["canAlways"], true);
            assert_eq!(ev["project"], "mi-app");
            assert!(is_valid_id(ev["id"].as_str().unwrap()));
        });
        assert_eq!(
            out,
            r#"{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}}"#
        );
    }

    #[test]
    fn deny_exact_output() {
        let (_d, p) = setup(true);
        let out = run_answering(&p, &bash_input(), decide("deny"), |_| {});
        assert_eq!(
            out,
            r#"{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"deny","message":"Denegado desde el reloj."}}}"#
        );
    }

    #[test]
    fn allow_always_session_destination() {
        let (_d, p) = setup(true);
        let out = run_answering(&p, &bash_input(), decide("allow_always"), |_| {});
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            v,
            json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": {
                "behavior": "allow",
                "updatedPermissions": [{"type": "addRules",
                    "rules": [{"toolName": "Bash", "ruleContent": "rm -rf node_modules"}],
                    "behavior": "allow", "destination": "session"}]
            }}})
        );
    }

    #[test]
    fn allow_always_drops_set_mode_and_directories() {
        let input = json!({"permission_suggestions": [
            {"type": "setMode", "mode": "bypassPermissions", "destination": "localSettings"},
            {"type": "addDirectories", "directories": ["C:/"], "destination": "localSettings"},
            {"type": "addRules", "rules": [{"toolName": "Bash"}], "behavior": "deny", "destination": "localSettings"},
            {"type": "addRules", "rules": [{"toolName": "Bash", "ruleContent": "npm test"}], "behavior": "allow", "destination": "localSettings"}
        ]});
        let r = session_allow_rules(&input);
        assert_eq!(r, vec![json!({"type": "addRules", "rules": [{"toolName": "Bash", "ruleContent": "npm test"}], "behavior": "allow", "destination": "session"})]);
        assert!(session_allow_rules(&json!({"permission_suggestions": [{"type": "setMode", "mode": "auto"}]})).is_empty());
    }

    #[test]
    fn allow_always_without_suggestions_is_rejected() {
        let (_d, p) = setup(true);
        let mut input = bash_input();
        input["permission_suggestions"] = json!([]);
        let out = run_answering(&p, &input, decide("allow_always"), |ev| {
            assert_eq!(ev["canAlways"], false);
        });
        assert_eq!(out, "");
    }

    #[test]
    fn invalid_answers_give_no_output() {
        type Responder = Box<dyn Fn(&str) -> Option<Value>>;
        let bad: Vec<Responder> = vec![
            Box::new(|id| Some(json!({"id": id, "decision": "ALLOW"}))),
            Box::new(|id| Some(json!({"id": id, "decision": "allow", "extra": 1}))),
            Box::new(|_| Some(json!({"id": "000000000000", "decision": "allow"}))),
            Box::new(|id| Some(json!({"id": id, "answers": {"x": "y"}}))),
            Box::new(|id| Some(json!({"id": id, "dismiss": true}))),
            Box::new(|id| Some(json!([id, "allow"]))),
        ];
        for b in bad {
            let (_d, p) = setup(true);
            assert_eq!(run_answering(&p, &bash_input(), b, |_| {}), "");
        }
        // JSON roto
        let (_d, p) = setup(true);
        let dir = p.pending.clone();
        let env = FakeEnv::new(move |_| {
            let id = ids_in(&dir).pop().unwrap();
            fs::write(answer_path(&dir, &id), b"{\"id\":").unwrap();
        });
        let mut out = Vec::new();
        run_hook_with(bash_input().to_string().as_bytes(), &mut out, &p, &env);
        assert!(out.is_empty());
    }

    #[test]
    fn ask_answers_update_input() {
        let (_d, p) = setup(true);
        let out = run_answering(
            &p,
            &ask_input(),
            |id| Some(json!({"id": id, "answers": {"¿Qué framework?": "Vue", "¿Tests?": "No"}})),
            |ev| {
                assert_eq!(ev["kind"], "ask");
                assert_eq!(ev["project"], "web");
                assert_eq!(
                    ev["questions"],
                    json!([
                        {"question": "¿Qué framework?", "header": "Framework", "options": ["React", "Vue"]},
                        {"question": "¿Tests?", "header": "Tests", "options": ["Sí", "No"]}
                    ])
                );
                assert!(ev.get("tool").is_none() && ev.get("canAlways").is_none());
            },
        );
        let v: Value = serde_json::from_str(&out).unwrap();
        let mut expected_input = ask_input()["tool_input"].clone();
        expected_input["answers"] = json!({"¿Qué framework?": "Vue", "¿Tests?": "No"});
        assert_eq!(
            v,
            json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest",
                "decision": {"behavior": "allow", "updatedInput": expected_input}}})
        );
    }

    #[test]
    fn ask_invalid_label_or_missing_question_no_output() {
        for answers in [
            json!({"¿Qué framework?": "Angular", "¿Tests?": "No"}),
            json!({"¿Qué framework?": "Vue"}),
            json!({"¿Qué framework?": "Vue", "¿Tests?": "No", "otra": "x"}),
            json!({"¿Qué framework?": "Vue", "¿Tests?": 1}),
        ] {
            let (_d, p) = setup(true);
            let a = answers.clone();
            let out = run_answering(&p, &ask_input(), move |id| Some(json!({"id": id, "answers": a})), |_| {});
            assert_eq!(out, "", "{answers}");
        }
        // decision sobre un ask: inválido
        let (_d, p) = setup(true);
        assert_eq!(run_answering(&p, &ask_input(), decide("allow"), |_| {}), "");
    }

    #[test]
    fn ask_multiselect_or_no_options_ignored() {
        for mutate in [
            |v: &mut Value| v["tool_input"]["questions"][1]["multiSelect"] = json!(true),
            |v: &mut Value| v["tool_input"]["questions"][0]["options"] = json!([]),
            |v: &mut Value| v["tool_input"]["questions"] = json!([]),
            |v: &mut Value| v["tool_input"]["questions"][0]["multiSelect"] = json!("no"),
        ] {
            let (_d, p) = setup(true);
            let mut input = ask_input();
            mutate(&mut input);
            let env = FakeEnv::new(|_| panic!("no debe esperar"));
            let mut out = Vec::new();
            run_hook_with(input.to_string().as_bytes(), &mut out, &p, &env);
            assert!(out.is_empty());
            assert!(ids_in(&p.pending).is_empty());
        }
    }

    #[test]
    fn exit_plan_mode_ignored() {
        let (_d, p) = setup(true);
        let input = json!({"hook_event_name": "PermissionRequest", "tool_name": "ExitPlanMode",
            "tool_input": {"plan": "x"}, "cwd": "/a"});
        let env = FakeEnv::new(|_| panic!("no debe esperar"));
        let mut out = Vec::new();
        run_hook_with(input.to_string().as_bytes(), &mut out, &p, &env);
        assert!(out.is_empty());
        assert!(ids_in(&p.pending).is_empty());
    }

    #[test]
    fn timeout_no_output() {
        let (_d, p) = setup(true);
        let dir = p.pending.clone();
        let env = FakeEnv::new(move |n| {
            if n == 1 {
                assert_eq!(ids_in(&dir).len(), 1);
            }
        });
        let mut out = Vec::new();
        run_hook_with(bash_input().to_string().as_bytes(), &mut out, &p, &env);
        assert!(out.is_empty());
        // 120 s / 300 ms = 400 esperas
        assert_eq!(env.sleeps.get(), 400);
        assert!(ids_in(&p.pending).is_empty());
    }

    #[test]
    fn away_off_no_output_and_no_pending() {
        let (_d, p) = setup(false);
        let env = FakeEnv::new(|_| panic!("no debe esperar"));
        let mut out = Vec::new();
        run_hook_with(bash_input().to_string().as_bytes(), &mut out, &p, &env);
        assert!(out.is_empty());
        assert!(!p.pending.exists());
        // compartir desactivado (aunque away=true): igual
        let mut cfg = share::load(&p.share);
        cfg.away = true;
        cfg.enabled = false;
        share::save(&p.share, &cfg).unwrap();
        run_hook_with(bash_input().to_string().as_bytes(), &mut out, &p, &env);
        let stop_in = json!({"hook_event_name": "Stop", "cwd": "/a", "last_assistant_message": "x"});
        run_hook_with(stop_in.to_string().as_bytes(), &mut out, &p, &env);
        assert!(out.is_empty());
        assert!(!p.pending.exists());
    }

    #[test]
    fn server_down_no_wait() {
        let (_d, p) = setup(true);
        let mut env = FakeEnv::new(|_| panic!("no debe esperar"));
        env.up = false;
        let mut out = Vec::new();
        run_hook_with(bash_input().to_string().as_bytes(), &mut out, &p, &env);
        assert!(out.is_empty());
        assert!(ids_in(&p.pending).is_empty());
    }

    #[test]
    fn away_disabled_while_waiting_stops() {
        let (_d, p) = setup(true);
        let share_path = p.share.clone();
        let env = FakeEnv::new(move |n| {
            if n == 1 {
                let mut c = share::load(&share_path);
                c.away = false;
                share::save(&share_path, &c).unwrap();
            }
        });
        let mut out = Vec::new();
        run_hook_with(bash_input().to_string().as_bytes(), &mut out, &p, &env);
        assert!(out.is_empty());
        assert!(env.sleeps.get() <= CONFIG_EVERY);
        assert!(ids_in(&p.pending).is_empty());
    }

    #[test]
    fn garbage_input_no_output() {
        let (_d, p) = setup(true);
        let env = FakeEnv::new(|_| panic!("no debe esperar"));
        for raw in [
            &b"no json"[..],
            b"{}",
            b"[]",
            br#"{"hook_event_name":"PermissionRequest"}"#,
            br#"{"hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":"x"}"#,
            br#"{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{}}"#,
        ] {
            let mut out = Vec::new();
            run_hook_with(raw, &mut out, &p, &env);
            assert!(out.is_empty());
        }
        let big = vec![b' '; (MAX_STDIN + 10) as usize];
        let mut out = Vec::new();
        run_hook_with(&big[..], &mut out, &p, &env);
        assert!(out.is_empty());
    }

    #[test]
    fn summaries_and_project() {
        assert_eq!(perm_summary("Edit", &json!({"file_path": "C:/a/b.rs", "old_string": "x"})), "C:/a/b.rs");
        assert_eq!(perm_summary("Read", &json!({"file_path": "/x"})), "/x");
        assert_eq!(perm_summary("WebFetch", &json!({"url": "https://e.com", "prompt": "p"})), "https://e.com");
        assert_eq!(perm_summary("mcp__x__y", &json!({"a": 1, "b": "c"})), r#"{"a":1,"b":"c"}"#);
        assert_eq!(perm_summary("Bash", &json!({"cmd": 1})), r#"{"cmd":1}"#);
        let long = "é".repeat(2500);
        let s = perm_summary("Bash", &json!({"command": long}));
        assert_eq!(s.chars().count(), 2000);
        assert!(s.ends_with('…'));
        assert_eq!(project_name("C:\\Users\\yo\\proyectos\\mi-app"), "mi-app");
        assert_eq!(project_name("/home/yo/web/"), "web");
        assert_eq!(project_name("C:/a/b\\c"), "c");
        assert_eq!(project_name("solo"), "solo");
        assert_eq!(project_name(""), "");
    }

    // ------------------------------------------------------------ §10.1 actividad

    fn activity_of(p: &TowPaths) -> Option<Value> {
        serde_json::from_slice(&fs::read(&p.activity).ok()?).ok()
    }

    fn run_silent(p: &TowPaths, input: Value) {
        let env = FakeEnv::new(|_| panic!("la actividad no espera"));
        let mut out = Vec::new();
        run_hook_with(input.to_string().as_bytes(), &mut out, p, &env);
        assert!(out.is_empty(), "{}", String::from_utf8_lossy(&out));
        assert!(!p.pending.exists() || ids_in(&p.pending).is_empty());
    }

    #[test]
    fn activity_events_write_without_away_and_no_output() {
        let (_d, p) = setup(false);
        let cwd = "C:\\u\\proj";
        run_silent(&p, json!({"hook_event_name":"SessionStart","cwd":cwd}));
        let a = activity_of(&p).unwrap();
        assert_eq!((a["mood"].as_str(), a["project"].as_str(), a["v"].as_u64()), (Some("idle"), Some("proj"), Some(1)));
        assert_eq!(a["ts"], 1_800_000_000u64);
        run_silent(&p, json!({"hook_event_name":"UserPromptSubmit","cwd":cwd,"prompt":"MI PROMPT SECRETO"}));
        let a = activity_of(&p).unwrap();
        assert_eq!((a["mood"].as_str(), a["label"].as_str()), (Some("think"), Some("Pensando")));
        assert!(!a.to_string().contains("SECRETO"));
        run_silent(&p, json!({"hook_event_name":"PreToolUse","cwd":cwd,"tool_name":"Edit",
            "tool_input":{"file_path":"C:\\u\\proj\\src\\a.rs","new_string":"CONTENIDO"}}));
        let a = activity_of(&p).unwrap();
        assert_eq!((a["mood"].as_str(), a["label"].as_str()), (Some("type"), Some("Editando a.rs")));
        assert!(!a.to_string().contains("CONTENIDO") && !a.to_string().contains("src"));
        run_silent(&p, json!({"hook_event_name":"Stop","cwd":cwd,"last_assistant_message":format!("Listo\n{}", "z".repeat(300))}));
        let a = activity_of(&p).unwrap();
        assert_eq!(a["mood"], "done");
        assert_eq!(a["label"].as_str().unwrap().chars().count(), 120);
    }

    #[test]
    fn activity_only_when_share_enabled() {
        let d = TempDir::new();
        let p = TowPaths::in_dir(d.path());
        // sin share.json
        run_silent(&p, json!({"hook_event_name":"UserPromptSubmit","cwd":"/a"}));
        assert!(!p.activity.exists());
        // con share.json desactivado
        let cfg = ShareConfig { enabled: false, token: "ABCD2345".into(), away: true, ..ShareConfig::default() };
        share::save(&p.share, &cfg).unwrap();
        run_silent(&p, json!({"hook_event_name":"PreToolUse","cwd":"/a","tool_name":"Read","tool_input":{}}));
        run_silent(&p, json!({"hook_event_name":"Stop","cwd":"/a"}));
        assert!(!p.activity.exists());
        assert!(!p.pending.exists());
    }

    #[test]
    fn pretooluse_bad_input_never_fails_or_outputs() {
        let (_d, p) = setup(true);
        run_silent(&p, json!({"hook_event_name":"PreToolUse"}));
        assert!(activity_of(&p).is_none());
        run_silent(&p, json!({"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":"x"}));
        assert_eq!(activity_of(&p).unwrap()["mood"], "run");
        // actividad ilegible/directorio ausente: sin pánico
        let mut out = Vec::new();
        run_hook_with(&b"{no json"[..], &mut out, &p, &FakeEnv::new(|_| {}));
        assert!(out.is_empty());
    }

    #[test]
    fn permission_request_marks_ask_and_keeps_flow() {
        // sin away: actividad ask y sin salida ni cola
        let (_d, p) = setup(false);
        run_silent(&p, bash_input());
        assert_eq!(activity_of(&p).unwrap()["mood"], "ask");
        // con away: mismo comportamiento de §9 (evento perm y respuesta)
        let (_d, p) = setup(true);
        let out = run_answering(&p, &bash_input(), |id| Some(json!({"id": id, "decision": "allow"})), |ev| {
            assert_eq!(ev["kind"], "perm");
        });
        assert!(out.contains("\"behavior\":\"allow\""));
        assert_eq!(activity_of(&p).unwrap()["mood"], "ask");
    }

    #[test]
    fn stop_with_away_writes_done_event_and_activity() {
        let (_d, p) = setup(true);
        run_hook_with(
            json!({"hook_event_name":"Stop","cwd":"/a/b","last_assistant_message":"ok"}).to_string().as_bytes(),
            &mut Vec::new(), &p, &FakeEnv::new(|_| {}),
        );
        assert_eq!(only_event(&p.pending)["kind"], "done");
        assert_eq!(activity_of(&p).unwrap()["label"], "ok");
    }

    #[test]
    fn stop_creates_done_and_expires() {
        let (_d, p) = setup(true);
        // TOW cerrado: nadie puede responder, así que el Stop no espera.
        let mut env = FakeEnv::new(|_| panic!("Stop no espera"));
        env.up = false;
        let input = json!({"hook_event_name": "Stop", "cwd": "/home/yo/proyecto-x",
            "last_assistant_message": format!("Hecho.\n\nResumen:\t{}", "a".repeat(400))});
        let mut out = Vec::new();
        run_hook_with(input.to_string().as_bytes(), &mut out, &p, &env);
        assert!(out.is_empty());
        let ev = only_event(&p.pending);
        assert_eq!(ev["kind"], "done");
        assert_eq!(ev["project"], "proyecto-x");
        let s = ev["summary"].as_str().unwrap();
        assert!(s.starts_with("Hecho. Resumen: aaa"));
        assert_eq!(s.chars().count(), 240);
        assert!(!s.contains('\n'));
        let now = env.now_ms() / 1000;
        assert_eq!(list_pending(&p.pending, now, 120).len(), 1);
        // Visible durante la hora; después ya no, y la limpieza lo borra.
        assert_eq!(list_pending(&p.pending, now + 3599, 120).len(), 1);
        assert!(list_pending(&p.pending, now + 3600, 120).is_empty());
        cleanup(&p.pending, now + 3599);
        assert_eq!(ids_in(&p.pending).len(), 1);
        cleanup(&p.pending, now + 3600);
        assert!(ids_in(&p.pending).is_empty());
    }

    #[test]
    fn at_most_20_done() {
        let (_d, p) = setup(true);
        let mut env = FakeEnv::new(|_| panic!("sin servidor no espera"));
        env.up = false;
        for i in 0..25 {
            env.now.set(env.now.get() + 1000);
            let input = json!({"hook_event_name": "Stop", "cwd": "/a", "last_assistant_message": format!("m{i}")});
            run_hook_with(input.to_string().as_bytes(), &mut Vec::new(), &p, &env);
        }
        let now = env.now_ms() / 1000;
        let evs = list_pending(&p.pending, now, 120);
        assert_eq!(evs.len(), MAX_DONE);
        assert_eq!(evs[0]["summary"], "m24");
        assert_eq!(evs[19]["summary"], "m5");
    }

    #[test]
    fn cleanup_removes_orphans_and_corrupt() {
        let d = TempDir::new();
        let dir = d.path();
        fs::write(dir.join("aaaaaaaaaaaa.answer.json"), b"{}").unwrap();
        fs::write(dir.join("bbbbbbbbbbbb.json"), b"no json").unwrap();
        fs::write(dir.join("otro.txt"), b"x").unwrap();
        cleanup(dir, 1_800_000_000);
        assert!(!dir.join("aaaaaaaaaaaa.answer.json").exists());
        assert!(!dir.join("bbbbbbbbbbbb.json").exists());
        assert!(dir.join("otro.txt").exists());
    }

    #[test]
    fn perm_events_hidden_after_timeout() {
        let ev = json!({"v":1,"id":"aaaaaaaaaaaa","kind":"perm","ts":1000});
        assert!(is_live(&ev, 1000 + 120 + LIVE_MARGIN_SECS, 120));
        assert!(!is_live(&ev, 1000 + 121 + LIVE_MARGIN_SECS, 120));
        assert!(!is_live(&ev, 900, 120));
    }

    #[test]
    fn id_regex() {
        assert!(is_valid_id("0123456789ab"));
        for bad in ["0123456789AB", "0123456789a", "0123456789abc", "../../etc/pa", "0123456789a/", ""] {
            assert!(!is_valid_id(bad), "{bad}");
        }
        let id = new_id().unwrap();
        assert!(is_valid_id(&id), "{id}");
    }

    // ------------------------------------------------------------ §11 responder y parar

    fn stop_input() -> Value {
        json!({"hook_event_name": "Stop", "cwd": "/a/proy", "last_assistant_message": "Listo"})
    }

    fn write_answer(p: &TowPaths, ans: Value) {
        let ev = only_event(&p.pending);
        let id = ev["id"].as_str().unwrap().to_string();
        let mut a = ans.as_object().unwrap().clone();
        a.insert("id".into(), Value::from(id.clone()));
        fs::write(answer_path(&p.pending, &id), Value::Object(a).to_string()).unwrap();
    }

    #[test]
    fn done_reply_makes_claude_continue() {
        let (_d, p) = setup(true);
        let p2 = p.clone();
        let env = FakeEnv::new(move |n| {
            if n == 1 {
                let ev = only_event(&p2.pending);
                assert_eq!(ev["canReply"], true);
                write_answer(&p2, json!({"reply": "  Ejecuta los tests  "}));
            }
        });
        let mut out = Vec::new();
        run_hook_with(stop_input().to_string().as_bytes(), &mut out, &p, &env);
        let v: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(v, json!({"decision": "block",
            "reason": "Mensaje del usuario desde el reloj: Ejecuta los tests"}));
        assert!(ids_in(&p.pending).is_empty());
    }

    #[test]
    fn done_without_reply_stays_as_plain_done() {
        let (_d, p) = setup(true);
        let env = FakeEnv::new(|_| {});
        let mut out = Vec::new();
        run_hook_with(stop_input().to_string().as_bytes(), &mut out, &p, &env);
        assert!(out.is_empty());
        let ev = only_event(&p.pending);
        assert_eq!(ev["kind"], "done");
        assert!(ev.get("canReply").is_none());
        assert!(!answer_path(&p.pending, ev["id"].as_str().unwrap()).exists());
    }

    #[test]
    fn done_dismissed_while_waiting_is_removed() {
        let (_d, p) = setup(true);
        let p2 = p.clone();
        let env = FakeEnv::new(move |n| {
            if n == 2 {
                let ev = only_event(&p2.pending);
                fs::remove_file(event_path(&p2.pending, ev["id"].as_str().unwrap())).unwrap();
            }
        });
        let mut out = Vec::new();
        run_hook_with(stop_input().to_string().as_bytes(), &mut out, &p, &env);
        assert!(out.is_empty());
        assert!(ids_in(&p.pending).is_empty());
    }

    #[test]
    fn reply_validation() {
        let ev = json!({"id": "aaaaaaaaaaaa", "kind": "done", "canReply": true});
        let ok = |r: Value| validate_answer(&ev, &json!({"id": "aaaaaaaaaaaa", "reply": r}));
        assert_eq!(ok(json!("Continúa")), Some(Answer::Reply("Continúa".into())));
        assert_eq!(ok(json!("   ")), None);
        assert_eq!(ok(json!("a\nb")), None);
        assert_eq!(ok(json!("x".repeat(REPLY_MAX + 1))), None);
        assert_eq!(ok(json!(5)), None);
        let plain = json!({"id": "aaaaaaaaaaaa", "kind": "done"});
        assert_eq!(validate_answer(&plain, &json!({"id": "aaaaaaaaaaaa", "reply": "x"})), None);
        let perm = json!({"id": "aaaaaaaaaaaa", "kind": "perm"});
        assert_eq!(validate_answer(&perm, &json!({"id": "aaaaaaaaaaaa", "reply": "x"})), None);
    }

    #[test]
    fn stop_request_cuts_next_tool_once() {
        let (_d, p) = setup(false); // funciona también sin modo Fuera
        let env = FakeEnv::new(|_| panic!("no espera"));
        request_stop(&p, env.now_ms() / 1000).unwrap();
        assert!(stop_pending(&p, env.now_ms() / 1000));
        let input = json!({"hook_event_name": "PreToolUse", "cwd": "/a/proy",
            "tool_name": "Bash", "tool_input": {"command": "ls"}});
        let mut out = Vec::new();
        run_hook_with(input.to_string().as_bytes(), &mut out, &p, &env);
        let v: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(v, json!({"continue": false, "stopReason": STOP_REASON}));
        assert!(!p.stop.exists());
        assert_eq!(activity_of(&p).unwrap()["mood"], "idle");
        // La siguiente herramienta ya no se corta.
        let mut out = Vec::new();
        run_hook_with(input.to_string().as_bytes(), &mut out, &p, &env);
        assert!(out.is_empty());
    }

    #[test]
    fn stop_request_denies_permission_with_interrupt() {
        let (_d, p) = setup(true);
        let env = FakeEnv::new(|_| panic!("no espera"));
        request_stop(&p, env.now_ms() / 1000).unwrap();
        let input = json!({"hook_event_name": "PermissionRequest", "cwd": "/a",
            "tool_name": "Bash", "tool_input": {"command": "rm x"}});
        let mut out = Vec::new();
        run_hook_with(input.to_string().as_bytes(), &mut out, &p, &env);
        let v: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(v["hookSpecificOutput"]["decision"]["behavior"], "deny");
        assert_eq!(v["hookSpecificOutput"]["decision"]["interrupt"], true);
        assert!(ids_in(&p.pending).is_empty());
    }

    #[test]
    fn stale_or_cleared_stop_request_is_ignored() {
        let (_d, p) = setup(false);
        let env = FakeEnv::new(|_| {});
        let now = env.now_ms() / 1000;
        request_stop(&p, now - STOP_TTL_SECS - 1).unwrap();
        assert!(!stop_pending(&p, now));
        let pre = json!({"hook_event_name": "PreToolUse", "cwd": "/a",
            "tool_name": "Read", "tool_input": {"file_path": "/a/x"}});
        let mut out = Vec::new();
        run_hook_with(pre.to_string().as_bytes(), &mut out, &p, &env);
        assert!(out.is_empty());
        // Un prompt nuevo del usuario anula la petición.
        request_stop(&p, now).unwrap();
        let ups = json!({"hook_event_name": "UserPromptSubmit", "cwd": "/a", "prompt": "hola"});
        run_hook_with(ups.to_string().as_bytes(), &mut Vec::new(), &p, &env);
        assert!(!p.stop.exists());
    }

    #[test]
    fn stop_hook_after_stop_request_does_not_wait() {
        let (_d, p) = setup(true);
        let env = FakeEnv::new(|_| panic!("no espera"));
        request_stop(&p, env.now_ms() / 1000).unwrap();
        let mut out = Vec::new();
        run_hook_with(stop_input().to_string().as_bytes(), &mut out, &p, &env);
        assert!(out.is_empty());
        assert!(only_event(&p.pending).get("canReply").is_none());
        assert!(!p.stop.exists());
    }
}
