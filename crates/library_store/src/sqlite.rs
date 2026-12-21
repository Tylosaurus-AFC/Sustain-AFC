// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! The SQLite-backed [`LibraryStore`] implementation.
//!
//! The trait methods here are deliberately thin: each acquires the connection
//! guard and delegates to a per-table free function in the submodules below,
//! which hold the actual SQL. Splitting by table keeps each file focused while
//! the single trait impl (Rust permits only one) stays a readable index of the
//! whole store surface. The free functions take `&Connection` (or
//! `&mut Connection` when they open a transaction), so they are independent of
//! the guard/locking concern and easy to compose — `save_tracks` simply calls
//! `tracks::save_track` inside its transaction, for example.

use super::*;

mod analysis;
mod column_layouts;
mod devices;
mod duplicate_consolidation;
mod online;
mod playlists;
mod smart_playlists;
mod smart_shuffle;
mod source_fingerprints;
mod sync_prep_cache;
mod synced_lyrics;
mod tag_mirror;
mod tracks;

/// Chunk size for `IN (...)` filters that are split to stay under SQLite's
/// bound-parameter limit. Shared by the analysis and online filter builders.
const FILTER_IN_LIST_CHUNK_SIZE: usize = 500;

fn metadata_text_param(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|value| !value.trim().is_empty())
}

impl SqliteLibraryStore {
    /// Move the pending artwork payloads this database left in the folder
    /// every database beside it used to share into its own.
    pub(crate) fn adopt_legacy_tag_mirror_artwork(&self, legacy_root: &Path) -> StoreResult<()> {
        let _publication = self.tag_mirror_artwork_publication_guard()?;
        let snapshot = std::time::SystemTime::now();
        let referenced = {
            let connection = self.connection_guard()?;
            tag_mirror::referenced_artwork(&connection)?
        };
        self.tag_mirror_blobs
            .adopt_legacy_payloads(legacy_root, &referenced, snapshot)
    }
}

impl LibraryStore for SqliteLibraryStore {
    fn backup_before_batch_edit(&self) -> StoreResult<std::path::PathBuf> {
        let connection = self.connection_guard()?;
        let source = connection
            .path()
            .filter(|path| !path.is_empty())
            .ok_or(StoreError::StoreUnavailable)?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| StoreError::StoreUnavailable)?
            .as_nanos();
        let mut name = std::ffi::OsString::from(source);
        name.push(format!(".before-multi-edit-{stamp}.sqlite"));
        let destination = std::path::PathBuf::from(name);
        // Sustain300e: VACUUM incluye el WAL y no sobrescribe respaldos existentes.
        connection
            .execute(
                "VACUUM main INTO ?1",
                [destination.to_str().ok_or(StoreError::StoreUnavailable)?],
            )
            .map_err(StoreError::from)?;
        Ok(destination)
    }

    fn podcast_downloaded_paths(&self) -> StoreResult<Vec<std::path::PathBuf>> {
        let connection = self.connection_guard()?;
        let mut statement = connection.prepare("SELECT DISTINCT downloaded_path FROM podcast_episodes WHERE downloaded_path IS NOT NULL AND downloaded_path <> ''")?;
        Ok(statement
            .query_map([], |row| {
                row.get::<_, String>(0).map(std::path::PathBuf::from)
            })?
            .collect::<Result<Vec<_>, _>>()?)
    }

    fn album_ratings(&self) -> StoreResult<HashMap<sustain_domain::AlbumRatingKey, Rating>> {
        let connection = self.connection_guard()?;
        let mut statement = connection.prepare("SELECT artist, album, stars FROM album_ratings")?;
        let rows = statement.query_map([], |row| {
            let stars: u8 = row.get(2)?;
            Ok((
                sustain_domain::AlbumRatingKey::new(
                    &row.get::<_, String>(0)?,
                    &row.get::<_, String>(1)?,
                ),
                Rating::new(stars).expect("restricción de estrellas"),
            ))
        })?;
        rows.collect::<Result<_, _>>().map_err(StoreError::from)
    }
    fn set_album_rating(
        &self,
        key: &sustain_domain::AlbumRatingKey,
        rating: Option<Rating>,
    ) -> StoreResult<()> {
        let key = sustain_domain::AlbumRatingKey::new(&key.artist, &key.album);
        let connection = self.connection_guard()?;
        if let Some(rating) = rating.filter(|rating| rating.stars() > 0) {
            connection.execute("INSERT INTO album_ratings(artist, album, stars) VALUES (?1,?2,?3) ON CONFLICT(artist,album) DO UPDATE SET stars=excluded.stars", params![key.artist, key.album, rating.stars()])?;
        } else {
            connection.execute(
                "DELETE FROM album_ratings WHERE artist=?1 AND album=?2",
                params![key.artist, key.album],
            )?;
        }
        Ok(())
    }

    fn track_loudness(&self, id: TrackId, versions: AnalyzerVersions) -> StoreResult<Option<f32>> {
        self.connection_guard()?.query_row("SELECT integrated_lufs FROM track_acoustics JOIN track_analysis USING(track_id) WHERE track_id=?1 AND audio_analyzer_version=?2",params![id.get(),versions.audio],|r| r.get(0)).optional().map_err(StoreError::from)
    }
    fn shuffle_exclusions(&self) -> StoreResult<Vec<TrackId>> {
        let c = self.connection_guard()?;
        let mut statement =
            c.prepare("SELECT track_id FROM song_options WHERE skip_shuffle=1 OR audiobook=1")?;
        let ids = statement
            .query_map([], |r| r.get::<_, i64>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids.into_iter().filter_map(TrackId::new).collect())
    }

    fn song_options(&self, id: TrackId) -> StoreResult<sustain_domain::SongOptions> {
        self.connection_guard()?
            .query_row(
                "SELECT start_ms,stop_ms,remember_position,skip_shuffle,gapless_album,volume_percent,bookmark_ms,audiobook,media_type,tv_show,season_number,episode_number FROM song_options WHERE track_id=?1",
                [id.get()],
                |r| {
                    let media: String = r.get(8)?;
                    Ok(sustain_domain::SongOptions {
                        start_ms: r.get(0)?,
                        stop_ms: r.get(1)?,
                        remember_position: r.get(2)?,
                        skip_shuffle: r.get(3)?,
                        gapless_album: r.get(4)?,
                        volume_percent: r.get(5)?,
                        bookmark_ms: r.get(6)?,
                        audiobook: r.get(7)?,
                        media_type: sustain_domain::MediaType::from_db_str(&media),
                        tv_show: r.get(9)?,
                        season_number: r.get(10)?,
                        episode_number: r.get(11)?,
                        ..Default::default()
                    })
                },
            )
            .optional()
            .map(|value| value.unwrap_or_default())
            .map_err(StoreError::from)
    }
    fn save_song_options(&self, id: TrackId, o: sustain_domain::SongOptions) -> StoreResult<()> {
        let tv_show = o
            .tv_show
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        self.connection_guard()?.execute(
            "INSERT INTO song_options(track_id,start_ms,stop_ms,remember_position,skip_shuffle,gapless_album,volume_percent,bookmark_ms,audiobook,media_type,tv_show,season_number,episode_number) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13) ON CONFLICT(track_id) DO UPDATE SET start_ms=excluded.start_ms,stop_ms=excluded.stop_ms,remember_position=excluded.remember_position,skip_shuffle=excluded.skip_shuffle,gapless_album=excluded.gapless_album,volume_percent=excluded.volume_percent,audiobook=excluded.audiobook,media_type=excluded.media_type,tv_show=excluded.tv_show,season_number=excluded.season_number,episode_number=excluded.episode_number",
            params![
                id.get(),
                o.start_ms,
                o.stop_ms,
                o.remember_position,
                o.skip_shuffle,
                o.gapless_album,
                o.volume_percent,
                o.bookmark_ms,
                o.audiobook,
                o.media_type.as_db_str(),
                tv_show,
                o.season_number,
                o.episode_number,
            ],
        )?;
        Ok(())
    }
    fn tracks_by_media_type(
        &self,
        media_type: sustain_domain::MediaType,
    ) -> StoreResult<Vec<TrackId>> {
        let c = self.connection_guard()?;
        let mut statement = c.prepare("SELECT track_id FROM song_options WHERE media_type=?1")?;
        let ids = statement
            .query_map([media_type.as_db_str()], |r| r.get::<_, i64>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids.into_iter().filter_map(TrackId::new).collect())
    }
    fn save_song_bookmark(&self, id: TrackId, position_ms: u32) -> StoreResult<()> {
        self.connection_guard()?.execute("UPDATE song_options SET bookmark_ms=?2 WHERE track_id=?1 AND (remember_position=1 OR audiobook=1) AND bookmark_ms<>?2", params![id.get(),position_ms])?;
        Ok(())
    }

    fn podcast_command(
        &self,
        command: podcasts::PodcastStoreCommand,
    ) -> StoreResult<podcasts::PodcastStoreReply> {
        self.execute_podcast_command(command)
    }
    fn track_eq_preset(&self, track_id: TrackId) -> StoreResult<Option<String>> {
        let connection = self.connection_guard()?;
        connection
            .query_row(
                "SELECT eq_preset FROM track_equalizer WHERE track_id = ?1",
                [track_id.get()],
                |row| row.get(0),
            )
            .optional()
            .map_err(StoreError::from)
    }
    fn set_track_eq_preset(&self, track_id: TrackId, preset: Option<&str>) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        if let Some(preset) = preset {
            connection.execute("INSERT INTO track_equalizer(track_id, eq_preset) VALUES (?1, ?2) ON CONFLICT(track_id) DO UPDATE SET eq_preset=excluded.eq_preset", params![track_id.get(), preset])?;
        } else {
            connection.execute(
                "DELETE FROM track_equalizer WHERE track_id=?1",
                [track_id.get()],
            )?;
        }
        Ok(())
    }

    fn save_track(&self, track: Track) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        tracks::save_track(&connection, &track)
    }

    fn save_tracks(&self, tracks: &[Track]) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        self::tracks::save_tracks(&mut connection, tracks)
    }

    fn reconcile_scanned_tracks(&self, tracks: &[Track]) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        self::tracks::reconcile_scanned_tracks(&mut connection, tracks)
    }

    fn update_track_location(
        &self,
        track_id: TrackId,
        location: &TrackLocation,
    ) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        tracks::update_track_location(&connection, track_id, location)
    }

    fn update_track_availability_if_path_matches(
        &self,
        track_id: TrackId,
        location: &TrackLocation,
    ) -> StoreResult<bool> {
        let connection = self.connection_guard()?;
        tracks::update_track_availability_if_path_matches(&connection, track_id, location)
    }

    fn update_track_locations(&self, updates: &[(TrackId, TrackLocation)]) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        tracks::update_track_locations(&mut connection, updates)
    }

    fn checked_library_root(&self) -> StoreResult<Option<std::path::PathBuf>> {
        let connection = self.connection_guard()?;
        tracks::checked_library_root(&connection)
    }

    fn forget_checked_library_root(&self) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        tracks::forget_checked_library_root(&connection)
    }

    fn record_track_availability_check(
        &self,
        updates: &[(TrackId, TrackLocation)],
        checked_root: Option<&Path>,
    ) -> StoreResult<Vec<bool>> {
        let mut connection = self.connection_guard()?;
        tracks::record_track_availability_check(&mut connection, updates, checked_root)
    }

    fn relocate_track_and_enqueue_mirror(
        &self,
        track_id: TrackId,
        location: &TrackLocation,
        file_size_bytes: u64,
    ) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        tag_mirror::relocate_track_and_enqueue(&mut connection, track_id, location, file_size_bytes)
    }

    fn replace_track_audio(
        &self,
        track_id: TrackId,
        location: &TrackLocation,
        audio_properties: TrackAudioProperties,
        file_size_bytes: u64,
        has_embedded_artwork: bool,
    ) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        tracks::replace_audio(
            &mut connection,
            track_id,
            location,
            audio_properties,
            file_size_bytes,
            has_embedded_artwork,
        )
    }

    fn update_tracks_checked(&self, track_ids: &[TrackId], checked: bool) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        let transaction = connection.transaction().map_err(StoreError::from)?;
        for id in track_ids {
            transaction
                .execute(
                    "UPDATE tracks SET checked = ?1 WHERE id = ?2",
                    params![checked, id.get()],
                )
                .map_err(StoreError::from)?;
        }
        transaction.commit().map_err(StoreError::from)
    }

    fn update_track_rating(&self, track_id: TrackId, rating: Rating) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        tracks::update_track_rating(&connection, track_id, rating)
    }

    fn update_track_rating_and_enqueue_mirror(
        &self,
        track_id: TrackId,
        rating: Rating,
    ) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        tag_mirror::update_track_rating_and_enqueue(&mut connection, track_id, rating)
    }

    fn update_track_statistics(
        &self,
        track_id: TrackId,
        statistics: &PlayStatistics,
    ) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        tracks::update_track_statistics(&connection, track_id, statistics)
    }

    fn record_play_with_statistics(
        &self,
        track_id: TrackId,
        statistics: &PlayStatistics,
        timestamp: i64,
        scrobble: bool,
    ) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        let transaction = connection.transaction()?;
        tracks::update_track_statistics(&transaction, track_id, statistics)?;
        transaction.execute("INSERT INTO play_events(track_id,played_at_unix,source,play_count,lastfm_state) VALUES(?1,?2,'laptop',1,?3)", params![track_id.get(), timestamp, if scrobble { "pending" } else { "skipped" }])?;
        transaction.commit()?;
        Ok(())
    }

    fn apply_track_metadata_change(
        &self,
        track_id: TrackId,
        change: &MetadataChange,
    ) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        let transaction = connection.transaction().map_err(StoreError::from)?;
        tracks::apply_track_metadata_change(&transaction, track_id, change)?;
        transaction.commit().map_err(StoreError::from)
    }

    fn apply_track_metadata_change_and_enqueue_mirror(
        &self,
        track_id: TrackId,
        change: &MetadataChange,
    ) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        tag_mirror::apply_track_metadata_change_and_enqueue(&mut connection, track_id, change)
    }

    fn fill_missing_track_metadata(
        &self,
        track_id: TrackId,
        change: &MetadataChange,
    ) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        tracks::fill_missing_track_metadata(&connection, track_id, change)
    }

    fn fill_missing_track_metadata_and_enqueue_mirror(
        &self,
        track_id: TrackId,
        change: &MetadataChange,
    ) -> StoreResult<bool> {
        let mut connection = self.connection_guard()?;
        tag_mirror::fill_missing_track_metadata_and_enqueue(&mut connection, track_id, change)
    }

    fn apply_track_metadata_change_and_location_and_enqueue_mirror(
        &self,
        track_id: TrackId,
        change: &MetadataChange,
        location: &TrackLocation,
    ) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        tag_mirror::apply_track_metadata_change_and_location_and_enqueue(
            &mut connection,
            track_id,
            change,
            location,
        )
    }

    fn commit_duplicate_consolidation(&self, plan: &DuplicateConsolidationPlan) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        duplicate_consolidation::commit(&mut connection, plan)
    }

    fn delete_track(&self, track_id: TrackId) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        tracks::delete_track(&connection, track_id)
    }

    fn delete_tracks(&self, track_ids: &[TrackId]) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        tracks::delete_tracks(&mut connection, track_ids)
    }

    fn track(&self, track_id: TrackId) -> StoreResult<Option<Track>> {
        let connection = self.connection_guard()?;
        tracks::track(&connection, track_id)
    }

    fn track_id_at(&self, relative_path: &TrackRelativePath) -> StoreResult<Option<TrackId>> {
        let connection = self.connection_guard()?;
        tracks::track_id_at(&connection, relative_path)
    }

    fn tracks(&self) -> StoreResult<Vec<Track>> {
        let connection = self.connection_guard()?;
        tracks::tracks(&connection)
    }

    fn flush_durable(&self) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        // In WAL mode with synchronous=NORMAL, ordinary commits deliberately
        // avoid fsync; a completed checkpoint is the durability boundary.
        // FULL waits for readers/writers and the returned frame counts prove
        // that the entire WAL was checkpointed before an external recovery
        // journal may be removed.
        let (busy, log_frames, checkpointed_frames) = connection
            .query_row("PRAGMA wal_checkpoint(FULL)", [], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(StoreError::from)?;
        if busy == 0 && log_frames == checkpointed_frames {
            Ok(())
        } else {
            Err(StoreError::Database(format!(
                "SQLite WAL durability checkpoint incomplete: busy={busy}, log={log_frames}, checkpointed={checkpointed_frames}"
            )))
        }
    }

    fn enqueue_tag_mirror_artwork(
        &self,
        track_id: TrackId,
        artwork: Option<&[u8]>,
    ) -> StoreResult<()> {
        let _publication = self.tag_mirror_artwork_publication_guard()?;
        let artwork = match artwork {
            Some(bytes) => TagMirrorArtwork::Set(self.tag_mirror_blobs.publish(bytes)?),
            None => TagMirrorArtwork::Clear,
        };
        let mut connection = self.connection_guard()?;
        tag_mirror::enqueue_user_artwork(&mut connection, track_id, artwork)
    }

    fn enqueue_retrieved_tag_mirror_artwork(
        &self,
        track_id: TrackId,
        bytes: &[u8],
    ) -> StoreResult<bool> {
        let _publication = self.tag_mirror_artwork_publication_guard()?;
        let artwork = self.tag_mirror_blobs.publish(bytes)?;
        let mut connection = self.connection_guard()?;
        tag_mirror::enqueue_retrieved_artwork(&mut connection, track_id, artwork)
    }

    fn tag_mirrors_due(&self, now_unix: i64, limit: usize) -> StoreResult<Vec<PendingTagMirror>> {
        let connection = self.connection_guard()?;
        tag_mirror::due(&connection, now_unix, limit)
    }

    fn next_tag_mirror_attempt_at(&self) -> StoreResult<Option<i64>> {
        let connection = self.connection_guard()?;
        tag_mirror::next_attempt_at(&connection)
    }

    fn complete_tag_mirror(&self, track_id: TrackId, generation: u64) -> StoreResult<bool> {
        let mut connection = self.connection_guard()?;
        tag_mirror::complete(&mut connection, track_id, generation)
    }

    fn record_tag_mirror_failure(
        &self,
        track_id: TrackId,
        generation: u64,
        next_attempt_at_unix: i64,
        error: &str,
    ) -> StoreResult<bool> {
        let connection = self.connection_guard()?;
        tag_mirror::record_failure(
            &connection,
            track_id,
            generation,
            next_attempt_at_unix,
            error,
        )
    }

    fn read_tag_mirror_artwork(&self, artwork: &StoredTagMirrorArtwork) -> StoreResult<Vec<u8>> {
        self.tag_mirror_blobs.read(artwork)
    }

    fn garbage_collect_tag_mirror_artwork(&self) -> StoreResult<()> {
        let _publication = self.tag_mirror_artwork_publication_guard()?;
        let snapshot = std::time::SystemTime::now();
        let referenced = {
            let connection = self.connection_guard()?;
            tag_mirror::referenced_artwork(&connection)?
        };
        self.tag_mirror_blobs.garbage_collect(&referenced, snapshot)
    }

    fn genre_track_counts(&self) -> StoreResult<Vec<(String, u64)>> {
        let connection = self.connection_guard()?;
        tracks::genre_track_counts(&connection)
    }

    fn save_playlist(&self, playlist: Playlist) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        playlists::save_playlist(&mut connection, playlist)
    }

    fn playlist(&self, playlist_id: PlaylistId) -> StoreResult<Option<Playlist>> {
        let connection = self.connection_guard()?;
        playlists::playlist(&connection, playlist_id)
    }

    fn playlists(&self) -> StoreResult<Vec<Playlist>> {
        let connection = self.connection_guard()?;
        playlists::playlists(&connection)
    }

    fn delete_playlist(&self, playlist_id: PlaylistId) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        playlists::delete_playlist(&connection, playlist_id)
    }

    fn save_playlist_folder(&self, folder: PlaylistFolder) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        playlists::save_playlist_folder(&connection, folder)
    }

    fn playlist_folder(&self, folder_id: PlaylistFolderId) -> StoreResult<Option<PlaylistFolder>> {
        let connection = self.connection_guard()?;
        playlists::playlist_folder(&connection, folder_id)
    }

    fn playlist_folders(&self) -> StoreResult<Vec<PlaylistFolder>> {
        let connection = self.connection_guard()?;
        playlists::playlist_folders(&connection)
    }

    fn delete_playlist_folder(&self, folder_id: PlaylistFolderId) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        playlists::delete_playlist_folder(&connection, folder_id)
    }

    fn playlist_item_picture(&self, item: PlaylistItem) -> StoreResult<Option<Vec<u8>>> {
        let connection = self.connection_guard()?;
        playlists::playlist_item_picture(&connection, item)
    }

    fn set_playlist_item_picture(
        &self,
        item: PlaylistItem,
        picture: Option<&[u8]>,
    ) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        playlists::set_playlist_item_picture(&mut connection, item, picture)
    }

    fn save_smart_playlist(&self, smart_playlist: SmartPlaylist) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        smart_playlists::save_smart_playlist(&mut connection, smart_playlist)
    }

    fn smart_playlist(
        &self,
        smart_playlist_id: SmartPlaylistId,
    ) -> StoreResult<Option<SmartPlaylist>> {
        let connection = self.connection_guard()?;
        smart_playlists::smart_playlist(&connection, smart_playlist_id)
    }

    fn smart_playlists(&self) -> StoreResult<Vec<SmartPlaylist>> {
        let connection = self.connection_guard()?;
        smart_playlists::smart_playlists(&connection)
    }

    fn delete_smart_playlist(&self, smart_playlist_id: SmartPlaylistId) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        smart_playlists::delete_smart_playlist(&connection, smart_playlist_id)
    }

    fn load_track_column_layout(
        &self,
        scope: TrackColumnLayoutScope,
    ) -> StoreResult<Option<TrackColumnLayout>> {
        let connection = self.connection_guard()?;
        column_layouts::load_track_column_layout(&connection, scope)
    }

    fn save_track_column_layout(
        &self,
        scope: TrackColumnLayoutScope,
        layout: &TrackColumnLayout,
    ) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        column_layouts::save_track_column_layout(&mut connection, scope, layout)
    }

    fn delete_track_column_layout(&self, scope: TrackColumnLayoutScope) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        column_layouts::delete_track_column_layout(&mut connection, scope)
    }

    fn record_analysis(
        &self,
        track_id: TrackId,
        analysis: &TrackAnalysis,
        capabilities: AnalysisCapabilities,
        context: AnalysisContext,
    ) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        analysis::record_analysis(
            &mut connection,
            &self.waveform_cache,
            track_id,
            analysis,
            capabilities,
            context,
        )
    }

    fn record_analysis_attempt_failure(
        &self,
        track_id: TrackId,
        capabilities: AnalysisCapabilities,
        context: AnalysisContext,
    ) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        analysis::record_analysis_attempt_failure(
            &mut connection,
            &self.waveform_cache,
            track_id,
            capabilities,
            context,
        )
    }

    fn tracks_needing_analysis(
        &self,
        capabilities: AnalysisCapabilities,
        versions: AnalyzerVersions,
        limit: usize,
    ) -> StoreResult<Vec<AnalysisDue>> {
        let connection = self.connection_guard()?;
        analysis::tracks_needing_analysis(
            &connection,
            &self.waveform_cache,
            capabilities,
            versions,
            limit,
        )
    }

    fn filter_tracks_needing_analysis(
        &self,
        track_ids: &[TrackId],
        capabilities: AnalysisCapabilities,
        versions: AnalyzerVersions,
    ) -> StoreResult<Vec<AnalysisDue>> {
        let connection = self.connection_guard()?;
        analysis::filter_tracks_needing_analysis(
            &connection,
            &self.waveform_cache,
            track_ids,
            capabilities,
            versions,
        )
    }

    fn load_waveform(&self, track_id: TrackId) -> StoreResult<Option<StoredWaveform>> {
        let connection = self.connection_guard()?;
        analysis::load_waveform(&connection, track_id)
    }

    fn load_waveform_preview(&self, track_id: TrackId) -> StoreResult<Option<WaveformSegments>> {
        let connection = self.connection_guard()?;
        analysis::load_waveform_preview(&connection, track_id)
    }

    fn waveform_versions(&self) -> StoreResult<HashMap<TrackId, WaveformVersion>> {
        let connection = self.connection_guard()?;
        analysis::waveform_versions(&connection)
    }

    fn load_beat_grid(&self, track_id: TrackId) -> StoreResult<Option<BeatGrid>> {
        let connection = self.connection_guard()?;
        analysis::load_beat_grid(&connection, track_id)
    }

    fn load_beat_grids(&self, track_ids: &[TrackId]) -> StoreResult<HashMap<TrackId, BeatGrid>> {
        let connection = self.connection_guard()?;
        analysis::load_beat_grids(&connection, track_ids)
    }

    fn load_all_acoustics(
        &self,
        versions: AnalyzerVersions,
    ) -> StoreResult<Vec<(TrackId, AcousticFeatures)>> {
        let connection = self.connection_guard()?;
        analysis::load_all_acoustics(&connection, versions)
    }

    fn record_synced_lyrics(
        &self,
        track_id: TrackId,
        lyrics: &SyncedLyrics,
        source: &str,
    ) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        synced_lyrics::record_synced_lyrics(&connection, track_id, lyrics, source)
    }

    fn load_synced_lyrics(&self, track_id: TrackId) -> StoreResult<Option<StoredSyncedLyrics>> {
        let connection = self.connection_guard()?;
        synced_lyrics::load_synced_lyrics(&connection, track_id)
    }

    fn clear_synced_lyrics(&self, track_id: TrackId) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        synced_lyrics::clear_synced_lyrics(&connection, track_id)
    }

    fn record_online_attempt(
        &self,
        track_id: TrackId,
        capabilities: OnlineCapabilities,
        context: OnlineContext,
    ) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        online::record_online_attempt(&connection, track_id, capabilities, context)
    }

    fn tracks_needing_online(
        &self,
        capabilities: OnlineCapabilities,
        provider_version: u32,
        limit: usize,
    ) -> StoreResult<Vec<TrackId>> {
        let connection = self.connection_guard()?;
        online::tracks_needing_online(&connection, capabilities, provider_version, limit)
    }

    fn filter_tracks_needing_online(
        &self,
        track_ids: &[TrackId],
        capabilities: OnlineCapabilities,
        provider_version: u32,
    ) -> StoreResult<Vec<TrackId>> {
        let connection = self.connection_guard()?;
        online::filter_tracks_needing_online(&connection, track_ids, capabilities, provider_version)
    }

    fn save_smart_shuffle_index(&self, index: &StoredSmartShuffleIndex) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        smart_shuffle::save_smart_shuffle_index(&connection, index)
    }

    fn load_smart_shuffle_index(&self) -> StoreResult<Option<StoredSmartShuffleIndex>> {
        let connection = self.connection_guard()?;
        smart_shuffle::load_smart_shuffle_index(&connection)
    }

    fn clear_smart_shuffle_index(&self) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        smart_shuffle::clear_smart_shuffle_index(&connection)
    }

    fn source_fingerprint(&self, track_id: TrackId) -> StoreResult<Option<SourceFingerprint>> {
        let connection = self.connection_guard()?;
        source_fingerprints::source_fingerprint(&connection, track_id)
    }

    fn save_source_fingerprint(
        &self,
        track_id: TrackId,
        fingerprint: &SourceFingerprint,
    ) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        source_fingerprints::save_source_fingerprint(&connection, track_id, fingerprint)
    }

    fn invalidate_source_fingerprint(&self, track_id: TrackId) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        source_fingerprints::invalidate_source_fingerprint(&connection, track_id)
    }

    fn save_sync_device(&self, device: &SyncDevice) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        devices::save_sync_device(&connection, device)
    }

    fn sync_device(&self, id: &SyncDeviceId) -> StoreResult<Option<SyncDevice>> {
        let connection = self.connection_guard()?;
        devices::sync_device(&connection, id)
    }

    fn sync_devices(&self) -> StoreResult<Vec<SyncDevice>> {
        let connection = self.connection_guard()?;
        devices::sync_devices(&connection)
    }

    fn delete_sync_device(&self, id: &SyncDeviceId) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        devices::delete_sync_device(&connection, id)
    }

    fn save_device_selection(
        &self,
        id: &SyncDeviceId,
        selection: &[PlaylistItem],
    ) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        devices::save_device_selection(&mut connection, id, selection)
    }

    fn device_selection(&self, id: &SyncDeviceId) -> StoreResult<Vec<PlaylistItem>> {
        let connection = self.connection_guard()?;
        devices::device_selection(&connection, id)
    }

    fn save_device_artist_selection(
        &self,
        id: &SyncDeviceId,
        artists: &[String],
    ) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        devices::save_device_artist_selection(&mut connection, id, artists)
    }

    fn device_artist_selection(&self, id: &SyncDeviceId) -> StoreResult<Vec<String>> {
        let connection = self.connection_guard()?;
        devices::device_artist_selection(&connection, id)
    }

    fn save_device_manifest(
        &self,
        id: &SyncDeviceId,
        entries: &[SyncManifestEntry],
    ) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        devices::save_device_manifest(&mut connection, id, entries)
    }

    fn record_device_manifest_entry(
        &self,
        id: &SyncDeviceId,
        entry: &SyncManifestEntry,
    ) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        devices::record_device_manifest_entry(&connection, id, entry)
    }

    fn forget_device_manifest_entry(
        &self,
        id: &SyncDeviceId,
        path: &DeviceRelativePath,
    ) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        devices::forget_device_manifest_entry(&connection, id, path)
    }

    fn device_manifest(&self, id: &SyncDeviceId) -> StoreResult<Vec<SyncManifestEntry>> {
        let connection = self.connection_guard()?;
        devices::device_manifest(&connection, id)
    }

    fn save_device_playlist_files(
        &self,
        id: &SyncDeviceId,
        paths: &[DeviceRelativePath],
    ) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        devices::save_device_playlist_files(&mut connection, id, paths)
    }

    fn device_playlist_files(&self, id: &SyncDeviceId) -> StoreResult<Vec<DeviceRelativePath>> {
        let connection = self.connection_guard()?;
        devices::device_playlist_files(&connection, id)
    }

    fn save_device_catalogue(
        &self,
        id: &SyncDeviceId,
        record: &CatalogueRecord,
    ) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        devices::save_device_catalogue(&mut connection, id, record)
    }

    fn device_catalogue(&self, id: &SyncDeviceId) -> StoreResult<CatalogueRecord> {
        let connection = self.connection_guard()?;
        devices::device_catalogue(&connection, id)
    }

    fn record_play_event(
        &self,
        track_id: TrackId,
        played_at_unix: i64,
        source: PlaySource,
        play_count: u64,
    ) -> StoreResult<()> {
        self.record_play_event_for_scrobble(track_id, played_at_unix, source, play_count, true)
    }

    fn record_play_event_for_scrobble(
        &self,
        track_id: TrackId,
        played_at_unix: i64,
        source: PlaySource,
        play_count: u64,
        scrobble: bool,
    ) -> StoreResult<()> {
        if play_count == 0 {
            return Ok(());
        }
        let connection = self.connection_guard()?;
        let count_i64 = i64::try_from(play_count).unwrap_or(i64::MAX);
        connection
            .execute(
                "INSERT INTO play_events (track_id, played_at_unix, source, play_count, lastfm_state) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![track_id.get(), played_at_unix, source.as_str(), count_i64, if scrobble { "pending" } else { "skipped" }],
            )
            .map_err(StoreError::from)?;
        Ok(())
    }

    fn play_events(&self) -> StoreResult<Vec<PlayEvent>> {
        let connection = self.connection_guard()?;
        let mut statement = connection
            .prepare(
                "SELECT track_id, played_at_unix, source, play_count
                 FROM play_events
                 ORDER BY played_at_unix ASC, id ASC",
            )
            .map_err(StoreError::from)?;
        let rows = statement
            .query_map([], |row| {
                let track_id: i64 = row.get(0)?;
                let played_at_unix: i64 = row.get(1)?;
                let source_str: String = row.get(2)?;
                let play_count: i64 = row.get(3)?;
                Ok((track_id, played_at_unix, source_str, play_count))
            })
            .map_err(StoreError::from)?;
        let mut events = Vec::new();
        for row in rows {
            let (raw_track_id, played_at_unix, source_str, raw_count) =
                row.map_err(StoreError::from)?;
            let Some(track_id) = TrackId::new(raw_track_id) else {
                continue;
            };
            let Some(source) = PlaySource::parse(&source_str) else {
                continue;
            };
            let play_count = u64::try_from(raw_count).unwrap_or(1).max(1);
            events.push(PlayEvent {
                track_id,
                played_at_unix,
                source,
                play_count,
            });
        }
        Ok(events)
    }

    fn visible_play_events(&self) -> StoreResult<Vec<PlayEvent>> {
        let connection = self.connection_guard()?;
        let mut statement = connection
            .prepare(
                "SELECT track_id, played_at_unix, source, play_count
                 FROM play_events
                 WHERE cleared = 0
                 ORDER BY played_at_unix DESC, id DESC",
            )
            .map_err(StoreError::from)?;
        let rows = statement
            .query_map([], |row| {
                let track_id: i64 = row.get(0)?;
                let played_at_unix: i64 = row.get(1)?;
                let source_str: String = row.get(2)?;
                let play_count: i64 = row.get(3)?;
                Ok((track_id, played_at_unix, source_str, play_count))
            })
            .map_err(StoreError::from)?;
        let mut events = Vec::new();
        for row in rows {
            let (raw_track_id, played_at_unix, source_str, raw_count) =
                row.map_err(StoreError::from)?;
            let Some(track_id) = TrackId::new(raw_track_id) else {
                continue;
            };
            let Some(source) = PlaySource::parse(&source_str) else {
                continue;
            };
            let play_count = u64::try_from(raw_count).unwrap_or(1).max(1);
            events.push(PlayEvent {
                track_id,
                played_at_unix,
                source,
                play_count,
            });
        }
        Ok(events)
    }

    fn clear_play_history(&self) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        connection
            .execute("UPDATE play_events SET cleared = 1 WHERE cleared = 0", [])
            .map(|_| ())
            .map_err(StoreError::from)
    }

    fn pending_scrobbles(&self, now: i64) -> StoreResult<Vec<crate::PendingScrobble>> {
        let connection = self.connection_guard()?;
        // Sustain300e: sin caducidad de 14 días; lo pendiente se intenta siempre (Last.fm rechaza lo viejo con código 1..=3).
        let mut statement = connection.prepare("SELECT id, track_id, played_at_unix, play_count-lastfm_sent_count FROM play_events WHERE lastfm_state='pending' AND played_at_unix<=?1 ORDER BY played_at_unix,id LIMIT 50")?;
        let rows = statement.query_map([now], |row| {
            Ok(crate::PendingScrobble {
                id: row.get(0)?,
                track_id: TrackId::new(row.get(1)?).expect("id válido"),
                timestamp: row.get(2)?,
                remaining: row.get::<_, i64>(3)? as u64,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }

    fn finish_scrobble(&self, id: i64, count: u64, state: &str, now: i64) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        connection.execute("UPDATE play_events SET lastfm_sent_count=lastfm_sent_count+?2, lastfm_state=CASE WHEN ?3='sent' AND lastfm_sent_count+?2<play_count THEN 'pending' ELSE ?3 END, lastfm_sent_at=CASE WHEN ?3='sent' THEN ?4 ELSE lastfm_sent_at END WHERE id=?1 AND lastfm_state='pending'", params![id, count as i64, state, now])?;
        Ok(())
    }

    fn scrobble_status(&self) -> StoreResult<crate::ScrobbleStatus> {
        let connection = self.connection_guard()?;
        connection.query_row("SELECT COALESCE(SUM(pending),0), MAX(sent_at) FROM (SELECT CASE WHEN lastfm_state='pending' THEN play_count-lastfm_sent_count ELSE 0 END AS pending, lastfm_sent_at AS sent_at FROM play_events UNION ALL SELECT CASE WHEN state='pending' THEN 1 ELSE 0 END, sent_at FROM lastfm_legacy_queue)", [], |row| Ok(crate::ScrobbleStatus { pending: row.get::<_, i64>(0)? as u64, last_sent: row.get(1)? })).map_err(StoreError::from)
    }

    fn pending_koito(&self, now: i64, since: i64) -> StoreResult<Vec<crate::PendingKoito>> {
        let connection = self.connection_guard()?;
        // Sustain300e: cola independiente para Koito, sin caducidad de 14 días, orden más antigua a más reciente.
        let mut statement = connection.prepare(
            "SELECT p.id, p.track_id, p.played_at_unix, p.source, p.play_count, COALESCE(k.sent_count, 0) \
             FROM play_events AS p \
             LEFT JOIN koito_outbox AS k ON k.event_id = p.id \
             WHERE p.played_at_unix >= ?1 \
               AND p.played_at_unix <= ?2 \
               AND (k.event_id IS NULL OR k.state = 'pending') \
               AND p.play_count > COALESCE(k.sent_count, 0) \
             ORDER BY p.played_at_unix ASC, p.id ASC \
             LIMIT 50",
        )?;
        let rows = statement.query_map(params![since, now], |row| {
            let source_str: String = row.get(3)?;
            let play_count = row.get::<_, i64>(4)?.max(1) as u64;
            let sent_count = row.get::<_, i64>(5)?.max(0) as u64;
            Ok(crate::PendingKoito {
                id: row.get(0)?,
                track_id: TrackId::new(row.get(1)?).expect("id válido"),
                timestamp: row.get(2)?,
                source: PlaySource::parse(&source_str).unwrap_or(PlaySource::Laptop),
                play_count,
                sent_count,
                remaining: play_count.saturating_sub(sent_count),
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }

    fn finish_koito(&self, id: i64, count: u64, state: &str, now: i64) -> StoreResult<()> {
        let connection = self.connection_guard()?;
        // Sustain300e: registrar progreso en koito_outbox sin modificar play_events.
        connection.execute(
            "INSERT INTO koito_outbox(event_id, sent_count, state, sent_at) \
             SELECT p.id, ?2, CASE WHEN ?3='sent' AND ?2 < p.play_count THEN 'pending' ELSE ?3 END, CASE WHEN ?3='sent' THEN ?4 ELSE NULL END \
             FROM play_events AS p WHERE p.id = ?1 \
             ON CONFLICT(event_id) DO UPDATE SET \
               sent_count = koito_outbox.sent_count + excluded.sent_count, \
               state = CASE WHEN ?3='sent' AND koito_outbox.sent_count + excluded.sent_count < (SELECT play_count FROM play_events WHERE id = ?1) THEN 'pending' ELSE ?3 END, \
               sent_at = CASE WHEN ?3='sent' THEN ?4 ELSE koito_outbox.sent_at END \
             WHERE koito_outbox.state = 'pending'",
            params![id, count as i64, state, now],
        )?;
        Ok(())
    }

    fn koito_status(&self, since: i64) -> StoreResult<crate::ScrobbleStatus> {
        let connection = self.connection_guard()?;
        let pending: i64 = connection.query_row(
            "SELECT COALESCE(SUM(p.play_count - COALESCE(k.sent_count, 0)), 0) \
             FROM play_events AS p \
             LEFT JOIN koito_outbox AS k ON k.event_id = p.id \
             WHERE p.played_at_unix >= ?1 \
               AND (k.event_id IS NULL OR k.state = 'pending') \
               AND p.play_count > COALESCE(k.sent_count, 0)",
            [since],
            |row| row.get(0),
        )?;
        let last_sent: Option<i64> =
            connection.query_row("SELECT MAX(sent_at) FROM koito_outbox", [], |row| {
                row.get(0)
            })?;
        Ok(crate::ScrobbleStatus {
            pending: pending.max(0) as u64,
            last_sent,
        })
    }

    fn legacy_scrobbles_imported(&self) -> StoreResult<bool> {
        self.connection_guard()?
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM lastfm_legacy_import)",
                [],
                |row| row.get(0),
            )
            .map_err(StoreError::from)
    }

    fn import_legacy_scrobbles(
        &self,
        events: &[crate::LegacyScrobble],
        seen: &[(i64, u64)],
    ) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        let transaction = connection.transaction()?;
        let imported: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM lastfm_legacy_import)",
            [],
            |row| row.get(0),
        )?;
        if !imported {
            for event in events {
                transaction.execute("INSERT INTO lastfm_legacy_queue(id,artist,title,album,duration,timestamp) VALUES(?1,?2,?3,?4,?5,?6)", params![event.id,event.artist,event.title,event.album,event.duration,event.timestamp])?;
            }
            // Sustain300e: recuperar también lo escuchado tras la última lectura del script.
            for &(track_id, total) in seen {
                let snapshot: Option<(i64, i64)> = transaction
                    .query_row(
                        "SELECT play_count,event_id FROM lastfm_handover_tracks WHERE track_id=?1",
                        [track_id],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()?;
                let Some((count, cutoff)) = snapshot else {
                    continue;
                };
                let mut remaining = (count as u64).saturating_sub(total);
                let mut statement = transaction.prepare("SELECT id,play_count FROM play_events WHERE track_id=?1 AND id<=?2 AND lastfm_state='sent' AND lastfm_sent_at IS NULL ORDER BY played_at_unix DESC,id DESC")?;
                let rows = statement
                    .query_map(params![track_id, cutoff], |row| {
                        Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                for (id, count) in rows {
                    if remaining == 0 {
                        break;
                    }
                    let pending = remaining.min(count as u64);
                    transaction.execute("UPDATE play_events SET lastfm_state='pending',lastfm_sent_count=play_count-?2 WHERE id=?1", params![id,pending as i64])?;
                    remaining -= pending;
                }
            }
            transaction.execute("INSERT INTO lastfm_legacy_import VALUES(1)", [])?;
            transaction.execute("DELETE FROM lastfm_handover_tracks", [])?;
        }
        transaction.commit()?;
        Ok(())
    }

    fn pending_legacy_scrobbles(&self, now: i64) -> StoreResult<Vec<crate::LegacyScrobble>> {
        let connection = self.connection_guard()?;
        // Sustain300e: sin caducidad de 14 días; lo pendiente se intenta siempre.
        let mut statement = connection.prepare("SELECT id,artist,title,album,duration,timestamp FROM lastfm_legacy_queue WHERE state='pending' AND timestamp<=?1 ORDER BY timestamp,id LIMIT 50")?;
        statement
            .query_map([now], |row| {
                Ok(crate::LegacyScrobble {
                    id: row.get(0)?,
                    artist: row.get(1)?,
                    title: row.get(2)?,
                    album: row.get(3)?,
                    duration: row.get(4)?,
                    timestamp: row.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(StoreError::from)
    }

    fn finish_legacy_scrobble(&self, id: i64, state: &str, now: i64) -> StoreResult<()> {
        self.connection_guard()?.execute("UPDATE lastfm_legacy_queue SET state=?2, sent_at=CASE WHEN ?2='sent' THEN ?3 ELSE sent_at END WHERE id=?1 AND state='pending'", params![id,state,now])?;
        Ok(())
    }

    fn load_sync_prep_cache(
        &self,
        profile_key: &str,
    ) -> StoreResult<HashMap<TrackId, SyncPrepCacheEntry>> {
        let connection = self.connection_guard()?;
        sync_prep_cache::load_sync_prep_cache(&connection, profile_key)
    }

    fn save_sync_prep_cache_batch(&self, entries: &[SyncPrepCacheEntry]) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        sync_prep_cache::save_sync_prep_cache_batch(&mut connection, entries)
    }

    fn load_sync_cover_cache(
        &self,
        edge: u32,
    ) -> StoreResult<HashMap<[u8; 32], CachedPreparedCover>> {
        let connection = self.connection_guard()?;
        sync_prep_cache::load_sync_cover_cache(&connection, edge)
    }

    fn save_sync_cover_cache_batch(
        &self,
        edge: u32,
        covers: &[([u8; 32], CachedPreparedCover)],
    ) -> StoreResult<()> {
        let mut connection = self.connection_guard()?;
        sync_prep_cache::save_sync_cover_cache_batch(&mut connection, edge, covers)
    }
}

/// Write the starter smart playlists a new library opens with, inside the
/// transaction that creates the library (#360).
pub(crate) fn write_starter_smart_playlists(transaction: &Connection) -> StoreResult<()> {
    sustain_domain::default_smart_playlists(1)
        .into_iter()
        .try_for_each(|smart_playlist| {
            smart_playlists::write_smart_playlist(transaction, smart_playlist)
        })
}
