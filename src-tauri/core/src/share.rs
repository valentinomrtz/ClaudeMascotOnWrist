//! Compartir con el reloj: servidor HTTP mínimo en la LAN que sirve
//! `usage.json` en `GET /v1/usage` con `Authorization: Bearer <token>`.
//! Solo std (más `getrandom` para el token). No registra nunca token ni cuerpo.

use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::fsutil;

pub const DEFAULT_PORT: u16 = 47615;
const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const TOKEN_LEN: usize = 8;
const MAX_REQUEST: usize = 8 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_CONNS: usize = 4;
const POLL: Duration = Duration::from_millis(100);
const MAX_USAGE_BYTES: u64 = 64 * 1024;
const MAX_CONFIG_BYTES: u64 = 4 * 1024;
const UNAUTHORIZED_DELAY: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareConfig {
    pub v: u32,
    pub enabled: bool,
    pub port: u16,
    pub token: String,
}

impl Default for ShareConfig {
    /// Desactivado, sin token (se genera al activar).
    fn default() -> Self {
        ShareConfig {
            v: 1,
            enabled: false,
            port: DEFAULT_PORT,
            token: String::new(),
        }
    }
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
        Some(c) if c.port != 0 && (c.token.is_empty() || valid_token(&c.token)) => c,
        _ => ShareConfig::default(),
    }
}

pub fn save(path: &Path, cfg: &ShareConfig) -> io::Result<()> {
    let data = serde_json::to_vec_pretty(cfg).map_err(io::Error::other)?;
    fsutil::write_atomic(path, &data)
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

// ---------------------------------------------------------------- servidor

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

/// Arranca en `0.0.0.0:<port>`. Error (p. ej. `AddrInUse`) si no se puede abrir.
pub fn start(config: &ShareConfig, usage_path: PathBuf) -> io::Result<ShareHandle> {
    start_on(
        SocketAddr::from((Ipv4Addr::UNSPECIFIED, config.port)),
        &config.token,
        usage_path,
    )
}

/// Como `start` pero en una dirección concreta (tests: loopback, puerto 0).
pub fn start_on(addr: SocketAddr, token: &str, usage_path: PathBuf) -> io::Result<ShareHandle> {
    if token.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "token vacío"));
    }
    let listener = TcpListener::bind(addr)?;
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?;
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let token: Arc<str> = Arc::from(token);
    let usage: Arc<PathBuf> = Arc::new(usage_path);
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
                        let (token, usage) = (token.clone(), usage.clone());
                        let spawned = thread::Builder::new()
                            .name("tow-share-conn".into())
                            .spawn(move || {
                                let _guard = guard;
                                handle_conn(stream, &token, &usage);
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

enum Parsed {
    Ok { method: String, path: String, auth: Option<String> },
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
            return parse_head(&buf[..pos]);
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

fn parse_head(head: &[u8]) -> Parsed {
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
    let mut auth = None;
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            if k.trim().eq_ignore_ascii_case("authorization") {
                auth = Some(v.trim().to_string());
            }
        }
    }
    Parsed::Ok {
        method: method.to_string(),
        path: path.to_string(),
        auth,
    }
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

fn handle_conn(mut stream: TcpStream, token: &str, usage: &Path) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(READ_TIMEOUT));
    match read_request(&mut stream) {
        Parsed::TooLarge => respond_error(&mut stream, "431 Request Header Fields Too Large"),
        Parsed::Bad => respond_error(&mut stream, "400 Bad Request"),
        Parsed::Ok { method, path, auth } => {
            if method != "GET" {
                respond_error(&mut stream, "405 Method Not Allowed");
            } else if path != "/v1/usage" {
                respond_error(&mut stream, "404 Not Found");
            } else if !authorized(auth.as_deref(), token) {
                thread::sleep(UNAUTHORIZED_DELAY);
                respond_error(&mut stream, "401 Unauthorized");
            } else {
                match fsutil::read_limited(usage, MAX_USAGE_BYTES) {
                    Ok(Some(body)) => respond(&mut stream, "200 OK", "application/json", &body),
                    Ok(None) => respond_error(&mut stream, "404 Not Found"),
                    Err(_) => respond_error(&mut stream, "500 Internal Server Error"),
                }
            }
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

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

    fn get(addr: SocketAddr, auth: Option<&str>) -> String {
        let mut r = String::from("GET /v1/usage HTTP/1.1\r\nHost: x\r\n");
        if let Some(a) = auth {
            r.push_str(&format!("{a}\r\n"));
        }
        r.push_str("\r\n");
        request(addr, r.as_bytes())
    }

    fn setup(with_usage: bool) -> (TempDir, ShareHandle) {
        let dir = TempDir::new();
        let usage = dir.path().join("usage.json");
        if with_usage {
            std::fs::write(&usage, br#"{"v":1,"x":42}"#).unwrap();
        }
        let h = start_on(lo(), "ABCD2345", usage).unwrap();
        (dir, h)
    }

    #[test]
    fn ok_200_with_json() {
        let (_d, h) = setup(true);
        let r = get(h.local_addr(), Some("Authorization: Bearer ABCD2345"));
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
    }

    #[test]
    fn missing_usage_404() {
        let (_d, h) = setup(false);
        let r = get(h.local_addr(), Some("Authorization: Bearer ABCD2345"));
        assert!(r.starts_with("HTTP/1.1 404"), "{r}");
    }

    #[test]
    fn unknown_path_404_and_post_405() {
        let (_d, h) = setup(true);
        let r = request(h.local_addr(), b"GET /otra HTTP/1.1\r\n\r\n");
        assert!(r.starts_with("HTTP/1.1 404"), "{r}");
        let r = request(h.local_addr(), b"POST /v1/usage HTTP/1.1\r\nContent-Length: 0\r\n\r\n");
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
        let (_d, h) = setup(true);
        let addr = h.local_addr();
        let err = start_on(addr, "ABCD2345", PathBuf::from("x")).err().unwrap();
        assert_eq!(err.kind(), io::ErrorKind::AddrInUse);
        h.stop();
        let h2 = start_on(addr, "ABCD2345", PathBuf::from("x")).unwrap();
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
        let c = ShareConfig { v: 1, enabled: true, port: 50000, token: t };
        save(&p, &c).unwrap();
        assert_eq!(load(&p), c);
        std::fs::write(&p, b"{no json").unwrap();
        assert_eq!(load(&p), ShareConfig::default());
        assert!(!load(&p).enabled);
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
}
