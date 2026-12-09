// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e: servidor HTTP/1.1 local para emitir audio y carátula al receptor Cast,
// con soporte de Range y token aleatorio por pista, activo solo mientras se emite.

use std::collections::hash_map::RandomState;
use std::fs::File;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::error::{CastError, CastResult};

#[derive(Clone)]
struct ServedTrack {
    token: String,
    path: PathBuf,
    content_type: String,
    artwork: Option<(Vec<u8>, String)>,
}

/// Servidor HTTP local efímero que solo sirve la pista activa bajo un token aleatorio.
pub struct LocalMediaServer {
    port: u16,
    running: Arc<AtomicBool>,
    current: Arc<RwLock<Option<ServedTrack>>>,
    join_handle: Option<JoinHandle<()>>,
}

impl LocalMediaServer {
    /// Arranca el servidor en `0.0.0.0:0` (puerto efímero).
    pub fn start() -> CastResult<Self> {
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0))
            .map_err(|err| CastError::HttpServer(err.to_string()))?;
        let port = listener
            .local_addr()
            .map_err(|err| CastError::HttpServer(err.to_string()))?
            .port();
        listener
            .set_nonblocking(false)
            .map_err(|err| CastError::HttpServer(err.to_string()))?;

        let running = Arc::new(AtomicBool::new(true));
        let current: Arc<RwLock<Option<ServedTrack>>> = Arc::new(RwLock::new(None));

        let running_clone = Arc::clone(&running);
        let current_clone = Arc::clone(&current);

        let join_handle = thread::Builder::new()
            .name("sustain-cast-http".to_owned())
            .spawn(move || {
                for incoming in listener.incoming() {
                    if !running_clone.load(Ordering::Acquire) {
                        break;
                    }
                    if let Ok(stream) = incoming {
                        let current_req = Arc::clone(&current_clone);
                        let _ = thread::Builder::new()
                            .name("sustain-cast-http-req".to_owned())
                            .spawn(move || {
                                let _ = handle_connection(stream, &current_req);
                            });
                    }
                }
            })
            .map_err(|err| CastError::HttpServer(err.to_string()))?;

        Ok(Self {
            port,
            running,
            current,
            join_handle: Some(join_handle),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Registra una nueva pista con token aleatorio (invalida automáticamente la anterior)
    /// y devuelve `(media_url, artwork_url)` accesibles desde `advertise_ip`.
    pub fn set_track(
        &self,
        advertise_ip: IpAddr,
        path: PathBuf,
        content_type: impl Into<String>,
        artwork: Option<(Vec<u8>, String)>,
    ) -> CastResult<(String, Option<String>)> {
        let token = generate_random_token();
        let has_art = artwork.is_some();
        let entry = ServedTrack {
            token: token.clone(),
            path,
            content_type: content_type.into(),
            artwork,
        };
        let mut guard = self
            .current
            .write()
            .map_err(|_| CastError::HttpServer("lock poisoned".to_owned()))?;
        *guard = Some(entry);

        let host_str = match advertise_ip {
            IpAddr::V4(v4) => v4.to_string(),
            IpAddr::V6(v6) => format!("[{v6}]"),
        };
        let media_url = format!("http://{host_str}:{}/media/{token}", self.port);
        let art_url = if has_art {
            Some(format!("http://{host_str}:{}/art/{token}", self.port))
        } else {
            None
        };
        Ok((media_url, art_url))
    }

    /// Retira la pista activa para que ninguna URL anterior siga respondiendo.
    pub fn clear_track(&self) {
        if let Ok(mut guard) = self.current.write() {
            *guard = None;
        }
    }
}

impl Drop for LocalMediaServer {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
        self.clear_track();
        // Despertamos al `accept()` bloqueante con una conexión efímera a loopback.
        let _ = TcpStream::connect_timeout(
            &SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)),
            Duration::from_millis(200),
        );
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

/// Determina la IP local de la interfaz que enruta hacia `target`.
pub fn local_ip_for_target(target: SocketAddr) -> CastResult<IpAddr> {
    if target.ip().is_loopback() {
        return Ok(target.ip());
    }
    let bind_addr: SocketAddr = match target {
        SocketAddr::V4(_) => SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
        SocketAddr::V6(_) => SocketAddr::from(([0u16; 8], 0)),
    };
    let socket = UdpSocket::bind(bind_addr)?;
    socket.connect(target)?;
    Ok(socket.local_addr()?.ip())
}

fn generate_random_token() -> String {
    let mut bytes = [0u8; 16];
    let filled_from_urandom = File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .is_ok();

    if !filled_from_urandom {
        // Respaldo portable si `/dev/urandom` no está disponible.
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let mut h1 = RandomState::new().build_hasher();
        h1.write_u128(now);
        let a = h1.finish().to_le_bytes();
        let mut h2 = RandomState::new().build_hasher();
        h2.write_u128(now.wrapping_mul(6364136223846793005));
        let b = h2.finish().to_le_bytes();
        bytes[..8].copy_from_slice(&a);
        bytes[8..].copy_from_slice(&b);
    }

    let mut hex = String::with_capacity(32);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn handle_connection(
    mut stream: TcpStream,
    current: &RwLock<Option<ServedTrack>>,
) -> std::io::Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }

    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");

    let mut range_header: Option<String> = None;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((name, val)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("range")
        {
            range_header = Some(val.trim().to_owned());
        }
    }

    if method != "GET" && method != "HEAD" {
        write_simple_response(&mut stream, "405 Method Not Allowed", "text/plain", b"")?;
        return Ok(());
    }

    let is_head = method == "HEAD";
    let snapshot = current.read().ok().and_then(|g| g.clone());
    let Some(track) = snapshot else {
        write_simple_response(&mut stream, "404 Not Found", "text/plain", b"Not Found")?;
        return Ok(());
    };

    if let Some(token) = path.strip_prefix("/art/") {
        if token == track.token
            && let Some((bytes, mime)) = track.artwork
        {
            return serve_bytes(&mut stream, &bytes, &mime, is_head);
        }
        write_simple_response(&mut stream, "404 Not Found", "text/plain", b"Not Found")?;
        return Ok(());
    }

    let Some(token) = path.strip_prefix("/media/") else {
        write_simple_response(&mut stream, "404 Not Found", "text/plain", b"Not Found")?;
        return Ok(());
    };

    if token != track.token {
        write_simple_response(&mut stream, "404 Not Found", "text/plain", b"Not Found")?;
        return Ok(());
    }

    serve_file(
        &mut stream,
        &track.path,
        &track.content_type,
        range_header.as_deref(),
        is_head,
    )
}

fn serve_bytes(
    stream: &mut TcpStream,
    bytes: &[u8],
    content_type: &str,
    is_head: bool,
) -> std::io::Result<()> {
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        bytes.len()
    );
    stream.write_all(header.as_bytes())?;
    if !is_head {
        stream.write_all(bytes)?;
    }
    stream.flush()
}

fn serve_file(
    stream: &mut TcpStream,
    path: &PathBuf,
    content_type: &str,
    range_header: Option<&str>,
    is_head: bool,
) -> std::io::Result<()> {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(_) => {
            return write_simple_response(stream, "404 Not Found", "text/plain", b"Not Found");
        }
    };
    let total_len = file.metadata()?.len();

    let (status, start, end) = if let Some(raw_range) = range_header {
        match parse_byte_range(raw_range, total_len) {
            Some((s, e)) => ("206 Partial Content", s, e),
            None => {
                let header = format!(
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total_len}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                stream.write_all(header.as_bytes())?;
                return stream.flush();
            }
        }
    } else if total_len == 0 {
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nAccept-Ranges: bytes\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(header.as_bytes())?;
        return stream.flush();
    } else {
        ("200 OK", 0, total_len - 1)
    };

    let content_len = end - start + 1;
    let mut header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nAccept-Ranges: bytes\r\nContent-Length: {content_len}\r\n"
    );
    if range_header.is_some() {
        header.push_str(&format!(
            "Content-Range: bytes {start}-{end}/{total_len}\r\n"
        ));
    }
    header.push_str("Connection: close\r\n\r\n");
    stream.write_all(header.as_bytes())?;

    if !is_head {
        file.seek(SeekFrom::Start(start))?;
        let mut remaining = content_len;
        let mut buf = vec![0u8; 32 * 1024];
        while remaining > 0 {
            let to_read = usize::try_from(remaining.min(buf.len() as u64)).unwrap_or(buf.len());
            let n = file.read(&mut buf[..to_read])?;
            if n == 0 {
                break;
            }
            stream.write_all(&buf[..n])?;
            remaining -= n as u64;
        }
    }
    stream.flush()
}

fn write_simple_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    if !body.is_empty() {
        stream.write_all(body)?;
    }
    stream.flush()
}

/// Parsea `bytes=start-end`, `bytes=start-` o `bytes=-suffix`.
pub(crate) fn parse_byte_range(header: &str, total_len: u64) -> Option<(u64, u64)> {
    if total_len == 0 {
        return None;
    }
    let spec = header.trim().strip_prefix("bytes=")?;
    // Solo soportamos un rango único (el que usan Chromecast / ExoPlayer).
    let first = spec.split(',').next()?.trim();
    let (start_s, end_s) = first.split_once('-')?;

    if start_s.is_empty() {
        let suffix: u64 = end_s.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total_len.saturating_sub(suffix);
        return Some((start, total_len - 1));
    }

    let start: u64 = start_s.parse().ok()?;
    if start >= total_len {
        return None;
    }
    let end = if end_s.is_empty() {
        total_len - 1
    } else {
        end_s.parse::<u64>().ok()?.min(total_len - 1)
    };
    if start > end {
        return None;
    }
    Some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_and_invalid_ranges() {
        assert_eq!(parse_byte_range("bytes=0-9", 100), Some((0, 9)));
        assert_eq!(parse_byte_range("bytes=50-", 100), Some((50, 99)));
        assert_eq!(parse_byte_range("bytes=-10", 100), Some((90, 99)));
        assert_eq!(parse_byte_range("bytes=0-999", 100), Some((0, 99)));
        assert_eq!(parse_byte_range("bytes=100-110", 100), None);
        assert_eq!(parse_byte_range("bytes=20-10", 100), None);
    }

    #[test]
    fn serves_media_with_range_and_rejects_wrong_token() {
        let server = LocalMediaServer::start().expect("start server");
        let mut tmp = tempfile::NamedTempFile::new().expect("tmp");
        tmp.write_all(b"0123456789abcdef").expect("write");

        let (url, art_url) = server
            .set_track(
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                tmp.path().to_path_buf(),
                "audio/mpeg",
                Some((vec![1, 2, 3, 4], "image/jpeg".to_owned())),
            )
            .expect("set track");
        assert!(art_url.is_some());

        let path = url
            .strip_prefix(&format!("http://127.0.0.1:{}", server.port()))
            .expect("path");

        // Petición con Range
        let mut conn = TcpStream::connect((Ipv4Addr::LOCALHOST, server.port())).expect("connect");
        write!(
            conn,
            "GET {path} HTTP/1.1\r\nHost: localhost\r\nRange: bytes=4-9\r\n\r\n"
        )
        .expect("send");
        let mut resp = String::new();
        conn.read_to_string(&mut resp).expect("read");
        assert!(resp.starts_with("HTTP/1.1 206 Partial Content"));
        assert!(resp.contains("Content-Range: bytes 4-9/16"));
        assert!(resp.ends_with("456789"));

        // Token inválido -> 404
        let mut conn2 = TcpStream::connect((Ipv4Addr::LOCALHOST, server.port())).expect("connect");
        write!(
            conn2,
            "GET /media/wrongtoken HTTP/1.1\r\nHost: localhost\r\n\r\n"
        )
        .expect("send");
        let mut resp2 = String::new();
        conn2.read_to_string(&mut resp2).expect("read");
        assert!(resp2.starts_with("HTTP/1.1 404 Not Found"));
    }
}
