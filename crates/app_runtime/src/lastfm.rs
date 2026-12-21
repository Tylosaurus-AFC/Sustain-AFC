// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e: Last.fm integrado; HTTP y secretos pertenecen solamente al trabajador.

use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use sustain_domain::{LastfmSettings, MediaType, Track, TrackId};
use sustain_library_store::{LibraryStore, ScrobbleStatus};

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub user: Option<String>,
    pub connected: bool,
    pub reconnect: bool,
    pub busy: bool,
    pub authorizing: bool,
    pub authorization_url: Option<String>,
    pub error: Option<Error>,
    pub queue: ScrobbleStatus,
}

// Nunca transportar cuerpos HTTP, URLs firmadas ni errores de bibliotecas a la UI/log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Credentials,
    Network,
    Response,
    Api(u64),
    Storage,
}
type Result<T> = std::result::Result<T, Error>;

struct Credentials {
    data: Value,
}
impl Credentials {
    fn load(path: &Path, legacy: Option<&Path>) -> Result<Self> {
        let imported = !path.exists();
        let source = if imported {
            legacy.filter(|p| p.exists()).unwrap_or(path)
        } else {
            path
        };
        let bytes = fs::read(source).map_err(|_| Error::Credentials)?;
        let data: Value = serde_json::from_slice(&bytes).map_err(|_| Error::Credentials)?;
        let credentials = Self { data };
        if credentials.get("api_key").is_empty() || credentials.get("shared_secret").is_empty() {
            return Err(Error::Credentials);
        }
        if imported {
            credentials.save(path)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))
                .map_err(|_| Error::Storage)?;
        }
        Ok(credentials)
    }
    fn get(&self, key: &str) -> &str {
        self.data[key].as_str().unwrap_or_default()
    }
    fn save(&self, path: &Path) -> Result<()> {
        let parent = path.parent().ok_or(Error::Storage)?;
        fs::create_dir_all(parent).map_err(|_| Error::Storage)?;
        let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|_| Error::Storage)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.as_file()
                .set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(|_| Error::Storage)?;
        }
        file.write_all(&serde_json::to_vec_pretty(&self.data).map_err(|_| Error::Storage)?)
            .map_err(|_| Error::Storage)?;
        file.as_file().sync_all().map_err(|_| Error::Storage)?;
        file.persist(path).map_err(|_| Error::Storage)?;
        Ok(())
    }
}

fn signature(parameters: &BTreeMap<String, String>, secret: &str) -> String {
    let mut checksum = glib::Checksum::new(glib::ChecksumType::Md5).expect("MD5 disponible");
    for (key, value) in parameters {
        if key != "format" && key != "callback" && key != "api_sig" {
            checksum.update(key.as_bytes());
            checksum.update(value.as_bytes());
        }
    }
    checksum.update(secret.as_bytes());
    checksum.string().expect("firma MD5")
}

struct Client {
    endpoint: String,
    agent: ureq::Agent,
}
impl Client {
    fn new(endpoint: &str) -> Self {
        Self {
            endpoint: endpoint.into(),
            agent: ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(15)))
                .http_status_as_error(false)
                .build()
                .into(),
        }
    }
    fn call(
        &self,
        credentials: &Credentials,
        method: &str,
        mut parameters: BTreeMap<String, String>,
        session: bool,
    ) -> Result<Value> {
        parameters.insert("method".into(), method.into());
        parameters.insert("api_key".into(), credentials.get("api_key").into());
        if session {
            parameters.insert("sk".into(), credentials.get("session_key").into());
        }
        parameters.insert(
            "api_sig".into(),
            signature(&parameters, credentials.get("shared_secret")),
        );
        parameters.insert("format".into(), "json".into());
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(&parameters)
            .finish();
        let mut response = self
            .agent
            .post(&self.endpoint)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .send(body.as_bytes())
            .map_err(|_| Error::Network)?;
        let value: Value = response
            .body_mut()
            .read_json()
            .map_err(|_| Error::Response)?;
        if let Some(code) = value["error"].as_u64() {
            eprintln!(
                "Sustain300e: Last.fm {method}: error {code}: {}",
                value["message"].as_str().unwrap_or("")
            );
            return Err(Error::Api(code));
        }
        if !response.status().is_success() {
            return Err(Error::Network);
        }
        Ok(value)
    }
}

enum Command {
    Connect,
    Authorized,
    Disconnect,
    Options(LastfmSettings),
    NowPlaying(TrackId, bool),
    QueueChanged,
    Wake,
}

pub struct Service {
    sender: mpsc::Sender<Command>,
    status: Arc<Mutex<Status>>,
    credentials_path: PathBuf,
}
impl Service {
    fn start(
        store: Arc<dyn LibraryStore>,
        path: PathBuf,
        legacy: Option<PathBuf>,
        options: LastfmSettings,
    ) -> Self {
        let (sender, receiver) = mpsc::channel();
        let status = Arc::new(Mutex::new(Status::default()));
        let shared = status.clone();
        let credentials_path = path.clone();
        let legacy_queue = legacy
            .as_ref()
            .and_then(|_| directories::BaseDirs::new())
            .map(|base| base.data_local_dir().join("ipod300e/datos.db"));
        std::thread::spawn(move || {
            let mut worker = Worker::new(store, path, legacy.as_deref(), options, shared);
            worker.legacy_queue = legacy_queue;
            worker.run(receiver);
        });
        Self {
            sender,
            status,
            credentials_path,
        }
    }
    /// Sustain300e: compartir la ubicación de configuración, nunca su contenido.
    pub fn credentials_path(&self) -> &Path {
        &self.credentials_path
    }
    pub fn status(&self) -> Status {
        self.status.lock().expect("estado Last.fm").clone()
    }
    pub fn take_authorization_url(&self) -> Option<String> {
        self.status
            .lock()
            .expect("estado Last.fm")
            .authorization_url
            .take()
    }
    pub fn connect(&self) {
        let _ = self.sender.send(Command::Connect);
    }
    pub fn authorized(&self) {
        let _ = self.sender.send(Command::Authorized);
    }
    pub fn disconnect(&self) {
        let _ = self.sender.send(Command::Disconnect);
    }
    pub fn wake(&self) {
        let _ = self.sender.send(Command::Wake);
    }
    pub(crate) fn queue_changed(&self) {
        let _ = self.sender.send(Command::QueueChanged);
    }
    fn options(&self, options: LastfmSettings) {
        let _ = self.sender.send(Command::Options(options));
    }
    fn now_playing(&self, id: TrackId, muted: bool) {
        let _ = self.sender.send(Command::NowPlaying(id, muted));
    }
}

struct Worker {
    store: Arc<dyn LibraryStore>,
    path: PathBuf,
    credentials: Option<Credentials>,
    options: LastfmSettings,
    client: Client,
    token: Option<String>,
    status: Arc<Mutex<Status>>,
    retry: Retry,
    legacy_queue: Option<PathBuf>,
    last_adjusted_ts: std::cell::Cell<Option<i64>>,
}

#[derive(Default)]
struct Retry {
    failures: u32,
    after: Option<Instant>,
}
impl Retry {
    fn failed(&mut self, now: Instant) {
        self.failures = self.failures.saturating_add(1);
        self.after = Some(now + Duration::from_secs((5_u64 << self.failures.min(9)).min(3600)));
    }
    fn ready(&self, now: Instant) -> bool {
        self.after.is_none_or(|after| now >= after)
    }
}

impl Worker {
    fn state(&self) -> std::sync::MutexGuard<'_, Status> {
        self.status.lock().expect("estado Last.fm")
    }

    fn new(
        store: Arc<dyn LibraryStore>,
        path: PathBuf,
        legacy: Option<&Path>,
        options: LastfmSettings,
        status: Arc<Mutex<Status>>,
    ) -> Self {
        let loaded = Credentials::load(&path, legacy);
        if let Err(error) = loaded {
            status.lock().expect("estado").error = Some(error);
        }
        Self {
            store,
            path,
            credentials: loaded.ok(),
            options,
            client: Client::new("https://ws.audioscrobbler.com/2.0/"),
            token: None,
            status,
            retry: Retry::default(),
            legacy_queue: None,
            last_adjusted_ts: std::cell::Cell::new(None),
        }
    }
    fn run(mut self, receiver: mpsc::Receiver<Command>) {
        self.refresh_status();
        loop {
            match receiver.recv_timeout(Duration::from_secs(2)) {
                Ok(command) => {
                    self.state().busy = true;
                    if let Err(error) = self.command(command) {
                        self.report(error);
                    }
                    self.state().busy = false;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => (),
            }
            let connected = self
                .credentials
                .as_ref()
                .is_some_and(|c| !c.get("session_key").is_empty());
            if connected
                && self.options.enabled
                && !self.state().reconnect
                && self.retry.ready(Instant::now())
            {
                match self
                    .import_legacy_queue()
                    .and_then(|()| self.send_batch(unix_now()))
                {
                    Ok(()) => self.retry = Retry::default(),
                    Err(error) => {
                        self.report(error);
                        self.retry.failed(Instant::now());
                    }
                }
            }
            self.refresh_status();
        }
    }
    fn report(&self, error: Error) {
        // Sustain300e: el error queda en el registro (nunca incluye claves ni la sesión).
        eprintln!("Sustain300e: Last.fm: {error:?}");
        let mut status = self.state();
        status.error = Some(error);
        if error == Error::Api(9) {
            status.reconnect = true;
        }
    }
    fn refresh_status(&self) {
        let mut status = self.state();
        status.connected = self
            .credentials
            .as_ref()
            .is_some_and(|c| !c.get("session_key").is_empty());
        status.user = self
            .credentials
            .as_ref()
            .map(|c| c.get("username").to_owned())
            .filter(|s| !s.trim().is_empty());
        status.authorizing = self.token.is_some();
        match self.store.scrobble_status() {
            Ok(queue) => status.queue = queue,
            Err(_) => status.error = Some(Error::Storage),
        }
    }
    fn command(&mut self, command: Command) -> Result<()> {
        match command {
            Command::QueueChanged => (),
            Command::Wake => self.retry.after = None,
            Command::Options(options) => {
                self.options = options;
                self.retry.after = None;
            }
            Command::Connect => {
                if self.credentials.is_none() {
                    self.credentials = Some(Credentials::load(&self.path, None)?);
                }
                let credentials = self.credentials.as_ref().ok_or(Error::Credentials)?;
                let value =
                    self.client
                        .call(credentials, "auth.getToken", BTreeMap::new(), false)?;
                let token = value["token"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or(Error::Response)?
                    .to_owned();
                let mut url = url::Url::parse("https://www.last.fm/api/auth/")
                    .map_err(|_| Error::Response)?;
                url.query_pairs_mut()
                    .append_pair("api_key", credentials.get("api_key"))
                    .append_pair("token", &token);
                self.token = Some(token);
                let mut status = self.state();
                status.authorization_url = Some(url.into());
                status.error = None;
            }
            Command::Authorized => {
                let credentials = self.credentials.as_mut().ok_or(Error::Credentials)?;
                let token = self.token.as_ref().ok_or(Error::Response)?;
                let value = self.client.call(
                    credentials,
                    "auth.getSession",
                    BTreeMap::from([("token".into(), token.clone())]),
                    false,
                )?;
                let key = value["session"]["key"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or(Error::Response)?;
                let user = value["session"]["name"].as_str().ok_or(Error::Response)?;
                let previous = credentials.data.clone();
                credentials.data["session_key"] = json!(key);
                credentials.data["username"] = json!(user);
                if let Err(error) = credentials.save(&self.path) {
                    credentials.data = previous;
                    return Err(error);
                }
                self.token = None;
                self.retry = Retry::default();
                let mut status = self.state();
                status.reconnect = false;
                status.error = None;
                status.authorization_url = None;
            }
            Command::Disconnect => {
                if let Some(credentials) = self.credentials.as_mut() {
                    let previous = credentials.data.clone();
                    credentials.data["session_key"] = json!("");
                    credentials.data["username"] = json!("");
                    if let Err(error) = credentials.save(&self.path) {
                        credentials.data = previous;
                        return Err(error);
                    }
                }
                self.token = None;
                *self.state() = Status::default();
            }
            Command::NowPlaying(id, muted) => {
                let Some(credentials) = self
                    .credentials
                    .as_ref()
                    .filter(|c| !c.get("session_key").is_empty())
                else {
                    return Ok(());
                };
                if !self.options.enabled || !self.options.now_playing || self.state().reconnect {
                    return Ok(());
                }
                if !eligible(
                    self.options,
                    muted,
                    self.options.skip_muted && system_muted(),
                ) {
                    return Ok(());
                }
                // Sustain300e: las notas de voz nunca se envían como «reproduciendo ahora».
                if self
                    .store
                    .song_options(id)
                    .map_err(|_| Error::Storage)?
                    .media_type
                    == MediaType::VoiceMemo
                {
                    return Ok(());
                }
                let Some(track) = self.store.track(id).map_err(|_| Error::Storage)? else {
                    return Ok(());
                };
                if let Some(parameters) = track_parameters(&track, "") {
                    self.client
                        .call(credentials, "track.updateNowPlaying", parameters, true)?;
                }
            }
        }
        Ok(())
    }

    fn import_legacy_queue(&self) -> Result<()> {
        if self
            .store
            .legacy_scrobbles_imported()
            .map_err(|_| Error::Storage)?
        {
            return Ok(());
        }
        let mut events = Vec::new();
        let mut seen = Vec::new();
        if let Some(path) = self.legacy_queue.as_ref().filter(|path| path.exists()) {
            // Abrir exclusivamente en lectura; nunca crear ni cambiar datos.db.
            let connection = rusqlite::Connection::open_with_flags(
                path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .map_err(|_| Error::Storage)?;
            let mut statement = connection.prepare("SELECT id,COALESCE(artista,''),COALESCE(titulo,''),COALESCE(album,''),COALESCE(segundos,0),momento FROM reproducciones WHERE enviado=0 ORDER BY momento,id").map_err(|_| Error::Storage)?;
            events = statement
                .query_map([], |row| {
                    Ok(sustain_library_store::LegacyScrobble {
                        id: row.get(0)?,
                        artist: row.get(1)?,
                        title: row.get(2)?,
                        album: row.get(3)?,
                        duration: row.get(4)?,
                        timestamp: row.get(5)?,
                    })
                })
                .map_err(|_| Error::Storage)?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|_| Error::Storage)?;
            let has_seen: bool = connection
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='sustain_visto')",
                    [],
                    |row| row.get(0),
                )
                .map_err(|_| Error::Storage)?;
            if has_seen {
                let mut statement = connection
                    .prepare("SELECT id,total FROM sustain_visto")
                    .map_err(|_| Error::Storage)?;
                seen = statement
                    .query_map([], |row| {
                        Ok((row.get(0)?, row.get::<_, i64>(1)?.max(0) as u64))
                    })
                    .map_err(|_| Error::Storage)?
                    .collect::<rusqlite::Result<Vec<_>>>()
                    .map_err(|_| Error::Storage)?;
            }
        }
        self.store
            .import_legacy_scrobbles(&events, &seen)
            .map_err(|_| Error::Storage)
    }

    fn send_batch(&self, now: i64) -> Result<()> {
        let events = self
            .store
            .pending_scrobbles(now)
            .map_err(|_| Error::Storage)?;
        let mut parameters = BTreeMap::new();
        let mut ids = Vec::new();
        let mut last_adjusted = self.last_adjusted_ts.get();
        for event in events {
            // Sustain300e: las notas de voz nunca hacen scrobble, tampoco las pendientes ya en cola.
            if self
                .store
                .song_options(event.track_id)
                .map_err(|_| Error::Storage)?
                .media_type
                == MediaType::VoiceMemo
            {
                self.store
                    .finish_scrobble(event.id, 0, "skipped", now)
                    .map_err(|_| Error::Storage)?;
                continue;
            }
            let track = self
                .store
                .track(event.track_id)
                .map_err(|_| Error::Storage)?;
            let fields = track.as_ref().and_then(|track| track_parameters(track, ""));
            let Some(fields) = fields else {
                self.store
                    .finish_scrobble(event.id, 0, "rejected", now)
                    .map_err(|_| Error::Storage)?;
                continue;
            };
            // Sustain300e: una repetición por evento y lote. El contador persistente
            // representa un prefijo aceptado; una respuesta parcial dentro del mismo
            // evento dejaría huecos y el reintento reenviaría fechas ya aceptadas.
            if event.remaining > 0 {
                let index = ids.len();
                for (key, value) in &fields {
                    parameters.insert(format!("{key}[{index}]"), value.clone());
                }
                // Sustain300e: el iPod solo guarda la hora de la última repetición; las
                // anteriores se escalonan hacia atrás según la duración (estimación).
                let gap = track
                    .as_ref()
                    .and_then(|track| track.metadata.duration)
                    .map(|duration| duration.as_secs() as i64)
                    .filter(|seconds| *seconds > 0)
                    .unwrap_or(180);
                // Last.fm rechaza escuchas de más de 14 días: se ajusta solo al enviar
                // (play_events conserva la fecha real).
                let raw_timestamp = event
                    .timestamp
                    .saturating_sub((event.remaining - 1) as i64 * gap);
                let timestamp = adjust_scrobble_timestamp(raw_timestamp, now, &mut last_adjusted);
                parameters.insert(format!("timestamp[{index}]"), timestamp.to_string());
                ids.push((event.id, false));
            }
            if ids.len() == 50 {
                break;
            }
        }
        for event in self
            .store
            .pending_legacy_scrobbles(now)
            .map_err(|_| Error::Storage)?
        {
            if ids.len() == 50 {
                break;
            }
            if event.artist.trim().is_empty() || event.title.trim().is_empty() {
                self.store
                    .finish_legacy_scrobble(event.id, "rejected", now)
                    .map_err(|_| Error::Storage)?;
                continue;
            }
            let index = ids.len();
            let timestamp = adjust_scrobble_timestamp(event.timestamp, now, &mut last_adjusted);
            for (key, value) in [
                ("artist", event.artist),
                ("track", event.title),
                ("album", event.album),
                ("duration", event.duration.to_string()),
                ("timestamp", timestamp.to_string()),
            ] {
                parameters.insert(format!("{key}[{index}]"), value);
            }
            ids.push((event.id, true));
        }
        if ids.is_empty() {
            return Ok(());
        }
        let credentials = self.credentials.as_ref().ok_or(Error::Credentials)?;
        let response = self
            .client
            .call(credentials, "track.scrobble", parameters, true)?;
        let scrobbles = &response["scrobbles"]["scrobble"];
        let entries: Vec<&Value> = match scrobbles {
            Value::Array(values) => values.iter().collect(),
            Value::Object(_) => vec![scrobbles],
            _ => return Err(Error::Response),
        };
        if entries.len() != ids.len() {
            return Err(Error::Response);
        }
        let codes: Vec<u64> = entries
            .iter()
            .map(|entry| {
                entry["ignoredMessage"]["code"]
                    .as_str()
                    .and_then(|s| s.parse().ok())
                    .or_else(|| entry["ignoredMessage"]["code"].as_u64())
                    .ok_or(Error::Response)
            })
            .collect::<Result<_>>()?;
        let mut retry = false;
        for ((id, legacy), code) in ids.into_iter().zip(codes) {
            if legacy {
                match code {
                    0 => self
                        .store
                        .finish_legacy_scrobble(id, "sent", now)
                        .map_err(|_| Error::Storage)?,
                    1..=3 => self
                        .store
                        .finish_legacy_scrobble(id, "rejected", now)
                        .map_err(|_| Error::Storage)?,
                    _ => retry = true,
                }
                continue;
            }
            match code {
                0 => self
                    .store
                    .finish_scrobble(id, 1, "sent", now)
                    .map_err(|_| Error::Storage)?,
                1..=3 => self
                    .store
                    .finish_scrobble(id, 0, "rejected", now)
                    .map_err(|_| Error::Storage)?,
                _ => retry = true,
            }
        }
        if retry {
            return Err(Error::Network);
        }
        self.last_adjusted_ts.set(last_adjusted);
        self.state().error = None;
        Ok(())
    }
}

// Sustain300e: Last.fm rechaza escuchas con más de 14 días; ajustamos al enviar
// dentro de una ventana segura de 13 días, conservando orden, >=1 s de separación
// y sin quedar nunca en el futuro. play_events conserva la fecha real.
const LASTFM_ADJUST_WINDOW_SECS: i64 = 13 * 86_400;

pub(crate) fn adjust_scrobble_timestamp(
    raw: i64,
    now: i64,
    last_adjusted: &mut Option<i64>,
) -> i64 {
    let min_valid = now.saturating_sub(LASTFM_ADJUST_WINDOW_SECS);
    if raw < min_valid {
        let candidate = match *last_adjusted {
            Some(prev) => prev.saturating_add(1).max(min_valid),
            None => min_valid,
        }
        .min(now);
        *last_adjusted = Some(candidate);
        candidate
    } else if let Some(prev) = *last_adjusted {
        if raw <= prev {
            let candidate = prev.saturating_add(1).min(now);
            *last_adjusted = Some(candidate);
            candidate
        } else {
            raw.min(now)
        }
    } else {
        raw.min(now)
    }
}

fn track_parameters(track: &Track, suffix: &str) -> Option<BTreeMap<String, String>> {
    let artist = track.metadata.artist.as_deref()?.trim();
    let title = track.metadata.title.as_deref()?.trim();
    if artist.is_empty() || title.is_empty() {
        return None;
    }
    let mut fields = BTreeMap::from([
        (format!("artist{suffix}"), artist.into()),
        (format!("track{suffix}"), title.into()),
    ]);
    if let Some(album) = track.metadata.album.as_deref() {
        fields.insert(format!("album{suffix}"), album.into());
    }
    if let Some(duration) = track.metadata.duration {
        fields.insert(format!("duration{suffix}"), duration.as_secs().to_string());
    }
    Some(fields)
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub(crate) fn eligible(options: LastfmSettings, sustain_muted: bool, system_muted: bool) -> bool {
    options.enabled && (!options.skip_muted || (!sustain_muted && !system_muted))
}

// PipeWire de GNOME; PulseAudio se consulta si wpctl no está disponible.
fn system_muted() -> bool {
    if let Ok(output) = std::process::Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
        && output.status.success()
    {
        let text = String::from_utf8_lossy(&output.stdout);
        return text.contains("[MUTED]")
            || text
                .split_whitespace()
                .nth(1)
                .and_then(|v| v.parse::<f64>().ok())
                .is_some_and(|v| v == 0.0);
    }
    [
        (["get-sink-mute", "@DEFAULT_SINK@"], true),
        (["get-sink-volume", "@DEFAULT_SINK@"], false),
    ]
    .iter()
    .any(|(args, mute)| {
        std::process::Command::new("pactl")
            .args(args)
            .env("LC_ALL", "C")
            .output()
            .ok()
            .is_some_and(|output| {
                let text = String::from_utf8_lossy(&output.stdout);
                output.status.success()
                    && if *mute {
                        text.contains("yes")
                    } else {
                        let volumes: Vec<_> = text
                            .split_whitespace()
                            .filter_map(|v| v.strip_suffix('%').and_then(|n| n.parse::<u32>().ok()))
                            .collect();
                        !volumes.is_empty() && volumes.iter().all(|v| *v == 0)
                    }
            })
    })
}

impl crate::ApplicationRuntime {
    pub fn start_lastfm(&mut self, path: PathBuf, legacy: Option<PathBuf>) {
        if let Some(store) = self.library_store.clone() {
            self.lastfm = Some(Service::start(store, path, legacy, self.settings.lastfm));
        }
    }
    pub fn lastfm(&self) -> Option<&Service> {
        self.lastfm.as_ref()
    }
    pub(crate) fn lastfm_options_changed(&self) {
        if let Some(service) = &self.lastfm {
            service.options(self.settings.lastfm);
        }
    }
    pub(crate) fn lastfm_now_playing(&self, id: TrackId) {
        if let Some(service) = &self.lastfm {
            service.now_playing(id, self.playback_volume().as_scalar() == 0.0);
        }
    }
    pub(crate) fn lastfm_eligible(&self) -> bool {
        eligible(
            self.settings.lastfm,
            self.playback_volume().as_scalar() == 0.0,
            self.lastfm.is_some() && self.settings.lastfm.skip_muted && system_muted(),
        )
    }
    pub(crate) fn lastfm_eligible_for_track(&self, id: TrackId) -> bool {
        let is_voice_memo = self
            .song_options(id)
            .is_ok_and(|options| options.media_type == MediaType::VoiceMemo);
        !is_voice_memo && self.lastfm_eligible()
    }
}

#[cfg(test)]
mod tests;
