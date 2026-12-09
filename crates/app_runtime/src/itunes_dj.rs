// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: integración en el runtime de iTunes DJ (Party Shuffle).
//! Mantiene la cola perezosa (sin trabajo al arranque ni en reposo), respeta
//! «Omitir al reproducir aleatoriamente», casillas de verificación y archivos disponibles,
//! y sincroniza con `PlaybackQueueSource::ItunesDj`.

use std::collections::HashSet;
use std::time::Duration;

use sustain_domain::{
    ItunesDjCandidate, ItunesDjSettings, ItunesDjSnapshot, ItunesDjSource, MediaType, PlayableId,
    PlaybackQueue, PlaybackQueueSource, Track, TrackId,
};

use crate::{
    ApplicationRuntime, ApplicationRuntimeError, ApplicationRuntimeResult,
    playback::playback_shuffle_seed,
};

const MAX_MISSING_SKIPS_PER_STEP: usize = 64;

impl ApplicationRuntime {
    /// Fuente efectiva de iTunes DJ: si la lista guardada dejó de existir,
    /// vuelve a la biblioteca completa.
    pub fn itunes_dj_effective_source(&self) -> ItunesDjSource {
        match self.settings.itunes_dj.source {
            ItunesDjSource::Library => ItunesDjSource::Library,
            ItunesDjSource::Playlist(id) => {
                if self.playlists.iter().any(|p| p.id == id) {
                    ItunesDjSource::Playlist(id)
                } else {
                    ItunesDjSource::Library
                }
            }
            ItunesDjSource::SmartPlaylist(id) => {
                if self.smart_playlists.iter().any(|s| s.id == id) {
                    ItunesDjSource::SmartPlaylist(id)
                } else {
                    ItunesDjSource::Library
                }
            }
        }
    }

    pub fn itunes_dj_is_initialized(&self) -> bool {
        self.itunes_dj.is_initialized()
    }

    pub fn itunes_dj_ensure_initialized(&mut self) {
        if self.itunes_dj.is_initialized() {
            return;
        }
        self.itunes_dj.reseed(playback_shuffle_seed());
        let candidates = self.itunes_dj_candidates();
        let settings = self.settings.itunes_dj;
        self.itunes_dj.ensure_initialized(&candidates, settings);
    }

    pub fn itunes_dj_snapshot(&self) -> ItunesDjSnapshot {
        let mut settings = self.settings.itunes_dj;
        settings.source = self.itunes_dj_effective_source();
        self.itunes_dj.snapshot(
            settings,
            self.playback_queue.source() == &PlaybackQueueSource::ItunesDj,
        )
    }

    pub fn itunes_dj_play(&mut self, entry_id: Option<u64>) -> ApplicationRuntimeResult<()> {
        if self.library_hydration_state() != crate::LibraryHydrationState::Ready {
            self.ensure_library_hydrated()?;
        }
        self.itunes_dj_ensure_initialized();
        let candidates = self.itunes_dj_candidates();
        let settings = self.settings.itunes_dj;
        let Some(first_id) =
            self.itunes_dj
                .start_or_activate_entry(entry_id, &candidates, settings)
        else {
            return Ok(());
        };

        let result = self.play_itunes_dj_or_skip_missing(first_id);
        if self.itunes_dj.current().is_some() {
            self.sync_playback_queue_from_itunes_dj();
            self.playing_disc = None;
            self.prepare_next_transition()?;
        }
        result
    }

    pub fn itunes_dj_play_track_now(&mut self, track_id: TrackId) -> ApplicationRuntimeResult<()> {
        if self.library_hydration_state() != crate::LibraryHydrationState::Ready {
            self.ensure_library_hydrated()?;
        }
        let _ = self.library_track_path(track_id)?;
        if !self.itunes_dj.is_initialized() {
            self.itunes_dj.reseed(playback_shuffle_seed());
        }
        let candidates = self.itunes_dj_candidates();
        let settings = self.settings.itunes_dj;
        self.itunes_dj
            .play_track_now(track_id, &candidates, settings);
        let result = self.play_track(track_id);
        if result.is_ok() {
            self.sync_playback_queue_from_itunes_dj();
            self.playing_disc = None;
            self.prepare_next_transition()?;
        }
        result
    }

    pub fn itunes_dj_play_next(&mut self, track_ids: Vec<TrackId>) -> usize {
        let filtered: Vec<TrackId> = self
            .playables_among(&track_ids)
            .into_iter()
            .filter_map(PlayableId::library_track_id)
            .collect();
        let count = filtered.len();
        if count == 0 {
            return 0;
        }
        if !self.itunes_dj.is_initialized() {
            self.itunes_dj.reseed(playback_shuffle_seed());
        }
        let candidates = self.itunes_dj_candidates();
        let settings = self.settings.itunes_dj;
        self.itunes_dj.play_next(&filtered, &candidates, settings);
        self.sync_active_itunes_dj_queue();
        count
    }

    pub fn itunes_dj_add_tracks(&mut self, track_ids: Vec<TrackId>) -> usize {
        let filtered: Vec<TrackId> = self
            .playables_among(&track_ids)
            .into_iter()
            .filter_map(PlayableId::library_track_id)
            .collect();
        let count = filtered.len();
        if count == 0 {
            return 0;
        }
        if !self.itunes_dj.is_initialized() {
            self.itunes_dj.reseed(playback_shuffle_seed());
        }
        let candidates = self.itunes_dj_candidates();
        let settings = self.settings.itunes_dj;
        self.itunes_dj.add_tracks(&filtered, &candidates, settings);
        self.sync_active_itunes_dj_queue();
        count
    }

    pub fn itunes_dj_remove_upcoming(&mut self, entry_id: u64) -> bool {
        let candidates = self.itunes_dj_candidates();
        let settings = self.settings.itunes_dj;
        let removed = self
            .itunes_dj
            .remove_upcoming(entry_id, &candidates, settings);
        if removed {
            self.sync_active_itunes_dj_queue();
        }
        removed
    }

    pub fn itunes_dj_move_upcoming(
        &mut self,
        entry_id: u64,
        target_entry_id: u64,
        place_after: bool,
    ) -> bool {
        let moved = self
            .itunes_dj
            .move_upcoming(entry_id, target_entry_id, place_after);
        if moved {
            self.sync_active_itunes_dj_queue();
        }
        moved
    }

    pub fn itunes_dj_move_upcoming_step(&mut self, entry_id: u64, delta: isize) -> bool {
        let moved = self.itunes_dj.move_upcoming_step(entry_id, delta);
        if moved {
            self.sync_active_itunes_dj_queue();
        }
        moved
    }

    pub fn itunes_dj_refresh(&mut self) {
        if !self.itunes_dj.is_initialized() {
            self.itunes_dj.reseed(playback_shuffle_seed());
        }
        let candidates = self.itunes_dj_candidates();
        let settings = self.settings.itunes_dj;
        self.itunes_dj.refresh_upcoming(&candidates, settings);
        self.sync_active_itunes_dj_queue();
    }

    pub fn itunes_dj_update_settings(
        &mut self,
        next: ItunesDjSettings,
    ) -> ApplicationRuntimeResult<()> {
        let previous = self.settings.itunes_dj;
        let normalized = next.normalized();
        if previous == normalized {
            return Ok(());
        }
        self.settings.itunes_dj = normalized;
        let save_result = self.persist_settings_with_visible_failure();
        if self.itunes_dj.is_initialized() {
            let candidates = self.itunes_dj_candidates();
            self.itunes_dj
                .apply_settings_change(previous, normalized, &candidates);
            self.sync_active_itunes_dj_queue();
        }
        save_result
    }

    pub(crate) fn itunes_dj_remove_upcoming_track(&mut self, track_id: TrackId) -> bool {
        let candidates = self.itunes_dj_candidates();
        let settings = self.settings.itunes_dj;
        let removed = self
            .itunes_dj
            .remove_upcoming_by_track_id(track_id, &candidates, settings);
        if removed {
            self.sync_active_itunes_dj_queue();
        }
        removed
    }

    pub(crate) fn itunes_dj_play_upcoming_track(
        &mut self,
        track_id: TrackId,
    ) -> ApplicationRuntimeResult<()> {
        let entry_id = self
            .itunes_dj
            .upcoming()
            .iter()
            .find(|entry| entry.track_id == track_id)
            .map(|entry| entry.entry_id);
        let Some(entry_id) = entry_id else {
            return Ok(());
        };
        self.itunes_dj_play(Some(entry_id))
    }

    pub(crate) fn advance_itunes_dj_next(&mut self) -> ApplicationRuntimeResult<()> {
        let candidates = self.itunes_dj_candidates();
        let settings = self.settings.itunes_dj;
        let Some(next_id) = self.itunes_dj.advance_next(&candidates, settings) else {
            return self.stop_itunes_dj_at_end();
        };
        let result = self.play_itunes_dj_or_skip_missing(next_id);
        if self.itunes_dj.current().is_some() {
            self.sync_playback_queue_from_itunes_dj();
        }
        result
    }

    pub(crate) fn step_itunes_dj_previous(&mut self) -> ApplicationRuntimeResult<()> {
        let Some(prev_id) = self.itunes_dj.step_previous() else {
            if self.playback_state().playable().is_some() {
                let _ = self.seek_playback(Duration::ZERO);
            }
            return Ok(());
        };
        let result = self.play_track(prev_id);
        self.sync_playback_queue_from_itunes_dj();
        result
    }

    pub(crate) fn itunes_dj_on_transition_to(&mut self, track_id: TrackId) {
        let candidates = self.itunes_dj_candidates();
        let settings = self.settings.itunes_dj;
        if self
            .itunes_dj
            .advance_to_expected(track_id, &candidates, settings)
        {
            self.sync_playback_queue_from_itunes_dj();
        }
    }

    pub(crate) fn prune_itunes_dj_if_initialized(&mut self) {
        if !self.itunes_dj.is_initialized() {
            return;
        }
        let candidates = self.itunes_dj_candidates();
        let settings = self.settings.itunes_dj;
        let available: HashSet<TrackId> = self
            .library_tracks
            .iter()
            .filter(|track| !track.location.is_missing())
            .map(|track| track.id)
            .collect();
        self.itunes_dj
            .prune_unavailable(|id| available.contains(&id), &candidates, settings);
        self.sync_active_itunes_dj_queue();
    }

    pub(crate) fn sync_playback_queue_from_itunes_dj(&mut self) {
        let Some(current) = self.itunes_dj.current() else {
            return;
        };
        self.playback_queue = PlaybackQueue::new(
            PlaybackQueueSource::ItunesDj,
            self.itunes_dj.queue_order(),
            PlayableId::Library(current.track_id),
            self.playback_queue.options(),
            0,
        );
    }

    fn sync_active_itunes_dj_queue(&mut self) {
        if self.playback_queue.source() == &PlaybackQueueSource::ItunesDj {
            self.sync_playback_queue_from_itunes_dj();
            let _ = self.prepare_next_transition();
        }
    }

    fn play_itunes_dj_or_skip_missing(
        &mut self,
        initial_id: TrackId,
    ) -> ApplicationRuntimeResult<()> {
        let mut candidate_id = initial_id;
        for _ in 0..MAX_MISSING_SKIPS_PER_STEP {
            let result = self.play_track(candidate_id);
            let is_missing = result == Err(ApplicationRuntimeError::TrackUnavailable)
                && !self.track_is_playable(candidate_id);
            if !is_missing {
                return result;
            }
            let candidates = self.itunes_dj_candidates();
            let settings = self.settings.itunes_dj;
            let Some(next_id) = self.itunes_dj.advance_next(&candidates, settings) else {
                return self.stop_itunes_dj_at_end();
            };
            candidate_id = next_id;
        }
        Err(ApplicationRuntimeError::TrackUnavailable)
    }

    fn stop_itunes_dj_at_end(&mut self) -> ApplicationRuntimeResult<()> {
        self.settle_current_playing_session();
        if let Some(service) = self.playback_service.as_deref() {
            let _ = service.stop();
        }
        self.playback_session = None;
        Ok(())
    }

    pub fn itunes_dj_candidates(&self) -> Vec<ItunesDjCandidate> {
        let excluded: HashSet<TrackId> = self
            .library_store
            .as_ref()
            .and_then(|store| store.shuffle_exclusions().ok())
            .unwrap_or_default()
            .into_iter()
            .collect();

        let source = self.itunes_dj_effective_source();
        let mut seen = HashSet::new();
        let mut out = Vec::new();

        let mut push_track = |track: &Track| {
            if track.checked
                && !track.location.is_missing()
                && !excluded.contains(&track.id)
                && seen.insert(track.id)
            {
                out.push(ItunesDjCandidate {
                    track_id: track.id,
                    rating_stars: track.rating.stars(),
                });
            }
        };

        match source {
            ItunesDjSource::Library => {
                let mut non_music: HashSet<TrackId> = HashSet::new();
                for media_type in [MediaType::Movie, MediaType::TvShow, MediaType::HomeVideo] {
                    non_music.extend(self.tracks_by_media_type(media_type));
                }
                for track in &self.library_tracks {
                    if !non_music.contains(&track.id) {
                        push_track(track);
                    }
                }
            }
            ItunesDjSource::Playlist(playlist_id) => {
                if let Some(playlist) = self.playlists.iter().find(|p| p.id == playlist_id) {
                    let mut entries: Vec<_> = playlist.entries.iter().collect();
                    entries.sort_by_key(|entry| entry.position);
                    for entry in entries {
                        if let Some(track) = self.library_track(entry.track_id) {
                            push_track(track);
                        }
                    }
                }
            }
            ItunesDjSource::SmartPlaylist(smart_id) => {
                for track in self.smart_playlist_matching_tracks(smart_id) {
                    push_track(track);
                }
            }
        }

        out
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use sustain_domain::{
        ApplicationCommand, ItunesDjSettings, ItunesDjSource, PlaybackCommand, PlaybackQueueSource,
        PlaybackState, PlaylistId, Rating, RepeatMode, SongOptions, Track, TrackLocation,
        TrackMetadata, TrackRelativePath,
    };
    use sustain_library_store::{LibraryStore, SqliteLibraryStore};
    use sustain_playback::NullPlaybackService;

    use super::*;

    fn unique_temp_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sustain-dj-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn make_track(root: &std::path::Path, raw_id: i64, checked: bool, stars: u8) -> Track {
        let name = format!("track-{raw_id}.wav");
        std::fs::write(root.join(&name), []).expect("audio file");
        Track {
            id: TrackId::new(raw_id).expect("id"),
            location: TrackLocation::available(TrackRelativePath::new(name).expect("rel")),
            metadata: TrackMetadata {
                title: Some(format!("Song {raw_id}")),
                duration: Some(Duration::from_secs(120)),
                ..Default::default()
            },
            rating: Rating::new(stars).unwrap_or_default(),
            statistics: Default::default(),
            checked,
            file_size_bytes: None,
            has_embedded_artwork: None,
            file_modified_at: None,
        }
    }

    fn setup_runtime(
        root: &std::path::Path,
        track_count: i64,
    ) -> (ApplicationRuntime, Arc<SqliteLibraryStore>) {
        let store = Arc::new(SqliteLibraryStore::open_in_memory().expect("store"));
        let mut runtime =
            ApplicationRuntime::new().with_playback_service(Box::new(NullPlaybackService::new()));
        runtime.library_store = Some(store.clone());
        runtime.settings.library.path = Some(root.to_path_buf());
        for i in 1..=track_count {
            let track = make_track(root, i, true, ((i % 5) + 1) as u8);
            store.save_track(track.clone()).expect("save track");
            runtime.library_tracks.push(track);
        }
        (runtime, store)
    }

    #[test]
    fn runtime_stays_idle_until_initialized_and_respects_skip_shuffle_and_checked() {
        let root = unique_temp_dir("filters");
        let (mut runtime, _store) = setup_runtime(&root, 15);
        assert!(!runtime.itunes_dj_is_initialized());

        let skipped = TrackId::new(2).expect("id");
        runtime
            .save_song_options(
                skipped,
                SongOptions {
                    skip_shuffle: true,
                    ..Default::default()
                },
            )
            .expect("skip shuffle");

        let audiobook = TrackId::new(3).expect("id");
        runtime
            .save_song_options(
                audiobook,
                SongOptions {
                    audiobook: true,
                    ..Default::default()
                },
            )
            .expect("audiobook");

        runtime.library_tracks[3].checked = false; // id 4

        let candidates: HashSet<TrackId> = runtime
            .itunes_dj_candidates()
            .into_iter()
            .map(|c| c.track_id)
            .collect();
        assert!(!candidates.contains(&skipped));
        assert!(!candidates.contains(&audiobook));
        assert!(!candidates.contains(&TrackId::new(4).expect("id")));
        assert_eq!(candidates.len(), 12);

        runtime.itunes_dj_ensure_initialized();
        assert!(runtime.itunes_dj_is_initialized());
        let snap = runtime.itunes_dj_snapshot();
        assert_eq!(snap.upcoming.len(), 12);

        std::fs::remove_dir_all(root).expect("cleanup");
    }

    #[test]
    fn playback_advances_refills_and_steps_back_and_honors_repeat_one() {
        let root = unique_temp_dir("playback");
        let (mut runtime, _store) = setup_runtime(&root, 25);
        runtime
            .itunes_dj_update_settings(ItunesDjSettings {
                source: ItunesDjSource::Library,
                recent_count: 5,
                upcoming_count: 10,
                prefer_higher_rated: false,
            })
            .expect("settings");

        runtime.itunes_dj_play(None).expect("start dj");
        assert_eq!(
            runtime.playback_queue_source(),
            &PlaybackQueueSource::ItunesDj
        );
        let first = runtime
            .itunes_dj_snapshot()
            .current
            .expect("current")
            .track_id;
        let expected_second = runtime.itunes_dj_snapshot().upcoming[0].track_id;

        runtime
            .handle_command(ApplicationCommand::Playback(PlaybackCommand::PlayNextTrack))
            .expect("next");
        let snap = runtime.itunes_dj_snapshot();
        assert_eq!(snap.current.map(|e| e.track_id), Some(expected_second));
        assert_eq!(snap.recent.len(), 1);
        assert_eq!(snap.recent[0].track_id, first);
        assert_eq!(snap.upcoming.len(), 10);

        // Repeat One repite la actual sin avanzar la cola de iTunes DJ; Skip sí avanza.
        runtime.playback_queue.set_repeat_mode(RepeatMode::One);
        runtime
            .handle_command(ApplicationCommand::Playback(PlaybackCommand::PlayNextTrack))
            .expect("repeat one");
        assert_eq!(
            runtime.itunes_dj_snapshot().current.map(|e| e.track_id),
            Some(expected_second)
        );
        assert_eq!(runtime.itunes_dj_snapshot().recent.len(), 1);

        let expected_third = runtime.itunes_dj_snapshot().upcoming[0].track_id;
        runtime
            .handle_command(ApplicationCommand::Playback(
                PlaybackCommand::SkipCurrentTrack,
            ))
            .expect("skip");
        assert_eq!(
            runtime.itunes_dj_snapshot().current.map(|e| e.track_id),
            Some(expected_third)
        );

        runtime
            .handle_command(ApplicationCommand::Playback(
                PlaybackCommand::PlayPreviousTrack,
            ))
            .expect("prev");
        assert_eq!(
            runtime.itunes_dj_snapshot().current.map(|e| e.track_id),
            Some(expected_second)
        );
        assert!(matches!(
            runtime.playback_state(),
            PlaybackState::Playing {
                track_id: PlayableId::Library(id),
                ..
            } if id == expected_second
        ));

        std::fs::remove_dir_all(root).expect("cleanup");
    }

    #[test]
    fn playlist_source_and_fallback_when_deleted() {
        let root = unique_temp_dir("playlist");
        let (mut runtime, _store) = setup_runtime(&root, 12);
        runtime
            .handle_command(ApplicationCommand::CreatePlaylist {
                name: "Party".into(),
                parent_folder_id: None,
            })
            .expect("create playlist");
        let pid = runtime.playlists()[0].id;
        runtime
            .handle_command(ApplicationCommand::AddTracksToPlaylist {
                playlist_id: pid,
                track_ids: vec![TrackId::new(5).expect("id"), TrackId::new(6).expect("id")],
            })
            .expect("add tracks");

        runtime
            .itunes_dj_update_settings(ItunesDjSettings {
                source: ItunesDjSource::Playlist(pid),
                recent_count: 5,
                upcoming_count: 10,
                prefer_higher_rated: false,
            })
            .expect("set source");
        assert_eq!(
            runtime.itunes_dj_effective_source(),
            ItunesDjSource::Playlist(pid)
        );
        assert_eq!(runtime.itunes_dj_candidates().len(), 2);

        let missing_pid = PlaylistId::new(999).expect("id");
        runtime.settings.itunes_dj.source = ItunesDjSource::Playlist(missing_pid);
        assert_eq!(
            runtime.itunes_dj_effective_source(),
            ItunesDjSource::Library
        );

        std::fs::remove_dir_all(root).expect("cleanup");
    }
}
