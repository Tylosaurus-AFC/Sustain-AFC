// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

use crate::{
    ApplicationRuntime, ApplicationRuntimeError as Error, ApplicationRuntimeResult as Result,
};
use std::time::Duration;
use sustain_domain::{MediaType, PlayableId, PlaybackState, SongOptions, TrackId};

// Sustain300e: misma precedencia y respaldo de extensión que el escritor Classic.
pub(crate) fn smart_media_kind(
    store: Option<&dyn sustain_library_store::LibraryStore>,
    track: &sustain_domain::Track,
) -> u32 {
    let options = match store.map(|store| store.song_options(track.id)).transpose() {
        Ok(options) => options.unwrap_or_default(),
        Err(_) => return 0,
    };
    let extension = track
        .location
        .path()
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    options.itunes_media_kind(
        false,
        extension.eq_ignore_ascii_case("m4v") || extension.eq_ignore_ascii_case("mp4"),
    )
}

// Sustain300e: opciones persistentes y su aplicación al transporte y la ganancia.
impl ApplicationRuntime {
    // Sustain300e: los podcasts no forman parte de library_tracks; sus reglas vivas
    // sí se evalúan sobre el catálogo completo del iPod.
    pub(crate) fn smart_media_kind(&self, track: &sustain_domain::Track) -> u32 {
        smart_media_kind(self.library_store.as_deref(), track)
    }
    pub fn set_audiobook_rate(&mut self, rate: f64) -> Result<()> {
        let Some(PlayableId::Library(id)) = self.playback_state().playable() else {
            return Err(Error::PlaybackFailed);
        };
        if !self.song_options(id)?.audiobook {
            return Err(Error::PlaybackFailed);
        }
        self.playback_service()?
            .set_rate(rate)
            .map_err(|_| Error::PlaybackFailed)?;
        self.audiobook_rate = rate;
        Ok(())
    }
    pub fn audiobook_rate(&self) -> f64 {
        self.audiobook_rate
    }
    pub fn song_options(&self, id: TrackId) -> Result<SongOptions> {
        self.library_store
            .as_ref()
            .map_or(Ok(SongOptions::default()), |store| {
                store
                    .song_options(id)
                    .map_err(|_| Error::LibraryStoreFailed)
            })
    }
    /// Sustain300e: devuelve los ids de pistas con el tipo de medio indicado.
    pub fn tracks_by_media_type(&self, media_type: MediaType) -> Vec<TrackId> {
        self.library_store
            .as_ref()
            .and_then(|store| store.tracks_by_media_type(media_type).ok())
            .unwrap_or_default()
    }
    pub fn save_song_options(&mut self, id: TrackId, options: SongOptions) -> Result<()> {
        let duration = self
            .library_track(id)
            .and_then(|t| t.metadata.duration)
            .map(|d| d.as_millis().min(u128::from(u32::MAX)) as u32);
        if !options.valid(duration) {
            return Err(Error::PlaybackFailed);
        }
        self.library_store
            .as_ref()
            .ok_or(Error::LibraryStoreFailed)?
            .save_song_options(id, options.clone())
            .map_err(|_| Error::LibraryStoreFailed)?;
        if self.playback_state().playable() == Some(PlayableId::Library(id)) {
            let audiobook = options.audiobook;
            self.active_song_options = Some((id, options));
            self.apply_song_gain(Some(id))?;
            self.playback_service()?
                .set_rate(if audiobook { self.audiobook_rate } else { 1.0 })
                .map_err(|_| Error::PlaybackFailed)?;
            self.prepare_next_transition()?;
        }
        Ok(())
    }
    pub(crate) fn song_gain(&self, id: Option<TrackId>) -> Result<f64> {
        let options = id
            .map(|id| self.song_options(id))
            .transpose()?
            .unwrap_or_default();
        let lufs = if self.settings.playback.sound_check {
            id.and_then(|id| {
                self.library_store
                    .as_ref()?
                    .track_loudness(id, sustain_analysis::ANALYZER_VERSIONS)
                    .ok()
                    .flatten()
            })
        } else {
            None
        };
        let gain = (1.0 + f64::from(options.volume_percent) / 100.0)
            * 10f64.powf(lufs.map_or(0.0, crate::ipod_transcode::sound_check_gain_db) / 20.0);
        Ok(gain)
    }
    pub(crate) fn apply_song_gain(&self, id: Option<TrackId>) -> Result<()> {
        if let Some(service) = &self.playback_service {
            service
                .set_track_gain(self.song_gain(id)?)
                .map_err(|_| Error::PlaybackFailed)?;
        }
        Ok(())
    }
    pub(crate) fn prepare_song_options(&mut self, id: TrackId) -> Result<()> {
        let o = self.song_options(id)?;
        self.apply_song_gain(Some(id))?;
        self.playback_service()?
            .set_rate(if o.audiobook {
                self.audiobook_rate
            } else {
                1.0
            })
            .map_err(|_| Error::PlaybackFailed)?;
        let start = Duration::from_millis(u64::from(o.initial_position_ms()));
        self.playback_service()?
            .set_playback_range(
                start,
                o.stop_ms.map(|ms| Duration::from_millis(u64::from(ms))),
            )
            .map_err(|_| Error::PlaybackFailed)?;
        self.active_song_options = Some((id, o));
        Ok(())
    }
    pub(crate) fn persist_song_position(&mut self, ended: bool) -> Result<()> {
        let Some((id, mut options)) = self.active_song_options.clone() else {
            return Ok(());
        };
        let position = match self.playback_state() {
            PlaybackState::Playing {
                track_id: PlayableId::Library(track),
                position,
            }
            | PlaybackState::Paused {
                track_id: PlayableId::Library(track),
                position,
            } if track == id => position,
            _ => return Ok(()),
        };
        let ms = if ended {
            0
        } else {
            position.as_millis().min(u128::from(u32::MAX)) as u32
        };
        if options.remember_position() && options.bookmark_ms != ms {
            self.library_store
                .as_ref()
                .ok_or(Error::LibraryStoreFailed)?
                .save_song_bookmark(id, ms)
                .map_err(|_| Error::LibraryStoreFailed)?;
            options.bookmark_ms = ms;
            self.active_song_options = Some((id, options));
        }
        Ok(())
    }
    pub(crate) fn skips_shuffle(&self, id: TrackId) -> bool {
        self.song_options(id)
            .is_ok_and(|options| options.skip_shuffle())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc, sync::Arc};
    use sustain_domain::{PlaybackSource, Track, TrackLocation, TrackRelativePath, VolumePercent};
    use sustain_library_store::{LibraryStore, SqliteLibraryStore};
    use sustain_playback::{
        NullPlaybackService, PlaybackEventCallback, PlaybackResult, PlaybackService,
    };
    struct Recording {
        inner: NullPlaybackService,
        gain: Rc<RefCell<f64>>,
        next: Rc<RefCell<Option<sustain_playback::Transition>>>,
    }
    impl PlaybackService for Recording {
        fn prepare_transition(
            &self,
            next: Option<sustain_playback::Transition>,
        ) -> PlaybackResult<()> {
            self.next.replace(next);
            Ok(())
        }
        fn set_track_gain(&self, gain: f64) -> PlaybackResult<()> {
            self.gain.replace(gain);
            Ok(())
        }
        fn set_playback_range(
            &self,
            start: Duration,
            stop: Option<Duration>,
        ) -> PlaybackResult<()> {
            self.inner.set_playback_range(start, stop)
        }
        fn play_track(&self, s: PlaybackSource) -> PlaybackResult<()> {
            self.inner.play_track(s)
        }
        fn pause(&self) -> PlaybackResult<()> {
            self.inner.pause()
        }
        fn resume(&self) -> PlaybackResult<()> {
            self.inner.resume()
        }
        fn stop(&self) -> PlaybackResult<()> {
            self.inner.stop()
        }
        fn seek(&self, p: Duration) -> PlaybackResult<()> {
            self.inner.seek(p)
        }
        fn set_volume(&self, v: VolumePercent) -> PlaybackResult<()> {
            self.inner.set_volume(v)
        }
        fn volume(&self) -> VolumePercent {
            self.inner.volume()
        }
        fn state(&self) -> PlaybackState {
            self.inner.state()
        }
        fn set_on_event(&self, c: PlaybackEventCallback) {
            self.inner.set_on_event(c);
        }
    }
    #[test]
    fn song_options_start_resume_reset_and_volume() {
        let store = Arc::new(SqliteLibraryStore::open_in_memory().expect("base sintética"));
        let gain = Rc::new(RefCell::new(1.0));
        let mut runtime = ApplicationRuntime::new().with_playback_service(Box::new(Recording {
            inner: NullPlaybackService::new(),
            gain: gain.clone(),
            next: Default::default(),
        }));
        runtime.library_store = Some(store.clone());
        runtime.settings.library.path = Some(std::env::temp_dir());
        let id = TrackId::new(1).expect("id");
        let track = Track {
            id,
            location: TrackLocation::available(
                TrackRelativePath::new("synthetic-options.flac").expect("ruta"),
            ),
            metadata: Default::default(),
            rating: Default::default(),
            statistics: Default::default(),
            checked: true,
            file_size_bytes: None,
            has_embedded_artwork: None,
            file_modified_at: None,
        };
        store.save_track(track.clone()).expect("canción");
        runtime.library_tracks.push(track);
        let options = SongOptions {
            start_ms: Some(1000),
            stop_ms: Some(10000),
            audiobook: true,
            volume_percent: -50,
            ..Default::default()
        };
        runtime
            .save_song_options(id, options.clone())
            .expect("guardar");
        let play = |runtime: &mut ApplicationRuntime| {
            runtime
                .play_track_with(id, |_| crate::file_presence::FilePresence::Present)
                .expect("reproducir")
        };
        play(&mut runtime);
        assert!(
            matches!(runtime.playback_state(),PlaybackState::Playing { position, .. } if position==Duration::from_secs(1))
        );
        assert_eq!(*gain.borrow(), 0.5);
        runtime.set_audiobook_rate(1.5).expect("velocidad de libro");
        assert_eq!(runtime.audiobook_rate(), 1.5);
        assert!(runtime.set_audiobook_rate(0.0).is_err());
        let features = sustain_domain::AcousticFeatures {
            integrated_lufs: -6.0,
            short_term_lufs_max: -4.0,
            loudness_range_lu: 2.0,
            onset_rate_hz: 1.0,
            low_band_ratio: 0.3,
            mid_band_ratio: 0.5,
            high_band_ratio: 0.2,
            low_band_variation: 0.1,
            tonalness: 0.5,
        };
        let analysis = sustain_domain::TrackAnalysis {
            bpm: None,
            key: None,
            beat_grid: None,
            waveform_preview: sustain_domain::WaveformSegments::empty(),
            waveform_detail: sustain_domain::WaveformSegments::empty(),
            acoustics: Some(features),
        };
        store
            .record_analysis(
                id,
                &analysis,
                sustain_library_store::AnalysisCapabilities::all(),
                sustain_library_store::AnalysisContext {
                    versions: sustain_analysis::ANALYZER_VERSIONS,
                    now_unix: 1,
                },
            )
            .expect("análisis sintético");
        let mut settings = runtime.settings().clone();
        settings.playback.sound_check = true;
        runtime
            .handle_command(crate::ApplicationCommand::UpdateSettings(settings))
            .expect("activar Sound Check en vivo");
        assert!((*gain.borrow() - 0.5 * 10f64.powf(-0.5)).abs() < 0.000001);
        let mut settings = runtime.settings().clone();
        settings.playback.sound_check = false;
        runtime
            .handle_command(crate::ApplicationCommand::UpdateSettings(settings))
            .expect("desactivar Sound Check");
        assert_eq!(*gain.borrow(), 0.5);

        runtime
            .playback_service()
            .expect("backend")
            .seek(Duration::from_secs(4))
            .expect("seek");
        runtime.persist_song_position(false).expect("posición");
        play(&mut runtime);
        assert!(
            matches!(runtime.playback_state(),PlaybackState::Playing { position, .. } if position==Duration::from_secs(4))
        );
        runtime.persist_song_position(true).expect("fin");
        // Simula la transición natural que limpia la sesión antes de iniciar la siguiente.
        runtime.active_song_options = None;
        play(&mut runtime);
        assert!(
            matches!(runtime.playback_state(),PlaybackState::Playing { position, .. } if position==Duration::from_secs(1))
        );
        assert!(
            runtime
                .save_song_options(
                    id,
                    SongOptions {
                        stop_ms: Some(500),
                        ..options.clone()
                    }
                )
                .is_err()
        );
    }
    #[test]
    fn transiciones_respetan_album_opciones_cola_y_conteo_unico() {
        use sustain_domain::{PlaybackQueue, PlaybackQueueSource};
        use sustain_playback::TransitionMode;
        let root = std::env::temp_dir().join(format!(
            "sustain-transiciones-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("hora")
                .as_nanos()
        ));
        std::fs::create_dir(&root).expect("directorio sintético");
        let store = Arc::new(SqliteLibraryStore::open_in_memory().expect("base sintética"));
        let prepared = Rc::new(RefCell::new(None));
        let mut runtime = ApplicationRuntime::new().with_playback_service(Box::new(Recording {
            inner: NullPlaybackService::new(),
            gain: Default::default(),
            next: prepared.clone(),
        }));
        runtime.library_store = Some(store.clone());
        runtime.settings.library.path = Some(root.clone());
        runtime.settings.playback.crossfade = true;
        runtime.settings.playback.crossfade_seconds = 8;
        let ids = [TrackId::new(1).expect("id"), TrackId::new(2).expect("id")];
        for (index, id) in ids.into_iter().enumerate() {
            let name = format!("tono-{index}.wav");
            std::fs::write(root.join(&name), []).expect("archivo de prueba");
            let metadata = sustain_domain::TrackMetadata {
                album: Some("Album de prueba".into()),
                artist: Some("Artista de prueba".into()),
                duration: Some(Duration::from_secs(100)),
                ..Default::default()
            };
            let track = Track {
                id,
                location: TrackLocation::available(TrackRelativePath::new(name).expect("ruta")),
                metadata,
                rating: Default::default(),
                statistics: Default::default(),
                checked: true,
                file_size_bytes: None,
                has_embedded_artwork: None,
                file_modified_at: None,
            };
            store.save_track(track.clone()).expect("guardar pista");
            runtime.library_tracks.push(track);
            runtime
                .save_song_options(
                    id,
                    SongOptions {
                        gapless_album: true,
                        ..Default::default()
                    },
                )
                .expect("opciones");
        }
        runtime
            .play_track_with(ids[0], |_| crate::file_presence::FilePresence::Present)
            .expect("reproducir");
        runtime.playback_queue = PlaybackQueue::new(
            PlaybackQueueSource::Library,
            ids.map(Into::into).to_vec(),
            ids[0].into(),
            Default::default(),
            1,
        );
        runtime.prepare_next_transition().expect("preparar");
        assert_eq!(
            prepared.borrow().as_ref().expect("plan").mode,
            TransitionMode::Gapless
        );
        assert_eq!(
            runtime.playback_queue_current_track_id(),
            Some(ids[0].into()),
            "preparar no mueve la cola"
        );
        // Sustain300e: activar Repetir (una) mientras suena recalcula la transición: repite la misma.
        for _ in 0..2 {
            runtime
                .handle_command(crate::ApplicationCommand::Playback(
                    crate::PlaybackCommand::CycleRepeatMode,
                ))
                .expect("cambiar repetir");
        }
        assert_eq!(
            runtime.playback_queue.options().repeat_mode,
            sustain_domain::RepeatMode::One
        );
        let repetida = format!("{:?}", prepared.borrow().as_ref().expect("plan").source);
        assert!(repetida.contains("tono-0.wav"), "{repetida}");
        // Desmarcada: Repetir una la repite igual.
        runtime.library_tracks[0].checked = false;
        runtime
            .prepare_next_transition()
            .expect("preparar desmarcada");
        let desmarcada = format!("{:?}", prepared.borrow().as_ref().expect("plan").source);
        assert!(desmarcada.contains("tono-0.wav"), "{desmarcada}");
        runtime.library_tracks[0].checked = true;
        for _ in 0..1 {
            runtime
                .handle_command(crate::ApplicationCommand::Playback(
                    crate::PlaybackCommand::CycleRepeatMode,
                ))
                .expect("quitar repetir");
        }
        let siguiente = format!("{:?}", prepared.borrow().as_ref().expect("plan").source);
        assert!(siguiente.contains("tono-1.wav"), "{siguiente}");
        let options = SongOptions {
            start_ms: Some(2000),
            stop_ms: Some(9000),
            volume_percent: -50,
            ..Default::default()
        };
        runtime
            .save_song_options(ids[1], options)
            .expect("recortes");
        runtime.prepare_next_transition().expect("preparar fundido");
        let next = prepared.borrow().clone().expect("plan");
        assert_eq!(next.mode, TransitionMode::Crossfade(Duration::from_secs(8)));
        assert_eq!(next.start, Duration::from_secs(2));
        assert_eq!(next.stop, Some(Duration::from_secs(9)));
        assert_eq!(next.gain, 0.5);
        runtime.library_tracks[1].checked = false;
        runtime.prepare_next_transition().expect("desmarcada");
        assert!(prepared.borrow().is_none());
        runtime.library_tracks[1].checked = true;
        runtime.settings.playback.crossfade = false;
        runtime.prepare_next_transition().expect("apagado");
        assert!(prepared.borrow().is_none());
        runtime.settings.playback.crossfade = true;
        runtime
            .prepare_next_transition()
            .expect("preparar otra vez");
        // Simular que el backend inició la siguiente sin pasar por play_track.
        runtime
            .playback_service()
            .expect("backend")
            .play_track(next.source)
            .expect("entrada");
        runtime
            .handle_transition_started(ids[1].into())
            .expect("transición");
        assert_eq!(
            runtime.playback_queue_current_track_id(),
            Some(ids[1].into())
        );
        assert_eq!(runtime.library_tracks[0].statistics.play_count, 1);
        runtime.on_playback_tick().expect("tick");
        assert_eq!(
            runtime.library_tracks[0].statistics.play_count, 1,
            "no duplicar al siguiente tick"
        );
        for index in 0..2 {
            std::fs::remove_file(root.join(format!("tono-{index}.wav"))).expect("limpiar archivo");
        }
        std::fs::remove_dir(root).expect("limpiar directorio");
    }
}
