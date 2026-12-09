// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e: cliente Google Cast v2 (TLS sobre 8009, Default Media Receiver CC1AD845).

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned};
use serde_json::Value;

use crate::discovery::CastDevice;
use crate::error::{CastError, CastResult};
use crate::protocol::{
    CastMediaMetadata, CastMessage, DEFAULT_MEDIA_RECEIVER_APP_ID, DEFAULT_SENDER_ID,
    NS_CONNECTION, NS_HEARTBEAT, NS_MEDIA, NS_RECEIVER, RECEIVER_ID, msg_close, msg_connect,
    msg_get_receiver_status, msg_launch, msg_load, msg_media_pause, msg_media_play, msg_media_seek,
    msg_media_stop, msg_ping, msg_pong, msg_set_volume, msg_stop_app, read_message, write_message,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(6);
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(10);
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(5);
const READ_POLL_TIMEOUT: Duration = Duration::from_millis(50);

/// Estado de reproducción reportado por el receptor Cast.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CastPlayerState {
    Idle,
    Buffering,
    Playing,
    Paused,
}

/// Instantánea del estado del cliente Cast.
#[derive(Clone, Debug)]
pub struct CastStatusSnapshot {
    pub connected: bool,
    pub transport_id: Option<String>,
    pub app_session_id: Option<String>,
    pub media_session_id: Option<i64>,
    pub player_state: CastPlayerState,
    pub position_seconds: f64,
    pub position_updated_at: Instant,
    pub volume: f32,
}

impl Default for CastStatusSnapshot {
    fn default() -> Self {
        Self {
            connected: false,
            transport_id: None,
            app_session_id: None,
            media_session_id: None,
            player_state: CastPlayerState::Idle,
            position_seconds: 0.0,
            position_updated_at: Instant::now(),
            volume: 1.0,
        }
    }
}

impl CastStatusSnapshot {
    /// Estima la posición actual interpolando el tiempo transcurrido si está en `Playing`.
    pub fn estimated_position(&self) -> Duration {
        let base = self.position_seconds.max(0.0);
        let extra = if self.player_state == CastPlayerState::Playing {
            self.position_updated_at.elapsed().as_secs_f64()
        } else {
            0.0
        };
        Duration::from_secs_f64(base + extra)
    }
}

/// Eventos asíncronos emitidos por `CastClient`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CastEvent {
    Started,
    TrackEnded,
    Disconnected,
    Error(String),
}

pub type CastEventCallback = Arc<dyn Fn(CastEvent) + Send + Sync>;

enum NetCommand {
    Send(CastMessage),
    Shutdown,
}

/// Cliente Cast v2 conectado a un receptor (real sobre TLS o falso sobre TCP en pruebas).
pub struct CastClient {
    source_id: String,
    next_request_id: AtomicU64,
    tx: mpsc::Sender<NetCommand>,
    state: Arc<(Mutex<CastStatusSnapshot>, Condvar)>,
    running: Arc<AtomicBool>,
    join_handle: Option<JoinHandle<()>>,
}

impl CastClient {
    /// Conecta por TLS al dispositivo Cast y lanza el Default Media Receiver (`CC1AD845`).
    pub fn connect(device: &CastDevice, on_event: Option<CastEventCallback>) -> CastResult<Self> {
        let addr = device.socket_addr();
        let tcp = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)?;
        let _ = tcp.set_nodelay(true);
        tcp.set_read_timeout(Some(CONNECT_TIMEOUT))?;
        tcp.set_write_timeout(Some(CONNECT_TIMEOUT))?;

        let tls_config = build_cast_tls_config()?;
        let server_name = ServerName::from(device.host);
        let conn = ClientConnection::new(Arc::new(tls_config), server_name)
            .map_err(|err| CastError::Tls(err.to_string()))?;
        let mut tls_stream = StreamOwned::new(conn, tcp);
        // Completamos el handshake antes de pasar al bucle de eventos.
        tls_stream
            .conn
            .complete_io(&mut tls_stream.sock)
            .map_err(|err| CastError::Tls(err.to_string()))?;
        tls_stream.sock.set_read_timeout(Some(READ_POLL_TIMEOUT))?;

        Self::from_stream(tls_stream, on_event)
    }

    /// Conecta sobre TCP sin TLS (pensado para el receptor falso en pruebas).
    pub fn connect_plain(
        addr: SocketAddr,
        on_event: Option<CastEventCallback>,
    ) -> CastResult<Self> {
        let tcp = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)?;
        let _ = tcp.set_nodelay(true);
        tcp.set_read_timeout(Some(READ_POLL_TIMEOUT))?;
        tcp.set_write_timeout(Some(CONNECT_TIMEOUT))?;
        Self::from_stream(tcp, on_event)
    }

    fn from_stream<S>(stream: S, on_event: Option<CastEventCallback>) -> CastResult<Self>
    where
        S: Read + Write + Send + 'static,
    {
        let source_id = DEFAULT_SENDER_ID.to_owned();
        let (tx, rx) = mpsc::channel::<NetCommand>();
        let state = Arc::new((
            Mutex::new(CastStatusSnapshot {
                connected: true,
                ..CastStatusSnapshot::default()
            }),
            Condvar::new(),
        ));
        let running = Arc::new(AtomicBool::new(true));

        let state_thread = Arc::clone(&state);
        let running_thread = Arc::clone(&running);
        let source_thread = source_id.clone();

        let join_handle = thread::Builder::new()
            .name("sustain-cast-client".to_owned())
            .spawn(move || {
                run_io_loop(
                    stream,
                    rx,
                    state_thread,
                    running_thread,
                    source_thread,
                    on_event,
                );
            })
            .map_err(CastError::Io)?;

        let client = Self {
            source_id,
            next_request_id: AtomicU64::new(1),
            tx,
            state,
            running,
            join_handle: Some(join_handle),
        };

        client.bootstrap_default_receiver()?;
        Ok(client)
    }

    fn next_req_id(&self) -> u64 {
        self.next_request_id.fetch_add(1, Ordering::Relaxed)
    }

    fn send(&self, msg: CastMessage) -> CastResult<()> {
        self.tx
            .send(NetCommand::Send(msg))
            .map_err(|_| CastError::Disconnected)
    }

    fn bootstrap_default_receiver(&self) -> CastResult<()> {
        self.send(msg_connect(&self.source_id, RECEIVER_ID))?;
        let req_status = self.next_req_id();
        self.send(msg_get_receiver_status(&self.source_id, req_status))?;
        let req_launch = self.next_req_id();
        self.send(msg_launch(
            &self.source_id,
            req_launch,
            DEFAULT_MEDIA_RECEIVER_APP_ID,
        ))?;

        let transport_id = self.wait_for_transport_id(LAUNCH_TIMEOUT)?;
        self.send(msg_connect(&self.source_id, &transport_id))?;
        Ok(())
    }

    fn wait_for_transport_id(&self, timeout: Duration) -> CastResult<String> {
        let (lock, cvar) = &*self.state;
        let deadline = Instant::now() + timeout;
        let mut guard = lock
            .lock()
            .map_err(|_| CastError::Protocol("state lock poisoned".to_owned()))?;
        loop {
            if let Some(tid) = guard.transport_id.clone() {
                return Ok(tid);
            }
            if !guard.connected {
                return Err(CastError::Disconnected);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(CastError::Timeout(
                    "timed out waiting for Default Media Receiver launch".to_owned(),
                ));
            }
            let (next_guard, _) = cvar
                .wait_timeout(guard, deadline.saturating_duration_since(now))
                .map_err(|_| CastError::Protocol("condvar wait failed".to_owned()))?;
            guard = next_guard;
        }
    }

    /// Carga y reproduce una URL HTTP en el Default Media Receiver.
    pub fn load(
        &self,
        content_url: &str,
        content_type: &str,
        metadata: &CastMediaMetadata,
        start_position: Duration,
    ) -> CastResult<()> {
        let transport_id = self.ensure_transport_id()?;
        // Sustain300e: no enviar órdenes de la pista nueva a la sesión anterior.
        if let Ok(mut state) = self.state.0.lock() {
            state.media_session_id = None;
            state.player_state = CastPlayerState::Buffering;
            state.position_seconds = start_position.as_secs_f64();
        }
        let req_id = self.next_req_id();
        self.send(msg_load(
            &self.source_id,
            &transport_id,
            req_id,
            content_url,
            content_type,
            metadata,
            start_position.as_secs_f64(),
        ))
    }

    pub fn play(&self) -> CastResult<()> {
        let (transport_id, media_session_id) = self.require_media_session()?;
        let req_id = self.next_req_id();
        self.send(msg_media_play(
            &self.source_id,
            &transport_id,
            req_id,
            media_session_id,
        ))?;
        self.update_requested_state(CastPlayerState::Playing, None);
        Ok(())
    }

    pub fn pause(&self) -> CastResult<()> {
        let (transport_id, media_session_id) = self.require_media_session()?;
        let req_id = self.next_req_id();
        self.send(msg_media_pause(
            &self.source_id,
            &transport_id,
            req_id,
            media_session_id,
        ))?;
        self.update_requested_state(CastPlayerState::Paused, None);
        Ok(())
    }

    pub fn stop(&self) -> CastResult<()> {
        let (transport_id, media_session_id) = match self.require_media_session() {
            Ok(pair) => pair,
            Err(_) => return Ok(()),
        };
        let req_id = self.next_req_id();
        self.send(msg_media_stop(
            &self.source_id,
            &transport_id,
            req_id,
            media_session_id,
        ))
    }

    pub fn seek(&self, position: Duration) -> CastResult<()> {
        let (transport_id, media_session_id) = self.require_media_session()?;
        let req_id = self.next_req_id();
        self.send(msg_media_seek(
            &self.source_id,
            &transport_id,
            req_id,
            media_session_id,
            position.as_secs_f64(),
        ))?;
        let state = self.status().player_state;
        self.update_requested_state(state, Some(position));
        Ok(())
    }

    // Sustain300e: mantiene coherentes los controles mientras llega la confirmación.
    fn update_requested_state(&self, player_state: CastPlayerState, position: Option<Duration>) {
        if let Ok(mut state) = self.state.0.lock() {
            state.position_seconds = position
                .unwrap_or_else(|| state.estimated_position())
                .as_secs_f64();
            state.position_updated_at = Instant::now();
            state.player_state = player_state;
        }
    }

    pub fn set_volume(&self, level: f32) -> CastResult<()> {
        let req_id = self.next_req_id();
        self.send(msg_set_volume(&self.source_id, req_id, level))
    }

    pub fn status(&self) -> CastStatusSnapshot {
        self.state.0.lock().map(|g| g.clone()).unwrap_or_default()
    }

    /// Detiene la app del receptor y cierra la conexión limpiamente.
    pub fn disconnect(&mut self) {
        let snap = self.status();
        if let Some(session_id) = snap.app_session_id {
            let req_id = self.next_req_id();
            let _ = self.send(msg_stop_app(&self.source_id, req_id, &session_id));
        }
        if let Some(tid) = snap.transport_id {
            let _ = self.send(msg_close(&self.source_id, &tid));
        }
        let _ = self.send(msg_close(&self.source_id, RECEIVER_ID));
        let _ = self.tx.send(NetCommand::Shutdown);
        self.running.store(false, Ordering::Release);
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }

    fn ensure_transport_id(&self) -> CastResult<String> {
        let snap = self.status();
        if let Some(tid) = snap.transport_id {
            return Ok(tid);
        }
        if !snap.connected {
            return Err(CastError::Disconnected);
        }
        let req_launch = self.next_req_id();
        self.send(msg_launch(
            &self.source_id,
            req_launch,
            DEFAULT_MEDIA_RECEIVER_APP_ID,
        ))?;
        let tid = self.wait_for_transport_id(LAUNCH_TIMEOUT)?;
        self.send(msg_connect(&self.source_id, &tid))?;
        Ok(tid)
    }

    fn require_media_session(&self) -> CastResult<(String, i64)> {
        // Sustain300e: esta espera solo ocurre en el trabajador de salida.
        let (lock, cvar) = &*self.state;
        let guard = lock.lock().map_err(|_| CastError::Disconnected)?;
        let (snap, _) = cvar
            .wait_timeout_while(guard, LAUNCH_TIMEOUT, |state| {
                state.connected
                    && state.media_session_id.is_none()
                    && state.player_state == CastPlayerState::Buffering
            })
            .map_err(|_| CastError::Disconnected)?;
        if !snap.connected {
            return Err(CastError::Disconnected);
        }
        let tid = snap
            .transport_id
            .clone()
            .ok_or_else(|| CastError::Protocol("no active Cast transport".to_owned()))?;
        let msid = snap
            .media_session_id
            .ok_or_else(|| CastError::Protocol("no active Cast media session".to_owned()))?;
        Ok((tid, msid))
    }
}

impl Drop for CastClient {
    fn drop(&mut self) {
        self.disconnect();
    }
}

fn run_io_loop<S: Read + Write>(
    mut stream: S,
    rx: mpsc::Receiver<NetCommand>,
    state: Arc<(Mutex<CastStatusSnapshot>, Condvar)>,
    running: Arc<AtomicBool>,
    source_id: String,
    on_event: Option<CastEventCallback>,
) {
    let mut last_ping = Instant::now();
    let mut last_received = Instant::now();
    let mut incoming = Vec::new();

    while running.load(Ordering::Acquire) {
        if last_received.elapsed() > Duration::from_secs(15)
            || !state.0.lock().map(|s| s.connected).unwrap_or(false)
        {
            mark_disconnected(&state, &on_event);
            return;
        }
        // 1. Enviar comandos pendientes.
        loop {
            match rx.try_recv() {
                Ok(NetCommand::Send(msg)) => {
                    if write_message(&mut stream, &msg).is_err() {
                        mark_disconnected(&state, &on_event);
                        return;
                    }
                }
                Ok(NetCommand::Shutdown) | Err(mpsc::TryRecvError::Disconnected) => {
                    mark_disconnected(&state, &on_event);
                    return;
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }

        // 2. Heartbeat periódico.
        if last_ping.elapsed() >= HEARTBEAT_INTERVAL {
            if write_message(&mut stream, &msg_ping(&source_id)).is_err() {
                mark_disconnected(&state, &on_event);
                return;
            }
            last_ping = Instant::now();
        }

        // 3. Leer siguiente mensaje con timeout corto.
        match read_available_message(&mut stream, &mut incoming) {
            Ok(Some(msg)) => {
                last_received = Instant::now();
                handle_incoming(&mut stream, &source_id, &msg, &state, &on_event);
            }
            Ok(None) => {}
            Err(CastError::Io(ref err))
                if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => {
                mark_disconnected(&state, &on_event);
                return;
            }
        }
    }
}

// Sustain300e: conserva cabecera y cuerpo parciales entre timeouts TCP/TLS.
fn read_available_message<S: Read>(
    stream: &mut S,
    pending: &mut Vec<u8>,
) -> CastResult<Option<CastMessage>> {
    if let Some(header) = pending.get(..4).and_then(|s| s.try_into().ok()) {
        let len = u32::from_be_bytes(header) as usize;
        if len == 0 || len > 1024 * 1024 {
            return Err(CastError::Protocol("invalid frame length".into()));
        }
        if pending.len() >= len + 4 {
            let message = read_message(&mut std::io::Cursor::new(&pending[..len + 4]))?;
            pending.drain(..len + 4);
            return Ok(Some(message));
        }
    }
    let mut bytes = [0u8; 8192];
    let count = stream.read(&mut bytes)?;
    if count == 0 {
        return Err(CastError::Disconnected);
    }
    pending.extend_from_slice(&bytes[..count]);
    Ok(None)
}

fn mark_disconnected(
    state: &Arc<(Mutex<CastStatusSnapshot>, Condvar)>,
    on_event: &Option<CastEventCallback>,
) {
    let (lock, cvar) = &**state;
    if let Ok(mut guard) = lock.lock() {
        if !guard.connected {
            return;
        }
        guard.connected = false;
        cvar.notify_all();
    }
    if let Some(cb) = on_event {
        cb(CastEvent::Disconnected);
    }
}

fn handle_incoming<S: Write>(
    stream: &mut S,
    source_id: &str,
    msg: &CastMessage,
    state: &Arc<(Mutex<CastStatusSnapshot>, Condvar)>,
    on_event: &Option<CastEventCallback>,
) {
    let Ok(payload) = msg.payload_json() else {
        return;
    };
    let msg_type = payload.get("type").and_then(Value::as_str).unwrap_or("");

    match msg.namespace.as_str() {
        NS_HEARTBEAT if msg_type == "PING" => {
            let _ = write_message(stream, &msg_pong(source_id));
        }
        NS_CONNECTION if msg_type == "CLOSE" => {
            let (lock, cvar) = &**state;
            if let Ok(mut guard) = lock.lock()
                && guard.transport_id.as_deref() == Some(msg.source_id.as_str())
            {
                guard.transport_id = None;
                guard.media_session_id = None;
                guard.player_state = CastPlayerState::Idle;
                cvar.notify_all();
            }
            mark_disconnected(state, on_event);
        }
        NS_RECEIVER if msg_type == "RECEIVER_STATUS" => {
            update_receiver_status(&payload, state);
        }
        NS_MEDIA => {
            if msg_type == "MEDIA_STATUS" {
                update_media_status(&payload, state, on_event);
            } else if (msg_type == "LOAD_FAILED" || msg_type == "INVALID_REQUEST")
                && let Some(cb) = on_event
            {
                cb(CastEvent::Error(format!("Cast media error: {msg_type}")));
            }
        }
        _ => {}
    }
}

fn update_receiver_status(payload: &Value, state: &Arc<(Mutex<CastStatusSnapshot>, Condvar)>) {
    let Some(status) = payload.get("status") else {
        return;
    };
    let (lock, cvar) = &**state;
    let Ok(mut guard) = lock.lock() else {
        return;
    };

    if let Some(level) = status
        .get("volume")
        .and_then(|v| v.get("level"))
        .and_then(Value::as_f64)
    {
        guard.volume = (level as f32).clamp(0.0, 1.0);
    }

    if let Some(apps) = status.get("applications").and_then(Value::as_array) {
        let matched = apps.iter().find(|app| {
            app.get("appId").and_then(Value::as_str) == Some(DEFAULT_MEDIA_RECEIVER_APP_ID)
        });
        if let Some(app) = matched {
            if let Some(tid) = app.get("transportId").and_then(Value::as_str) {
                guard.transport_id = Some(tid.to_owned());
            }
            if let Some(sid) = app.get("sessionId").and_then(Value::as_str) {
                guard.app_session_id = Some(sid.to_owned());
            }
        }
    }
    cvar.notify_all();
}

fn update_media_status(
    payload: &Value,
    state: &Arc<(Mutex<CastStatusSnapshot>, Condvar)>,
    on_event: &Option<CastEventCallback>,
) {
    let Some(first) = payload
        .get("status")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
    else {
        return;
    };

    let mut emit_event: Option<CastEvent> = None;

    {
        let (lock, cvar) = &**state;
        let Ok(mut guard) = lock.lock() else {
            return;
        };

        let prev_state = guard.player_state;

        if let Some(msid) = first.get("mediaSessionId").and_then(Value::as_i64) {
            guard.media_session_id = Some(msid);
        }
        if let Some(pos) = first.get("currentTime").and_then(Value::as_f64) {
            guard.position_seconds = pos.max(0.0);
            guard.position_updated_at = Instant::now();
        }
        if let Some(ps) = first.get("playerState").and_then(Value::as_str) {
            let new_state = match ps {
                "PLAYING" => CastPlayerState::Playing,
                "PAUSED" => CastPlayerState::Paused,
                "BUFFERING" => CastPlayerState::Buffering,
                _ => CastPlayerState::Idle,
            };
            guard.player_state = new_state;

            if new_state == CastPlayerState::Playing && prev_state != CastPlayerState::Playing {
                emit_event = Some(CastEvent::Started);
            } else if new_state == CastPlayerState::Idle {
                let idle_reason = first
                    .get("idleReason")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if idle_reason == "FINISHED" && prev_state != CastPlayerState::Idle {
                    emit_event = Some(CastEvent::TrackEnded);
                } else if idle_reason == "ERROR" {
                    emit_event = Some(CastEvent::Error(
                        "Cast receiver reported playback ERROR".to_owned(),
                    ));
                }
            }
        }
        cvar.notify_all();
    }

    if let (Some(event), Some(cb)) = (emit_event, on_event) {
        cb(event);
    }
}

/// Verificador TLS para dispositivos Google Cast en LAN: los Chromecast usan certificados
/// autofirmados de dispositivo fuera de WebPKI, igual que los clientes Cast oficiales/open-source.
#[derive(Debug)]
struct CastDeviceCertVerifier;

impl ServerCertVerifier for CastDeviceCertVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![
            SignatureScheme::RSA_PKCS1_SHA256,
            SignatureScheme::RSA_PKCS1_SHA384,
            SignatureScheme::RSA_PKCS1_SHA512,
            SignatureScheme::ECDSA_NISTP256_SHA256,
            SignatureScheme::ECDSA_NISTP384_SHA384,
            SignatureScheme::RSA_PSS_SHA256,
            SignatureScheme::RSA_PSS_SHA384,
            SignatureScheme::RSA_PSS_SHA512,
            SignatureScheme::ED25519,
        ]
    }
}

fn build_cast_tls_config() -> CastResult<ClientConfig> {
    let provider = rustls::crypto::ring::default_provider();
    let config = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(|err| CastError::Tls(err.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(CastDeviceCertVerifier))
        .with_no_client_auth();
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fragmented_frame_survives_read_timeout() {
        let message = msg_ping("test-sender");
        let mut bytes = Vec::new();
        write_message(&mut bytes, &message).expect("encode");
        let mut pending = Vec::new();
        assert!(
            read_available_message(&mut &bytes[..2], &mut pending)
                .expect("header fragment")
                .is_none()
        );
        struct Timeout;
        impl Read for Timeout {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::from(ErrorKind::TimedOut))
            }
        }
        assert!(read_available_message(&mut Timeout, &mut pending).is_err());
        assert!(
            read_available_message(&mut &bytes[2..], &mut pending)
                .expect("body")
                .is_none()
        );
        assert_eq!(
            read_available_message(&mut &[][..], &mut pending).expect("frame"),
            Some(message)
        );
    }

    #[test]
    fn repeated_finished_status_emits_one_end_event() {
        let state = Arc::new((
            Mutex::new(CastStatusSnapshot {
                player_state: CastPlayerState::Playing,
                ..CastStatusSnapshot::default()
            }),
            Condvar::new(),
        ));
        let events = Arc::new(Mutex::new(Vec::new()));
        let received = events.clone();
        let callback: Option<CastEventCallback> = Some(Arc::new(move |event| {
            received.lock().expect("lock").push(event)
        }));
        let status = json!({"status": [{"playerState": "IDLE", "idleReason": "FINISHED"}]});
        update_media_status(&status, &state, &callback);
        update_media_status(&status, &state, &callback);
        assert_eq!(*events.lock().expect("lock"), vec![CastEvent::TrackEnded]);
    }
}
