// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e: integración de salida Google Cast en ApplicationRuntime (SU-04).

use std::rc::Rc;

use sustain_chromecast::CastPlaybackService;
pub use sustain_chromecast::{CastDevice, discover_devices as discover_cast_devices};
use sustain_domain::{PlayableId, PlaybackState, TrackId, VolumePercent};
use sustain_i18n::{gettext, tr_format};
use sustain_playback::PlaybackEvent;

use crate::{
    ApplicationRuntime, ApplicationRuntimeError, ApplicationRuntimeResult, NotificationCategory,
    NotificationSeverity,
};

/// Destino de reproducción activo.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OutputTarget {
    Local,
    Cast(CastDevice),
}

impl ApplicationRuntime {
    pub fn poll_playback_events(&self) {
        if let Some(service) = self.playback_service.as_ref() {
            service.poll_events();
        }
    }
    /// Devuelve la salida de audio activa (local o dispositivo Google Cast).
    pub fn active_output(&self) -> OutputTarget {
        match &self.cast_output_device {
            Some(device) => OutputTarget::Cast(device.clone()),
            None => OutputTarget::Local,
        }
    }

    /// Registra un callback compartible de eventos de reproducción para re-instalarlo
    /// automáticamente al cambiar entre salida local y Google Cast.
    pub fn set_shared_playback_event_callback(&mut self, callback: Rc<dyn Fn(PlaybackEvent)>) {
        self.playback_event_callback = Some(Rc::clone(&callback));
        if let Some(service) = self.playback_service.as_ref() {
            service.set_on_event(Box::new(move |ev| callback(ev)));
        }
    }

    /// Cambia la reproducción a la salida local del equipo, desconectando cualquier sesión Cast.
    pub fn select_local_output(&mut self) -> ApplicationRuntimeResult<()> {
        if self.cast_output_device.is_none() {
            return Ok(());
        }

        let (resume_track, resume_pos, was_playing) = self.capture_active_playback();
        let volume = self.playback_volume_or_default();

        if let Some(current) = self.playback_service.as_ref() {
            let _ = current.stop();
        }

        // Al reemplazar `playback_service`, `CastPlaybackService` se suelta y cierra
        // tanto la conexión Cast v2 como el servidor HTTP local.
        if let Some(local) = self.local_playback_service.take() {
            self.playback_service = Some(local);
        }
        self.cast_output_device = None;
        self.reattach_playback_event_callback();

        if let Some(service) = self.playback_service.as_ref() {
            let _ = service.set_volume(volume);
        }

        if let Some(track_id) = resume_track {
            self.resume_track_on_active_output(track_id, resume_pos)?;
            if !was_playing {
                self.playback_service()?
                    .pause()
                    .map_err(|_| ApplicationRuntimeError::PlaybackFailed)?;
            }
        }

        Ok(())
    }

    /// Conecta a un dispositivo Google Cast y redirige la reproducción hacia él.
    pub fn select_cast_output(&mut self, device: CastDevice) -> ApplicationRuntimeResult<()> {
        if self.cast_output_device.as_ref() == Some(&device) {
            return Ok(());
        }

        let (resume_track, resume_pos, was_playing) = self.capture_active_playback();
        let volume = self.playback_volume_or_default();

        let cast_service = match CastPlaybackService::connect(device.clone(), volume) {
            Ok(service) => service,
            Err(err) => {
                eprintln!("Sustain: Google Cast connection failed: {err}");
                self.push_ephemeral_notification(
                    NotificationCategory::Playback,
                    NotificationSeverity::Error,
                    tr_format!(
                        gettext("Could not connect to {device}."),
                        device = device.name
                    ),
                );
                return Err(ApplicationRuntimeError::PlaybackFailed);
            }
        };

        if let Some(current) = self.playback_service.as_ref() {
            let _ = current.stop();
        }

        // Guardamos el backend local solo la primera vez que pasamos a Cast.
        if self.cast_output_device.is_none()
            && let Some(local) = self.playback_service.take()
        {
            self.local_playback_service = Some(local);
        }

        self.playback_service = Some(Box::new(cast_service));
        self.cast_output_device = Some(device.clone());
        self.reattach_playback_event_callback();

        self.push_ephemeral_notification(
            NotificationCategory::Playback,
            NotificationSeverity::Info,
            tr_format!(gettext("Casting audio to {device}."), device = device.name),
        );

        if let Some(track_id) = resume_track {
            self.resume_track_on_active_output(track_id, resume_pos)?;
            if !was_playing {
                self.playback_service()?
                    .pause()
                    .map_err(|_| ApplicationRuntimeError::PlaybackFailed)?;
            }
        }

        Ok(())
    }

    /// Envía título, artista, álbum y carátula al backend activo (usado por Google Cast).
    pub(crate) fn apply_cast_track_metadata(&self, track_id: TrackId) {
        if self.cast_output_device.is_none() {
            return;
        }
        let Some(service) = self.playback_service.as_ref() else {
            return;
        };
        let Some(track) = self.library_track(track_id) else {
            return;
        };

        let title = track.metadata.title.as_deref();
        let artist = track.metadata.artist.as_deref();
        let album = track.metadata.album.as_deref();

        // Carátula embebida si el servicio de metadatos está disponible.
        let artwork: Option<(Vec<u8>, String)> = self
            .metadata_service
            .as_ref()
            .and_then(|meta| {
                let path = self.absolute_track_path(track)?;
                meta.read_artwork(&path).ok().flatten()
            })
            .map(|bytes| {
                let mime = if bytes.get(1..4) == Some(&b"PNG"[..]) {
                    "image/png"
                } else {
                    "image/jpeg"
                };
                (bytes, mime.to_owned())
            });

        let art_ref = artwork
            .as_ref()
            .map(|(bytes, mime)| (bytes.as_slice(), mime.as_str()));

        service.set_track_metadata(title, artist, album, art_ref);
    }

    fn capture_active_playback(&self) -> (Option<TrackId>, std::time::Duration, bool) {
        match self
            .playback_service
            .as_ref()
            .map_or(PlaybackState::Stopped, |service| service.handoff_state())
        {
            PlaybackState::Playing {
                track_id: PlayableId::Library(id),
                position,
            } => (Some(id), position, true),
            PlaybackState::Paused {
                track_id: PlayableId::Library(id),
                position,
            } => (Some(id), position, false),
            PlaybackState::Loading {
                track_id: PlayableId::Library(id),
            } => (Some(id), std::time::Duration::ZERO, true),
            _ => (None, std::time::Duration::ZERO, false),
        }
    }

    fn playback_volume_or_default(&self) -> VolumePercent {
        self.playback_service
            .as_ref()
            .map_or_else(VolumePercent::default, |s| s.volume())
    }

    fn reattach_playback_event_callback(&self) {
        if let (Some(service), Some(cb)) = (
            self.playback_service.as_ref(),
            self.playback_event_callback.as_ref(),
        ) {
            let cb = Rc::clone(cb);
            service.set_on_event(Box::new(move |ev| cb(ev)));
        }
    }

    fn resume_track_on_active_output(
        &mut self,
        track_id: TrackId,
        position: std::time::Duration,
    ) -> ApplicationRuntimeResult<()> {
        let path = self.library_track_path(track_id)?;
        self.apply_cast_track_metadata(track_id);
        let service = self.playback_service()?;
        let _ = service.set_playback_range(position, None);
        service
            .play_track(sustain_domain::PlaybackSource::file(track_id.into(), path))
            .map_err(|_| ApplicationRuntimeError::PlaybackFailed)
    }
}
