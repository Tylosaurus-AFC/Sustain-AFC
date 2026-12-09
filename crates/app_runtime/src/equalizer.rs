// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

use crate::{ApplicationRuntime, ApplicationRuntimeError, ApplicationRuntimeResult};
use sustain_domain::{PlayableId, TrackId, equalizer::EqualizerSettings};

// Sustain300e: prioridad canción > global; desactivado neutraliza ambos.
impl ApplicationRuntime {
    pub fn track_eq_preset(&self, track_id: TrackId) -> ApplicationRuntimeResult<Option<String>> {
        self.library_store
            .as_ref()
            .ok_or(ApplicationRuntimeError::LibraryStoreFailed)?
            .track_eq_preset(track_id)
            .map_err(|_| ApplicationRuntimeError::LibraryStoreFailed)
    }

    pub fn set_track_eq_preset(
        &mut self,
        track_id: TrackId,
        preset: Option<&str>,
    ) -> ApplicationRuntimeResult<()> {
        self.library_store
            .as_ref()
            .ok_or(ApplicationRuntimeError::LibraryStoreFailed)?
            .set_track_eq_preset(track_id, preset)
            .map_err(|_| ApplicationRuntimeError::LibraryStoreFailed)?;
        self.refresh_equalizer()
    }

    pub fn set_equalizer(&mut self, settings: EqualizerSettings) -> ApplicationRuntimeResult<()> {
        let applied = self.preview_equalizer(settings);
        self.persist_settings_with_visible_failure()?;
        applied
    }

    pub fn preview_equalizer(
        &mut self,
        settings: EqualizerSettings,
    ) -> ApplicationRuntimeResult<()> {
        self.settings.equalizer = settings.normalized();
        self.refresh_equalizer()
    }

    pub(crate) fn refresh_equalizer(&self) -> ApplicationRuntimeResult<()> {
        let track = self
            .playback_service
            .as_ref()
            .and_then(|service| service.state().playable())
            .and_then(|id| match id {
                PlayableId::Library(id) => Some(id),
                PlayableId::AudioCdTrack { .. }
                | PlayableId::PodcastEpisode { .. }
                | PlayableId::YoutubeMusic { .. } => None,
            });
        self.apply_equalizer(track)
    }

    pub(crate) fn apply_equalizer(
        &self,
        track_id: Option<TrackId>,
    ) -> ApplicationRuntimeResult<()> {
        let preset = if self.library_store.is_some() {
            track_id
                .map(|id| self.track_eq_preset(id))
                .transpose()?
                .flatten()
        } else {
            None
        };
        self.apply_song_gain(track_id)?;
        if track_id.is_none()
            && let Some(service) = self.playback_service.as_ref()
        {
            service
                .set_rate(1.0)
                .map_err(|_| ApplicationRuntimeError::PlaybackFailed)?;
            service
                .set_playback_range(std::time::Duration::ZERO, None)
                .map_err(|_| ApplicationRuntimeError::PlaybackFailed)?;
        }
        if let Some(service) = self.playback_service.as_ref() {
            service
                .set_equalizer(&self.settings.equalizer.effective_curve(preset.as_deref()))
                .map_err(|_| ApplicationRuntimeError::PlaybackFailed)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};
    use sustain_domain::equalizer::EqualizerCurve;
    use sustain_domain::{
        PlaybackSource, PlaybackState, Track, TrackLocation, TrackRelativePath, VolumePercent,
    };
    use sustain_library_store::{LibraryStore, SqliteLibraryStore};
    use sustain_playback::{
        NullPlaybackService, PlaybackEventCallback, PlaybackResult, PlaybackService,
    };

    struct RecordingPlayback {
        inner: NullPlaybackService,
        curve: Rc<RefCell<EqualizerCurve>>,
    }
    impl PlaybackService for RecordingPlayback {
        fn set_equalizer(&self, curve: &EqualizerCurve) -> PlaybackResult<()> {
            self.curve.replace(curve.clone());
            Ok(())
        }
        fn play_track(&self, source: PlaybackSource) -> PlaybackResult<()> {
            self.inner.play_track(source)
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
        fn seek(&self, position: Duration) -> PlaybackResult<()> {
            self.inner.seek(position)
        }
        fn set_volume(&self, volume: VolumePercent) -> PlaybackResult<()> {
            self.inner.set_volume(volume)
        }
        fn volume(&self) -> VolumePercent {
            self.inner.volume()
        }
        fn state(&self) -> PlaybackState {
            self.inner.state()
        }
        fn set_on_event(&self, callback: PlaybackEventCallback) {
            self.inner.set_on_event(callback);
        }
    }

    #[test]
    fn equalizer_applies_track_override_live_and_restores_global_on_next_track() {
        let store = Arc::new(SqliteLibraryStore::open_in_memory().expect("dato de prueba válido"));
        let curve = Rc::new(RefCell::new(EqualizerCurve::default()));
        let mut runtime =
            ApplicationRuntime::new().with_playback_service(Box::new(RecordingPlayback {
                inner: NullPlaybackService::new(),
                curve: curve.clone(),
            }));
        runtime.library_store = Some(store.clone());
        runtime.settings.library.path = Some(std::env::temp_dir());
        for number in [1, 2] {
            let track = Track {
                id: TrackId::new(number).expect("dato de prueba válido"),
                location: TrackLocation::available(
                    TrackRelativePath::new(format!("equalizer-test-{number}.flac"))
                        .expect("dato de prueba válido"),
                ),
                metadata: Default::default(),
                rating: Default::default(),
                checked: true,
                statistics: Default::default(),
                file_size_bytes: None,
                has_embedded_artwork: None,
                file_modified_at: None,
            };
            store
                .save_track(track.clone())
                .expect("dato de prueba válido");
            runtime.library_tracks.push(track);
        }
        let one = TrackId::new(1).expect("dato de prueba válido");
        let two = TrackId::new(2).expect("dato de prueba válido");
        let mut settings = EqualizerSettings {
            enabled: true,
            ..Default::default()
        };
        settings.curve.preamp = -30;
        runtime
            .set_equalizer(settings.clone())
            .expect("dato de prueba válido");
        runtime
            .set_track_eq_preset(one, Some("Rock"))
            .expect("dato de prueba válido");
        runtime
            .play_track_with(one, |_| crate::file_presence::FilePresence::Present)
            .expect("dato de prueba válido");
        assert_eq!(
            *curve.borrow(),
            settings
                .preset_curve("Rock")
                .expect("dato de prueba válido")
        );
        runtime
            .set_track_eq_preset(one, Some("Jazz"))
            .expect("dato de prueba válido");
        assert_eq!(
            *curve.borrow(),
            settings
                .preset_curve("Jazz")
                .expect("dato de prueba válido")
        );
        runtime
            .set_equalizer(EqualizerSettings {
                enabled: false,
                ..settings.clone()
            })
            .expect("dato de prueba válido");
        assert_eq!(*curve.borrow(), EqualizerCurve::default());
        runtime
            .set_equalizer(settings.clone())
            .expect("dato de prueba válido");
        runtime
            .play_track_with(two, |_| crate::file_presence::FilePresence::Present)
            .expect("dato de prueba válido");
        assert_eq!(*curve.borrow(), settings.curve);
        runtime
            .set_track_eq_preset(two, Some("Preset borrado"))
            .expect("dato de prueba válido");
        assert_eq!(*curve.borrow(), settings.curve);
        runtime
            .apply_equalizer(None)
            .expect("dato de prueba válido");
        assert_eq!(*curve.borrow(), settings.curve);
    }
}
