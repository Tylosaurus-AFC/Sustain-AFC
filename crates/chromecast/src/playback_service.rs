// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e: adaptador PlaybackService para emitir música a un dispositivo Google Cast.

use std::cell::RefCell;
use std::net::IpAddr;
use std::rc::Rc;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sustain_domain::{PlayableId, PlaybackLocation, PlaybackSource, PlaybackState, VolumePercent};
use sustain_playback::{
    PlaybackBackendError, PlaybackError, PlaybackEvent, PlaybackEventCallback, PlaybackResult,
    PlaybackService,
};

use crate::client::{CastClient, CastEvent, CastPlayerState};
use crate::discovery::CastDevice;
use crate::error::CastResult;
use crate::media_server::{LocalMediaServer, local_ip_for_target};
use crate::protocol::CastMediaMetadata;
use crate::transcode::{PreparedMedia, prepare_media};

/// Metadatos pendientes que `ApplicationRuntime` informa justo antes de `play_track`.
#[derive(Clone, Debug, Default)]
pub struct PendingTrackMetadata {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub artwork: Option<(Vec<u8>, String)>,
}

/// Implementación de `PlaybackService` respaldada por un `CastClient` y un `LocalMediaServer`.
/// El servidor HTTP local solo existe mientras esta sesión de Cast esté activa.
struct CastWorker {
    advertise_ip: IpAddr,
    client: RefCell<CastClient>,
    server: LocalMediaServer,
    current_media: RefCell<Option<PreparedMedia>>,
    current_track: Arc<Mutex<Option<PlayableId>>>,
    pending_metadata: RefCell<PendingTrackMetadata>,
    initial_position: RefCell<Duration>,
    volume: RefCell<VolumePercent>,
    on_event: Rc<RefCell<Option<PlaybackEventCallback>>>,
    pending_events: Arc<Mutex<Vec<PlaybackEvent>>>,
}

impl CastWorker {
    /// Conecta a un dispositivo Cast real (TLS) y arranca el servidor HTTP local.
    pub fn connect(device: CastDevice, initial_volume: VolumePercent) -> CastResult<Self> {
        let advertise_ip = local_ip_for_target(device.socket_addr())?;
        let server = LocalMediaServer::start()?;
        let current_track: Arc<Mutex<Option<PlayableId>>> = Arc::new(Mutex::new(None));
        let pending_events: Arc<Mutex<Vec<PlaybackEvent>>> = Arc::new(Mutex::new(Vec::new()));

        let cb = make_event_bridge(Arc::clone(&current_track), Arc::clone(&pending_events));
        let client = CastClient::connect(&device, Some(cb))?;
        let _ = client.set_volume(initial_volume.as_scalar() as f32);

        Ok(Self {
            advertise_ip,
            client: RefCell::new(client),
            server,
            current_media: RefCell::new(None),
            current_track,
            pending_metadata: RefCell::new(PendingTrackMetadata::default()),
            initial_position: RefCell::new(Duration::ZERO),
            volume: RefCell::new(initial_volume),
            on_event: Rc::new(RefCell::new(None)),
            pending_events,
        })
    }

    /// Conecta a un receptor falso sin TLS (para pruebas de integración).
    pub fn connect_plain(device: CastDevice, initial_volume: VolumePercent) -> CastResult<Self> {
        let advertise_ip = local_ip_for_target(device.socket_addr())?;
        let server = LocalMediaServer::start()?;
        let current_track: Arc<Mutex<Option<PlayableId>>> = Arc::new(Mutex::new(None));
        let pending_events: Arc<Mutex<Vec<PlaybackEvent>>> = Arc::new(Mutex::new(Vec::new()));

        let cb = make_event_bridge(Arc::clone(&current_track), Arc::clone(&pending_events));
        let client = CastClient::connect_plain(device.socket_addr(), Some(cb))?;
        let _ = client.set_volume(initial_volume.as_scalar() as f32);

        Ok(Self {
            advertise_ip,
            client: RefCell::new(client),
            server,
            current_media: RefCell::new(None),
            current_track,
            pending_metadata: RefCell::new(PendingTrackMetadata::default()),
            initial_position: RefCell::new(Duration::ZERO),
            volume: RefCell::new(initial_volume),
            on_event: Rc::new(RefCell::new(None)),
            pending_events,
        })
    }

    /// Entrega en el hilo principal los eventos recibidos desde el hilo de red de Cast.
    pub fn poll_events(&self) {
        let drained: Vec<PlaybackEvent> = {
            let Ok(mut guard) = self.pending_events.lock() else {
                return;
            };
            std::mem::take(&mut *guard)
        };
        if drained.is_empty() {
            return;
        }
        if let Some(cb) = self.on_event.borrow().as_ref() {
            for event in drained {
                cb(event);
            }
        }
    }
}

// Sustain300e: toda conexión, conversión y destrucción vive en este trabajador.
// GTK solo encola órdenes y lee instantáneas; nunca espera al receptor.
type Command = Box<dyn FnOnce(&CastWorker) -> PlaybackResult<()> + Send>;

pub struct CastPlaybackService {
    device: CastDevice,
    commands: mpsc::Sender<Command>,
    events: mpsc::Receiver<PlaybackEvent>,
    state: Arc<Mutex<PlaybackState>>,
    disconnected: Arc<std::sync::atomic::AtomicBool>,
    cancelled: Arc<std::sync::atomic::AtomicBool>,
    volume: RefCell<VolumePercent>,
    callback: RefCell<Option<PlaybackEventCallback>>,
    initial_position: RefCell<Duration>,
    loading_state: RefCell<PlaybackState>,
}

impl CastPlaybackService {
    pub fn connect(device: CastDevice, volume: VolumePercent) -> CastResult<Self> {
        Self::start(device, volume, false)
    }

    pub fn connect_plain(device: CastDevice, volume: VolumePercent) -> CastResult<Self> {
        Self::start(device, volume, true)
    }

    fn start(device: CastDevice, volume: VolumePercent, plain: bool) -> CastResult<Self> {
        let (commands, rx) = mpsc::channel::<Command>();
        let (tx, events) = mpsc::channel();
        let state = Arc::new(Mutex::new(PlaybackState::Stopped));
        let disconnected = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_cancelled = cancelled.clone();
        let worker_state = state.clone();
        let worker_disconnected = disconnected.clone();
        let target = device.clone();
        std::thread::Builder::new()
            .name("sustain-cast-output".into())
            .spawn(move || {
                let result = if plain {
                    CastWorker::connect_plain(target, volume)
                } else {
                    CastWorker::connect(target, volume)
                };
                let worker = match result {
                    Ok(worker) => worker,
                    Err(error) => {
                        eprintln!("Sustain300e: Cast: {error}");
                        worker_disconnected.store(true, std::sync::atomic::Ordering::Release);
                        let _ = tx.send(PlaybackEvent::PauseRequested);
                        return;
                    }
                };
                let event_tx = tx.clone();
                worker.set_on_event(Box::new(move |event| {
                    let _ = event_tx.send(event);
                }));
                loop {
                    if worker_cancelled.load(std::sync::atomic::Ordering::Acquire) {
                        break;
                    }
                    match rx.recv_timeout(Duration::from_millis(20)) {
                        Ok(command) => {
                            if let Err(error) = command(&worker)
                                && worker.client.borrow().status().connected
                            {
                                let track_id = worker.current_track.lock().ok().and_then(|g| *g);
                                let _ = tx.send(PlaybackEvent::FatalError(PlaybackBackendError {
                                    track_id,
                                    message: format!("{error:?}"),
                                }));
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    if !worker.client.borrow().status().connected {
                        worker_disconnected.store(true, std::sync::atomic::Ordering::Release);
                        worker.poll_events();
                        break;
                    }
                    if let Ok(mut state) = worker_state.lock()
                        && worker
                            .current_track
                            .lock()
                            .ok()
                            .is_some_and(|track| track.is_some())
                    {
                        *state = worker.state();
                    }
                    worker.poll_events();
                }
            })
            .map_err(crate::error::CastError::Io)?;
        Ok(Self {
            device,
            commands,
            events,
            state,
            disconnected,
            cancelled,
            volume: RefCell::new(volume),
            callback: RefCell::new(None),
            initial_position: RefCell::new(Duration::ZERO),
            loading_state: RefCell::new(PlaybackState::Stopped),
        })
    }

    pub fn device(&self) -> &CastDevice {
        &self.device
    }

    fn send(
        &self,
        command: impl FnOnce(&CastWorker) -> PlaybackResult<()> + Send + 'static,
    ) -> PlaybackResult<()> {
        self.commands
            .send(Box::new(command))
            .map_err(|_| PlaybackError::PlaybackFailed)
    }

    pub fn poll_events(&self) {
        for event in self.events.try_iter() {
            if let Some(callback) = self.callback.borrow().as_ref() {
                callback(event);
            }
        }
    }
}

impl Drop for CastPlaybackService {
    fn drop(&mut self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Release);
    }
}

impl PlaybackService for CastPlaybackService {
    fn handoff_state(&self) -> PlaybackState {
        match self.state() {
            PlaybackState::Loading { .. } => self.loading_state.borrow().clone(),
            state => state,
        }
    }
    fn poll_events(&self) {
        CastPlaybackService::poll_events(self);
    }
    fn output_disconnected(&self) -> bool {
        self.disconnected.load(std::sync::atomic::Ordering::Acquire)
    }
    fn set_track_metadata(
        &self,
        title: Option<&str>,
        artist: Option<&str>,
        album: Option<&str>,
        artwork: Option<(&[u8], &str)>,
    ) {
        let metadata = PendingTrackMetadata {
            title: title.map(str::to_owned),
            artist: artist.map(str::to_owned),
            album: album.map(str::to_owned),
            artwork: artwork.map(|(b, m)| (b.to_vec(), m.to_owned())),
        };
        let _ = self.send(move |worker| {
            *worker.pending_metadata.borrow_mut() = metadata;
            Ok(())
        });
    }
    fn set_playback_range(&self, start: Duration, stop: Option<Duration>) -> PlaybackResult<()> {
        *self.initial_position.borrow_mut() = start;
        self.send(move |worker| worker.set_playback_range(start, stop))
    }
    fn play_track(&self, source: PlaybackSource) -> PlaybackResult<()> {
        *self.loading_state.borrow_mut() = PlaybackState::Playing {
            track_id: source.track_id,
            position: self.initial_position.replace(Duration::ZERO),
        };
        if let Ok(mut state) = self.state.lock() {
            *state = PlaybackState::Loading {
                track_id: source.track_id,
            };
        }
        self.send(move |worker| worker.play_track(source))
    }
    fn pause(&self) -> PlaybackResult<()> {
        self.send(|worker| worker.pause())?;
        let loading = self.loading_state.borrow().clone();
        if let PlaybackState::Playing { track_id, position } = loading {
            self.loading_state
                .replace(PlaybackState::Paused { track_id, position });
        }
        if let Ok(mut state) = self.state.lock()
            && let PlaybackState::Playing { track_id, position } = *state
        {
            *state = PlaybackState::Paused { track_id, position };
        }
        Ok(())
    }
    fn resume(&self) -> PlaybackResult<()> {
        self.send(|worker| worker.resume())?;
        let loading = self.loading_state.borrow().clone();
        if let PlaybackState::Paused { track_id, position } = loading {
            self.loading_state
                .replace(PlaybackState::Playing { track_id, position });
        }
        if let Ok(mut state) = self.state.lock()
            && let PlaybackState::Paused { track_id, position } = *state
        {
            *state = PlaybackState::Playing { track_id, position };
        }
        Ok(())
    }
    fn stop(&self) -> PlaybackResult<()> {
        self.send(|worker| worker.stop())?;
        if let Ok(mut state) = self.state.lock() {
            *state = PlaybackState::Stopped;
        }
        Ok(())
    }
    fn seek(&self, position: Duration) -> PlaybackResult<()> {
        self.send(move |worker| worker.seek(position))?;
        if let Ok(mut state) = self.state.lock() {
            match &mut *state {
                PlaybackState::Playing {
                    position: current, ..
                }
                | PlaybackState::Paused {
                    position: current, ..
                } => *current = position,
                _ => {}
            }
        }
        Ok(())
    }
    fn set_volume(&self, volume: VolumePercent) -> PlaybackResult<()> {
        *self.volume.borrow_mut() = volume;
        self.send(move |worker| worker.set_volume(volume))
    }
    fn volume(&self) -> VolumePercent {
        *self.volume.borrow()
    }
    fn state(&self) -> PlaybackState {
        self.state
            .lock()
            .map(|state| state.clone())
            .unwrap_or_default()
    }
    fn set_on_event(&self, callback: PlaybackEventCallback) {
        *self.callback.borrow_mut() = Some(callback);
    }
    fn prepare_for_sleep(&self) -> PlaybackResult<()> {
        self.send(|worker| {
            if matches!(worker.state(), PlaybackState::Playing { .. }) {
                worker.pause()?;
            }
            Ok(())
        })
    }
}

fn make_event_bridge(
    current_track: Arc<Mutex<Option<PlayableId>>>,
    pending_events: Arc<Mutex<Vec<PlaybackEvent>>>,
) -> Arc<dyn Fn(CastEvent) + Send + Sync> {
    Arc::new(move |event| {
        let track_id = current_track.lock().ok().and_then(|g| *g);
        let mapped = match event {
            CastEvent::Started => track_id.map(PlaybackEvent::Started),
            CastEvent::TrackEnded => Some(PlaybackEvent::TrackEnded),
            CastEvent::Disconnected => Some(PlaybackEvent::PauseRequested),
            CastEvent::Error(message) => Some(PlaybackEvent::FatalError(PlaybackBackendError {
                track_id,
                message,
            })),
        };
        if let Some(ev) = mapped
            && let Ok(mut guard) = pending_events.lock()
        {
            guard.push(ev);
        }
    })
}

impl PlaybackService for CastWorker {
    fn set_track_metadata(
        &self,
        title: Option<&str>,
        artist: Option<&str>,
        album: Option<&str>,
        artwork: Option<(&[u8], &str)>,
    ) {
        *self.pending_metadata.borrow_mut() = PendingTrackMetadata {
            title: title.map(str::to_owned),
            artist: artist.map(str::to_owned),
            album: album.map(str::to_owned),
            artwork: artwork.map(|(b, m)| (b.to_vec(), m.to_owned())),
        };
    }

    fn set_playback_range(&self, start: Duration, _stop: Option<Duration>) -> PlaybackResult<()> {
        *self.initial_position.borrow_mut() = start;
        Ok(())
    }

    fn play_track(&self, source: PlaybackSource) -> PlaybackResult<()> {
        let path = match &source.location {
            PlaybackLocation::File(path) => path.clone(),
            _ => return Err(PlaybackError::SourceUriFailed),
        };

        if let Ok(mut guard) = self.current_track.lock() {
            *guard = Some(source.track_id);
        }

        let prepared = prepare_media(&path).map_err(|_| PlaybackError::PlaybackFailed)?;
        let pending = self.pending_metadata.borrow_mut().clone();

        let (media_url, art_url) = self
            .server
            .set_track(
                self.advertise_ip,
                prepared.path().to_path_buf(),
                prepared.content_type(),
                pending.artwork,
            )
            .map_err(|_| PlaybackError::PlaybackFailed)?;

        let cast_meta = CastMediaMetadata {
            title: pending.title,
            artist: pending.artist,
            album: pending.album,
            artwork_url: art_url,
        };

        let start = *self.initial_position.borrow();
        *self.initial_position.borrow_mut() = Duration::ZERO;

        *self.current_media.borrow_mut() = Some(prepared);

        self.client
            .borrow()
            .load(
                &media_url,
                cast_meta_type(&self.current_media),
                &cast_meta,
                start,
            )
            .map_err(|_| PlaybackError::PlaybackFailed)
    }

    fn pause(&self) -> PlaybackResult<()> {
        self.client
            .borrow()
            .pause()
            .map_err(|_| PlaybackError::PlaybackFailed)
    }

    fn resume(&self) -> PlaybackResult<()> {
        self.client
            .borrow()
            .play()
            .map_err(|_| PlaybackError::PlaybackFailed)
    }

    fn stop(&self) -> PlaybackResult<()> {
        let _ = self.client.borrow().stop();
        self.server.clear_track();
        *self.current_media.borrow_mut() = None;
        if let Ok(mut guard) = self.current_track.lock() {
            *guard = None;
        }
        Ok(())
    }

    fn seek(&self, position: Duration) -> PlaybackResult<()> {
        self.client
            .borrow()
            .seek(position)
            .map_err(|_| PlaybackError::PlaybackFailed)
    }

    fn set_volume(&self, volume: VolumePercent) -> PlaybackResult<()> {
        *self.volume.borrow_mut() = volume;
        self.client
            .borrow()
            .set_volume(volume.as_scalar() as f32)
            .map_err(|_| PlaybackError::PlaybackFailed)
    }

    fn volume(&self) -> VolumePercent {
        *self.volume.borrow()
    }

    fn state(&self) -> PlaybackState {
        let track_id = self.current_track.lock().ok().and_then(|g| *g);
        let Some(track_id) = track_id else {
            return PlaybackState::Stopped;
        };
        let snap = self.client.borrow().status();
        let position = snap.estimated_position();
        match snap.player_state {
            CastPlayerState::Playing => PlaybackState::Playing { track_id, position },
            CastPlayerState::Paused => PlaybackState::Paused { track_id, position },
            CastPlayerState::Buffering => PlaybackState::Loading { track_id },
            CastPlayerState::Idle => PlaybackState::Stopped,
        }
    }

    fn set_on_event(&self, callback: PlaybackEventCallback) {
        *self.on_event.borrow_mut() = Some(callback);
    }
}

fn cast_meta_type(media: &RefCell<Option<PreparedMedia>>) -> &'static str {
    media
        .borrow()
        .as_ref()
        .map_or("audio/mpeg", PreparedMedia::content_type)
}
