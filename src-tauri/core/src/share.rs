//! Compartir con el reloj: servidor HTTP mínimo en la LAN (§8, ampliado en §9.2).
//! Rutas (todas con `Authorization: Bearer <token>`):
//! - `GET /v1/usage`: `usage.json` tal cual.
//! - `GET /v1/state`: modo Fuera, uso, eventos pendientes y actividad.
//! - `POST /v1/answer`: respuesta del reloj a un evento pendiente.
//! - `POST /v1/away`: activa o desactiva el modo Fuera.
//!
//! Solo std (más `getrandom` para el token). No registra nunca token ni cuerpo.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::fsutil;
use crate::paths::TowPaths;
use crate::remote;

pub const DEFAULT_PORT: u16 = 47615;
pub const DEFAULT_AWAY_TIMEOUT: u32 = 120;
pub const MIN_AWAY_TIMEOUT: u32 = 30;
pub const MAX_AWAY_TIMEOUT: u32 = 600;
const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const TOKEN_LEN: usize = 8;
const MAX_REQUEST: usize = 8 * 1024;
const MAX_BODY: usize = 4 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_CONNS: usize = 4;
const POLL: Duration = Duration::from_millis(100);
const MAX_USAGE_BYTES: u64 = 64 * 1024;
const MAX_ACTIVITY_BYTES: u64 = 4 * 1024;
const MAX_CONFIG_BYTES: u64 = 4 * 1024;
const UNAUTHORIZED_DELAY: Duration = Duration::from_millis(300);
/// Anti fuerza bruta: `LOCK_FAILS` tokens incorrectos en `LOCK_WINDOW`
/// bloquean el servidor durante `LOCK_FOR` (todas las peticiones: 429).
const LOCK_FAILS: usize = 10;
const LOCK_WINDOW: Duration = Duration::from_secs(60);
const LOCK_FOR: Duration = Duration::from_secs(60);

fn default_away_timeout() -> u32 {
    DEFAULT_AWAY_TIMEOUT
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareConfig {
    pub v: u32,
    pub enabled: bool,
    pub port: u16,
    pub token: String,
    /// Modo «Fuera» (§9). Ausente en ficheros antiguos: falso.
    #[serde(default)]
    pub away: bool,
    /// Espera máxima del hook en segundos, acotada a 30–600.
    #[serde(default = "default_away_timeout")]
    pub away_timeout_sec: u32,
}

impl Default for ShareConfig {
    /// Desactivado, sin token (se genera al activar).
    fn default() -> Self {
        ShareConfig {
            v: 1,
            enabled: false,
            port: DEFAULT_PORT,
            token: String::new(),
            away: false,
            away_timeout_sec: DEFAULT_AWAY_TIMEOUT,
        }
    }
}

/// Acota el tiempo de espera a 30–600 s.
pub fn clamp_away_timeout(sec: u64) -> u32 {
    sec.clamp(u64::from(MIN_AWAY_TIMEOUT), u64::from(MAX_AWAY_TIMEOUT)) as u32
}

fn valid_token(t: &str) -> bool {
    t.len() == TOKEN_LEN && t.bytes().all(|b| ALPHABET.contains(&b))
}

/// Lee share.json. Si no existe, está corrupto o es inválido: desactivado.
pub fn load(path: &Path) -> ShareConfig {
    let parsed = fsutil::read_limited(path, MAX_CONFIG_BYTES)
        .ok()
        .flatten()
        .and_then(|b| serde_json::from_slice::<ShareConfig>(&b).ok());
    match parsed {
        Some(mut c) if c.port != 0 && (c.token.is_empty() || valid_token(&c.token)) => {
            c.away_timeout_sec = clamp_away_timeout(u64::from(c.away_timeout_sec));
            c
        }
        _ => ShareConfig::default(),
    }
}

pub fn save(path: &Path, cfg: &ShareConfig) -> io::Result<()> {
    let data = serde_json::to_vec_pretty(cfg).map_err(io::Error::other)?;
    fsutil::write_atomic(path, &data)
}

/// Serializa las lecturas-modificación-escritura de share.json dentro del
/// proceso (comandos de Tauri y servidor).
static CONFIG_LOCK: Mutex<()> = Mutex::new(());

/// Carga, modifica con `f` y guarda share.json de forma atómica.
pub fn update(path: &Path, f: impl FnOnce(&mut ShareConfig)) -> io::Result<ShareConfig> {
    let _g = CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = load(path);
    f(&mut cfg);
    cfg.away_timeout_sec = clamp_away_timeout(u64::from(cfg.away_timeout_sec));
    save(path, &cfg)?;
    Ok(cfg)
}

/// Token de 8 caracteres del alfabeto del contrato, con el RNG del SO.
pub fn generate_token() -> io::Result<String> {
    let mut buf = [0u8; TOKEN_LEN];
    getrandom::fill(&mut buf).map_err(|e| io::Error::other(format!("RNG del sistema: {e}")))?;
    // 256 es múltiplo de 32: `& 31` no introduce sesgo.
    Ok(buf
        .iter()
        .map(|b| ALPHABET[(*b & 31) as usize] as char)
        .collect())
}

/// IPv4 de la LAN (no loopback). Sin enviar paquetes: un `connect` UDP solo
/// elige la interfaz de salida. Lista vacía si falla.
pub fn lan_addresses() -> Vec<Ipv4Addr> {
    let probe = || -> io::Result<Ipv4Addr> {
        let s = UdpSocket::bind("0.0.0.0:0")?;
        s.connect("192.0.2.1:9")?;
        match s.local_addr()?.ip() {
            IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Ok(ip),
            _ => Err(io::Error::other("sin IPv4 de LAN")),
        }
    };
    probe().into_iter().collect()
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// ---------------------------------------------------------------- servidor

/// Aviso de cambio del modo Fuera desde el reloj (para sincronizar la bandeja).
pub type AwayCallback = Arc<dyn Fn(bool) + Send + Sync>;

/// Servidor en marcha. `stop` (o `Drop`) lo detiene y libera el puerto.
pub struct ShareHandle {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    addr: SocketAddr,
}

impl ShareHandle {
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for ShareHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[derive(Default)]
struct Lockout {
    fails: VecDeque<Instant>,
    until: Option<Instant>,
}

impl Lockout {
    fn locked(&mut self, now: Instant) -> bool {
        match self.until {
            Some(t) if now < t => true,
            Some(_) => {
                self.until = None;
                false
            }
            None => false,
        }
    }

    fn fail(&mut self, now: Instant) {
        while self
            .fails
            .front()
            .is_some_and(|t| now.duration_since(*t) >= LOCK_WINDOW)
        {
            self.fails.pop_front();
        }
        self.fails.push_back(now);
        if self.fails.len() >= LOCK_FAILS {
            self.fails.clear();
            self.until = Some(now + LOCK_FOR);
        }
    }
}

struct Ctx {
    token: String,
    paths: TowPaths,
    on_away: Option<AwayCallback>,
    lockout: Mutex<Lockout>,
}

impl Ctx {
    fn lockout(&self) -> std::sync::MutexGuard<'_, Lockout> {
        self.lockout.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Arranca en `0.0.0.0:<port>`. Error (p. ej. `AddrInUse`) si no se puede abrir.
pub fn start(
    config: &ShareConfig,
    paths: &TowPaths,
    on_away: Option<AwayCallback>,
) -> io::Result<ShareHandle> {
    start_on(
        SocketAddr::from((Ipv4Addr::UNSPECIFIED, config.port)),
        &config.token,
        paths.clone(),
        on_away,
    )
}

/// Como `start` pero en una dirección concreta (tests: loopback, puerto 0).
pub fn start_on(
    addr: SocketAddr,
    token: &str,
    paths: TowPaths,
    on_away: Option<AwayCallback>,
) -> io::Result<ShareHandle> {
    if token.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "token vacío"));
    }
    let listener = TcpListener::bind(addr)?;
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?;
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let ctx = Arc::new(Ctx {
        token: token.to_string(),
        paths,
        on_away,
        lockout: Mutex::new(Lockout::default()),
    });
    let active = Arc::new(AtomicUsize::new(0));
    let thread = thread::Builder::new()
        .name("tow-share".into())
        .spawn(move || {
            while !stop2.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if active.fetch_add(1, Ordering::SeqCst) >= MAX_CONNS {
                            active.fetch_sub(1, Ordering::SeqCst);
                            drop(stream);
                            continue;
                        }
                        let guard = ConnGuard(active.clone());
                        let ctx = ctx.clone();
                        let spawned = thread::Builder::new()
                            .name("tow-share-conn".into())
                            .spawn(move || {
                                let _guard = guard;
                                handle_conn(stream, &ctx);
                            });
                        // Si no se pudo crear el hilo, el cierre de `guard` libera el cupo.
                        drop(spawned);
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(POLL),
                    Err(_) => thread::sleep(POLL),
                }
            }
        })?;
    Ok(ShareHandle {
        stop,
        thread: Some(thread),
        addr,
    })
}

struct ConnGuard(Arc<AtomicUsize>);
impl Drop for ConnGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

struct Request {
    method: String,
    path: String,
    auth: Option<String>,
    /// `None`: sin cabecera. `Some(None)`: inválida o repetida.
    content_length: Option<Option<usize>>,
    transfer_encoding: bool,
    /// Bytes ya leídos tras la cabecera (inicio del cuerpo).
    rest: Vec<u8>,
    deadline: Instant,
}

enum Parsed {
    Ok(Request),
    TooLarge,
    Bad,
}

/// Lee hasta `\r\n\r\n` con límite de tamaño y plazo total.
fn read_request(stream: &mut TcpStream) -> Parsed {
    let deadline = Instant::now() + READ_TIMEOUT;
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            return parse_head(&buf[..pos], buf[pos + 4..].to_vec(), deadline);
        }
        if buf.len() >= MAX_REQUEST {
            return Parsed::TooLarge;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
            return Parsed::Bad;
        }
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return Parsed::Bad,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
}

fn parse_head(head: &[u8], rest: Vec<u8>, deadline: Instant) -> Parsed {
    let Ok(text) = std::str::from_utf8(head) else {
        return Parsed::Bad;
    };
    let mut lines = text.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let (Some(method), Some(path), Some(ver), None) =
        (first.next(), first.next(), first.next(), first.next())
    else {
        return Parsed::Bad;
    };
    if !ver.starts_with("HTTP/") || method.is_empty() || path.is_empty() {
        return Parsed::Bad;
    }
    let mut req = Request {
        method: method.to_string(),
        path: path.to_string(),
        auth: None,
        content_length: None,
        transfer_encoding: false,
        rest,
        deadline,
    };
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            let k = k.trim();
            if k.eq_ignore_ascii_case("authorization") {
                req.auth = Some(v.trim().to_string());
            } else if k.eq_ignore_ascii_case("content-length") {
                let v = v.trim();
                let n = (!v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
                    .then(|| v.parse::<usize>().ok())
                    .flatten();
                req.content_length = match req.content_length {
                    None => Some(n),
                    Some(_) => Some(None), // repetida: inválida
                };
            } else if k.eq_ignore_ascii_case("transfer-encoding") {
                req.transfer_encoding = true;
            }
        }
    }
    Parsed::Ok(req)
}

/// Comparación en tiempo constante (en la longitud del más largo).
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        diff |= usize::from(a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0));
    }
    diff == 0
}

fn authorized(auth: Option<&str>, token: &str) -> bool {
    let Some(h) = auth else { return false };
    let Some((scheme, rest)) = h.split_once(' ') else {
        return false;
    };
    let ok_scheme = scheme.eq_ignore_ascii_case("bearer");
    let ok_token = ct_eq(rest.trim().as_bytes(), token.as_bytes());
    ok_scheme & ok_token
}

fn respond(stream: &mut TcpStream, status: &str, ctype: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn respond_error(stream: &mut TcpStream, status: &str) {
    respond(stream, status, "text/plain; charset=utf-8", status.as_bytes());
}

fn respond_no_content(stream: &mut TcpStream) {
    let _ = stream.write_all(
        b"HTTP/1.1 204 No Content\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
    );
    let _ = stream.flush();
}

const S400: &str = "400 Bad Request";
const S404: &str = "404 Not Found";
const S500: &str = "500 Internal Server Error";

/// Cuerpo de un POST: `Content-Length` obligatorio, máximo 4 KiB, sin
/// `Transfer-Encoding`. `Err(status)` si no se acepta.
fn read_body(stream: &mut TcpStream, req: &mut Request) -> Result<Vec<u8>, &'static str> {
    if req.transfer_encoding {
        return Err(S400);
    }
    let len = match req.content_length {
        None => return Err("411 Length Required"),
        Some(None) => return Err(S400),
        Some(Some(n)) => n,
    };
    if len > MAX_BODY {
        return Err("413 Payload Too Large");
    }
    let mut body = std::mem::take(&mut req.rest);
    if body.len() > len {
        return Err(S400); // sin pipelining
    }
    let mut chunk = [0u8; 1024];
    while body.len() < len {
        let left = req.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
            return Err(S400);
        }
        let want = (len - body.len()).min(chunk.len());
        match stream.read(&mut chunk[..want]) {
            Ok(0) | Err(_) => return Err(S400),
            Ok(n) => body.extend_from_slice(&chunk[..n]),
        }
    }
    Ok(body)
}

fn handle_conn(mut stream: TcpStream, ctx: &Ctx) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(READ_TIMEOUT));
    match read_request(&mut stream) {
        Parsed::TooLarge => respond_error(&mut stream, "431 Request Header Fields Too Large"),
        Parsed::Bad => respond_error(&mut stream, S400),
        Parsed::Ok(mut req) => route(&mut stream, ctx, &mut req),
    }
    let _ = stream.shutdown(Shutdown::Both);
}

fn route(stream: &mut TcpStream, ctx: &Ctx, req: &mut Request) {
    if ctx.lockout().locked(Instant::now()) {
        return respond_error(stream, "429 Too Many Requests");
    }
    let expected = match req.path.as_str() {
        "/v1/usage" | "/v1/state" => "GET",
        "/v1/answer" | "/v1/away" | "/v1/stop" => "POST",
        _ => return respond_error(stream, S404),
    };
    if req.method != expected {
        return respond_error(stream, "405 Method Not Allowed");
    }
    if !authorized(req.auth.as_deref(), &ctx.token) {
        ctx.lockout().fail(Instant::now());
        thread::sleep(UNAUTHORIZED_DELAY);
        return respond_error(stream, "401 Unauthorized");
    }
    match req.path.as_str() {
        "/v1/usage" => match fsutil::read_limited(&ctx.paths.usage, MAX_USAGE_BYTES) {
            Ok(Some(body)) => respond(stream, "200 OK", "application/json", &body),
            Ok(None) => respond_error(stream, S404),
            Err(_) => respond_error(stream, S500),
        },
        "/v1/state" => {
            let body = state_json(&ctx.paths, now_secs()).to_string();
            respond(stream, "200 OK", "application/json", body.as_bytes());
        }
        _ => {
            let body = match read_body(stream, req) {
                Ok(b) => b,
                Err(status) => return respond_error(stream, status),
            };
            let result = match req.path.as_str() {
                "/v1/answer" => post_answer(&ctx.paths, &body, now_secs()),
                "/v1/stop" => post_stop(&ctx.paths, &body, now_secs()),
                _ => post_away(ctx, &body),
            };
            match result {
                Ok(()) => respond_no_content(stream),
                Err(status) => respond_error(stream, status),
            }
        }
    }
}

/// Cuerpo de `GET /v1/state`.
pub fn state_json(paths: &TowPaths, now: u64) -> Value {
    let cfg = load(&paths.share);
    let usage = fsutil::read_limited(&paths.usage, MAX_USAGE_BYTES)
        .ok()
        .flatten()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .filter(Value::is_object)
        .unwrap_or(Value::Null);
    let events = remote::list_pending(&paths.pending, now, cfg.away_timeout_sec);
    let activity = fsutil::read_limited(&paths.activity, MAX_ACTIVITY_BYTES)
        .ok()
        .flatten()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .filter(Value::is_object)
        .unwrap_or(Value::Null);
    json!({
        "v": 1,
        "away": cfg.away,
        "awayTimeoutSec": cfg.away_timeout_sec,
        "usage": usage,
        "events": events,
        "activity": activity,
        "stopPending": remote::stop_pending(paths, now),
    })
}

static ANSWER_LOCK: Mutex<()> = Mutex::new(());

/// `POST /v1/answer`. 400 cuerpo inválido, 404 id inexistente, 409 ya contestado.
fn post_answer(paths: &TowPaths, body: &[u8], now: u64) -> Result<(), &'static str> {
    let v: Value = serde_json::from_slice(body).map_err(|_| S400)?;
    let obj = v.as_object().ok_or(S400)?;
    let id = obj.get("id").and_then(Value::as_str).ok_or(S400)?;
    if !remote::is_valid_id(id) || obj.len() != 2 {
        return Err(S400);
    }
    let shape_ok = matches!(
        (obj.get("decision"), obj.get("answers"), obj.get("dismiss"), obj.get("reply")),
        (Some(Value::String(_)), None, None, None)
            | (None, Some(Value::Object(_)), None, None)
            | (None, None, Some(Value::Bool(true)), None)
            | (None, None, None, Some(Value::String(_)))
    );
    if !shape_ok {
        return Err(S400);
    }
    let dir = &paths.pending;
    let cfg = load(&paths.share);
    let event = remote::read_event(dir, id)
        .filter(|ev| remote::is_live(ev, now, cfg.away_timeout_sec))
        .ok_or(S404)?;
    let answer = remote::validate_answer(&event, &v).ok_or(S400)?;
    if answer == remote::Answer::Dismiss {
        return std::fs::remove_file(remote::event_path(dir, id)).map_err(|_| S404);
    }
    let ans_path = remote::answer_path(dir, id);
    // El servidor es el único que escribe respuestas: comprobar y escribir
    // bajo el mismo cerrojo evita que dos peticiones simultáneas se pisen.
    let _g = ANSWER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if ans_path.exists() {
        return Err("409 Conflict"); // la primera respuesta manda
    }
    let data = answer.to_json(id).to_string();
    fsutil::write_atomic(&ans_path, data.as_bytes()).map_err(|_| S500)
}

/// `POST /v1/stop` con exactamente `{stop: true}` (§11.2).
fn post_stop(paths: &TowPaths, body: &[u8], now: u64) -> Result<(), &'static str> {
    let v: Value = serde_json::from_slice(body).map_err(|_| S400)?;
    let obj = v.as_object().ok_or(S400)?;
    if obj.len() != 1 || obj.get("stop") != Some(&Value::Bool(true)) {
        return Err(S400);
    }
    remote::request_stop(paths, now).map_err(|_| S500)
}

/// `POST /v1/away` con exactamente `{away: bool}`.
fn post_away(ctx: &Ctx, body: &[u8]) -> Result<(), &'static str> {
    let v: Value = serde_json::from_slice(body).map_err(|_| S400)?;
    let obj = v.as_object().ok_or(S400)?;
    let away = match (obj.len(), obj.get("away")) {
        (1, Some(Value::Bool(b))) => *b,
        _ => return Err(S400),
    };
    update(&ctx.paths.share, |c| c.away = away).map_err(|_| S500)?;
    if let Some(cb) = &ctx.on_away {
        cb(away);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::fs;

    const AUTH: &str = "Authorization: Bearer ABCD2345";

    fn lo() -> SocketAddr {
        "127.0.0.1:0".parse().unwrap()
    }

    fn request(addr: SocketAddr, raw: &[u8]) -> String {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let _ = s.write_all(raw);
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        String::from_utf8_lossy(&out).into_owned()
    }

    fn get_path(addr: SocketAddr, path: &str, auth: Option<&str>) -> String {
        let mut r = format!("GET {path} HTTP/1.1\r\nHost: x\r\n");
        if let Some(a) = auth {
            r.push_str(&format!("{a}\r\n"));
        }
        r.push_str("\r\n");
        request(addr, r.as_bytes())
    }

    fn get(addr: SocketAddr, auth: Option<&str>) -> String {
        get_path(addr, "/v1/usage", auth)
    }

    fn post(addr: SocketAddr, path: &str, body: &str) -> String {
        let r = format!(
            "POST {path} HTTP/1.1\r\nHost: x\r\n{AUTH}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        request(addr, r.as_bytes())
    }

    fn body_of(r: &str) -> Value {
        serde_json::from_str(r.split_once("\r\n\r\n").unwrap().1).unwrap()
    }

    struct Env {
        d: TempDir,
        paths: TowPaths,
        h: ShareHandle,
    }

    fn setup_env(with_usage: bool, on_away: Option<AwayCallback>) -> Env {
        let d = TempDir::new();
        let paths = TowPaths::in_dir(d.path());
        if with_usage {
            fs::write(&paths.usage, br#"{"v":1,"x":42}"#).unwrap();
        }
        let cfg = ShareConfig {
            enabled: true,
            token: "ABCD2345".into(),
            ..ShareConfig::default()
        };
        save(&paths.share, &cfg).unwrap();
        let h = start_on(lo(), "ABCD2345", paths.clone(), on_away).unwrap();
        Env { d, paths, h }
    }

    fn setup(with_usage: bool) -> (TempDir, ShareHandle) {
        let e = setup_env(with_usage, None);
        (e.d, e.h)
    }

    fn now() -> u64 {
        now_secs()
    }

    fn put_event(paths: &TowPaths, ev: Value) {
        let id = ev["id"].as_str().unwrap().to_string();
        fsutil::write_atomic(&remote::event_path(&paths.pending, &id), ev.to_string().as_bytes()).unwrap();
    }

    fn perm(id: &str, ts: u64) -> Value {
        json!({"v":1,"id":id,"kind":"perm","ts":ts,"project":"p","tool":"Bash","summary":"ls","canAlways":false})
    }

    #[test]
    fn ok_200_with_json() {
        let (_d, h) = setup(true);
        let r = get(h.local_addr(), Some(AUTH));
        assert!(r.starts_with("HTTP/1.1 200 OK\r\n"), "{r}");
        assert!(r.contains("Content-Length: 14\r\n"));
        assert!(r.contains("Connection: close\r\n"));
        assert!(r.contains("Cache-Control: no-store\r\n"));
        assert!(r.contains("Content-Type: application/json\r\n"));
        assert!(r.ends_with("\r\n\r\n{\"v\":1,\"x\":42}"));
        // cabecera insensible a mayúsculas
        let r = get(h.local_addr(), Some("aUtHoRiZaTiOn: bearer ABCD2345"));
        assert!(r.starts_with("HTTP/1.1 200"), "{r}");
    }

    #[test]
    fn unauthorized_401() {
        let (_d, h) = setup(true);
        let t = Instant::now();
        assert!(get(h.local_addr(), Some("Authorization: Bearer WRONG222")).starts_with("HTTP/1.1 401"));
        assert!(t.elapsed() >= Duration::from_millis(250));
        assert!(get(h.local_addr(), None).starts_with("HTTP/1.1 401"));
        assert!(get(h.local_addr(), Some("Authorization: ABCD2345")).starts_with("HTTP/1.1 401"));
        assert!(get(h.local_addr(), Some("Authorization: Bearer ABCD234")).starts_with("HTTP/1.1 401"));
        assert!(get_path(h.local_addr(), "/v1/state", None).starts_with("HTTP/1.1 401"));
        let r = request(
            h.local_addr(),
            b"POST /v1/away HTTP/1.1\r\nContent-Length: 13\r\n\r\n{\"away\":true}",
        );
        assert!(r.starts_with("HTTP/1.1 401"), "{r}");
    }

    #[test]
    fn missing_usage_404() {
        let (_d, h) = setup(false);
        let r = get(h.local_addr(), Some(AUTH));
        assert!(r.starts_with("HTTP/1.1 404"), "{r}");
    }

    #[test]
    fn unknown_path_404_and_wrong_method_405() {
        let (_d, h) = setup(true);
        let r = request(h.local_addr(), b"GET /otra HTTP/1.1\r\n\r\n");
        assert!(r.starts_with("HTTP/1.1 404"), "{r}");
        let r = request(h.local_addr(), b"POST /v1/usage HTTP/1.1\r\nContent-Length: 0\r\n\r\n");
        assert!(r.starts_with("HTTP/1.1 405"), "{r}");
        let r = request(h.local_addr(), b"GET /v1/answer HTTP/1.1\r\n\r\n");
        assert!(r.starts_with("HTTP/1.1 405"), "{r}");
        let r = request(h.local_addr(), b"POST /v1/state HTTP/1.1\r\nContent-Length: 0\r\n\r\n");
        assert!(r.starts_with("HTTP/1.1 405"), "{r}");
    }

    #[test]
    fn huge_request_cut() {
        let (_d, h) = setup(true);
        let mut raw = b"GET /v1/usage HTTP/1.1\r\nX-Big: ".to_vec();
        raw.extend(std::iter::repeat_n(b'a', 20_000));
        let r = request(h.local_addr(), &raw);
        assert!(!r.starts_with("HTTP/1.1 200"));
        assert!(r.starts_with("HTTP/1.1 431") || r.is_empty(), "{r}");
    }

    #[test]
    fn stalled_request_times_out() {
        let (_d, h) = setup(true);
        let mut s = TcpStream::connect(h.local_addr()).unwrap();
        s.write_all(b"GET /v1/usage HTTP/1.1\r\n").unwrap();
        s.set_read_timeout(Some(Duration::from_secs(6))).unwrap();
        let t = Instant::now();
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        assert!(t.elapsed() < Duration::from_secs(5));
        assert!(String::from_utf8_lossy(&out).starts_with("HTTP/1.1 400"));
    }

    #[test]
    fn stop_frees_port_and_busy_port_errors() {
        let (d, h) = setup(true);
        let addr = h.local_addr();
        let p = TowPaths::in_dir(d.path());
        let err = start_on(addr, "ABCD2345", p.clone(), None).err().unwrap();
        assert_eq!(err.kind(), io::ErrorKind::AddrInUse);
        h.stop();
        let h2 = start_on(addr, "ABCD2345", p, None).unwrap();
        h2.stop();
    }

    #[test]
    fn token_format_and_config_roundtrip() {
        let t = generate_token().unwrap();
        assert!(valid_token(&t), "{t}");
        assert_ne!(t, generate_token().unwrap());
        let d = TempDir::new();
        let p = d.path().join("share.json");
        assert_eq!(load(&p), ShareConfig::default());
        let c = ShareConfig {
            enabled: true,
            port: 50000,
            token: t,
            away: true,
            away_timeout_sec: 300,
            ..ShareConfig::default()
        };
        save(&p, &c).unwrap();
        assert_eq!(load(&p), c);
        let raw: Value = serde_json::from_slice(&fs::read(&p).unwrap()).unwrap();
        assert_eq!(raw["awayTimeoutSec"], 300);
        assert_eq!(raw["away"], true);
        fs::write(&p, b"{no json").unwrap();
        assert_eq!(load(&p), ShareConfig::default());
        assert!(!load(&p).enabled);
    }

    #[test]
    fn old_share_json_is_compatible_and_timeout_clamped() {
        let d = TempDir::new();
        let p = d.path().join("share.json");
        fs::write(&p, br#"{"v":1,"enabled":true,"port":47615,"token":"ABCD2345"}"#).unwrap();
        let c = load(&p);
        assert!(c.enabled && !c.away);
        assert_eq!(c.away_timeout_sec, 120);
        fs::write(&p, br#"{"v":1,"enabled":true,"port":47615,"token":"ABCD2345","away":true,"awayTimeoutSec":5}"#).unwrap();
        assert_eq!(load(&p).away_timeout_sec, 30);
        fs::write(&p, br#"{"v":1,"enabled":true,"port":47615,"token":"ABCD2345","awayTimeoutSec":99999}"#).unwrap();
        assert_eq!(load(&p).away_timeout_sec, 600);
        // away de tipo incorrecto: fichero inválido, todo desactivado
        fs::write(&p, br#"{"v":1,"enabled":true,"port":47615,"token":"ABCD2345","away":"yes"}"#).unwrap();
        assert_eq!(load(&p), ShareConfig::default());
        let c = update(&p, |c| {
            c.away = true;
            c.away_timeout_sec = 1;
        })
        .unwrap();
        assert!(c.away);
        assert_eq!(load(&p).away_timeout_sec, 30);
    }

    #[test]
    fn ct_eq_works() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"abcd"));
    }

    #[test]
    fn lan_addresses_never_loopback() {
        assert!(lan_addresses().iter().all(|ip| !ip.is_loopback()));
    }

    // ------------------------------------------------------------ §9.2

    #[test]
    fn state_lists_pending_without_answer() {
        let e = setup_env(true, None);
        let t = now();
        put_event(&e.paths, perm("aaaaaaaaaaaa", t - 5));
        put_event(&e.paths, perm("bbbbbbbbbbbb", t - 1));
        put_event(&e.paths, perm("cccccccccccc", t - 2));
        fs::write(remote::answer_path(&e.paths.pending, "cccccccccccc"), b"{}").unwrap();
        put_event(&e.paths, perm("dddddddddddd", t - 1000)); // caducado
        put_event(&e.paths, json!({"v":1,"id":"eeeeeeeeeeee","kind":"done","ts":t - 1000,"project":"p","summary":"ok"}));
        let r = get_path(e.h.local_addr(), "/v1/state", Some(AUTH));
        assert!(r.starts_with("HTTP/1.1 200"), "{r}");
        assert!(r.contains("Cache-Control: no-store"));
        let v = body_of(&r);
        assert_eq!(v["v"], 1);
        assert_eq!(v["away"], false);
        assert_eq!(v["awayTimeoutSec"], 120);
        assert_eq!(v["usage"], json!({"v":1,"x":42}));
        let ids: Vec<&str> = v["events"].as_array().unwrap().iter().map(|e| e["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["bbbbbbbbbbbb", "aaaaaaaaaaaa", "eeeeeeeeeeee"]);
    }

    #[test]
    fn state_includes_activity() {
        let e = setup_env(false, None);
        let v = body_of(&get_path(e.h.local_addr(), "/v1/state", Some(AUTH)));
        assert!(v["activity"].is_null());
        let act = json!({"v":1,"mood":"read","label":"Leyendo a.rs","project":"p","ts":5});
        fs::write(&e.paths.activity, act.to_string()).unwrap();
        let v = body_of(&get_path(e.h.local_addr(), "/v1/state", Some(AUTH)));
        assert_eq!(v["activity"], act);
        fs::write(&e.paths.activity, b"[1]").unwrap();
        let v = body_of(&get_path(e.h.local_addr(), "/v1/state", Some(AUTH)));
        assert!(v["activity"].is_null());
    }

    #[test]
    fn state_without_usage_is_null() {
        let e = setup_env(false, None);
        let v = body_of(&get_path(e.h.local_addr(), "/v1/state", Some(AUTH)));
        assert!(v["usage"].is_null());
        assert_eq!(v["events"], json!([]));
    }

    #[test]
    fn answer_204_404_400_409() {
        let e = setup_env(true, None);
        let a = e.h.local_addr();
        put_event(&e.paths, perm("aaaaaaaaaaaa", now()));
        let ans = remote::answer_path(&e.paths.pending, "aaaaaaaaaaaa");

        for bad in [
            r#"{"id":"aaaaaaaaaaaa","decision":"allow_always"}"#, // canAlways = false
            r#"{"id":"aaaaaaaaaaaa","decision":"maybe"}"#,
            r#"{"id":"aaaaaaaaaaaa","answers":{"q":"x"}}"#,
            r#"{"id":"aaaaaaaaaaaa","dismiss":true}"#,
            r#"{"id":"aaaaaaaaaaaa","decision":"allow","x":1}"#,
            r#"{"id":"aaaaaaaaaaaa","decision":"allow","answers":{}}"#,
            r#"{"id":"aaaaaaaaaaaa"}"#,
            r#"{"id":"AAAAAAAAAAAA","decision":"allow"}"#,
            r#"{"id":"../../share.j","decision":"allow"}"#,
            r#"{"id":"../aaaaaaaaa","decision":"allow"}"#,
            r#"["aaaaaaaaaaaa","allow"]"#,
            "no json",
            "",
        ] {
            let r = post(a, "/v1/answer", bad);
            assert!(r.starts_with("HTTP/1.1 400"), "{bad}: {r}");
            assert!(!ans.exists());
        }
        let r = post(a, "/v1/answer", r#"{"id":"0123456789ab","decision":"allow"}"#);
        assert!(r.starts_with("HTTP/1.1 404"), "{r}");
        assert!(!remote::answer_path(&e.paths.pending, "0123456789ab").exists());

        let r = post(a, "/v1/answer", r#"{"id":"aaaaaaaaaaaa","decision":"deny"}"#);
        assert!(r.starts_with("HTTP/1.1 204 No Content\r\n"), "{r}");
        let written: Value = serde_json::from_slice(&fs::read(&ans).unwrap()).unwrap();
        assert_eq!(written, json!({"id":"aaaaaaaaaaaa","decision":"deny"}));
        // la primera respuesta manda
        let r = post(a, "/v1/answer", r#"{"id":"aaaaaaaaaaaa","decision":"allow"}"#);
        assert!(r.starts_with("HTTP/1.1 409"), "{r}");
        let written: Value = serde_json::from_slice(&fs::read(&ans).unwrap()).unwrap();
        assert_eq!(written["decision"], "deny");
        // ya no aparece en state
        let v = body_of(&get_path(a, "/v1/state", Some(AUTH)));
        assert_eq!(v["events"], json!([]));
        // un perm caducado ya no se puede contestar
        put_event(&e.paths, perm("bbbbbbbbbbbb", now() - 1000));
        let r = post(a, "/v1/answer", r#"{"id":"bbbbbbbbbbbb","decision":"allow"}"#);
        assert!(r.starts_with("HTTP/1.1 404"), "{r}");
    }

    #[test]
    fn answer_ask_and_dismiss_done() {
        let e = setup_env(true, None);
        let a = e.h.local_addr();
        put_event(&e.paths, json!({"v":1,"id":"aaaaaaaaaaaa","kind":"ask","ts":now(),"project":"p",
            "questions":[{"question":"¿Q?","header":"H","options":["Sí","No"]}]}));
        let r = post(a, "/v1/answer", r#"{"id":"aaaaaaaaaaaa","answers":{"¿Q?":"Quizá"}}"#);
        assert!(r.starts_with("HTTP/1.1 400"), "{r}");
        let r = post(a, "/v1/answer", r#"{"id":"aaaaaaaaaaaa","answers":{"¿Q?":"No"}}"#);
        assert!(r.starts_with("HTTP/1.1 204"), "{r}");

        put_event(&e.paths, json!({"v":1,"id":"dddddddddddd","kind":"done","ts":now(),"project":"p","summary":"ok"}));
        let r = post(a, "/v1/answer", r#"{"id":"dddddddddddd","decision":"allow"}"#);
        assert!(r.starts_with("HTTP/1.1 400"), "{r}");
        let r = post(a, "/v1/answer", r#"{"id":"dddddddddddd","dismiss":false}"#);
        assert!(r.starts_with("HTTP/1.1 400"), "{r}");
        let r = post(a, "/v1/answer", r#"{"id":"dddddddddddd","dismiss":true}"#);
        assert!(r.starts_with("HTTP/1.1 204"), "{r}");
        assert!(!remote::event_path(&e.paths.pending, "dddddddddddd").exists());
        assert!(!remote::answer_path(&e.paths.pending, "dddddddddddd").exists());
    }

    #[test]
    fn body_limits() {
        let e = setup_env(true, None);
        let a = e.h.local_addr();
        put_event(&e.paths, perm("aaaaaaaaaaaa", now()));
        // sin Content-Length
        let r = request(a, format!("POST /v1/answer HTTP/1.1\r\n{AUTH}\r\n\r\n{{}}").as_bytes());
        assert!(r.starts_with("HTTP/1.1 411"), "{r}");
        // chunked
        let r = request(
            a,
            format!("POST /v1/answer HTTP/1.1\r\n{AUTH}\r\nTransfer-Encoding: chunked\r\nContent-Length: 2\r\n\r\n{{}}").as_bytes(),
        );
        assert!(r.starts_with("HTTP/1.1 400"), "{r}");
        // Content-Length repetido o inválido
        let r = request(
            a,
            format!("POST /v1/answer HTTP/1.1\r\n{AUTH}\r\nContent-Length: 2\r\nContent-Length: 2\r\n\r\n{{}}").as_bytes(),
        );
        assert!(r.starts_with("HTTP/1.1 400"), "{r}");
        let r = request(a, format!("POST /v1/answer HTTP/1.1\r\n{AUTH}\r\nContent-Length: -1\r\n\r\n").as_bytes());
        assert!(r.starts_with("HTTP/1.1 400"), "{r}");
        // más de 4 KiB
        let big = format!(r#"{{"id":"aaaaaaaaaaaa","decision":"allow","p":"{}"}}"#, "x".repeat(4100));
        let r = post(a, "/v1/answer", &big);
        assert!(r.starts_with("HTTP/1.1 413"), "{r}");
        // cuerpo más corto que Content-Length: plazo agotado
        let r = request(
            a,
            format!("POST /v1/answer HTTP/1.1\r\n{AUTH}\r\nContent-Length: 50\r\n\r\n{{\"id\"").as_bytes(),
        );
        assert!(r.starts_with("HTTP/1.1 400"), "{r}");
        // más bytes que Content-Length
        let r = request(
            a,
            format!("POST /v1/away HTTP/1.1\r\n{AUTH}\r\nContent-Length: 2\r\n\r\n{{\"away\":true}}").as_bytes(),
        );
        assert!(r.starts_with("HTTP/1.1 400"), "{r}");
        assert!(!load(&e.paths.share).away);
    }

    #[test]
    fn away_endpoint_updates_config_and_notifies() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        let cb: AwayCallback = Arc::new(move |b| seen2.lock().unwrap().push(b));
        let e = setup_env(true, Some(cb));
        let a = e.h.local_addr();
        for bad in [r#"{"away":1}"#, r#"{"away":true,"x":1}"#, "{}", "true"] {
            assert!(post(a, "/v1/away", bad).starts_with("HTTP/1.1 400"), "{bad}");
        }
        let r = post(a, "/v1/away", r#"{"away":true}"#);
        assert!(r.starts_with("HTTP/1.1 204"), "{r}");
        let c = load(&e.paths.share);
        assert!(c.away && c.enabled);
        assert_eq!(c.token, "ABCD2345");
        assert_eq!(body_of(&get_path(a, "/v1/state", Some(AUTH)))["away"], true);
        assert!(post(a, "/v1/away", r#"{"away":false}"#).starts_with("HTTP/1.1 204"));
        assert!(!load(&e.paths.share).away);
        assert_eq!(*seen.lock().unwrap(), vec![true, false]);
    }

    #[test]
    fn brute_force_lockout_429() {
        let e = setup_env(true, None);
        let a = e.h.local_addr();
        // 9 fallos: aún responde
        for _ in 0..9 {
            assert!(get(a, Some("Authorization: Bearer WRONG222")).starts_with("HTTP/1.1 401"));
        }
        assert!(get(a, Some(AUTH)).starts_with("HTTP/1.1 200"));
        assert!(get(a, Some("Authorization: Bearer WRONG222")).starts_with("HTTP/1.1 401"));
        // bloqueado: incluso con el token correcto y en cualquier ruta
        let t = Instant::now();
        assert!(get(a, Some(AUTH)).starts_with("HTTP/1.1 429"));
        assert!(t.elapsed() < Duration::from_millis(250));
        assert!(post(a, "/v1/away", r#"{"away":true}"#).starts_with("HTTP/1.1 429"));
        assert!(!load(&e.paths.share).away);
    }

    #[test]
    fn lockout_window_and_expiry() {
        let mut l = Lockout::default();
        let t0 = Instant::now();
        for i in 0..9 {
            l.fail(t0 + Duration::from_secs(i * 7));
        }
        // el primero (t0) cae fuera de la ventana de 60 s
        l.fail(t0 + Duration::from_secs(61));
        assert!(!l.locked(t0 + Duration::from_secs(61)));
        l.fail(t0 + Duration::from_secs(62));
        assert!(l.locked(t0 + Duration::from_secs(62)));
        assert!(l.locked(t0 + Duration::from_secs(121)));
        assert!(!l.locked(t0 + Duration::from_secs(122)));
    }

    #[test]
    fn start_requires_token() {
        let d = TempDir::new();
        assert!(start_on(lo(), "", TowPaths::in_dir(d.path()), None).is_err());
    }

    #[test]
    fn stop_endpoint_validates_and_sets_flag() {
        let d = TempDir::new();
        let p = TowPaths::in_dir(d.path());
        assert_eq!(post_stop(&p, b"{}", 100), Err(S400));
        assert_eq!(post_stop(&p, br#"{"stop":false}"#, 100), Err(S400));
        assert_eq!(post_stop(&p, br#"{"stop":true,"x":1}"#, 100), Err(S400));
        assert!(state_json(&p, 100)["stopPending"] == false);
        assert_eq!(post_stop(&p, br#"{"stop":true}"#, 100), Ok(()));
        assert!(state_json(&p, 100)["stopPending"] == true);
    }

    #[test]
    fn answer_accepts_reply_shape_only_for_reply_done() {
        let d = TempDir::new();
        let p = TowPaths::in_dir(d.path());
        fs::create_dir_all(&p.pending).unwrap();
        let ev = json!({"v":1,"id":"aaaaaaaaaaaa","kind":"done","ts":100,"project":"x","summary":"s","canReply":true});
        fs::write(remote::event_path(&p.pending, "aaaaaaaaaaaa"), ev.to_string()).unwrap();
        assert_eq!(post_answer(&p, br#"{"id":"aaaaaaaaaaaa","reply":5}"#, 100), Err(S400));
        assert_eq!(post_answer(&p, br#"{"id":"aaaaaaaaaaaa","reply":"Continua"}"#, 100), Ok(()));
        let a: Value = serde_json::from_slice(&fs::read(remote::answer_path(&p.pending, "aaaaaaaaaaaa")).unwrap()).unwrap();
        assert_eq!(a, json!({"id":"aaaaaaaaaaaa","reply":"Continua"}));
    }
}
