// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e: pruebas unitarias y de integración de Koito con servidor HTTP falso local.
use super::*;
use std::{
    io::Read,
    net::TcpListener,
    sync::atomic::{AtomicUsize, Ordering},
};
use sustain_domain::{
    PlaySource, SongOptions, TrackId, TrackLocation, TrackMetadata, TrackRelativePath,
};
use sustain_library_store::SqliteLibraryStore;

#[derive(Debug)]
struct CapturedRequest {
    request_line: String,
    authorization: Option<String>,
    body: Value,
}

fn mock_server(statuses: Vec<u16>) -> (String, mpsc::Receiver<CapturedRequest>, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("servidor falso");
    let url = format!("http://{}", listener.local_addr().expect("dirección"));
    let (sender, receiver) = mpsc::channel();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = hits.clone();
    std::thread::spawn(move || {
        for status in statuses {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            hits_clone.fetch_add(1, Ordering::SeqCst);
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .expect("tiempo límite");
            let mut bytes = Vec::new();
            let mut byte = [0];
            while !bytes.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).expect("cabecera");
                bytes.push(byte[0]);
            }
            let headers = String::from_utf8(bytes).expect("HTTP");
            let mut lines = headers.lines();
            let request_line = lines.next().unwrap_or_default().to_owned();
            let mut length = 0usize;
            let mut authorization = None;
            for line in lines {
                let lower = line.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    length = v.trim().parse().expect("longitud");
                } else if lower.starts_with("authorization:") {
                    authorization = line.split_once(':').map(|(_, v)| v.trim().to_owned());
                }
            }
            let mut body_bytes = vec![0; length];
            stream.read_exact(&mut body_bytes).expect("cuerpo");
            let body: Value = serde_json::from_slice(&body_bytes).expect("JSON");
            sender
                .send(CapturedRequest {
                    request_line,
                    authorization,
                    body,
                })
                .expect("petición capturada");
            let reason = match status {
                200 => "OK",
                400 => "Bad Request",
                500 => "Internal Server Error",
                _ => "Status",
            };
            let resp = r#"{"status":"ok"}"#;
            let _ = write!(
                stream,
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp}",
                resp.len()
            );
        }
    });
    (url, receiver, hits)
}

fn test_store() -> Arc<SqliteLibraryStore> {
    let store = Arc::new(SqliteLibraryStore::open_in_memory().expect("SQLite de prueba"));
    store
        .save_track(Track {
            id: TrackId::new(1).expect("id"),
            location: TrackLocation::available(
                TrackRelativePath::new(PathBuf::from("test.flac")).expect("ruta"),
            ),
            metadata: TrackMetadata {
                artist: Some("Artista Prueba".into()),
                title: Some("Canción Prueba".into()),
                album: Some("Álbum Prueba".into()),
                duration: Some(Duration::from_secs(215)),
                ..TrackMetadata::default()
            },
            rating: Default::default(),
            statistics: Default::default(),
            checked: true,
            file_size_bytes: None,
            has_embedded_artwork: None,
            file_modified_at: None,
        })
        .expect("pista");
    store
}

fn test_worker(
    store: Arc<SqliteLibraryStore>,
    path: &Path,
    url: &str,
    options: KoitoSettings,
) -> Worker {
    let activated_at = options.enabled.then_some(1_900_000);
    Worker {
        store,
        path: path.into(),
        credentials: Some(Credentials {
            url: url.into(),
            token: "tok-prueba-123".into(), // gitleaks:allow (token ficticio de prueba)
        }),
        options,
        activated_at,
        client: Client::new(),
        status: Arc::new(Mutex::new(Status::default())),
        retry: Retry::default(),
        batch_limit: std::cell::Cell::new(super::MAX_BATCH),
    }
}

#[test]
fn empty_queue_sends_nothing() {
    let store = test_store();
    let dir = tempfile::tempdir().expect("dir");
    let (url, _rx, hits) = mock_server(vec![200]);
    let worker = test_worker(
        store,
        &dir.path().join("koito.json"),
        &url,
        KoitoSettings {
            enabled: true,
            koito_desde: Some(0),
        },
    );
    worker.send_batch(2_000_000).expect("cola vacía");
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[test]
fn disabled_by_default_and_never_sends() {
    let defaults = KoitoSettings::default();
    assert!(!defaults.enabled);
    assert_eq!(defaults.koito_desde, None);

    let store = test_store();
    store
        .record_play_event(
            TrackId::new(1).expect("id"),
            1_950_000,
            PlaySource::Laptop,
            1,
        )
        .expect("evento");
    let dir = tempfile::tempdir().expect("dir");
    let (url, _rx, hits) = mock_server(vec![200]);
    let worker = test_worker(
        store.clone(),
        &dir.path().join("koito.json"),
        &url,
        defaults,
    );
    worker.send_batch(2_000_000).expect("desactivado");
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    assert_eq!(store.koito_status(0).expect("estado").pending, 1);
}

#[test]
fn batch_of_50_oldest_first_without_14_day_expiry() {
    let store = test_store();
    // 55 eventos, incluyendo varios con más de 14 días de antigüedad (hace > 30 días).
    let now = 2_000_000_000_i64;
    let base = now - 40 * 86_400;
    for i in 0..55_i64 {
        store
            .record_play_event(
                TrackId::new(1).expect("id"),
                base + i * 10,
                PlaySource::Laptop,
                1,
            )
            .expect("evento");
    }
    let dir = tempfile::tempdir().expect("dir");
    let (url, rx, hits) = mock_server(vec![200, 200]);
    let worker = test_worker(
        store.clone(),
        &dir.path().join("koito.json"),
        &url,
        KoitoSettings {
            enabled: true,
            koito_desde: Some(0),
        },
    );

    // Primer lote: 50 más antiguos en orden ascendente.
    worker.send_batch(now).expect("lote 1");
    let req1 = rx.recv_timeout(Duration::from_secs(5)).expect("req 1");
    assert_eq!(
        req1.request_line,
        "POST /apis/listenbrainz/1/submit-listens HTTP/1.1"
    );
    assert_eq!(req1.authorization.as_deref(), Some("Token tok-prueba-123"));
    assert_eq!(req1.body["listen_type"], "import");
    let payload1 = req1.body["payload"].as_array().expect("payload 1");
    assert_eq!(payload1.len(), 50);
    assert_eq!(payload1[0]["listened_at"], base);
    assert_eq!(payload1[49]["listened_at"], base + 490);
    assert_eq!(
        payload1[0]["track_metadata"]["additional_info"]["submission_client"],
        "Sustain300e"
    );
    assert_eq!(
        payload1[0]["track_metadata"]["additional_info"]["media_player"],
        "Sustain300e"
    );
    assert_eq!(
        payload1[0]["track_metadata"]["additional_info"]["origin"],
        "laptop"
    );
    assert_eq!(
        payload1[0]["track_metadata"]["additional_info"]["duration"],
        215
    );
    assert_eq!(store.koito_status(0).expect("estado").pending, 5);

    // Segundo lote: los 5 restantes.
    worker.send_batch(now).expect("lote 2");
    let req2 = rx.recv_timeout(Duration::from_secs(5)).expect("req 2");
    let payload2 = req2.body["payload"].as_array().expect("payload 2");
    assert_eq!(payload2.len(), 5);
    assert_eq!(payload2[0]["listened_at"], base + 500);
    assert_eq!(payload2[4]["listened_at"], base + 540);
    assert_eq!(store.koito_status(0).expect("estado").pending, 0);
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[test]
fn ipod_repeats_spaced_by_track_duration() {
    let store = test_store();
    store
        .record_play_event(TrackId::new(1).expect("id"), 1_950_000, PlaySource::Ipod, 4)
        .expect("evento ipod");
    let dir = tempfile::tempdir().expect("dir");
    let (url, rx, _hits) = mock_server(vec![200]);
    let worker = test_worker(
        store.clone(),
        &dir.path().join("koito.json"),
        &url,
        KoitoSettings {
            enabled: true,
            koito_desde: Some(0),
        },
    );
    worker.send_batch(2_000_000).expect("envío ipod");
    let req = rx.recv_timeout(Duration::from_secs(5)).expect("req");
    let payload = req.body["payload"].as_array().expect("payload");
    assert_eq!(payload.len(), 4);
    let timestamps: Vec<i64> = payload
        .iter()
        .map(|item| item["listened_at"].as_i64().expect("ts"))
        .collect();
    assert_eq!(timestamps, vec![1_949_355, 1_949_570, 1_949_785, 1_950_000]);
    assert_eq!(
        payload[0]["track_metadata"]["additional_info"]["origin"],
        "ipod"
    );
    assert_eq!(store.koito_status(0).expect("estado").pending, 0);
}

#[test]
fn http_4xx_marks_rejected_without_retry_loop() {
    let store = test_store();
    store
        .record_play_event(
            TrackId::new(1).expect("id"),
            1_950_000,
            PlaySource::Laptop,
            1,
        )
        .expect("evento");
    let dir = tempfile::tempdir().expect("dir");
    let (url, _rx, hits) = mock_server(vec![400, 200]);
    let worker = test_worker(
        store.clone(),
        &dir.path().join("koito.json"),
        &url,
        KoitoSettings {
            enabled: true,
            koito_desde: Some(0),
        },
    );
    worker.send_batch(2_000_000).expect("4xx manejado");
    assert_eq!(store.koito_status(0).expect("estado").pending, 0);
    // Un segundo intento no debe volver a enviar el evento rechazado.
    worker.send_batch(2_000_001).expect("sin bucle");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[test]
fn network_failure_and_5xx_retry_without_duplicating() {
    let store = test_store();
    store
        .record_play_event(
            TrackId::new(1).expect("id"),
            1_950_000,
            PlaySource::Laptop,
            1,
        )
        .expect("evento");
    let dir = tempfile::tempdir().expect("dir");

    // 1) Red caída (puerto cerrado).
    let dead_listener = TcpListener::bind("127.0.0.1:0").expect("puerto");
    let dead_url = format!("http://{}", dead_listener.local_addr().expect("addr"));
    drop(dead_listener);
    let mut worker = test_worker(
        store.clone(),
        &dir.path().join("koito.json"),
        &dead_url,
        KoitoSettings {
            enabled: true,
            koito_desde: Some(0),
        },
    );
    assert_eq!(worker.send_batch(2_000_000), Err(Error::Network));
    assert_eq!(store.koito_status(0).expect("estado").pending, 1);

    // 2) Servidor responde 500 y luego 200.
    let (url, rx, hits) = mock_server(vec![500, 200]);
    worker.credentials = Some(Credentials {
        url,
        token: "tok-prueba-123".into(), // gitleaks:allow (token ficticio de prueba)
    });
    assert_eq!(worker.send_batch(2_000_001), Err(Error::Network));
    let _ = rx.recv_timeout(Duration::from_secs(5)).expect("req 500");
    assert_eq!(store.koito_status(0).expect("estado").pending, 1);

    worker.send_batch(2_000_002).expect("reintento 200");
    let req_ok = rx.recv_timeout(Duration::from_secs(5)).expect("req 200");
    assert_eq!(req_ok.body["payload"].as_array().expect("arr").len(), 1);
    assert_eq!(store.koito_status(0).expect("estado").pending, 0);

    // 3) Otro send_batch ya no envía nada (sin duplicar).
    worker.send_batch(2_000_003).expect("ya enviado");
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[test]
fn excludes_voice_memos_and_empty_metadata() {
    let store = test_store();
    // Pista 2: nota de voz.
    store
        .save_track(Track {
            id: TrackId::new(2).expect("id"),
            location: TrackLocation::available(
                TrackRelativePath::new(PathBuf::from("memo.m4a")).expect("ruta"),
            ),
            metadata: TrackMetadata {
                artist: Some("Artista de prueba".into()),
                title: Some("Nota".into()),
                ..TrackMetadata::default()
            },
            rating: Default::default(),
            statistics: Default::default(),
            checked: true,
            file_size_bytes: None,
            has_embedded_artwork: None,
            file_modified_at: None,
        })
        .expect("pista 2");
    store
        .save_song_options(
            TrackId::new(2).expect("id"),
            SongOptions {
                media_type: MediaType::VoiceMemo,
                ..SongOptions::default()
            },
        )
        .expect("opciones");
    // Pista 3: sin artista.
    store
        .save_track(Track {
            id: TrackId::new(3).expect("id"),
            location: TrackLocation::available(
                TrackRelativePath::new(PathBuf::from("sin_artista.mp3")).expect("ruta"),
            ),
            metadata: TrackMetadata {
                artist: Some("   ".into()),
                title: Some("Sin artista".into()),
                ..TrackMetadata::default()
            },
            rating: Default::default(),
            statistics: Default::default(),
            checked: true,
            file_size_bytes: None,
            has_embedded_artwork: None,
            file_modified_at: None,
        })
        .expect("pista 3");

    store
        .record_play_event(
            TrackId::new(2).expect("id"),
            1_950_000,
            PlaySource::Laptop,
            1,
        )
        .expect("ev 2");
    store
        .record_play_event(
            TrackId::new(3).expect("id"),
            1_950_010,
            PlaySource::Laptop,
            1,
        )
        .expect("ev 3");

    let dir = tempfile::tempdir().expect("dir");
    let (url, _rx, hits) = mock_server(vec![200]);
    let worker = test_worker(
        store.clone(),
        &dir.path().join("koito.json"),
        &url,
        KoitoSettings {
            enabled: true,
            koito_desde: Some(0),
        },
    );
    worker.send_batch(2_000_000).expect("filtrado");
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    assert_eq!(store.koito_status(0).expect("estado").pending, 0);
}

#[test]
fn koito_desde_prevents_accidental_history_send() {
    let store = test_store();
    // Evento anterior a la activación (1_900_000) y evento posterior.
    store
        .record_play_event(
            TrackId::new(1).expect("id"),
            1_800_000,
            PlaySource::Laptop,
            1,
        )
        .expect("viejo");
    store
        .record_play_event(
            TrackId::new(1).expect("id"),
            1_950_000,
            PlaySource::Laptop,
            1,
        )
        .expect("nuevo");
    let dir = tempfile::tempdir().expect("dir");
    let (url, rx, _hits) = mock_server(vec![200]);
    let worker = test_worker(
        store.clone(),
        &dir.path().join("koito.json"),
        &url,
        KoitoSettings {
            enabled: true,
            koito_desde: None,
        },
    );
    worker.send_batch(2_000_000).expect("envío");
    let req = rx.recv_timeout(Duration::from_secs(5)).expect("req");
    let payload = req.body["payload"].as_array().expect("payload");
    assert_eq!(payload.len(), 1);
    assert_eq!(payload[0]["listened_at"], 1_950_000);
}

#[test]
fn credentials_saved_with_0600_and_loaded() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("koito.json");
    let creds = Credentials {
        url: "http://127.0.0.1:4110".into(),
        token: "secreto-falso".into(),
    };
    creds.save(&path).expect("guardar");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&path).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    let loaded = Credentials::load(&path).expect("cargar");
    assert_eq!(loaded.url, creds.url);
    assert_eq!(loaded.token, creds.token);
}

#[test]
fn lastfm_pending_has_no_14_day_expiry() {
    let store = test_store();
    let now = 2_000_000_000_i64;
    let old = now - 60 * 86_400; // Hace 60 días.
    store
        .record_play_event(TrackId::new(1).expect("id"), old, PlaySource::Laptop, 1)
        .expect("evento viejo");
    let pending = store.pending_scrobbles(now).expect("pendientes lastfm");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].timestamp, old);
}

#[test]
fn migration_v49_preserves_existing_play_events() {
    let dir = tempfile::tempdir().expect("dir");
    let db_path = dir.path().join("copia.sqlite");
    // Crear base actual, insertar pista y evento, y verificar que koito_outbox existe sin alterar play_events.
    {
        let store = SqliteLibraryStore::open(&db_path, dir.path().join("cache")).expect("abrir");
        store
            .save_track(Track {
                id: TrackId::new(1).expect("id"),
                location: TrackLocation::available(
                    TrackRelativePath::new(PathBuf::from("migracion.flac")).expect("ruta"),
                ),
                metadata: TrackMetadata {
                    artist: Some("Artista".into()),
                    title: Some("Título".into()),
                    ..TrackMetadata::default()
                },
                rating: Default::default(),
                statistics: Default::default(),
                checked: true,
                file_size_bytes: None,
                has_embedded_artwork: None,
                file_modified_at: None,
            })
            .expect("pista");
        store
            .record_play_event(
                TrackId::new(1).expect("id"),
                1_700_000_000,
                PlaySource::Ipod,
                2,
            )
            .expect("evento");
    }
    // Simular copia en versión 48 (sin koito_outbox) y reabrir para disparar la migración 49.
    {
        let conn = rusqlite::Connection::open(&db_path).expect("sqlite");
        conn.execute("DROP TABLE koito_outbox", []).expect("drop");
        conn.pragma_update(None, "user_version", 48_u32)
            .expect("v48");
    }
    let reopened =
        SqliteLibraryStore::open(&db_path, dir.path().join("cache")).expect("migrar a v49");
    let pending = reopened
        .pending_koito(2_000_000_000, 0)
        .expect("pendientes koito");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].timestamp, 1_700_000_000);
    assert_eq!(pending[0].play_count, 2);
    assert_eq!(pending[0].source, PlaySource::Ipod);
}

#[test]
fn token_or_route_errors_retry_and_never_discard() {
    let store = test_store();
    store
        .record_play_event(
            TrackId::new(1).expect("id"),
            1_950_000,
            PlaySource::Laptop,
            1,
        )
        .expect("evento");
    let dir = tempfile::tempdir().expect("dir");
    let (url, _rx, hits) = mock_server(vec![401, 404, 429]);
    let worker = test_worker(
        store.clone(),
        &dir.path().join("koito.json"),
        &url,
        KoitoSettings {
            enabled: true,
            koito_desde: Some(0),
        },
    );
    for now in [2_000_000, 2_000_001, 2_000_002] {
        assert_eq!(worker.send_batch(now), Err(Error::Network));
    }
    assert_eq!(hits.load(Ordering::SeqCst), 3);
    // Nada se descartó: sigue pendiente para cuando se corrija el token o la ruta.
    assert_eq!(store.koito_status(0).expect("estado").pending, 1);
}

#[test]
fn one_bad_event_does_not_discard_the_rest_of_the_batch() {
    let store = test_store();
    for ts in [1_950_000, 1_950_100] {
        store
            .record_play_event(TrackId::new(1).expect("id"), ts, PlaySource::Laptop, 1)
            .expect("evento");
    }
    let dir = tempfile::tempdir().expect("dir");
    // Lote completo rechazado; reenvío por evento: el primero entra, el segundo es el malo.
    let (url, _rx, hits) = mock_server(vec![400, 200, 400]);
    let worker = test_worker(
        store.clone(),
        &dir.path().join("koito.json"),
        &url,
        KoitoSettings {
            enabled: true,
            koito_desde: Some(0),
        },
    );
    worker.send_batch(2_000_000).expect("lote");
    assert_eq!(hits.load(Ordering::SeqCst), 3);
    assert_eq!(store.koito_status(0).expect("estado").pending, 0);
    let sent: i64 = {
        let status = store.koito_status(0).expect("estado");
        status.last_sent.map(|_| 1).unwrap_or(0)
    };
    assert_eq!(sent, 1, "el evento bueno quedó marcado como enviado");
}

#[test]
fn activation_time_survives_restart() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("koito.json");
    let first = super::persisted_activation(&path);
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(super::persisted_activation(&path), first);
}

#[test]
fn batch_shrinks_on_timeout_and_grows_back_after_success() {
    let store = test_store();
    for ts in 0..8 {
        store
            .record_play_event(
                TrackId::new(1).expect("id"),
                1_950_000 + ts * 300,
                PlaySource::Laptop,
                1,
            )
            .expect("evento");
    }
    let dir = tempfile::tempdir().expect("dir");
    let dead = TcpListener::bind("127.0.0.1:0").expect("puerto");
    let dead_url = format!("http://{}", dead.local_addr().expect("addr"));
    drop(dead);
    let worker = test_worker(
        store.clone(),
        &dir.path().join("koito.json"),
        &dead_url,
        KoitoSettings {
            enabled: true,
            koito_desde: Some(0),
        },
    );
    assert_eq!(worker.batch_limit.get(), super::MAX_BATCH);
    assert_eq!(worker.send_batch(2_000_000), Err(Error::Network));
    assert_eq!(worker.batch_limit.get(), super::MAX_BATCH / 2);
    for _ in 0..8 {
        let _ = worker.send_batch(2_000_001);
    }
    assert_eq!(worker.batch_limit.get(), 1, "nunca baja de 1");
    let (url, rx, _hits) = mock_server(vec![200]);
    let mut worker = worker;
    worker.credentials = Some(Credentials {
        url,
        token: "tok-prueba-123".into(), // gitleaks:allow (token ficticio de prueba)
    });
    worker.send_batch(2_000_002).expect("envío con límite 1");
    let req = rx.recv_timeout(Duration::from_secs(5)).expect("req");
    assert_eq!(req.body["payload"].as_array().expect("arr").len(), 1);
    assert_eq!(worker.batch_limit.get(), 2, "crece tras un éxito");
    assert_eq!(store.koito_status(0).expect("estado").pending, 7);
}
