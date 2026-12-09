// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: red y descargas de podcasts fuera del hilo GTK.

use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use sustain_library_store::{
    LibraryStore,
    podcasts::{PodcastStoreCommand as StoreCommand, PodcastStoreReply, PodcastSubscription},
};
use sustain_metadata_remote::podcasts::{
    PodcastSearchResult, SubscriptionSource, apple_search_url, parse_apple_results, parse_feed,
    subscription_source,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlayingPodcast {
    pending_resume: Option<u64>,
    pub subscription_id: i64,
    pub episode: sustain_domain::PodcastEpisode,
    pub metadata: sustain_domain::TrackMetadata,
    /// Sustain300e: carátula efectiva del episodio (propia o del programa) cacheada en disco.
    pub artwork_path: Option<PathBuf>,
}

// Sustain300e: se ejecuta en el trabajador de descarga/preparación, nunca en GTK.
fn podcast_video_duration(path: &Path) -> Result<Option<u64>, String> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_streams",
            "-show_format",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .map_err(|error| format!("Podcast probe: {error}"))?;
    if !output.status.success() {
        return Err("Invalid podcast media".into());
    }
    let info: serde_json::Value =
        serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())?;
    podcast_video_duration_from_probe(&info)
}

fn podcast_video_duration_from_probe(info: &serde_json::Value) -> Result<Option<u64>, String> {
    let video = info["streams"].as_array().is_some_and(|streams| {
        streams.iter().any(|stream| {
            stream["codec_type"] == "video"
                && stream["disposition"]["attached_pic"].as_u64().unwrap_or(0) == 0
        })
    });
    if !video {
        return Ok(None);
    }
    let seconds = info["format"]["duration"]
        .as_str()
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
        .ok_or("Podcast video duration unavailable")?;
    Ok(Some(seconds.ceil() as u64))
}

impl crate::ApplicationRuntime {
    pub(crate) fn podcast_sync_enabled(&self, device: &str) -> bool {
        self.library_store.as_ref().is_some_and(|store| matches!(store.podcast_command(StoreCommand::DevicePolicy(device.into())), Ok(PodcastStoreReply::DevicePolicy(mode)) if mode != 0))
    }
    pub fn podcast_episode(&self, id: i64) -> Option<&PlayingPodcast> {
        self.playing_podcast
            .as_ref()
            .filter(|podcast| podcast.episode.id == id)
    }

    pub fn play_podcast_episode(
        &mut self,
        subscription: &PodcastSubscription,
        episode: &sustain_domain::PodcastEpisode,
    ) -> crate::ApplicationRuntimeResult<()> {
        use sustain_domain::{PlayableId, PlaybackQueue, PlaybackQueueSource, TrackMetadata};
        self.settle_current_playing_session();
        let mut episode = episode.clone();
        if let Some(store) = &self.library_store
            && let Ok(PodcastStoreReply::ProgressState(position, listened)) =
                store.podcast_command(StoreCommand::ProgressState(episode.id))
        {
            episode.position_seconds = position;
            episode.listened = listened;
        }
        let metadata = TrackMetadata {
            title: Some(episode.title.clone()),
            artist: Some(subscription.feed.title.clone()),
            album: Some(subscription.feed.title.clone()),
            duration: (episode.duration_seconds > 0)
                .then(|| Duration::from_secs(episode.duration_seconds)),
            ..TrackMetadata::default()
        };
        // Sustain300e: usar la carátula del episodio si está en disco, si no la del programa.
        let artwork_path = episode
            .artwork_path
            .clone()
            .filter(|path| path.is_file())
            .or_else(|| {
                subscription
                    .artwork_path
                    .clone()
                    .filter(|path| path.is_file())
            });
        self.playing_podcast = Some(PlayingPodcast {
            pending_resume: None,
            subscription_id: subscription.id,
            episode: episode.clone(),
            metadata,
            artwork_path,
        });
        let playable = PlayableId::PodcastEpisode { id: episode.id };
        self.playback_queue = PlaybackQueue::new(
            PlaybackQueueSource::Podcasts,
            vec![playable],
            playable,
            self.playback_queue.options(),
            0,
        );
        self.resume_podcast_episode(episode.id)
    }

    pub(crate) fn resume_podcast_episode(
        &mut self,
        id: i64,
    ) -> crate::ApplicationRuntimeResult<()> {
        use crate::ApplicationRuntimeError as E;
        use sustain_domain::{PlayableId, PlaybackSource};
        let episode = self
            .podcast_episode(id)
            .ok_or(E::TrackUnavailable)?
            .episode
            .clone();
        let path = episode
            .downloaded_path
            .as_deref()
            .filter(|path| Path::new(path).is_file())
            .ok_or(E::TrackUnavailable)?;
        self.settle_current_playing_session();
        self.apply_equalizer(None)?;
        let service = self.playback_service.as_ref().ok_or(E::PlaybackFailed)?;
        service
            .play_track(PlaybackSource::file(
                PlayableId::PodcastEpisode { id },
                path,
            ))
            .map_err(|_| E::PlaybackFailed)?;
        self.playback_session = None;
        if let Some(podcast) = self.playing_podcast.as_mut() {
            podcast.pending_resume = (episode.position_seconds > 0
                && (episode.duration_seconds == 0
                    || episode.position_seconds < episode.duration_seconds))
                .then_some(episode.position_seconds);
        }
        self.persist_podcast_position();
        Ok(())
    }

    pub(crate) fn persist_podcast_position(&mut self) {
        use sustain_domain::{PlayableId, PlaybackState};
        let (id, position) = match self.playback_state() {
            PlaybackState::Playing {
                track_id: PlayableId::PodcastEpisode { id },
                position,
            }
            | PlaybackState::Paused {
                track_id: PlayableId::PodcastEpisode { id },
                position,
            } => (id, position.as_secs()),
            _ => return,
        };
        let Some(podcast) = self
            .playing_podcast
            .as_mut()
            .filter(|podcast| podcast.episode.id == id)
        else {
            return;
        };
        // Sustain300e: seek durante Loading no hace nada en GStreamer; esperar a Playing.
        if let Some(seconds) = podcast.pending_resume {
            if self
                .playback_service
                .as_ref()
                .is_some_and(|service| service.seek(Duration::from_secs(seconds)).is_ok())
            {
                podcast.pending_resume = None;
            }
            return;
        }
        if podcast.episode.position_seconds == position {
            return;
        }
        podcast.episode.record_position(position);
        if let Some(store) = &self.library_store {
            let _ = store.podcast_command(StoreCommand::Progress {
                id: podcast.subscription_id,
                guid: podcast.episode.guid.clone(),
                seconds: position,
                now: now(),
            });
        }
    }
}

pub enum PodcastCommand {
    List,
    Subscribe(String),
    Search(String),
    Preview(String),
    SubscribeEpisode { url: String, guid: String },
    Preferences(sustain_domain::PodcastDefaults),
    Refresh,
    RefreshProgram(i64),
    Download { id: i64, guid: String },
    DeleteDownload { id: i64, guid: String },
    Store(StoreCommand),
    Directory(PathBuf),
}

pub enum PodcastEvent {
    DownloadState { id: i64, guid: String, active: bool },
    Working,
    Subscriptions(Vec<PodcastSubscription>),
    SearchResults(Vec<PodcastSearchResult>),
    Preview(PodcastSubscription),
    Error(String),
    Idle,
}

#[derive(Clone)]
pub struct PodcastWorker {
    inner: Arc<WorkerHandle>,
}

struct WorkerHandle {
    sender: mpsc::Sender<PodcastCommand>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl PodcastWorker {
    pub fn start(
        store: Arc<dyn LibraryStore>,
        directory: PathBuf,
    ) -> std::io::Result<(Self, mpsc::Receiver<PodcastEvent>)> {
        Self::start_with_preferences(store, directory, sustain_domain::PodcastDefaults::default())
    }

    pub fn start_with_preferences(
        store: Arc<dyn LibraryStore>,
        directory: PathBuf,
        preferences: sustain_domain::PodcastDefaults,
    ) -> std::io::Result<(Self, mpsc::Receiver<PodcastEvent>)> {
        let (sender, receiver) = mpsc::channel();
        let (events, result) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = cancelled.clone();
        thread::Builder::new()
            .name("sustain-podcasts".into())
            .spawn(move || {
                let _trace = crate::startup_trace::task("hilo de podcasts");
                let _ = crate::priority::apply_to_current_thread(
                    crate::priority::NiceLevel::Background,
                    crate::priority::IoPriorityClass::Idle,
                );
                let mut service = Service {
                    events: Some(events.clone()),
                    preferences: preferences.normalized(),
                    store,
                    directory,
                    cancelled: worker_cancelled,
                    agent: ureq::Agent::config_builder()
                        .timeout_global(Some(Duration::from_secs(120)))
                        .build()
                        .into(),
                };
                let mut last_refresh = Instant::now();
                // Sustain300e: mostrar lo guardado antes de contactar servidores.
                emit_list(&service, &events);
                // Sustain300e: conservar la respuesta manual inmediata; red automatica tras 2 min.
                let mut initial_refresh = true;
                let _ = events.send(PodcastEvent::Idle);
                loop {
                    let wait = if initial_refresh {
                        Duration::from_secs(120).saturating_sub(last_refresh.elapsed())
                    } else {
                        Duration::from_secs(60)
                    };
                    let command = match receiver.recv_timeout(wait) {
                        Ok(command) => command,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            let due = automatic_refresh_due(
                                initial_refresh,
                                service.preferences.refresh_minutes,
                                last_refresh.elapsed(),
                            );
                            if service.preferences.refresh_minutes == 0 {
                                initial_refresh = false;
                            }
                            if !due {
                                continue;
                            }
                            initial_refresh = false;
                            last_refresh = Instant::now();
                            PodcastCommand::Refresh
                        }
                    };
                    let subscribed = matches!(
                        &command,
                        PodcastCommand::Subscribe(_) | PodcastCommand::SubscribeEpisode { .. }
                    );
                    if matches!(
                        &command,
                        PodcastCommand::Refresh | PodcastCommand::Preferences(_)
                    ) {
                        initial_refresh = false;
                        last_refresh = Instant::now();
                    }
                    let _ = events.send(PodcastEvent::Working);
                    let _command_trace = crate::startup_trace::task("podcasts: ejecutar comando");
                    match service.execute(command) {
                        Ok(Some(results)) => {
                            let _ = events.send(PodcastEvent::SearchResults(results));
                        }
                        Ok(None) => emit_list(&service, &events),
                        Err(error) => {
                            emit_list(&service, &events);
                            let _ = events.send(PodcastEvent::Error(error));
                        }
                    }
                    if subscribed {
                        if let Err(error) = service.refresh() {
                            let _ = events.send(PodcastEvent::Error(error));
                        }
                        emit_list(&service, &events);
                    }
                    let _ = events.send(PodcastEvent::Idle);
                }
            })?;
        Ok((
            Self {
                inner: Arc::new(WorkerHandle { sender, cancelled }),
            },
            result,
        ))
    }

    pub fn send(&self, command: PodcastCommand) -> bool {
        self.inner.sender.send(command).is_ok()
    }
}

fn emit_list(service: &Service, events: &mpsc::Sender<PodcastEvent>) {
    match service.list() {
        Ok(items) => {
            let _ = events.send(PodcastEvent::Subscriptions(items));
        }
        Err(error) => {
            let _ = events.send(PodcastEvent::Error(error));
        }
    }
}

pub fn default_download_directory() -> Option<PathBuf> {
    std::env::var_os("SUSTAIN300E_PODCASTS")
        .map(PathBuf::from)
        .or_else(|| Some(sustain_domain::identity::auxiliary_data_dir().join("podcasts")))
}

/// Sustain300e: ruta en disco en `.artwork/<sha256(url)>.jpg` para una carátula de podcast.
fn artwork_cache_path(directory: &Path, url: &str) -> PathBuf {
    directory.join(".artwork").join(format!(
        "{}.jpg",
        Sha256::digest(url.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    ))
}

/// Sustain300e: las etiquetas se leen, nunca se reescribe el audio descargado.
fn embedded_artwork_path(directory: &Path, audio: &Path) -> Option<PathBuf> {
    use sustain_metadata::{LoftyMetadataService, MetadataService};
    let bytes = LoftyMetadataService.read_artwork(audio).ok().flatten()?;
    let hash: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let path = directory
        .join(".artwork")
        .join(format!("embedded-{hash}.jpg"));
    if !path.is_file() {
        let normalized = sustain_artwork::normalize_artwork(&bytes).ok()?;
        fs::create_dir_all(path.parent()?).ok()?;
        fs::write(&path, normalized).ok()?;
    }
    Some(path)
}

/// Sustain300e: imagen RSS del episodio, del programa o portada de la carpeta antigua.
fn cached_podcast_artwork(
    directory: &Path,
    episode: &sustain_domain::PodcastEpisode,
    subscription: &PodcastSubscription,
) -> Option<PathBuf> {
    [
        episode.artwork_url.as_deref(),
        subscription.feed.artwork_url.as_deref(),
    ]
    .into_iter()
    .flatten()
    .map(|url| artwork_cache_path(directory, url))
    .find(|path| path.is_file())
    .or_else(|| {
        subscription
            .artwork_path
            .clone()
            .filter(|path| path.is_file())
    })
    .or_else(|| {
        episode.downloaded_path.as_deref().and_then(|audio| {
            Path::new(audio)
                .parent()
                .map(|dir| dir.join("cover.jpg"))
                .filter(|path| path.is_file())
        })
    })
}

/// Sustain300e: máximo de carátulas distintas de episodios recientes a precargar por feed.
const MAX_EPISODE_ARTWORKS_PER_REFRESH: usize = 20;

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |value| value.as_secs().min(i64::MAX as u64) as i64)
}

struct Service {
    preferences: sustain_domain::PodcastDefaults,
    events: Option<mpsc::Sender<PodcastEvent>>,
    cancelled: Arc<AtomicBool>,
    store: Arc<dyn LibraryStore>,
    directory: PathBuf,
    agent: ureq::Agent,
}

impl Service {
    fn program_directory(&self, subscription: &PodcastSubscription) -> Result<PathBuf, String> {
        fs::create_dir_all(&self.directory).map_err(|error| error.to_string())?;
        let root = self
            .directory
            .canonicalize()
            .map_err(|error| error.to_string())?;
        let directory = root.join(safe_program_name(&subscription.feed.title, subscription.id));
        fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        if fs::symlink_metadata(&directory)
            .map_err(|error| error.to_string())?
            .file_type()
            .is_symlink()
            || !directory
                .canonicalize()
                .map_err(|error| error.to_string())?
                .starts_with(&root)
        {
            return Err("Podcast folder points outside the download directory".into());
        }
        Ok(directory)
    }
    fn store(&self, command: StoreCommand) -> Result<PodcastStoreReply, String> {
        self.store
            .podcast_command(command)
            .map_err(|error| error.to_string())
    }

    fn list(&self) -> Result<Vec<PodcastSubscription>, String> {
        match self.store(StoreCommand::List)? {
            PodcastStoreReply::Subscriptions(mut items) => {
                for item in &mut items {
                    for episode in &mut item.feed.episodes {
                        episode.downloaded_bytes = episode
                            .downloaded_path
                            .as_ref()
                            .and_then(|path| fs::metadata(path).ok())
                            .map_or(0, |meta| meta.len());
                    }
                    let cover = item
                        .feed
                        .artwork_url
                        .as_deref()
                        .map(|url| artwork_cache_path(&self.directory, url))
                        .filter(|path| path.is_file())
                        .unwrap_or_else(|| {
                            self.directory
                                .join(safe_program_name(&item.feed.title, item.id))
                                .join("cover.jpg")
                        });
                    item.artwork_path = cover.is_file().then_some(cover);
                    let subscription = item.clone();
                    for episode in &mut item.feed.episodes {
                        episode.artwork_path = episode
                            .downloaded_path
                            .as_deref()
                            .and_then(|audio| {
                                embedded_artwork_path(&self.directory, Path::new(audio))
                            })
                            .or_else(|| {
                                cached_podcast_artwork(&self.directory, episode, &subscription)
                            });
                    }
                }
                Ok(items)
            }
            _ => Err("Invalid podcast store reply".into()),
        }
    }

    fn get_text(&self, url: &str) -> Result<String, String> {
        let mut response = self
            .agent
            .get(url)
            .call()
            .map_err(|error| error.to_string())?;
        response
            .body_mut()
            .with_config()
            .limit(8 * 1024 * 1024)
            .read_to_string()
            .map_err(|error| error.to_string())
    }

    fn resolve_feed(&self, input: &str) -> Result<(String, sustain_domain::PodcastFeed), String> {
        let url = match subscription_source(input)? {
            SubscriptionSource::Feed(url) => url,
            SubscriptionSource::AppleLookup(url) => parse_apple_results(&self.get_text(&url)?)?
                .first()
                .ok_or("Apple returned no RSS feed")?
                .feed_url
                .clone(),
            SubscriptionSource::YoutubeChannel(url) => {
                let json = run_ytdlp(
                    &[
                        "--dump-single-json",
                        "--flat-playlist",
                        "--playlist-end",
                        "1",
                        "--",
                        &url,
                    ],
                    &self.cancelled,
                )?;
                let value: serde_json::Value =
                    serde_json::from_slice(&json).map_err(|error| error.to_string())?;
                let id = value
                    .get("channel_id")
                    .and_then(serde_json::Value::as_str)
                    .ok_or("Missing YouTube channel id")?;
                match subscription_source(&format!("https://www.youtube.com/channel/{id}"))? {
                    SubscriptionSource::Feed(url) => url,
                    _ => return Err("Invalid YouTube channel".into()),
                }
            }
            SubscriptionSource::Search(_) => return Err("Search for a podcast name first".into()),
        };
        let feed = parse_feed(&self.get_text(&url)?)?;
        if let Some(artwork) = &feed.artwork_url {
            let _ = self.cache_artwork(artwork);
        }
        // Sustain300e: cachear también las carátulas propias de los episodios recientes.
        let mut seen_artworks = std::collections::HashSet::new();
        if let Some(artwork) = &feed.artwork_url {
            seen_artworks.insert(artwork.as_str());
        }
        for episode in feed.episodes.iter().take(MAX_EPISODE_ARTWORKS_PER_REFRESH) {
            if self.cancelled.load(Ordering::Relaxed) {
                break;
            }
            if let Some(artwork) = episode.artwork_url.as_deref()
                && seen_artworks.insert(artwork)
            {
                let _ = self.cache_artwork(artwork);
            }
        }
        Ok((url, feed))
    }

    fn subscribe(&self, input: &str) -> Result<(), String> {
        let (url, feed) = self.resolve_feed(input)?;
        let existed = self.list()?.iter().any(|item| item.feed_url == url);
        if let PodcastStoreReply::Saved(id) = self.store(StoreCommand::SaveFeed {
            url,
            feed,
            now: now(),
        })? && !existed
        {
            self.store(StoreCommand::Configure {
                id,
                latest: self.preferences.auto_download,
                delete_days: None,
                oldest_first: false,
                keep_limit: self.preferences.keep_limit,
            })?;
        }
        Ok(())
    }

    fn refresh(&self) -> Result<(), String> {
        self.refresh_subset(None)
    }

    fn refresh_subset(&self, only: Option<i64>) -> Result<(), String> {
        let mut errors = Vec::new();
        for subscription in self
            .list()?
            .into_iter()
            .filter(|s| only.is_none_or(|id| s.id == id))
        {
            if self.cancelled.load(Ordering::Relaxed) {
                return Err("Podcast update cancelled".into());
            }
            if let Err(error) = self.subscribe(&subscription.feed_url) {
                errors.push(format!("{}: {error}", subscription.feed.title));
            }
        }
        if let PodcastStoreReply::Downloads(expired) =
            self.store(StoreCommand::ExpiredDownloads(now()))?
        {
            let subscriptions = self.list()?;
            for (id, guid) in expired {
                if let Some(subscription) = subscriptions.iter().find(|subscription| {
                    subscription.id == id && only.is_none_or(|selected| selected == id)
                }) && let Err(error) = self.delete_download(subscription, &guid)
                {
                    errors.push(error);
                }
            }
        }
        for subscription in self
            .list()?
            .into_iter()
            .filter(|s| only.is_none_or(|id| s.id == id))
        {
            let _ = self.fetch_artwork(&subscription);
            let count = match subscription.auto_download {
                -1 => usize::MAX,
                n => n.max(0) as usize,
            };
            for episode in subscription
                .feed
                .episodes
                .iter()
                .take(if subscription.keep_limit > 0 {
                    count.min(subscription.keep_limit as usize)
                } else {
                    count
                })
                .filter(|episode| !episode.listened && episode.downloaded_path.is_none())
            {
                if let Err(error) = self.download(&subscription, &episode.guid) {
                    errors.push(format!("{}: {error}", episode.title));
                }
            }
        }
        for subscription in self
            .list()?
            .into_iter()
            .filter(|s| only.is_none_or(|id| s.id == id))
        {
            if let Err(error) = self.apply_retention(&subscription) {
                errors.push(error);
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("\n"))
        }
    }

    fn apply_retention(&self, subscription: &PodcastSubscription) -> Result<(), String> {
        for (index, episode) in subscription.feed.episodes.iter().enumerate() {
            let discard = subscription.keep_limit == -1 && episode.listened
                || subscription.keep_limit > 0 && index >= subscription.keep_limit as usize;
            if discard && episode.downloaded_path.is_some() {
                self.delete_download(subscription, &episode.guid)?;
            }
        }
        Ok(())
    }

    fn download(&self, subscription: &PodcastSubscription, guid: &str) -> Result<(), String> {
        let emit = |active| {
            if let Some(events) = &self.events {
                let _ = events.send(PodcastEvent::DownloadState {
                    id: subscription.id,
                    guid: guid.to_owned(),
                    active,
                });
            }
        };
        emit(true);
        let result = self.download_media(subscription, guid);
        emit(false);
        if result.is_ok()
            && let Some(events) = &self.events
        {
            emit_list(self, events);
        }
        result
    }

    fn download_media(&self, subscription: &PodcastSubscription, guid: &str) -> Result<(), String> {
        let episode = subscription
            .feed
            .episodes
            .iter()
            .find(|episode| episode.guid == guid)
            .ok_or("Missing podcast episode")?;
        if episode.downloaded_path.is_some() {
            return Ok(());
        }
        let directory = self.program_directory(subscription)?;
        let staging = tempfile::tempdir_in(&directory).map_err(|error| error.to_string())?;
        let extension = if subscription.feed.youtube {
            "m4a"
        } else {
            let url = url::Url::parse(&episode.media_url).map_err(|error| error.to_string())?;
            match Path::new(url.path())
                .extension()
                .and_then(|value| value.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str()
            {
                "m4a" | "mp4" => "m4a",
                "ogg" => "ogg",
                "opus" => "opus",
                _ => "mp3",
            }
        };
        let staged = staging.path().join(format!("audio.{extension}"));
        if subscription.feed.youtube {
            run_ytdlp(
                &[
                    "--no-playlist",
                    "--no-progress",
                    "--format",
                    "bestaudio",
                    "--max-filesize",
                    "1G",
                    "-x",
                    "--audio-format",
                    "m4a",
                    "-o",
                    staged.to_str().ok_or("Invalid download path")?,
                    "--",
                    &episode.media_url,
                ],
                &self.cancelled,
            )?;
        } else {
            let mut response = self
                .agent
                .get(&episode.media_url)
                .call()
                .map_err(|error| error.to_string())?;
            let mut reader = response.body_mut().as_reader().take(1024 * 1024 * 1024 + 1);
            let mut file = fs::File::create(&staged).map_err(|error| error.to_string())?;
            let size = std::io::copy(&mut reader, &mut file).map_err(|error| error.to_string())?;
            if size == 0 || size > 1024 * 1024 * 1024 {
                return Err("Invalid podcast download size".into());
            }
            file.flush().map_err(|error| error.to_string())?;
            file.sync_all().map_err(|error| error.to_string())?;
        }
        if !staged.is_file() || staged.metadata().map_err(|error| error.to_string())?.len() == 0 {
            return Err("Empty podcast download".into());
        }
        use sustain_metadata::{AudioFormat, MetadataService};
        // Sustain300e: comprobar streams reales; ni el MIME del feed ni la extensión
        // distinguen un MP4 de audio, un video o una carátula adjunta.
        let video_duration = podcast_video_duration(&staged)?;
        let extension = if video_duration.is_some() {
            "m4v"
        } else {
            match sustain_metadata::audio_format_from_content(&staged)
                .ok_or("Unsupported podcast audio")?
            {
                AudioFormat::Mp3 => "mp3",
                AudioFormat::Mp4 => "m4a",
                AudioFormat::Ogg => "ogg",
                AudioFormat::Flac => "flac",
                AudioFormat::Wav => "wav",
                AudioFormat::Aiff => "aiff",
            }
        };
        let recognized = staging.path().join(format!("validated.{extension}"));
        fs::rename(&staged, &recognized).map_err(|error| error.to_string())?;
        let staged = recognized;
        let duration = if let Some(duration) = video_duration {
            duration
        } else {
            let tags = sustain_metadata::LoftyMetadataService
                .read_initial_tags(&staged)
                .map_err(|error| format!("Invalid podcast audio: {error:?}"))?;
            tags.metadata
                .duration
                .ok_or("Podcast duration unavailable")?
                .as_secs()
        };
        if duration == 0 {
            return Err("Empty podcast audio".into());
        }
        // Sustain300e: conservar la portada separada del audio original.
        for url in [
            episode.artwork_url.as_deref(),
            subscription.feed.artwork_url.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            let _ = self.cache_artwork(url);
        }
        let hash: String = Sha256::digest(guid.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let target = directory.join(format!("{hash}.{extension}"));
        // Sustain300e: publicar sin sobrescribir archivos existentes.
        let mut output =
            tempfile::NamedTempFile::new_in(&directory).map_err(|error| error.to_string())?;
        std::io::copy(
            &mut fs::File::open(&staged).map_err(|error| error.to_string())?,
            &mut output,
        )
        .map_err(|error| error.to_string())?;
        output
            .as_file()
            .sync_all()
            .map_err(|error| error.to_string())?;
        output
            .persist_noclobber(&target)
            .map_err(|error| error.to_string())?;
        self.store(StoreCommand::RegisterDownload {
            id: subscription.id,
            guid: guid.into(),
            path: target.to_string_lossy().into_owned(),
            root: self
                .directory
                .canonicalize()
                .map_err(|error| error.to_string())?
                .to_string_lossy()
                .into_owned(),
            duration: duration.min(i64::MAX as u64) as i64,
        })?;
        Ok(())
    }

    fn cache_artwork(&self, url: &str) -> Result<PathBuf, String> {
        let cache = self.directory.join(".artwork");
        fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
        let path = artwork_cache_path(&self.directory, url);
        if path.is_file() {
            return Ok(path);
        }
        let mut response = self.agent.get(url).call().map_err(|e| e.to_string())?;
        let bytes = sustain_artwork::read_artwork(response.body_mut().as_reader())
            .map_err(|e| e.to_string())?;
        let normalized = sustain_artwork::normalize_artwork(&bytes).map_err(|e| e.to_string())?;
        let mut staged = tempfile::NamedTempFile::new_in(&cache).map_err(|e| e.to_string())?;
        staged.write_all(&normalized).map_err(|e| e.to_string())?;
        staged.persist(&path).map_err(|e| e.to_string())?;
        Ok(path)
    }

    fn fetch_artwork(&self, subscription: &PodcastSubscription) -> Result<(), String> {
        if subscription.artwork_path.is_none()
            && let Some(url) = &subscription.feed.artwork_url
        {
            let _ = self.cache_artwork(url);
        }
        // Sustain300e: asegurar carátula en disco para episodios descargados y los más recientes.
        let mut seen = std::collections::HashSet::new();
        for (index, episode) in subscription.feed.episodes.iter().enumerate() {
            if self.cancelled.load(Ordering::Relaxed) {
                break;
            }
            if index >= MAX_EPISODE_ARTWORKS_PER_REFRESH && episode.downloaded_path.is_none() {
                continue;
            }
            if episode.artwork_path.is_none()
                && let Some(url) = episode.artwork_url.as_deref()
                && seen.insert(url)
            {
                let _ = self.cache_artwork(url);
            }
        }
        Ok(())
    }

    fn delete_download(
        &self,
        subscription: &PodcastSubscription,
        guid: &str,
    ) -> Result<(), String> {
        let episode = subscription
            .feed
            .episodes
            .iter()
            .find(|episode| episode.guid == guid)
            .ok_or("Missing podcast episode")?;
        if let Some(path) = &episode.downloaded_path {
            let path = Path::new(path);
            if path.exists() {
                let root = match self.store(StoreCommand::DownloadRoot {
                    id: subscription.id,
                    guid: guid.into(),
                })? {
                    PodcastStoreReply::DownloadRoot(Some(root)) => PathBuf::from(root),
                    _ => self.directory.clone(),
                }
                .canonicalize()
                .map_err(|error| error.to_string())?;
                let actual = path.canonicalize().map_err(|error| error.to_string())?;
                if !actual.starts_with(root)
                    || fs::symlink_metadata(path)
                        .map_err(|error| error.to_string())?
                        .file_type()
                        .is_symlink()
                {
                    return Err("Download is outside the podcast folder".into());
                }
                fs::remove_file(path).map_err(|error| error.to_string())?;
            }
        }
        self.store(StoreCommand::Download {
            id: subscription.id,
            guid: guid.into(),
            path: None,
        })?;
        Ok(())
    }

    fn execute(
        &mut self,
        command: PodcastCommand,
    ) -> Result<Option<Vec<PodcastSearchResult>>, String> {
        match command {
            PodcastCommand::List => (),
            PodcastCommand::Preferences(preferences) => self.preferences = preferences.normalized(),
            PodcastCommand::Preview(input) => {
                let (feed_url, feed) = self.resolve_feed(&input)?;
                let artwork_path = feed
                    .artwork_url
                    .as_ref()
                    .and_then(|url| self.cache_artwork(url).ok());
                if let Some(events) = &self.events {
                    let _ = events.send(PodcastEvent::Preview(PodcastSubscription {
                        id: 0,
                        feed_url,
                        feed,
                        artwork_path,
                        auto_download: self.preferences.auto_download,
                        delete_after_days: None,
                        oldest_first: false,
                        keep_limit: self.preferences.keep_limit,
                        last_checked: None,
                    }));
                }
            }
            PodcastCommand::SubscribeEpisode { url, guid } => {
                self.subscribe(&url)?;
                let item = self
                    .list()?
                    .into_iter()
                    .find(|item| item.feed_url == url)
                    .ok_or("Missing subscription")?;
                self.download(&item, &guid)?;
            }
            PodcastCommand::Subscribe(input) => self.subscribe(&input)?,
            PodcastCommand::Search(term) => {
                // Sustain300e: ambas fuentes comparten búsqueda; una caída no oculta la otra.
                let apple = self
                    .get_text(&apple_search_url(&term))
                    .and_then(|json| parse_apple_results(&json));
                let youtube = run_ytdlp(
                    &[
                        "--dump-single-json",
                        "--flat-playlist",
                        "--",
                        &format!("ytsearch10:{term}"),
                    ],
                    &self.cancelled,
                )
                .and_then(|json| youtube_search_results(&json));
                let mut results = match (apple, youtube) {
                    (Ok(mut a), Ok(b)) => {
                        a.extend(b);
                        a
                    }
                    (Ok(a), Err(_)) | (Err(_), Ok(a)) => a,
                    (Err(a), Err(b)) => return Err(format!("{a}\n{b}")),
                };
                for result in &mut results {
                    if let Some(url) = &result.artwork_url {
                        result.artwork_path = self.cache_artwork(url).ok();
                    }
                }
                return Ok(Some(results));
            }
            PodcastCommand::Refresh => self.refresh()?,
            PodcastCommand::RefreshProgram(id) => {
                self.refresh_subset(Some(id))?;
            }
            PodcastCommand::Download { id, guid } => {
                let subscription = self
                    .list()?
                    .into_iter()
                    .find(|item| item.id == id)
                    .ok_or("Missing subscription")?;
                self.download(&subscription, &guid)?;
            }
            PodcastCommand::DeleteDownload { id, guid } => {
                let subscription = self
                    .list()?
                    .into_iter()
                    .find(|item| item.id == id)
                    .ok_or("Missing subscription")?;
                self.delete_download(&subscription, &guid)?;
            }
            PodcastCommand::Store(command) => {
                self.store(command)?;
            }
            PodcastCommand::Directory(directory) => self.directory = directory,
        }
        Ok(None)
    }
}

pub fn safe_program_name(title: &str, id: i64) -> String {
    let name: String = title
        .chars()
        .take(80)
        .map(|ch| {
            if ch.is_alphanumeric() || matches!(ch, ' ' | '-' | '_') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    format!(
        "{}-{id}",
        if name.trim().is_empty() {
            "Podcast"
        } else {
            name.trim()
        }
    )
}

fn youtube_search_results(json: &[u8]) -> Result<Vec<PodcastSearchResult>, String> {
    let value: serde_json::Value =
        serde_json::from_slice(json).map_err(|error| error.to_string())?;
    let entries = value
        .get("entries")
        .and_then(serde_json::Value::as_array)
        .ok_or("Missing YouTube search results")?;
    let mut seen = std::collections::HashSet::new();
    Ok(entries
        .iter()
        .filter_map(|entry| {
            let id = entry.get("channel_id")?.as_str()?;
            if !seen.insert(id) {
                return None;
            }
            let source =
                subscription_source(&format!("https://www.youtube.com/channel/{id}")).ok()?;
            let SubscriptionSource::Feed(feed_url) = source else {
                return None;
            };
            Some(PodcastSearchResult {
                author: entry
                    .get("uploader")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .into(),
                youtube: true,
                artwork_path: None,
                title: entry
                    .get("channel")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or(id)
                    .into(),
                feed_url,
                artwork_url: entry
                    .get("thumbnail")
                    .or_else(|| {
                        entry
                            .get("thumbnails")
                            .and_then(serde_json::Value::as_array)
                            .and_then(|items| items.last())
                            .and_then(|item| item.get("url"))
                    })
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned),
            })
        })
        .collect())
}

pub(crate) fn append_sync_podcasts(
    store: &dyn LibraryStore,
    device: &str,
    selected_subscription_ids: Option<&[i64]>,
    tracks: &mut Vec<sustain_device_sync::SyncInputTrack>,
    playlists: &mut Vec<sustain_device_sync::SyncInputPlaylist>,
) -> Result<(), String> {
    use sustain_device_sync::{SourceSnapshot, SyncInputTrack, source_file_stat};
    use sustain_metadata::{LoftyMetadataService, MetadataService};
    let mode = match store.podcast_command(StoreCommand::DevicePolicy(device.into())) {
        Ok(PodcastStoreReply::DevicePolicy(mode)) => mode,
        // Sustain300e: almacenes de pruebas anteriores no tienen podcasts.
        Err(sustain_library_store::StoreError::StoreUnavailable) => 0,
        Err(error) => return Err(error.to_string()),
        _ => return Err("Invalid podcast policy".into()),
    };
    if mode == 0 {
        return Ok(());
    }
    let PodcastStoreReply::Subscriptions(subscriptions) = store
        .podcast_command(StoreCommand::List)
        .map_err(|error| error.to_string())?
    else {
        return Err("Invalid subscription reply".into());
    };
    let mut indices = Vec::new();
    for subscription in subscriptions {
        if let Some(allowed) = selected_subscription_ids
            && !allowed.contains(&subscription.id)
        {
            continue;
        }
        for episode in sustain_domain::podcast_sync_selection(
            &subscription.feed,
            (mode > 0).then_some(mode as usize),
        ) {
            let Some(path) = episode
                .downloaded_path
                .as_ref()
                .map(PathBuf::from)
                .filter(|path| path.is_file())
            else {
                continue;
            };
            // Sustain300e: enviar la portada al catálogo del iPod sin tocar el audio.
            let podcast_root = path
                .parent()
                .and_then(Path::parent)
                .map(Path::to_path_buf)
                .or_else(default_download_directory);
            let fallback_artwork_path = podcast_root
                .as_deref()
                .and_then(|root| cached_podcast_artwork(root, episode, &subscription));
            let video_duration = podcast_video_duration(&path)?;
            let metadata = if let Some(duration) = video_duration {
                sustain_domain::TrackMetadata {
                    duration: Some(Duration::from_secs(duration)),
                    ..Default::default()
                }
            } else {
                LoftyMetadataService
                    .read_initial_tags(&path)
                    .map_err(|error| format!("Podcast metadata: {error:?}"))?
                    .metadata
            };
            // Sustain300e: espacio de ids de exportación separado; nunca se guarda como canción.
            let id = episode
                .id
                .checked_add(1_i64 << 62)
                .and_then(sustain_domain::TrackId::new)
                .ok_or("Podcast id out of range")?;
            if tracks.iter().any(|track| track.track_id == id) {
                return Err("Podcast export id collision".into());
            }
            let source = SourceSnapshot::provisional(
                source_file_stat(&path).map_err(|error| error.to_string())?,
            );
            let extension = path
                .extension()
                .and_then(|value| value.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let published_unix = parse_podcast_timestamp(&episode.published);
            let fallback_unix =
                Some(source.stat.modified_at_ns / 1_000_000_000).filter(|&secs| secs > 0);
            let local_published = crate::ipod_plays::to_ipod_local(published_unix);
            let local_added = crate::ipod_plays::to_ipod_local(published_unix.or(fallback_unix));
            indices.push(tracks.len());
            tracks.push(SyncInputTrack {
                fallback_artwork_path,
                lyrics: None,
                podcast: Some(sustain_ipod::PodcastInfo {
                    media_url: episode.media_url.clone(),
                    feed_url: subscription.feed_url.clone(),
                    guid: episode.guid.clone(),
                    bookmark_ms: episode
                        .position_seconds
                        .saturating_mul(1000)
                        .min(u64::from(u32::MAX)) as u32,
                    listened: episode.listened,
                    published_at: local_published,
                }),
                track_id: id,
                source_path: path,
                title: episode.title.clone(),
                artist: subscription.feed.title.clone(),
                album: subscription.feed.title.clone(),
                genre: Some("Podcast".into()),
                composer: None,
                comment: None,
                album_artist: None,
                compilation: false,
                sort_title: None,
                sort_artist: None,
                sort_album: None,
                sort_album_artist: None,
                sort_composer: None,
                track_number: None,
                track_total: None,
                disc_number: None,
                disc_total: None,
                year: None,
                duration_ms: metadata.duration.map_or(0, |duration| {
                    duration.as_millis().min(u128::from(u32::MAX)) as u32
                }),
                rating: 0,
                album_rating: 0,
                bpm: None,
                key: None,
                bitrate_kbps: metadata.bitrate_kbps,
                sample_rate_hz: metadata.sample_rate_hz.unwrap_or(44_100),
                bit_depth: metadata.bit_depth.map_or(16, u16::from),
                source,
                date_added: local_added,
                plays: sustain_device_sync::PlayHistory {
                    options: sustain_domain::SongOptions {
                        media_type: if video_duration.is_some() {
                            sustain_domain::MediaType::Movie
                        } else {
                            sustain_domain::MediaType::Music
                        },
                        ..Default::default()
                    },
                    ..Default::default()
                },
                extension,
                manifest_source_state: None,
            });
        }
    }
    if !indices.is_empty() {
        playlists.push(sustain_device_sync::SyncInputPlaylist {
            name: "Podcasts".into(),
            track_indices: indices,
            smart: None,
        });
    }
    Ok(())
}

/// Sustain300e: convierte la fecha de publicación del feed (ISO-8601 o RFC-2822 de RSS) a Unix UTC.
pub(crate) fn parse_podcast_timestamp(text: &str) -> Option<i64> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(dt) = glib::DateTime::from_iso8601(trimmed, None) {
        return Some(dt.to_unix());
    }
    // RFC-2822 habitual en RSS: "[Mon, ]23 Nov 2026 12:34:56 +0000"
    let after_comma = trimmed
        .split_once(',')
        .map_or(trimmed, |(_, rest)| rest)
        .trim();
    let mut parts = after_comma.split_whitespace();
    let day: i64 = parts.next()?.parse().ok()?;
    let month: i64 = match parts.next()?.to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let year: i64 = parts.next()?.parse().ok()?;
    let time_str = parts.next()?;
    let mut tparts = time_str.split(':');
    let hour: i64 = tparts.next()?.parse().ok()?;
    let minute: i64 = tparts.next()?.parse().ok()?;
    let second: i64 = tparts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    if !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=60).contains(&second)
    {
        return None;
    }
    let tz_offset_secs = match parts.next() {
        None | Some("GMT" | "UTC" | "Z") => 0,
        Some("EST") => -5 * 3600,
        Some("EDT") => -4 * 3600,
        Some("CST") => -6 * 3600,
        Some("CDT") => -5 * 3600,
        Some("MST") => -7 * 3600,
        Some("MDT") => -6 * 3600,
        Some("PST") => -8 * 3600,
        Some("PDT") => -7 * 3600,
        Some(zone) if zone.len() == 5 && (zone.starts_with('+') || zone.starts_with('-')) => {
            let sign: i64 = if zone.starts_with('-') { -1 } else { 1 };
            let h: i64 = zone[1..3].parse().ok()?;
            let m: i64 = zone[3..5].parse().ok()?;
            sign * (h * 3600 + m * 60)
        }
        Some(_) => 0,
    };
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second - tz_offset_secs)
}

/// Sin shell; salida en archivo para evitar bloqueos de tuberías y límite temporal.
fn run_ytdlp(args: &[&str], cancelled: &AtomicBool) -> Result<Vec<u8>, String> {
    use std::os::unix::process::CommandExt;
    let output = tempfile::tempfile().map_err(|error| error.to_string())?;
    let mut command = Command::new("yt-dlp");
    command.process_group(0);
    command
        .arg("--ignore-config")
        .args(args)
        .stdin(Stdio::null())
        .stdout(output.try_clone().map_err(|error| error.to_string())?)
        .stderr(Stdio::null());
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let started = Instant::now();
    loop {
        match child.try_wait().map_err(|error| error.to_string())? {
            Some(status) if status.success() => break,
            Some(_) => return Err("yt-dlp failed".into()),
            None if cancelled.load(Ordering::Relaxed)
                || started.elapsed() > Duration::from_secs(30 * 60) =>
            {
                if let Some(pid) = rustix::process::Pid::from_raw(child.id() as i32) {
                    let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err("yt-dlp cancelled or timed out".into());
            }
            None => thread::sleep(Duration::from_millis(100)),
        }
    }
    use std::io::{Seek, SeekFrom};
    let mut output = output;
    output
        .seek(SeekFrom::Start(0))
        .map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    output
        .take(8 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sustain_playback::{PlaybackResult, PlaybackService};

    #[test]
    fn video_probe_distinguishes_cover_audio_and_video() {
        use serde_json::json;
        assert_eq!(
            podcast_video_duration_from_probe(&json!({
                "streams": [{"codec_type": "audio"},
                    {"codec_type": "video", "disposition": {"attached_pic": 1}}],
                "format": {"duration": "12.5"}
            }))
            .expect("audio con portada"),
            None
        );
        assert_eq!(
            podcast_video_duration_from_probe(&json!({
                "streams": [{"codec_type": "video", "disposition": {"attached_pic": 0}}],
                "format": {"duration": "12.5"}
            }))
            .expect("video"),
            Some(13)
        );
        assert!(
            podcast_video_duration_from_probe(&json!({
                "streams": [{"codec_type": "video"}], "format": {"duration": "NaN"}
            }))
            .is_err()
        );
    }

    #[test]
    fn video_enclosure_download_and_ipod_projection() {
        use std::net::TcpListener;
        let directory = tempfile::tempdir().expect("carpeta");
        let source = directory.path().join("source.mp4");
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=size=64x48:duration=1",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=duration=1",
                    "-c:v",
                    "libx264",
                    "-c:a",
                    "aac",
                    "-shortest",
                ])
                .arg(&source)
                .status()
                .expect("ffmpeg")
                .success()
        );
        let bytes = fs::read(&source).expect("video");
        let listener = TcpListener::bind("127.0.0.1:0").expect("servidor");
        let address = listener.local_addr().expect("dirección");
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("cliente");
            let mut request = [0_u8; 4096];
            let read = socket.read(&mut request).expect("petición");
            assert!(read > 0);
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            )
            .expect("cabecera");
            socket.write_all(&bytes).expect("video");
        });
        let store =
            Arc::new(sustain_library_store::SqliteLibraryStore::open_in_memory().expect("base"));
        let feed = parse_feed(&format!("<rss><channel><title>Video</title><item><guid>video</guid><enclosure type=\"video/mp4\" url=\"http://{address}/opaque\"/></item></channel></rss>")).expect("feed");
        store
            .save_podcast_feed("https://example.org/rss", &feed, 1)
            .expect("suscribir");
        let service = Service {
            preferences: Default::default(),
            events: None,
            store: store.clone(),
            directory: directory.path().join("downloads"),
            cancelled: Arc::new(AtomicBool::new(false)),
            agent: ureq::Agent::new_with_defaults(),
        };
        service
            .download(&service.list().expect("leer")[0], "video")
            .expect("descargar");
        server.join().expect("servidor");
        let subscription = service.list().expect("leer").remove(0);
        assert!(
            Path::new(
                subscription.feed.episodes[0]
                    .downloaded_path
                    .as_ref()
                    .expect("ruta")
            )
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("m4v"))
        );
        store
            .podcast_command(StoreCommand::SetDevicePolicy {
                device: "test".into(),
                mode: -1,
            })
            .expect("política");
        let mut tracks = Vec::new();
        append_sync_podcasts(store.as_ref(), "test", None, &mut tracks, &mut Vec::new())
            .expect("exportar");
        assert_eq!(tracks.len(), 1);
        let mut classic = tracks[0].clone();
        crate::ipod_transcode::plan_for_ipod(&mut classic, None).expect("Classic");
        assert_eq!(classic.extension, "m4v");
        assert_eq!(classic.plays.options.itunes_media_kind(true, true), 6);
        let mut nano = tracks[0].clone();
        crate::ipod_transcode::plan_for_ipod(&mut nano, Some(256)).expect("nano/shuffle");
        assert_eq!(nano.extension, "m4a");
        assert!(!nano.plays.options.media_type.is_video());
        assert!(nano.podcast.is_some());
    }

    struct DelayedPlayback {
        ready: std::rc::Rc<std::cell::Cell<bool>>,
        backend: sustain_playback::NullPlaybackService,
    }
    impl PlaybackService for DelayedPlayback {
        fn play_track(&self, source: sustain_domain::PlaybackSource) -> PlaybackResult<()> {
            self.backend.play_track(source)
        }
        fn pause(&self) -> PlaybackResult<()> {
            self.backend.pause()
        }
        fn resume(&self) -> PlaybackResult<()> {
            self.backend.resume()
        }
        fn stop(&self) -> PlaybackResult<()> {
            self.backend.stop()
        }
        fn seek(&self, position: Duration) -> PlaybackResult<()> {
            assert!(self.ready.get(), "no buscar mientras carga");
            self.backend.seek(position)
        }
        fn set_volume(&self, volume: sustain_domain::VolumePercent) -> PlaybackResult<()> {
            self.backend.set_volume(volume)
        }
        fn volume(&self) -> sustain_domain::VolumePercent {
            self.backend.volume()
        }
        fn state(&self) -> sustain_domain::PlaybackState {
            if !self.ready.get()
                && let Some(track_id) = self.backend.state().playable()
            {
                return sustain_domain::PlaybackState::Loading { track_id };
            }
            self.backend.state()
        }
        fn set_on_event(&self, callback: sustain_playback::PlaybackEventCallback) {
            self.backend.set_on_event(callback);
        }
    }
    #[test]
    fn youtube_results_are_channels_without_duplicates() {
        let results = youtube_search_results(br#"{"entries":[{"channel_id":"UC_example","channel":"Programa"},{"channel_id":"UC_example"},{"channel_id":"../escape"}]}"#).expect("resultados locales");
        assert_eq!(results.len(), 1);
        assert!(results[0].feed_url.ends_with("channel_id=UC_example"));
        assert!(!safe_program_name("../../escape", 1).contains('/'));
    }

    #[test]
    fn podcast_uses_common_transport_without_music_statistics() {
        use sustain_domain::{
            PlayableId, PlaybackCommand, PlaybackState, PodcastEpisode, PodcastFeed,
        };
        let directory = tempfile::tempdir().expect("carpeta temporal");
        let path = directory.path().join("test.mp3");
        fs::write(&path, b"test").expect("archivo de prueba para backend nulo");
        let store =
            Arc::new(sustain_library_store::SqliteLibraryStore::open_in_memory().expect("base"));
        let feed = PodcastFeed {
            author: String::new(),
            description: String::new(),
            title: "Programa".into(),
            artwork_url: None,
            youtube: false,
            episodes: vec![PodcastEpisode {
                checked: true,
                explicit: None,
                downloaded_bytes: 0,
                description: String::new(),
                id: 0,
                guid: "episode".into(),
                title: "Episodio".into(),
                media_url: "https://example.org/test.mp3".into(),
                published: String::new(),
                duration_seconds: 100,
                position_seconds: 0,
                listened: false,
                downloaded_path: None,
                artwork_url: None,
                artwork_path: None,
            }],
        };
        let id = store
            .save_podcast_feed("https://example.org/rss", &feed, 1)
            .expect("guardar");
        store
            .set_podcast_download(id, "episode", path.to_str())
            .expect("descarga");
        store
            .save_podcast_progress(id, "episode", 20, 2)
            .expect("posición");
        let subscriptions = store.podcast_subscriptions().expect("leer");
        let episode = &subscriptions[0].feed.episodes[0];
        let mut runtime = crate::ApplicationRuntime::new()
            .with_playback_service(Box::new(sustain_playback::NullPlaybackService::new()));
        runtime.library_store = Some(store.clone());
        runtime
            .play_podcast_episode(&subscriptions[0], episode)
            .expect("reproducir");
        assert_eq!(
            runtime.playback_state(),
            PlaybackState::Playing {
                track_id: PlayableId::PodcastEpisode { id: episode.id },
                position: Duration::from_secs(20)
            }
        );
        runtime
            .handle_playback_command(PlaybackCommand::Seek(Duration::from_secs(90)))
            .expect("buscar");
        runtime.on_playback_tick().expect("tick");
        assert!(
            store.podcast_subscriptions().expect("leer")[0]
                .feed
                .episodes[0]
                .listened
        );
        assert!(runtime.playback_session.is_none());
        assert!(
            runtime
                .now_playing()
                .item
                .expect("metadatos")
                .library_track()
                .is_none()
        );
        assert!(episode.id > 0);
        assert!(runtime.library_tracks().is_empty());
        // Sustain300e: UI obsoleta y backend asíncrono no deben reiniciar la posición.
        assert!(
            store.podcast_subscriptions().expect("leer")[0]
                .feed
                .episodes[0]
                .listened
        );
        let ready = std::rc::Rc::new(std::cell::Cell::new(false));
        let mut delayed =
            crate::ApplicationRuntime::new().with_playback_service(Box::new(DelayedPlayback {
                ready: ready.clone(),
                backend: sustain_playback::NullPlaybackService::new(),
            }));
        delayed.library_store = Some(store.clone());
        delayed
            .play_podcast_episode(&subscriptions[0], episode)
            .expect("cargar");
        delayed.on_playback_tick().expect("cargando");
        assert_eq!(
            store.podcast_subscriptions().expect("leer")[0]
                .feed
                .episodes[0]
                .position_seconds,
            90
        );
        ready.set(true);
        delayed.on_playback_tick().expect("retomar tras cargar");
        assert_eq!(
            delayed.playback_state(),
            PlaybackState::Playing {
                track_id: PlayableId::PodcastEpisode { id: episode.id },
                position: Duration::from_secs(90)
            }
        );
    }

    #[test]
    fn retention_prunes_only_downloads_and_failure_clears_progress() {
        let directory = tempfile::tempdir().expect("carpeta temporal");
        let store =
            Arc::new(sustain_library_store::SqliteLibraryStore::open_in_memory().expect("base"));
        let feed = parse_feed(r#"<rss><channel><title>Prueba</title><item><guid>one</guid><enclosure url="https://example.org/one.mp3"/></item><item><guid>two</guid><enclosure url="https://example.org/two.mp3"/></item></channel></rss>"#).expect("feed");
        let id = store
            .save_podcast_feed("https://example.org/rss", &feed, 1)
            .expect("guardar");
        let (events, receiver) = mpsc::channel();
        let service = Service {
            preferences: Default::default(),
            events: Some(events),
            store: store.clone(),
            directory: directory.path().into(),
            cancelled: Arc::new(AtomicBool::new(false)),
            agent: ureq::Agent::new_with_defaults(),
        };
        let subscription = service.list().expect("leer").remove(0);
        let root = service
            .program_directory(&subscription)
            .expect("carpeta propia");
        for guid in ["one", "two"] {
            let path = root.join(format!("{guid}.mp3"));
            fs::write(&path, b"archivo sintetico").expect("descarga de prueba");
            store
                .podcast_command(StoreCommand::RegisterDownload {
                    id,
                    guid: guid.into(),
                    path: path.to_string_lossy().into_owned(),
                    root: root.to_string_lossy().into_owned(),
                    duration: 100,
                })
                .expect("registrar");
        }
        store
            .podcast_command(StoreCommand::Configure {
                id,
                latest: 0,
                delete_days: None,
                oldest_first: false,
                keep_limit: 1,
            })
            .expect("último episodio");
        service
            .apply_retention(&service.list().expect("leer")[0])
            .expect("conservar el primero");
        assert!(root.join("one.mp3").is_file());
        assert!(!root.join("two.mp3").exists());
        store
            .mark_podcast_listened(id, "one", true, 2)
            .expect("escuchado");
        store
            .podcast_command(StoreCommand::Configure {
                id,
                latest: 0,
                delete_days: None,
                oldest_first: false,
                keep_limit: -1,
            })
            .expect("sin reproducir");
        service
            .apply_retention(&service.list().expect("leer")[0])
            .expect("quitar escuchado");
        assert!(!root.join("one.mp3").exists());
        let item = service.list().expect("leer").remove(0);
        assert_eq!(
            item.feed.episodes.len(),
            2,
            "conserva catálogo y posiciones"
        );
        assert!(service.download(&item, "missing").is_err());
        assert!(matches!(
            receiver.recv().expect("inicio"),
            PodcastEvent::DownloadState { active: true, .. }
        ));
        assert!(matches!(
            receiver.recv().expect("fin"),
            PodcastEvent::DownloadState { active: false, .. }
        ));
    }

    #[test]
    fn artwork_is_cached_and_reused_without_network() {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").expect("servidor local");
        let url = format!(
            "http://{}/cover.png",
            listener.local_addr().expect("dirección")
        );
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("cliente");
            let mut request = [0_u8; 4096];
            let _ = socket.read(&mut request).expect("petición");
            let png: &[u8] = &[
                137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0,
                1, 8, 2, 0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 80,
                112, 104, 0, 0, 1, 100, 0, 225, 199, 19, 201, 246, 0, 0, 0, 0, 73, 69, 78, 68, 174,
                66, 96, 130,
            ];
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                png.len()
            )
            .expect("cabecera");
            socket.write_all(png).expect("imagen");
        });
        let directory = tempfile::tempdir().expect("caché temporal");
        let store =
            Arc::new(sustain_library_store::SqliteLibraryStore::open_in_memory().expect("base"));
        let service = Service {
            preferences: Default::default(),
            events: None,
            store: store.clone(),
            directory: directory.path().into(),
            cancelled: Arc::new(AtomicBool::new(false)),
            agent: ureq::Agent::new_with_defaults(),
        };
        let first = service.cache_artwork(&url).expect("descargar portada");
        server.join().expect("servidor cerrado");
        assert!(first.is_file());
        assert_eq!(
            service
                .cache_artwork(&url)
                .expect("reutilizar sin servidor"),
            first
        );
        let feed = parse_feed(&format!(
            "<rss><channel><title>Programa</title><image><url>{url}</url></image></channel></rss>"
        ))
        .expect("feed");
        store
            .save_podcast_feed("https://example.org/rss", &feed, 1)
            .expect("guardar");
        assert_eq!(
            service.list().expect("lista")[0].artwork_path.as_ref(),
            Some(&first)
        );
    }

    #[test]
    fn episode_artwork_falls_back_to_program_without_changing_audio() {
        use sustain_metadata::{LoftyMetadataService, MetadataService};
        let directory = tempfile::tempdir().expect("carpeta podcasts");
        let store =
            Arc::new(sustain_library_store::SqliteLibraryStore::open_in_memory().expect("base"));
        let program_url = "https://example.org/program.png";
        let episode_url = "https://example.org/episode.png";
        let feed = parse_feed(&format!(
            r#"<rss xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd"><channel>
                <title>Programa</title>
                <itunes:image href="{program_url}"/>
                <item>
                    <guid>ep-with-art</guid>
                    <title>Con carátula</title>
                    <itunes:image href="{episode_url}"/>
                    <enclosure url="https://example.org/ep1.wav"/>
                </item>
                <item>
                    <guid>ep-fallback</guid>
                    <title>Sin carátula propia</title>
                    <enclosure url="https://example.org/ep2.wav"/>
                </item>
            </channel></rss>"#
        ))
        .expect("feed");
        let id = store
            .save_podcast_feed("https://example.org/rss", &feed, 1)
            .expect("guardar feed");

        // Sembrar las dos carátulas en la caché `.artwork/` como JPEG normalizado.
        let png: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 2, 0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 80, 112,
            104, 0, 0, 1, 100, 0, 225, 199, 19, 201, 246, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96,
            130,
        ];
        let jpeg = sustain_artwork::normalize_artwork(png).expect("normalizar");
        let program_cover = artwork_cache_path(directory.path(), program_url);
        let episode_cover = artwork_cache_path(directory.path(), episode_url);
        fs::create_dir_all(program_cover.parent().expect("dir")).expect("crear .artwork");
        fs::write(&program_cover, &jpeg).expect("escribir portada programa");
        fs::write(&episode_cover, &jpeg).expect("escribir portada episodio");

        // Crear audios WAV mínimos sin carátula embebida dentro de la carpeta del programa.
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&88_236_u32.to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16_u32.to_le_bytes());
        wav.extend_from_slice(&1_u16.to_le_bytes());
        wav.extend_from_slice(&1_u16.to_le_bytes());
        wav.extend_from_slice(&44_100_u32.to_le_bytes());
        wav.extend_from_slice(&88_200_u32.to_le_bytes());
        wav.extend_from_slice(&2_u16.to_le_bytes());
        wav.extend_from_slice(&16_u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&88_200_u32.to_le_bytes());
        wav.resize(88_244, 0);
        let program_dir = directory.path().join(safe_program_name("Programa", id));
        fs::create_dir_all(&program_dir).expect("crear carpeta programa");
        let ep1_audio = program_dir.join("ep1.wav");
        let ep2_audio = program_dir.join("ep2.wav");
        fs::write(&ep1_audio, &wav).expect("escribir ep1");
        fs::write(&ep2_audio, &wav).expect("escribir ep2");
        store
            .set_podcast_download(id, "ep-with-art", ep1_audio.to_str())
            .expect("registrar ep1");
        store
            .set_podcast_download(id, "ep-fallback", ep2_audio.to_str())
            .expect("registrar ep2");

        let service = Service {
            preferences: Default::default(),
            events: None,
            store: store.clone(),
            directory: directory.path().into(),
            cancelled: Arc::new(AtomicBool::new(false)),
            agent: ureq::Agent::new_with_defaults(),
        };
        let subscription = service.list().expect("lista").remove(0);
        assert_eq!(subscription.artwork_path.as_ref(), Some(&program_cover));
        let ep1 = subscription
            .feed
            .episodes
            .iter()
            .find(|e| e.guid == "ep-with-art")
            .expect("ep1");
        let ep2 = subscription
            .feed
            .episodes
            .iter()
            .find(|e| e.guid == "ep-fallback")
            .expect("ep2");
        assert_eq!(ep1.artwork_path.as_ref(), Some(&episode_cover));
        assert_eq!(ep2.artwork_path.as_ref(), Some(&program_cover));

        // Reproducción: ep1 usa la suya, ep2 cae a la del programa.
        let mut runtime = crate::ApplicationRuntime::new()
            .with_playback_service(Box::new(sustain_playback::NullPlaybackService::new()));
        runtime.library_store = Some(store.clone());
        runtime
            .play_podcast_episode(&subscription, ep1)
            .expect("reproducir ep1");
        assert_eq!(
            runtime
                .podcast_episode(ep1.id)
                .and_then(|p| p.artwork_path.as_ref()),
            Some(&episode_cover)
        );
        runtime
            .play_podcast_episode(&subscription, ep2)
            .expect("reproducir ep2");
        assert_eq!(
            runtime
                .podcast_episode(ep2.id)
                .and_then(|p| p.artwork_path.as_ref()),
            Some(&program_cover)
        );

        // Sustain300e: sincronizar transmite las rutas sin escribir etiquetas.
        store
            .podcast_command(StoreCommand::SetDevicePolicy {
                device: "ipod-test".into(),
                mode: -1,
            })
            .expect("política");
        let mut tracks = Vec::new();
        let mut playlists = Vec::new();
        append_sync_podcasts(
            store.as_ref(),
            "ipod-test",
            Some(&[id]),
            &mut tracks,
            &mut playlists,
        )
        .expect("sincronizar podcasts");
        assert_eq!(tracks.len(), 2);
        for audio in [&ep1_audio, &ep2_audio] {
            assert_eq!(fs::read(audio).expect("audio original"), wav);
            assert!(
                LoftyMetadataService
                    .read_artwork(audio)
                    .expect("etiquetas")
                    .is_none()
            );
        }
        assert_eq!(
            tracks
                .iter()
                .find(|t| t.title == ep1.title)
                .expect("ep1")
                .fallback_artwork_path
                .as_ref(),
            Some(&episode_cover)
        );
        assert_eq!(
            tracks
                .iter()
                .find(|t| t.title == ep2.title)
                .expect("ep2")
                .fallback_artwork_path
                .as_ref(),
            Some(&program_cover)
        );

        // Una portada incrustada conserva prioridad sobre el feed, también en la interfaz.
        LoftyMetadataService
            .write_artwork(&ep2_audio, Some(png.to_vec()))
            .expect("etiquetas de prueba");
        let original = fs::read(&ep2_audio).expect("audio con portada");
        let subscription = service.list().expect("lista con etiquetas").remove(0);
        let embedded = subscription
            .feed
            .episodes
            .iter()
            .find(|e| e.guid == "ep-fallback")
            .and_then(|e| e.artwork_path.as_ref())
            .expect("portada incrustada en caché");
        assert_ne!(embedded, &program_cover);
        assert_eq!(fs::read(embedded).expect("imagen"), jpeg);
        assert_eq!(fs::read(&ep2_audio).expect("audio intacto"), original);

        // Carpeta antigua: aun con URL RSS, si falta su caché se usa cover.jpg.
        fs::remove_file(&program_cover).expect("retirar caché de prueba");
        fs::remove_file(&episode_cover).expect("retirar caché de prueba");
        let legacy_cover = program_dir.join("cover.jpg");
        fs::write(&legacy_cover, &jpeg).expect("portada antigua");
        assert_eq!(
            service.list().expect("carpeta antigua")[0]
                .artwork_path
                .as_ref(),
            Some(&legacy_cover)
        );
        let mut tracks = Vec::new();
        append_sync_podcasts(
            store.as_ref(),
            "ipod-test",
            Some(&[id]),
            &mut tracks,
            &mut Vec::new(),
        )
        .expect("sincronizar carpeta antigua");
        assert!(
            tracks
                .iter()
                .all(|track| track.fallback_artwork_path.as_ref() == Some(&legacy_cover))
        );
    }

    #[test]
    fn subscription_http_is_tested_only_on_localhost() {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").expect("servidor local");
        let address = listener.local_addr().expect("dirección");
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("cliente");
            let mut request = [0_u8; 4096];
            let _ = socket.read(&mut request).expect("petición");
            let body = "<rss><channel><title>Local</title><item><guid>one</guid><enclosure url=\"https://example.org/one.mp3\"/></item></channel></rss>";
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .expect("respuesta");
        });
        let directory = tempfile::tempdir().expect("carpeta");
        let store =
            Arc::new(sustain_library_store::SqliteLibraryStore::open_in_memory().expect("base"));
        let service = Service {
            preferences: Default::default(),
            events: None,
            store,
            directory: directory.path().into(),
            cancelled: Arc::new(AtomicBool::new(false)),
            agent: ureq::Agent::new_with_defaults(),
        };
        service
            .subscribe(&format!("http://{address}/rss"))
            .expect("suscribir");
        assert_eq!(service.list().expect("lista")[0].feed.episodes.len(), 1);
        server.join().expect("servidor finalizado");
    }

    #[test]
    fn download_validates_audio_syncs_and_deletes_only_owned_downloads() {
        use std::net::TcpListener;
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&88_236_u32.to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16_u32.to_le_bytes());
        wav.extend_from_slice(&1_u16.to_le_bytes());
        wav.extend_from_slice(&1_u16.to_le_bytes());
        wav.extend_from_slice(&44_100_u32.to_le_bytes());
        wav.extend_from_slice(&88_200_u32.to_le_bytes());
        wav.extend_from_slice(&2_u16.to_le_bytes());
        wav.extend_from_slice(&16_u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&88_200_u32.to_le_bytes());
        wav.resize(88_244, 0);
        let listener = TcpListener::bind("127.0.0.1:0").expect("servidor");
        let address = listener.local_addr().expect("dirección");
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("cliente");
            let mut request = [0_u8; 4096];
            let _ = socket.read(&mut request).expect("petición");
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                wav.len()
            )
            .expect("cabecera");
            socket.write_all(&wav).expect("audio");
        });
        let directory = tempfile::tempdir().expect("carpeta");
        let store =
            Arc::new(sustain_library_store::SqliteLibraryStore::open_in_memory().expect("base"));
        let feed = parse_feed(&format!("<rss><channel><title>Prueba</title><item><guid>one</guid><enclosure url=\"http://{address}/opaque\"/></item></channel></rss>")).expect("feed");
        let id = store
            .save_podcast_feed("https://example.org/rss", &feed, 1)
            .expect("suscripción");
        let service = Service {
            preferences: Default::default(),
            events: None,
            store: store.clone(),
            directory: directory.path().into(),
            cancelled: Arc::new(AtomicBool::new(false)),
            agent: ureq::Agent::new_with_defaults(),
        };
        service
            .download(&service.list().expect("leer")[0], "one")
            .expect("descarga local");
        server.join().expect("servidor");
        let subscription = service.list().expect("leer").remove(0);
        let episode = &subscription.feed.episodes[0];
        let path = PathBuf::from(episode.downloaded_path.as_ref().expect("ruta"));
        assert_eq!(path.extension().expect("extensión"), "wav");
        assert_eq!(episode.duration_seconds, 1);
        store
            .podcast_command(StoreCommand::SetDevicePolicy {
                device: "test-device".into(),
                mode: -1,
            })
            .expect("política");
        let mut tracks = Vec::new();
        let mut playlists = Vec::new();
        append_sync_podcasts(
            store.as_ref(),
            "test-device",
            Some(&[id + 999]),
            &mut tracks,
            &mut playlists,
        )
        .expect("filtro vacío");
        assert!(tracks.is_empty());
        append_sync_podcasts(
            store.as_ref(),
            "test-device",
            Some(&[id]),
            &mut tracks,
            &mut playlists,
        )
        .expect("selección iPod");
        assert_eq!(tracks.len(), 1);
        assert!(tracks[0].podcast.is_some());
        assert_eq!(playlists[0].name, "Podcasts");
        assert!(tracks[0].track_id.get() > 1_i64 << 62);
        store.set_podcast_policy(id, 0, Some(1)).expect("retención");
        store
            .mark_podcast_listened(id, "one", true, 1)
            .expect("escuchado");
        assert!(
            matches!(store.podcast_command(StoreCommand::ExpiredDownloads(86_401)).expect("caducados"), PodcastStoreReply::Downloads(items) if items.len()==1)
        );
        let moved_service = Service {
            directory: directory.path().join("new-folder"),
            ..service
        };
        moved_service
            .delete_download(&subscription, "one")
            .expect("borrar descarga propia tras cambiar carpeta");
        assert!(!path.exists());
        let outside = tempfile::NamedTempFile::new().expect("archivo ajeno");
        store
            .set_podcast_download(id, "one", outside.path().to_str())
            .expect("simular ruta externa");
        assert!(
            moved_service
                .delete_download(&moved_service.list().expect("leer")[0], "one")
                .is_err()
        );
        assert!(outside.path().exists());
    }
}

// Sustain300e: la primera actualizacion automatica respeta el reposo inicial.
fn automatic_refresh_due(initial: bool, minutes: u32, elapsed: Duration) -> bool {
    minutes > 0
        && elapsed
            >= Duration::from_secs(if initial {
                120
            } else {
                u64::from(minutes) * 60
            })
}

#[cfg(test)]
mod startup_refresh_tests {
    use super::*;

    #[test]
    fn automatic_refresh_preserves_startup_grace_and_user_interval() {
        assert!(!automatic_refresh_due(true, 1, Duration::from_secs(119)));
        assert!(automatic_refresh_due(true, 60, Duration::from_secs(120)));
        assert!(!automatic_refresh_due(false, 60, Duration::from_secs(120)));
        assert!(automatic_refresh_due(false, 60, Duration::from_secs(3600)));
        assert!(!automatic_refresh_due(true, 0, Duration::from_secs(3600)));
        assert!(!automatic_refresh_due(false, 0, Duration::from_secs(3600)));
    }

    #[test]
    fn parse_podcast_timestamp_supports_iso_and_rfc2822() {
        assert_eq!(
            parse_podcast_timestamp("2026-11-28T12:00:00Z"),
            Some(1_795_867_200)
        );
        assert_eq!(
            parse_podcast_timestamp("Sat, 28 Nov 2026 06:00:00 -0600"),
            Some(1_795_867_200)
        );
        assert_eq!(
            parse_podcast_timestamp("Sat, 28 Nov 2026 12:00:00 GMT"),
            Some(1_795_867_200)
        );
        assert_eq!(parse_podcast_timestamp(""), None);
        assert_eq!(parse_podcast_timestamp("sin fecha"), None);
    }
}
