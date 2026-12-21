// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e: envío directo a Koito (API ListenBrainz); independiente de Last.fm.

use serde_json::{Map, Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use sustain_domain::{KoitoSettings, MediaType, PlaySource, Track};
use sustain_library_store::{LibraryStore, ScrobbleStatus};

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub configured: bool,
    pub busy: bool,
    pub error: Option<Error>,
    pub queue: ScrobbleStatus,
}

// Nunca transportar cuerpos HTTP ni tokens a la UI/log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Credentials,
    Network,
    Rejected(u16),
    Storage,
}

type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug)]
pub(crate) struct Credentials {
    pub(crate) url: String,
    pub(crate) token: String,
}

impl Credentials {
    pub(crate) fn load(path: &Path) -> Result<Self> {
        let bytes = fs::read(path).map_err(|_| Error::Credentials)?;
        let data: Value = serde_json::from_slice(&bytes).map_err(|_| Error::Credentials)?;
        let url = data["url"].as_str().unwrap_or_default().trim().to_owned();
        let token = data["token"].as_str().unwrap_or_default().trim().to_owned();
        if url.is_empty() || token.is_empty() {
            return Err(Error::Credentials);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))
                .map_err(|_| Error::Storage)?;
        }
        Ok(Self { url, token })
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn save(&self, path: &Path) -> Result<()> {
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
        let body = serde_json::to_vec_pretty(&json!({
            "url": self.url,
            "token": self.token,
        }))
        .map_err(|_| Error::Storage)?;
        file.write_all(&body).map_err(|_| Error::Storage)?;
        file.as_file().sync_all().map_err(|_| Error::Storage)?;
        file.persist(path).map_err(|_| Error::Storage)?;
        Ok(())
    }
}

pub(crate) struct Client {
    agent: ureq::Agent,
}

impl Client {
    pub(crate) fn new() -> Self {
        Self {
            agent: ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(60)))
                .http_status_as_error(false)
                .build()
                .into(),
        }
    }

    pub(crate) fn submit_listens(
        &self,
        credentials: &Credentials,
        payload: &[Value],
    ) -> Result<()> {
        let base = credentials.url.trim_end_matches('/');
        let endpoint = format!("{base}/apis/listenbrainz/1/submit-listens");
        let body = serde_json::to_vec(&json!({
            "listen_type": "import",
            "payload": payload,
        }))
        .map_err(|_| Error::Network)?;
        let response = self
            .agent
            .post(&endpoint)
            .header("Authorization", &format!("Token {}", credentials.token))
            .header("Content-Type", "application/json")
            .send(body.as_slice())
            .map_err(|_| Error::Network)?;
        let status = response.status().as_u16();
        match status {
            200 => Ok(()),
            // Solo un cuerpo mal formado/imposible es rechazo definitivo. Token malo (401/403),
            // ruta mal puesta (404), límite (429) o caída (5xx) se reintentan sin perder nada.
            400 | 413 | 422 => {
                eprintln!("Sustain300e: Koito rechazó el lote con HTTP {status}");
                Err(Error::Rejected(status))
            }
            _ => {
                eprintln!("Sustain300e: Koito error temporal o de acceso HTTP {status}");
                Err(Error::Network)
            }
        }
    }
}

enum Command {
    Options(KoitoSettings),
    QueueChanged,
    Wake,
}

pub struct Service {
    sender: mpsc::Sender<Command>,
    status: Arc<Mutex<Status>>,
    credentials_path: PathBuf,
}

impl Service {
    fn start(store: Arc<dyn LibraryStore>, path: PathBuf, options: KoitoSettings) -> Self {
        let (sender, receiver) = mpsc::channel();
        let status = Arc::new(Mutex::new(Status::default()));
        let shared = status.clone();
        let credentials_path = path.clone();
        std::thread::spawn(move || {
            let worker = Worker::new(store, path, options, shared);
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
        self.status.lock().expect("estado Koito").clone()
    }

    pub fn wake(&self) {
        let _ = self.sender.send(Command::Wake);
    }

    pub(crate) fn queue_changed(&self) {
        let _ = self.sender.send(Command::QueueChanged);
    }

    fn options(&self, options: KoitoSettings) {
        let _ = self.sender.send(Command::Options(options));
    }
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

/// Tamaño máximo de lote. Si Koito está lento y hay timeout, el lote se reduce a la mitad (mínimo 1)
/// y vuelve a crecer cuando responde bien; los reintentos son seguros porque Koito deduplica.
const MAX_BATCH: usize = 50;

struct Worker {
    store: Arc<dyn LibraryStore>,
    path: PathBuf,
    credentials: Option<Credentials>,
    options: KoitoSettings,
    activated_at: Option<i64>,
    client: Client,
    status: Arc<Mutex<Status>>,
    retry: Retry,
    batch_limit: std::cell::Cell<usize>,
}

impl Worker {
    fn state(&self) -> std::sync::MutexGuard<'_, Status> {
        self.status.lock().expect("estado Koito")
    }

    fn new(
        store: Arc<dyn LibraryStore>,
        path: PathBuf,
        options: KoitoSettings,
        status: Arc<Mutex<Status>>,
    ) -> Self {
        let loaded = Credentials::load(&path);
        let activated_at = options.enabled.then(|| persisted_activation(&path));
        Self {
            store,
            path,
            credentials: loaded.ok(),
            options,
            activated_at,
            client: Client::new(),
            status,
            retry: Retry::default(),
            batch_limit: std::cell::Cell::new(MAX_BATCH),
        }
    }

    fn effective_since(&self) -> i64 {
        // Sustain300e: si koito_desde no se configuró explícitamente, usar el momento de activación
        // para no enviar historial antiguo por accidente.
        self.options
            .koito_desde
            .or(self.activated_at)
            .unwrap_or_else(unix_now)
    }

    fn run(mut self, receiver: mpsc::Receiver<Command>) {
        self.refresh_status();
        loop {
            match receiver.recv_timeout(Duration::from_secs(2)) {
                Ok(command) => {
                    self.state().busy = true;
                    self.command(command);
                    self.state().busy = false;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => (),
            }
            if self.options.enabled && self.retry.ready(Instant::now()) {
                if self.credentials.is_none() {
                    self.credentials = Credentials::load(&self.path).ok();
                }
                if self.credentials.is_some() {
                    match self.send_batch(unix_now()) {
                        Ok(()) => self.retry = Retry::default(),
                        Err(error) => {
                            self.report(error);
                            self.retry.failed(Instant::now());
                        }
                    }
                } else {
                    self.state().error = Some(Error::Credentials);
                }
            }
            self.refresh_status();
        }
    }

    fn report(&self, error: Error) {
        eprintln!("Sustain300e: Koito: {error:?}");
        self.state().error = Some(error);
    }

    fn refresh_status(&self) {
        let mut status = self.state();
        status.configured = self.credentials.is_some();
        let since = self.effective_since();
        match self.store.koito_status(since) {
            Ok(queue) => status.queue = queue,
            Err(_) => status.error = Some(Error::Storage),
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::QueueChanged => (),
            Command::Wake => {
                self.retry.after = None;
                if self.credentials.is_none() {
                    self.credentials = Credentials::load(&self.path).ok();
                }
            }
            Command::Options(options) => {
                let was_enabled = self.options.enabled;
                self.options = options;
                if options.enabled && !was_enabled && self.activated_at.is_none() {
                    self.activated_at = Some(persisted_activation(&self.path));
                }
                self.retry.after = None;
            }
        }
    }

    fn send_batch(&self, now: i64) -> Result<()> {
        if !self.options.enabled {
            return Ok(());
        }
        let since = self.effective_since();
        let events = self
            .store
            .pending_koito(now, since)
            .map_err(|_| Error::Storage)?;
        let mut payload = Vec::new();
        let mut batch_events: Vec<(i64, u64, Vec<Value>)> = Vec::new();

        for event in events {
            if payload.len() >= self.batch_limit.get() {
                break;
            }
            // Sustain300e: las notas de voz nunca se envían a Koito.
            if self
                .store
                .song_options(event.track_id)
                .map_err(|_| Error::Storage)?
                .media_type
                == MediaType::VoiceMemo
            {
                self.store
                    .finish_koito(event.id, 0, "skipped", now)
                    .map_err(|_| Error::Storage)?;
                continue;
            }
            let track = self
                .store
                .track(event.track_id)
                .map_err(|_| Error::Storage)?;
            let Some(metadata) = track
                .as_ref()
                .and_then(|track| track_metadata(track, event.source))
            else {
                self.store
                    .finish_koito(event.id, 0, "rejected", now)
                    .map_err(|_| Error::Storage)?;
                continue;
            };

            let first = payload.len();
            let space = self.batch_limit.get() - payload.len();
            let take = (event.remaining as usize).min(space);
            if take == 0 {
                continue;
            }
            // Sustain300e: el iPod solo guarda la hora de la última repetición; las anteriores se
            // escalonan hacia atrás según la duración de la pista (igual que en Last.fm, para que
            // ambos destinos cuenten la misma historia y ninguna repetición se confunda con otra).
            let gap = track
                .as_ref()
                .and_then(|track| track.metadata.duration)
                .map(|duration| duration.as_secs() as i64)
                .filter(|seconds| *seconds > 0)
                .unwrap_or(180);
            for offset in 0..take {
                let index = event.sent_count + offset as u64;
                let back = event.play_count.saturating_sub(1).saturating_sub(index) as i64;
                let listened_at = event.timestamp.saturating_sub(back * gap);
                payload.push(json!({
                    "listened_at": listened_at,
                    "track_metadata": metadata,
                }));
            }
            batch_events.push((event.id, take as u64, payload[first..].to_vec()));
        }

        if payload.is_empty() {
            return Ok(());
        }

        let credentials = self.credentials.as_ref().ok_or(Error::Credentials)?;
        match self.client.submit_listens(credentials, &payload) {
            Ok(()) => {
                for (id, count, _) in batch_events {
                    self.store
                        .finish_koito(id, count, "sent", now)
                        .map_err(|_| Error::Storage)?;
                }
                self.state().error = None;
                self.batch_limit
                    .set((self.batch_limit.get() * 2).min(MAX_BATCH));
                Ok(())
            }
            Err(Error::Rejected(status)) => {
                // Si el lote traía varios eventos, uno solo malo no debe llevarse a los demás:
                // se reenvía cada evento por separado y solo el que falla queda rechazado.
                if batch_events.len() > 1 {
                    for (id, count, items) in batch_events {
                        match self.client.submit_listens(credentials, &items) {
                            Ok(()) => self
                                .store
                                .finish_koito(id, count, "sent", now)
                                .map_err(|_| Error::Storage)?,
                            Err(Error::Rejected(_)) => self
                                .store
                                .finish_koito(id, 0, "rejected", now)
                                .map_err(|_| Error::Storage)?,
                            Err(error) => return Err(error),
                        }
                    }
                    self.state().error = None;
                    return Ok(());
                }
                for (id, _, _) in batch_events {
                    self.store
                        .finish_koito(id, 0, "rejected", now)
                        .map_err(|_| Error::Storage)?;
                }
                self.state().error = Some(Error::Rejected(status));
                Ok(())
            }
            Err(error) => {
                if error == Error::Network {
                    self.batch_limit.set((self.batch_limit.get() / 2).max(1));
                }
                Err(error)
            }
        }
    }
}

fn track_metadata(track: &Track, source: PlaySource) -> Option<Value> {
    let artist = track.metadata.artist.as_deref()?.trim();
    let title = track.metadata.title.as_deref()?.trim();
    if artist.is_empty() || title.is_empty() {
        return None;
    }
    let origin = match source {
        PlaySource::Laptop => "laptop",
        PlaySource::Ipod => "ipod",
    };
    let mut additional_info = Map::new();
    additional_info.insert("submission_client".into(), json!("Sustain300e"));
    additional_info.insert("media_player".into(), json!("Sustain300e"));
    additional_info.insert("origin".into(), json!(origin));
    if let Some(duration) = track.metadata.duration {
        additional_info.insert("duration".into(), json!(duration.as_secs()));
    }

    let mut metadata = Map::new();
    metadata.insert("artist_name".into(), json!(artist));
    metadata.insert("track_name".into(), json!(title));
    if let Some(album) = track.metadata.album.as_deref().map(str::trim)
        && !album.is_empty()
    {
        metadata.insert("release_name".into(), json!(album));
    }
    metadata.insert("additional_info".into(), Value::Object(additional_info));
    Some(Value::Object(metadata))
}

/// Momento en que se activó Koito por primera vez, guardado junto a koito.json. Sin esto, cada arranque
/// de Sustain reiniciaría la fecha de corte y se perderían las escuchas hechas con el programa cerrado.
fn persisted_activation(credentials_path: &Path) -> i64 {
    let file = credentials_path.with_file_name("koito.desde");
    if let Some(value) = fs::read_to_string(&file)
        .ok()
        .and_then(|text| text.trim().parse::<i64>().ok())
    {
        return value;
    }
    let now = unix_now();
    let _ = fs::write(&file, now.to_string());
    now
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

impl crate::ApplicationRuntime {
    pub fn start_koito(&mut self, path: PathBuf) {
        if let Some(store) = self.library_store.clone() {
            self.koito = Some(Service::start(store, path, self.settings.koito));
        }
    }

    pub fn koito(&self) -> Option<&Service> {
        self.koito.as_ref()
    }

    pub(crate) fn koito_options_changed(&self) {
        if let Some(service) = &self.koito {
            service.options(self.settings.koito);
        }
    }
}

#[cfg(test)]
mod tests;
