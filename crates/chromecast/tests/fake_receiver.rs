// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e: pruebas de integración con un receptor Google Cast v2 falso sobre TCP local.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sustain_chromecast::protocol::{
    CastMessage, DEFAULT_MEDIA_RECEIVER_APP_ID, NS_CONNECTION, NS_HEARTBEAT, NS_MEDIA, NS_RECEIVER,
    RECEIVER_ID, read_message, write_message,
};
use sustain_chromecast::{CastDevice, CastPlaybackService};
use sustain_domain::{PlayableId, PlaybackSource, PlaybackState, TrackId, VolumePercent};
use sustain_playback::{PlaybackEvent, PlaybackService};

const FAKE_TRANSPORT_ID: &str = "fake-transport-1";
const FAKE_SESSION_ID: &str = "fake-session-1";

struct FakeReceiverState {
    launched_app: Option<String>,
    loaded_url: Option<String>,
    loaded_title: Option<String>,
    loaded_artwork_url: Option<String>,
    fetched_range_bytes: Vec<u8>,
    last_volume: Option<f64>,
    last_seek: Option<f64>,
    commands: Vec<String>,
}

struct FakeCastReceiver {
    addr: SocketAddr,
    state: Arc<Mutex<FakeReceiverState>>,
    finish_now: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl FakeCastReceiver {
    fn start() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind fake receiver");
        let addr = listener.local_addr().expect("local addr");
        let state = Arc::new(Mutex::new(FakeReceiverState {
            launched_app: None,
            loaded_url: None,
            loaded_title: None,
            loaded_artwork_url: None,
            fetched_range_bytes: Vec::new(),
            last_volume: None,
            last_seek: None,
            commands: Vec::new(),
        }));
        let finish_now = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let st = Arc::clone(&state);
        let fin = Arc::clone(&finish_now);
        let stp = Arc::clone(&stop_flag);

        let handle = thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
            let mut current_pos = 0.0_f64;

            while !stp.load(Ordering::Acquire) {
                if fin.swap(false, Ordering::AcqRel) {
                    let finished = CastMessage::json(
                        FAKE_TRANSPORT_ID,
                        "sender-0",
                        NS_MEDIA,
                        &json!({
                            "type": "MEDIA_STATUS",
                            "status": [{
                                "mediaSessionId": 42,
                                "playerState": "IDLE",
                                "idleReason": "FINISHED",
                                "currentTime": current_pos
                            }]
                        }),
                    );
                    let _ = write_message(&mut stream, &finished);
                }

                let msg = match read_message(&mut stream) {
                    Ok(m) => m,
                    Err(sustain_chromecast::CastError::Io(ref e))
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) =>
                    {
                        continue;
                    }
                    Err(_) => break,
                };

                let Ok(payload) = msg.payload_json() else {
                    continue;
                };
                let msg_type = payload.get("type").and_then(Value::as_str).unwrap_or("");
                let req_id = payload
                    .get("requestId")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);

                if let Ok(mut guard) = st.lock() {
                    guard.commands.push(format!("{}:{msg_type}", msg.namespace));
                }

                match (msg.namespace.as_str(), msg_type) {
                    (NS_HEARTBEAT, "PING") => {
                        let pong = CastMessage::json(
                            RECEIVER_ID,
                            &msg.source_id,
                            NS_HEARTBEAT,
                            &json!({ "type": "PONG" }),
                        );
                        let _ = write_message(&mut stream, &pong);
                    }
                    (NS_RECEIVER, "LAUNCH") => {
                        let app_id = payload
                            .get("appId")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        if let Ok(mut guard) = st.lock() {
                            guard.launched_app = Some(app_id.clone());
                        }
                        let resp = CastMessage::json(
                            RECEIVER_ID,
                            &msg.source_id,
                            NS_RECEIVER,
                            &json!({
                                "type": "RECEIVER_STATUS",
                                "requestId": req_id,
                                "status": {
                                    "applications": [{
                                        "appId": app_id,
                                        "sessionId": FAKE_SESSION_ID,
                                        "transportId": FAKE_TRANSPORT_ID,
                                    }],
                                    "volume": { "level": 0.8, "muted": false }
                                }
                            }),
                        );
                        let _ = write_message(&mut stream, &resp);
                    }
                    (NS_RECEIVER, "SET_VOLUME") => {
                        if let Some(level) = payload
                            .get("volume")
                            .and_then(|v| v.get("level"))
                            .and_then(Value::as_f64)
                            && let Ok(mut guard) = st.lock()
                        {
                            guard.last_volume = Some(level);
                        }
                    }
                    (NS_MEDIA, "LOAD") => {
                        let url = payload["media"]["contentId"]
                            .as_str()
                            .unwrap_or("")
                            .to_owned();
                        let title = payload["media"]["metadata"]["title"]
                            .as_str()
                            .map(str::to_owned);
                        let art = payload["media"]["metadata"]["images"]
                            .as_array()
                            .and_then(|arr| arr.first())
                            .and_then(|img| img.get("url"))
                            .and_then(Value::as_str)
                            .map(str::to_owned);

                        // El receptor falso descarga realmente un rango HTTP del servidor local.
                        let bytes = fetch_http_range(&url, 2, 7);
                        if let Ok(mut guard) = st.lock() {
                            guard.loaded_url = Some(url);
                            guard.loaded_title = title;
                            guard.loaded_artwork_url = art;
                            guard.fetched_range_bytes = bytes;
                        }
                        current_pos = payload["currentTime"].as_f64().unwrap_or(0.0);

                        let status = CastMessage::json(
                            FAKE_TRANSPORT_ID,
                            &msg.source_id,
                            NS_MEDIA,
                            &json!({
                                "type": "MEDIA_STATUS",
                                "requestId": req_id,
                                "status": [{
                                    "mediaSessionId": 42,
                                    "playerState": "PLAYING",
                                    "currentTime": current_pos
                                }]
                            }),
                        );
                        let _ = write_message(&mut stream, &status);
                    }
                    (NS_MEDIA, "PAUSE") => {
                        let status = CastMessage::json(
                            FAKE_TRANSPORT_ID,
                            &msg.source_id,
                            NS_MEDIA,
                            &json!({
                                "type": "MEDIA_STATUS",
                                "requestId": req_id,
                                "status": [{
                                    "mediaSessionId": 42,
                                    "playerState": "PAUSED",
                                    "currentTime": current_pos
                                }]
                            }),
                        );
                        let _ = write_message(&mut stream, &status);
                    }
                    (NS_MEDIA, "PLAY") => {
                        let status = CastMessage::json(
                            FAKE_TRANSPORT_ID,
                            &msg.source_id,
                            NS_MEDIA,
                            &json!({
                                "type": "MEDIA_STATUS",
                                "requestId": req_id,
                                "status": [{
                                    "mediaSessionId": 42,
                                    "playerState": "PLAYING",
                                    "currentTime": current_pos
                                }]
                            }),
                        );
                        let _ = write_message(&mut stream, &status);
                    }
                    (NS_MEDIA, "SEEK") => {
                        current_pos = payload["currentTime"].as_f64().unwrap_or(0.0);
                        if let Ok(mut guard) = st.lock() {
                            guard.last_seek = Some(current_pos);
                        }
                        let status = CastMessage::json(
                            FAKE_TRANSPORT_ID,
                            &msg.source_id,
                            NS_MEDIA,
                            &json!({
                                "type": "MEDIA_STATUS",
                                "requestId": req_id,
                                "status": [{
                                    "mediaSessionId": 42,
                                    "playerState": "PLAYING",
                                    "currentTime": current_pos
                                }]
                            }),
                        );
                        let _ = write_message(&mut stream, &status);
                    }
                    (NS_CONNECTION, "CLOSE") if msg.destination_id == RECEIVER_ID => break,
                    _ => {}
                }
            }
        });

        Self {
            addr,
            state,
            finish_now,
            stop_flag,
            handle: Some(handle),
        }
    }

    fn trigger_track_finished(&self) {
        self.finish_now.store(true, Ordering::Release);
    }
}

impl Drop for FakeCastReceiver {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn fetch_http_range(url: &str, start: u64, end: u64) -> Vec<u8> {
    let stripped = url.strip_prefix("http://").unwrap_or(url);
    let Some((host_port, path)) = stripped.split_once('/') else {
        return Vec::new();
    };
    let Ok(mut conn) = TcpStream::connect(host_port) else {
        return Vec::new();
    };
    let req = format!(
        "GET /{path} HTTP/1.1\r\nHost: {host_port}\r\nRange: bytes={start}-{end}\r\nConnection: close\r\n\r\n"
    );
    let _ = conn.write_all(req.as_bytes());
    let mut raw = Vec::new();
    let _ = conn.read_to_end(&mut raw);
    raw.windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|idx| raw[idx + 4..].to_vec())
        .unwrap_or_default()
}

fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pred() {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    pred()
}

#[test]
fn full_playback_lifecycle_against_fake_receiver() {
    let receiver = FakeCastReceiver::start();
    let device = CastDevice {
        id: "fake-1".to_owned(),
        name: "Living Room TV".to_owned(),
        model: "Android TV".to_owned(),
        host: IpAddr::V4(Ipv4Addr::LOCALHOST),
        port: receiver.addr.port(),
    };

    let service =
        CastPlaybackService::connect_plain(device, VolumePercent::new(75).expect("volumen"))
            .expect("connect");

    let events: Arc<Mutex<Vec<PlaybackEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let events_cb = Arc::clone(&events);
    service.set_on_event(Box::new(move |ev| {
        events_cb.lock().expect("lock").push(ev);
    }));

    let mut mp3 = tempfile::Builder::new()
        .suffix(".mp3")
        .tempfile()
        .expect("tmp");
    mp3.write_all(b"ABCDEFGHIJKLMNOP").expect("write");

    service.set_track_metadata(
        Some("Test Song"),
        Some("Test Artist"),
        Some("Test Album"),
        Some((b"fake-jpg", "image/jpeg")),
    );
    let track_id = PlayableId::Library(TrackId::new(1).expect("id"));
    service
        .set_playback_range(Duration::from_secs(11), None)
        .expect("range");
    service
        .play_track(PlaybackSource::file(track_id, mp3.path().to_path_buf()))
        .expect("play");
    service.pause().expect("pause pending connection");
    assert!(wait_until(Duration::from_secs(3), || {
        matches!(service.handoff_state(), PlaybackState::Paused { track_id: id, position } if id == track_id && position >= Duration::from_secs(11))
    }));
    service.resume().expect("resume pending connection");

    assert!(wait_until(Duration::from_secs(3), || {
        matches!(service.state(), PlaybackState::Playing { .. })
    }));

    // Verifica que el receptor recibió CC1AD845, metadatos, carátula y leyó bytes con Range.
    {
        let st = receiver.state.lock().expect("lock");
        assert_eq!(
            st.launched_app.as_deref(),
            Some(DEFAULT_MEDIA_RECEIVER_APP_ID)
        );
        assert_eq!(st.loaded_title.as_deref(), Some("Test Song"));
        assert!(st.loaded_artwork_url.is_some());
        assert_eq!(st.fetched_range_bytes, b"CDEFGH");
    }

    // Pausa, reanuda, seek y volumen.
    service.pause().expect("pause");
    assert!(wait_until(Duration::from_secs(2), || {
        matches!(service.state(), PlaybackState::Paused { .. })
    }));

    service.resume().expect("resume");
    assert!(wait_until(Duration::from_secs(2), || {
        matches!(service.state(), PlaybackState::Playing { .. })
    }));

    service.seek(Duration::from_secs(33)).expect("seek");
    service
        .set_volume(VolumePercent::new(50).expect("volumen"))
        .expect("set_volume");

    assert!(wait_until(Duration::from_secs(2), || {
        let st = receiver.state.lock().expect("lock");
        st.last_seek.is_some_and(|s| (s - 33.0).abs() < 0.1)
            && st.last_volume.is_some_and(|v| (v - 0.5).abs() < 0.05)
    }));

    // Simula fin de pista -> debe entregar PlaybackEvent::TrackEnded.
    receiver.trigger_track_finished();
    assert!(wait_until(Duration::from_secs(2), || {
        service.poll_events();
        events
            .lock()
            .expect("lock")
            .contains(&PlaybackEvent::TrackEnded)
    }));

    // Sustain300e: siguiente pista y órdenes inmediatas esperan la nueva sesión.
    let next = PlayableId::Library(TrackId::new(2).expect("id"));
    service
        .play_track(PlaybackSource::file(next, mp3.path().to_path_buf()))
        .expect("next");
    service.pause().expect("pause while loading");
    assert!(wait_until(Duration::from_secs(3), || {
        matches!(service.state(), PlaybackState::Paused { track_id, .. } if track_id == next)
    }));
    service.resume().expect("resume next");
    assert!(wait_until(
        Duration::from_secs(2),
        || matches!(service.state(), PlaybackState::Playing { track_id, .. } if track_id == next)
    ));
    service.prepare_for_sleep().expect("sleep");
    assert!(wait_until(Duration::from_secs(2), || matches!(
        service.state(),
        PlaybackState::Paused { .. }
    )));

    // El receptor usa un puerto efímero (como los grupos), nunca se fuerza 8009.
    assert_eq!(service.device().port, receiver.addr.port());
    receiver.stop_flag.store(true, Ordering::Release);
    assert!(wait_until(Duration::from_secs(3), || {
        service.poll_events();
        service.output_disconnected()
            && events
                .lock()
                .expect("lock")
                .contains(&PlaybackEvent::PauseRequested)
    }));
}
