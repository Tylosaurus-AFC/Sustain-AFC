// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e: solamente claves ficticias y HTTP local; nunca cuentas reales.
use super::*;
use std::{io::Read, net::TcpListener};
use sustain_domain::{PlaySource, TrackLocation, TrackMetadata, TrackRelativePath};
use sustain_library_store::SqliteLibraryStore;

fn credentials() -> Credentials {
    Credentials {
        data: json!({"api_key":"fake-key", "shared_secret":"fake-secret", "session_key":"fake-session", "username":"test-user"}),
    }
}

fn server(response: Value) -> (Client, mpsc::Receiver<BTreeMap<String, String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("servidor falso");
    let endpoint = format!("http://{}/", listener.local_addr().expect("dirección"));
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("conexión");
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
        let length = headers
            .lines()
            .find_map(|line| {
                line.to_ascii_lowercase()
                    .strip_prefix("content-length:")
                    .and_then(|n| n.trim().parse::<usize>().ok())
            })
            .expect("longitud");
        let mut body = vec![0; length];
        stream.read_exact(&mut body).expect("formulario");
        sender
            .send(url::form_urlencoded::parse(&body).into_owned().collect())
            .expect("petición capturada");
        let body = response.to_string();
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).expect("respuesta falsa");
    });
    (Client::new(&endpoint), receiver)
}

fn store() -> Arc<SqliteLibraryStore> {
    let store = Arc::new(SqliteLibraryStore::open_in_memory().expect("SQLite de prueba"));
    store
        .save_track(Track {
            id: TrackId::new(1).expect("id"),
            location: TrackLocation::available(
                TrackRelativePath::new(PathBuf::from("test.flac")).expect("ruta"),
            ),
            metadata: TrackMetadata {
                artist: Some("Artista ñ & prueba".into()),
                title: Some("Título + prueba".into()),
                album: Some("Álbum".into()),
                duration: Some(Duration::from_secs(240)),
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

fn worker(store: Arc<SqliteLibraryStore>, path: &Path, client: Client) -> Worker {
    Worker {
        store,
        path: path.into(),
        credentials: Some(credentials()),
        options: LastfmSettings::default(),
        client,
        token: None,
        status: Arc::new(Mutex::new(Status::default())),
        retry: Retry::default(),
        legacy_queue: None,
        last_adjusted_ts: std::cell::Cell::new(None),
    }
}

fn accepted(count: usize) -> Value {
    json!({"scrobbles":{"scrobble":(0..count).map(|_| json!({"ignoredMessage":{"code":"0"}})).collect::<Vec<_>>()}})
}

#[test]
fn signature_sorted_utf8_and_encoded_form() {
    let (client, request) = server(json!({"token":"fake-token"}));
    client
        .call(&credentials(), "auth.getToken", BTreeMap::new(), false)
        .expect("token");
    let parameters = request
        .recv_timeout(Duration::from_secs(5))
        .expect("formulario");
    // Vector independiente: md5(api_keyfake-keymethodauth.getTokenfake-secret).
    assert_eq!(parameters["api_sig"], "f0ccb82172136c0f32b587c214d6cda1");
    let parameters = BTreeMap::from([("z".into(), "ñ".into()), ("a".into(), "+ &".into())]);
    let sig = signature(&parameters, "fake-secret");
    let mut with_format = parameters;
    with_format.insert("format".into(), "json".into());
    assert_eq!(sig, signature(&with_format, "fake-secret"));
}

#[test]
fn batches_of_50_keep_ipod_progress_and_do_not_repeat_sent_events() {
    let store = store();
    for timestamp in 1_999_948..=2_000_000 {
        store
            .record_play_event(TrackId::new(1).expect("id"), timestamp, PlaySource::Ipod, 1)
            .expect("evento");
    }
    let directory = tempfile::tempdir().expect("directorio");
    let (client, request) = server(accepted(50));
    let mut worker = worker(store.clone(), &directory.path().join("lastfm.json"), client);
    worker.send_batch(2_000_010).expect("primer lote");
    let parameters = request
        .recv_timeout(Duration::from_secs(5))
        .expect("petición");
    assert!(parameters.contains_key("artist[49]"));
    assert!(!parameters.contains_key("artist[50]"));
    assert_eq!(parameters["track[0]"], "Título + prueba");
    assert_eq!(parameters["artist[0]"], "Artista ñ & prueba");
    assert_eq!(parameters["timestamp[0]"], "1999948");
    assert_eq!(parameters["timestamp[49]"], "1999997");
    assert_eq!(store.scrobble_status().expect("estado").pending, 3);
    let (client, request) = server(accepted(3));
    worker.client = client;
    worker.send_batch(2_000_011).expect("resto");
    assert_eq!(
        request
            .recv_timeout(Duration::from_secs(5))
            .expect("petición")["timestamp[2]"],
        "2000000"
    );
    assert_eq!(store.scrobble_status().expect("estado").pending, 0);
    worker.send_batch(2_000_012).expect("sin reenviar");
    assert_eq!(
        store.scrobble_status().expect("estado").last_sent,
        Some(2_000_011)
    );
}

#[test]
fn aggregated_ipod_retries_only_the_unaccepted_timestamp() {
    // Sustain300e: no mezclar varias repeticiones del mismo evento en una
    // respuesta que puede aceptar entradas no consecutivas (0, 5, 0).
    let store = store();
    store
        .record_play_event(TrackId::new(1).expect("id"), 2_000_000, PlaySource::Ipod, 3)
        .expect("evento");
    let directory = tempfile::tempdir().expect("directorio");
    let (client, request) = server(accepted(1));
    let mut worker = worker(store.clone(), &directory.path().join("lastfm.json"), client);
    worker.send_batch(2_000_010).expect("primera repetición");
    let parameters = request
        .recv_timeout(Duration::from_secs(5))
        .expect("petición");
    assert_eq!(parameters["timestamp[0]"], "1999520");
    assert!(!parameters.contains_key("timestamp[1]"));
    assert_eq!(store.scrobble_status().expect("estado").pending, 2);

    let (client, request) =
        server(json!({"scrobbles":{"scrobble":{"ignoredMessage":{"code":"5"}}}}));
    worker.client = client;
    assert_eq!(worker.send_batch(2_000_011), Err(Error::Network));
    assert_eq!(
        request
            .recv_timeout(Duration::from_secs(5))
            .expect("aplazada")["timestamp[0]"],
        "1999760"
    );
    assert_eq!(store.scrobble_status().expect("estado").pending, 2);

    for timestamp in ["1999760", "2000000"] {
        let (client, request) = server(accepted(1));
        worker.client = client;
        worker.send_batch(2_000_012).expect("reanudar");
        assert_eq!(
            request
                .recv_timeout(Duration::from_secs(5))
                .expect("petición")["timestamp[0]"],
            timestamp
        );
    }
    assert_eq!(store.scrobble_status().expect("estado").pending, 0);
    worker.send_batch(2_000_013).expect("sin reenvío");
}

#[test]
fn offline_and_invalid_session_keep_queue_until_reconnected() {
    let store = store();
    store
        .record_play_event(
            TrackId::new(1).expect("id"),
            2_000_000,
            PlaySource::Laptop,
            1,
        )
        .expect("evento");
    let directory = tempfile::tempdir().expect("directorio");
    let (client, request) = server(json!({"error":9,"message":"invalid fake session"}));
    let mut worker = worker(store.clone(), &directory.path().join("lastfm.json"), client);
    let error = worker.send_batch(2_000_010).expect_err("sesión inválida");
    request
        .recv_timeout(Duration::from_secs(5))
        .expect("petición");
    assert_eq!(error, Error::Api(9));
    worker.report(error);
    assert!(worker.status.lock().expect("estado").reconnect);
    assert_eq!(store.scrobble_status().expect("estado").pending, 1);
    let listener = TcpListener::bind("127.0.0.1:0").expect("puerto");
    let endpoint = format!("http://{}/", listener.local_addr().expect("dirección"));
    drop(listener);
    worker.client = Client::new(&endpoint);
    assert_eq!(worker.send_batch(2_000_010), Err(Error::Network));
    assert_eq!(store.scrobble_status().expect("estado").pending, 1);
    let now = Instant::now();
    worker.retry.failed(now);
    assert!(!worker.retry.ready(now + Duration::from_secs(9)));
    assert!(worker.retry.ready(now + Duration::from_secs(10)));
    worker.retry.failed(now);
    assert!(!worker.retry.ready(now + Duration::from_secs(19)));
    worker.command(Command::Wake).expect("red recuperada");
    assert!(worker.retry.ready(now));
    let (client, request) = server(accepted(1));
    worker.client = client;
    worker.send_batch(2_000_020).expect("reintento");
    request
        .recv_timeout(Duration::from_secs(5))
        .expect("petición");
    assert_eq!(store.scrobble_status().expect("estado").pending, 0);
}

#[test]
fn old_events_stay_pending_and_muted_events_never_enter_queue() {
    let store = store();
    let id = TrackId::new(1).expect("id");
    store
        .record_play_event(id, 1, PlaySource::Ipod, 1)
        .expect("viejo");
    for (app_muted, system_muted) in [(true, false), (false, true), (true, true)] {
        assert!(!eligible(
            LastfmSettings::default(),
            app_muted,
            system_muted
        ));
        store
            .record_play_event_for_scrobble(
                id,
                2_000_000,
                PlaySource::Laptop,
                1,
                eligible(LastfmSettings::default(), app_muted, system_muted),
            )
            .expect("silencio");
    }
    assert!(!eligible(
        LastfmSettings {
            enabled: false,
            ..LastfmSettings::default()
        },
        false,
        false
    ));
    assert!(eligible(
        LastfmSettings {
            skip_muted: false,
            ..LastfmSettings::default()
        },
        true,
        true
    ));
    // Decisión de diseño (20 dic 2026): lo viejo ya no caduca; queda pendiente (se ajusta la fecha al enviar).
    // Los silenciados no entran nunca a la cola.
    assert_eq!(store.pending_scrobbles(2_000_001).expect("cola").len(), 1);
    assert_eq!(store.play_events().expect("historial conservado").len(), 4);
    assert_eq!(store.scrobble_status().expect("estado").pending, 1);
}

#[test]
fn token_session_disconnect_and_single_import_with_private_permissions() {
    let directory = tempfile::tempdir().expect("directorio");
    let path = directory.path().join("lastfm.json");
    let legacy = directory.path().join("legacy.json");
    fs::write(&legacy, credentials().data.to_string()).expect("credenciales ficticias");
    let loaded = Credentials::load(&path, Some(&legacy)).expect("importación");
    assert_eq!(loaded.get("api_key"), "fake-key");
    let (client, request) = server(json!({"token":"fake-token"}));
    let mut worker = worker(store(), &path, client);
    worker.report(Error::Credentials);
    worker.command(Command::Connect).expect("conectar");
    request
        .recv_timeout(Duration::from_secs(5))
        .expect("petición");
    let status = worker.status.lock().expect("estado");
    assert!(
        status
            .authorization_url
            .as_ref()
            .expect("URL")
            .contains("token=fake-token")
    );
    assert_eq!(status.error, None);
    drop(status);
    let (client, request) =
        server(json!({"session":{"key":"new-fake-session","name":"fake-user"}}));
    worker.client = client;
    worker.command(Command::Authorized).expect("autorizar");
    assert_eq!(
        request
            .recv_timeout(Duration::from_secs(5))
            .expect("petición")["token"],
        "fake-token"
    );
    assert_eq!(
        Credentials::load(&path, None)
            .expect("persistencia")
            .get("session_key"),
        "new-fake-session"
    );
    worker.command(Command::Disconnect).expect("desconectar");
    assert_eq!(
        Credentials::load(&path, Some(&legacy))
            .expect("no reimportar")
            .get("session_key"),
        ""
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).expect("archivo").permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn now_playing_options_and_partial_rejections() {
    let store = store();
    let directory = tempfile::tempdir().expect("directorio");
    let (client, request) = server(json!({"nowplaying":{}}));
    let mut worker = worker(store.clone(), &directory.path().join("lastfm.json"), client);
    worker.options.now_playing = false;
    worker
        .command(Command::NowPlaying(TrackId::new(1).expect("id"), false))
        .expect("desactivado");
    assert!(request.try_recv().is_err());
    worker.options.now_playing = true;
    worker.options.skip_muted = false;
    worker
        .command(Command::NowPlaying(TrackId::new(1).expect("id"), false))
        .expect("sonando");
    let parameters = request
        .recv_timeout(Duration::from_secs(5))
        .expect("petición");
    assert_eq!(parameters["method"], "track.updateNowPlaying");
    assert_eq!(parameters["duration"], "240");
    let (client, request) = server(
        json!({"scrobbles":{"scrobble":[{"ignoredMessage":{"code":"0"}},{"ignoredMessage":{"code":"5"}}]}}),
    );
    worker.client = client;
    for time in [2_000_000, 2_000_001] {
        store
            .record_play_event(TrackId::new(1).expect("id"), time, PlaySource::Laptop, 1)
            .expect("evento");
    }
    assert_eq!(worker.send_batch(2_000_010), Err(Error::Network));
    request
        .recv_timeout(Duration::from_secs(5))
        .expect("petición");
    assert_eq!(store.scrobble_status().expect("estado").pending, 1);
}

#[test]
fn imports_only_external_unsent_once_without_changing_legacy_database() {
    let directory = tempfile::tempdir().expect("directorio");
    let legacy = directory.path().join("datos.db");
    {
        let connection = rusqlite::Connection::open(&legacy).expect("base sintética");
        connection.execute_batch("CREATE TABLE reproducciones(id INTEGER PRIMARY KEY,artista TEXT,titulo TEXT,album TEXT,segundos INTEGER,momento INTEGER,enviado INTEGER); CREATE TABLE sustain_visto(id INTEGER PRIMARY KEY,total INTEGER); INSERT INTO reproducciones VALUES(1,'Artista','Pendiente','Álbum',240,2000000,0),(2,'Artista','Enviada','Álbum',240,2000001,1),(3,'Artista','Caducada','Álbum',240,1,2);").expect("historial externo ficticio");
    }
    let original = fs::read(&legacy).expect("archivo");
    let store = store();
    let (client, request) = server(accepted(1));
    let mut worker = worker(store.clone(), &directory.path().join("lastfm.json"), client);
    worker.legacy_queue = Some(legacy.clone());
    worker.import_legacy_queue().expect("traspaso");
    assert_eq!(store.scrobble_status().expect("cola").pending, 1);
    assert!(
        store
            .play_events()
            .expect("sin duplicar estadísticas")
            .is_empty()
    );
    worker.send_batch(2_000_010).expect("envío");
    assert_eq!(
        request
            .recv_timeout(Duration::from_secs(5))
            .expect("petición")["track[0]"],
        "Pendiente"
    );
    worker.import_legacy_queue().expect("idempotencia");
    assert_eq!(store.scrobble_status().expect("cola").pending, 0);
    assert_eq!(fs::read(legacy).expect("archivo externo intacto"), original);
}

#[test]
fn voice_memo_skips_now_playing_and_pending_scrobbles() {
    let store = store();
    let memo_id = TrackId::new(1).expect("id");
    let song_id = TrackId::new(2).expect("id");
    store
        .save_track(Track {
            id: song_id,
            location: TrackLocation::available(
                TrackRelativePath::new(PathBuf::from("music.flac")).expect("ruta"),
            ),
            metadata: TrackMetadata {
                artist: Some("Banda".into()),
                title: Some("Canción".into()),
                album: Some("Disco".into()),
                duration: Some(Duration::from_secs(180)),
                ..TrackMetadata::default()
            },
            rating: Default::default(),
            statistics: Default::default(),
            checked: true,
            file_size_bytes: None,
            has_embedded_artwork: None,
            file_modified_at: None,
        })
        .expect("canción");
    // Pendiente ya en cola antes de marcar la pista como nota de voz.
    store
        .record_play_event(memo_id, 2_000_000, PlaySource::Laptop, 1)
        .expect("pendiente nota");
    store
        .record_play_event(song_id, 2_000_001, PlaySource::Laptop, 1)
        .expect("pendiente canción");
    store
        .save_song_options(
            memo_id,
            sustain_domain::SongOptions {
                media_type: MediaType::VoiceMemo,
                ..Default::default()
            },
        )
        .expect("nota de voz");

    let directory = tempfile::tempdir().expect("directorio");
    let (client, request) = server(accepted(1));
    let mut worker = worker(store.clone(), &directory.path().join("lastfm.json"), client);
    worker.options.now_playing = true;
    worker.options.skip_muted = false;
    worker
        .command(Command::NowPlaying(memo_id, false))
        .expect("sin now playing");
    assert!(request.try_recv().is_err());

    worker.send_batch(2_000_010).expect("lote sin nota de voz");
    let parameters = request
        .recv_timeout(Duration::from_secs(5))
        .expect("petición");
    assert_eq!(parameters["track[0]"], "Canción");
    assert!(!parameters.contains_key("track[1]"));
    assert_eq!(store.scrobble_status().expect("estado").pending, 0);
    assert_eq!(store.play_events().expect("historial conservado").len(), 2);
}

#[test]
fn adjust_scrobble_timestamp_preserves_order_window_and_recent() {
    let now = 1_750_000_000_i64;
    let min_valid = now - LASTFM_ADJUST_WINDOW_SECS;
    let mut last_adjusted = None;

    // Tres escuchas viejas (>14 días) en orden ascendente: se ajustan a min_valid, +1, +2.
    let t1 = adjust_scrobble_timestamp(now - 30 * 86_400, now, &mut last_adjusted);
    let t2 = adjust_scrobble_timestamp(now - 20 * 86_400, now, &mut last_adjusted);
    let t3 = adjust_scrobble_timestamp(now - 15 * 86_400, now, &mut last_adjusted);
    assert_eq!(t1, min_valid);
    assert_eq!(t2, min_valid + 1);
    assert_eq!(t3, min_valid + 2);
    assert!(t1 < t2 && t2 < t3 && t3 <= now);

    // Una escucha reciente queda intacta.
    let recent = now - 3600;
    let t4 = adjust_scrobble_timestamp(recent, now, &mut last_adjusted);
    assert_eq!(t4, recent);

    // Nunca en el futuro aunque la fecha venga adelantada.
    let future = adjust_scrobble_timestamp(now + 500, now, &mut last_adjusted);
    assert_eq!(future, now);
}

#[test]
fn old_plays_over_14_days_are_adjusted_for_lastfm_but_keep_real_timestamp_in_db() {
    let store = store();
    let track_id = TrackId::new(1).expect("id");
    let now = 1_750_000_000_i64;
    let old_1 = now - 30 * 86_400;
    let old_2 = now - 20 * 86_400;
    let recent = now - 600;

    store
        .record_play_event(track_id, old_1, PlaySource::Ipod, 1)
        .expect("vieja 1");
    store
        .record_play_event(track_id, old_2, PlaySource::Ipod, 1)
        .expect("vieja 2");
    store
        .record_play_event(track_id, recent, PlaySource::Laptop, 1)
        .expect("reciente");

    let directory = tempfile::tempdir().expect("directorio");
    let (client, request) = server(accepted(3));
    let worker = worker(store.clone(), &directory.path().join("lastfm.json"), client);
    worker.send_batch(now).expect("envío con ajuste");

    let parameters = request
        .recv_timeout(Duration::from_secs(5))
        .expect("petición");
    let ts0: i64 = parameters["timestamp[0]"].parse().expect("ts0");
    let ts1: i64 = parameters["timestamp[1]"].parse().expect("ts1");
    let ts2: i64 = parameters["timestamp[2]"].parse().expect("ts2");
    let min_valid = now - LASTFM_ADJUST_WINDOW_SECS;

    assert_eq!(ts0, min_valid);
    assert_eq!(ts1, min_valid + 1);
    assert_eq!(ts2, recent);
    assert!(ts0 < ts1 && ts1 < ts2 && ts2 <= now);
    assert_eq!(store.scrobble_status().expect("estado").pending, 0);

    // play_events conserva intactas las fechas reales.
    let saved = store.play_events().expect("eventos");
    assert_eq!(saved.len(), 3);
    assert_eq!(saved[0].played_at_unix, old_1);
    assert_eq!(saved[1].played_at_unix, old_2);
    assert_eq!(saved[2].played_at_unix, recent);
}
