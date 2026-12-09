// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Verified publication of a staged YouTube audio replacement.

use std::{fs, path::Path, time::Duration};

use sustain_domain::{
    LibraryManagementMode, ManagedTrackPathInput, ManagedTrackPathPlanner, Track, TrackLocation,
    TrackRelativePath,
};
use sustain_i18n::gettext;
use sustain_library_store::LibraryStore;
use sustain_metadata::{MetadataService, audio_format_from_path, hash_file_content};

use crate::{
    ApplicationRuntime, ApplicationRuntimeError, ApplicationRuntimeResult, NotificationCategory,
    NotificationSeverity, YoutubeAudioDownloadResult,
    managed_library::file_ops::{RegularFileCapability, copy_file_verified, open_regular_file},
    youtube_audio_downloader::{
        MAX_YOUTUBE_REPLACEMENT_DURATION, StagedYoutubeAudio, YoutubeAudioDownloadError,
    },
    youtube_audio_journal::{
        YoutubeReplacementJournalEntry, remove_youtube_replacement_journal_if_present,
        write_youtube_replacement_journal,
    },
};

pub const MAX_YOUTUBE_REPLACEMENT_SOURCE_BITRATE_KBPS: u32 = 192;
const MIN_YOUTUBE_REPLACEMENT_BITRATE_KBPS: u32 = 128;
const MAX_DURATION_DIFFERENCE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct YoutubeAudioReplacementOutcome {
    pub(crate) original_retained: bool,
}

impl ApplicationRuntime {
    pub(crate) fn report_youtube_replacement_recovery(
        &mut self,
        outcome: crate::youtube_audio_journal::YoutubeReplacementRecoveryOutcome,
    ) {
        if outcome.original_retained {
            self.push_ephemeral_notification(
                NotificationCategory::YoutubeAudioReplacement,
                NotificationSeverity::Warning,
                gettext(
                    "Recovered an interrupted YouTube audio replacement, but retained the previous pathname because its identity could not be proven.",
                ),
            );
        }
    }

    pub fn youtube_audio_replacement_is_eligible(&self, track_id: sustain_domain::TrackId) -> bool {
        self.library_track(track_id).is_some_and(track_is_eligible)
    }

    pub(super) fn request_youtube_audio_replacement(
        &mut self,
        track_id: sustain_domain::TrackId,
        url: String,
    ) -> ApplicationRuntimeResult<()> {
        self.ensure_no_conflicting_library_mutation()?;
        let track = self
            .library_track(track_id)
            .ok_or(ApplicationRuntimeError::TrackUnavailable)?;
        ensure_track_is_eligible(track)?;
        if !self
            .youtube_audio_downloader
            .as_ref()
            .ok_or(ApplicationRuntimeError::YoutubeAudioDownloadUnavailable)?
            .submit(track_id, url)
        {
            return Err(ApplicationRuntimeError::YoutubeAudioDownloadUnavailable);
        }
        self.register_pending_youtube_audio_replacement(track_id);
        let notification_id = self.push_persistent_notification(
            NotificationCategory::YoutubeAudioReplacement,
            NotificationSeverity::Info,
            gettext("Downloading replacement audio from YouTube..."),
            false,
        );
        self.youtube_audio_replacement_notification_ids
            .insert(track_id, notification_id);
        Ok(())
    }

    /// Sustain300e: "Reemplazar archivo…": el archivo `source` reemplaza el
    /// de la canción; reproducciones, estrellas y listas se conservan.
    pub(super) fn request_local_audio_replacement(
        &mut self,
        track_id: sustain_domain::TrackId,
        source: std::path::PathBuf,
    ) -> ApplicationRuntimeResult<()> {
        // Varios reemplazos pueden esperar juntos: el escritor los hace en
        // orden. Solo una tarea de fondo de la biblioteca (escaneo,
        // importación) los impide.
        self.ensure_no_background_library_task()?;
        if self
            .library_track(track_id)
            .is_none_or(|track| track.location.is_missing())
        {
            return Err(ApplicationRuntimeError::TrackUnavailable);
        }
        let management_mode = self.settings.library.management_mode;
        if !self.metadata_writer().is_some_and(|writer| {
            writer.replace_track_audio_from_file(track_id, source, management_mode)
        }) {
            return Err(ApplicationRuntimeError::YoutubeAudioReplacementFailed);
        }
        self.register_pending_youtube_audio_replacement(track_id);
        let notification_id = self.push_persistent_notification(
            NotificationCategory::YoutubeAudioReplacement,
            NotificationSeverity::Info,
            gettext("Replacing the track's file..."),
            false,
        );
        self.youtube_audio_replacement_notification_ids
            .insert(track_id, notification_id);
        Ok(())
    }

    pub fn set_youtube_audio_download_result_sink(
        &mut self,
        sink: async_channel::Sender<YoutubeAudioDownloadResult>,
    ) {
        self.youtube_audio_download_result_sink = Some(sink);
    }

    pub fn start_youtube_audio_downloader(&mut self) -> ApplicationRuntimeResult<()> {
        if self.youtube_audio_downloader.is_some() {
            return Ok(());
        }
        let sink = self
            .youtube_audio_download_result_sink
            .clone()
            .ok_or(ApplicationRuntimeError::YoutubeAudioDownloadUnavailable)?;
        self.youtube_audio_downloader = Some(
            crate::youtube_audio_downloader::YoutubeAudioDownloader::start(sink)
                .map_err(|_| ApplicationRuntimeError::YoutubeAudioDownloadUnavailable)?,
        );
        Ok(())
    }

    pub fn shutdown_youtube_audio_downloader(&mut self) {
        if let Some(downloader) = self.youtube_audio_downloader.take() {
            downloader.shutdown();
        }
    }

    pub fn apply_youtube_audio_download_result(&mut self, result: YoutubeAudioDownloadResult) {
        match result.outcome {
            Ok(staged) => {
                let submitted = self.metadata_writer().is_some_and(|writer| {
                    writer.replace_track_audio_from_youtube(
                        result.track_id,
                        staged,
                        self.settings.library.management_mode,
                    )
                });
                if !submitted {
                    self.finish_youtube_audio_replacement(
                        result.track_id,
                        NotificationSeverity::Error,
                        gettext("The downloaded audio could not be published safely."),
                    );
                }
            }
            Err(error) => {
                self.finish_youtube_audio_replacement(
                    result.track_id,
                    NotificationSeverity::Error,
                    youtube_audio_download_error_text(error),
                );
            }
        }
    }

    pub(crate) fn apply_youtube_audio_replacement_result(
        &mut self,
        result: crate::metadata_writer::YoutubeAudioReplacementResult,
    ) {
        match result.outcome {
            Ok(()) => {
                // The new audio discards the old file's analysis.
                self.apply_track_updated(crate::TrackUpdated {
                    track_id: result.track_id,
                    analysis: true,
                });
                self.refresh_playback_queue_track_ids();
                self.wake_background_sweeps();
                self.smart_shuffle_index = None;
                self.smart_shuffle_metadata = None;
                self.request_smart_shuffle_rebuild();
                let (severity, body) = if result.local_file && result.original_retained {
                    (
                        NotificationSeverity::Warning,
                        gettext("File replaced, but the previous file could not be deleted."),
                    )
                } else if result.local_file {
                    (NotificationSeverity::Info, gettext("Track file replaced."))
                } else if result.original_retained {
                    (
                        NotificationSeverity::Warning,
                        gettext(
                            "Replacement installed, but the previous audio file could not be moved to trash.",
                        ),
                    )
                } else {
                    (
                        NotificationSeverity::Info,
                        gettext("Track audio replaced from YouTube."),
                    )
                };
                self.finish_youtube_audio_replacement(result.track_id, severity, body);
            }
            Err(error) => {
                self.finish_youtube_audio_replacement(
                    result.track_id,
                    NotificationSeverity::Error,
                    crate::runtime_error_text(&error),
                );
            }
        }
    }

    /// Sustain300e: si quedan reemplazos de archivo por terminar.
    pub fn track_file_replacements_pending(&self) -> bool {
        self.has_pending_youtube_audio_replacement()
    }

    pub(crate) fn has_pending_youtube_audio_replacement(&self) -> bool {
        !self.pending_youtube_audio_replacements.is_empty()
    }

    pub(crate) fn register_pending_youtube_audio_replacement(
        &mut self,
        track_id: sustain_domain::TrackId,
    ) {
        *self
            .pending_youtube_audio_replacements
            .entry(track_id)
            .or_default() += 1;
    }

    fn finish_youtube_audio_replacement(
        &mut self,
        track_id: sustain_domain::TrackId,
        severity: NotificationSeverity,
        body: String,
    ) {
        if let Some(notification_id) = self
            .youtube_audio_replacement_notification_ids
            .remove(&track_id)
        {
            self.dismiss_notification(notification_id);
        }
        let Some(count) = self.pending_youtube_audio_replacements.get_mut(&track_id) else {
            return;
        };
        *count -= 1;
        if *count == 0 {
            self.pending_youtube_audio_replacements.remove(&track_id);
        }
        self.push_ephemeral_notification(
            NotificationCategory::YoutubeAudioReplacement,
            severity,
            body,
        );
    }
}

fn youtube_audio_download_error_text(error: YoutubeAudioDownloadError) -> String {
    match error {
        YoutubeAudioDownloadError::InvalidUrl => gettext("Paste a valid YouTube URL."),
        YoutubeAudioDownloadError::YtDlpUnavailable => {
            gettext("Install yt-dlp and FFmpeg before replacing audio from YouTube.")
        }
        YoutubeAudioDownloadError::DownloadFailed => {
            gettext("yt-dlp could not download usable audio from that YouTube URL.")
        }
        YoutubeAudioDownloadError::OutputRejected => {
            gettext("yt-dlp returned an unsupported or unsafe audio file.")
        }
        YoutubeAudioDownloadError::PayloadTooLarge => {
            gettext("The downloaded YouTube replacement exceeded Sustain's size limit.")
        }
        YoutubeAudioDownloadError::TimedOut => {
            gettext("The YouTube audio download exceeded Sustain's time limit.")
        }
        YoutubeAudioDownloadError::Cancelled => {
            gettext("The YouTube audio download was cancelled.")
        }
    }
}

/// Replace `track_id`'s audio with the `staged` download. Once the
/// library points at the replacement, `trash_original` moves the original
/// file to the trash (the desktop trash in production); a failure leaves
/// the original in place and is reported as retained.
pub(crate) fn replace_track_audio_from_youtube(
    library_root: &Path,
    management_mode: LibraryManagementMode,
    store: &dyn LibraryStore,
    metadata_service: &dyn MetadataService,
    track_id: sustain_domain::TrackId,
    staged: StagedYoutubeAudio,
    trash_original: impl FnOnce(&Path, &RegularFileCapability) -> std::io::Result<()>,
) -> ApplicationRuntimeResult<YoutubeAudioReplacementOutcome> {
    let canonical_root = fs::canonicalize(library_root)
        .map_err(|_| ApplicationRuntimeError::LibraryPathUnavailable)?;
    let track = store
        .track(track_id)
        .map_err(|_| ApplicationRuntimeError::LibraryStoreFailed)?
        .filter(|track| !track.location.is_missing())
        .ok_or(ApplicationRuntimeError::TrackUnavailable)?;
    if !staged.local_file {
        ensure_track_is_eligible(&track)?;
    }
    let original_path = track.location.absolute_path(&canonical_root);
    let original =
        open_regular_file(&original_path).map_err(|_| ApplicationRuntimeError::TrackUnavailable)?;

    audio_format_from_path(&staged.path)
        .map_err(|_| ApplicationRuntimeError::YoutubeAudioReplacementFailed)?;
    let downloaded = metadata_service
        .read_persisted_tags(&staged.path)
        .map_err(|_| ApplicationRuntimeError::YoutubeAudioReplacementFailed)?;
    if staged.local_file {
        validate_chosen_audio(&track, &downloaded.metadata)?;
    } else {
        validate_downloaded_audio(&track, &downloaded.metadata)?;
    }
    let artwork = metadata_service
        .read_artwork(&original_path)
        .map_err(|_| ApplicationRuntimeError::YoutubeAudioReplacementFailed)?;
    // La copia preparada no es un archivo de la biblioteca, pero el modo
    // "no tocar archivos" cierra toda escritura de etiquetas: en ese modo
    // el archivo nuevo entra con sus etiquetas y la base conserva las suyas.
    if !sustain_metadata::files_read_only() {
        crate::staged_tags::mirror_onto_staged_file(
            metadata_service,
            &staged.path,
            &downloaded.metadata,
            &track.metadata,
            track.rating,
            &artwork,
        )
        .map_err(|_| ApplicationRuntimeError::YoutubeAudioReplacementFailed)?;
    }

    let destination_relative_path = if staged.local_file {
        chosen_file_destination(&canonical_root, store, &track, &staged.path)?
    } else {
        replacement_destination(
            &canonical_root,
            management_mode,
            store,
            &track,
            &staged.path,
        )?
    };
    let destination_path = destination_relative_path.resolve(&canonical_root);
    let content_hash = hash_file_content(&staged.path)
        .map_err(|_| ApplicationRuntimeError::YoutubeAudioReplacementFailed)?;
    let replacement_size_bytes = fs::metadata(&staged.path)
        .map_err(|_| ApplicationRuntimeError::YoutubeAudioReplacementFailed)?
        .len();
    write_youtube_replacement_journal(
        &canonical_root,
        &YoutubeReplacementJournalEntry {
            track_id: track.id,
            original_identity: original.identity(),
            original_relative_path: track.location.relative_path.clone(),
            replacement_content_hash: content_hash.clone(),
            replacement_size_bytes,
            replacement_relative_path: destination_relative_path.clone(),
        },
    )?;
    let copy = match copy_file_verified(&staged.path, &destination_path, &content_hash) {
        Ok(copy) => copy,
        Err(_) => {
            if fs::symlink_metadata(&destination_path)
                .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
            {
                let _ = remove_youtube_replacement_journal_if_present(&canonical_root);
            }
            return Err(ApplicationRuntimeError::YoutubeAudioReplacementFailed);
        }
    };
    let location = TrackLocation::available(destination_relative_path);
    if store
        .replace_track_audio(
            track.id,
            &location,
            downloaded.metadata.audio_properties(),
            copy.bytes_copied,
            artwork.is_some(),
        )
        .is_err()
    {
        return Err(ApplicationRuntimeError::LibraryStoreFailed);
    }
    store
        .flush_durable()
        .map_err(|_| ApplicationRuntimeError::LibraryStoreFailed)?;

    let original_retained = trash_original(&original_path, &original).is_err();
    remove_youtube_replacement_journal_if_present(&canonical_root)?;
    if staged.local_file && clears_provisional_mark(&track) {
        // Ya no es la versión provisional de YouTube: sale de "Provisionales".
        let change = sustain_domain::MetadataChange {
            comments: sustain_domain::FieldChange::Clear,
            ..sustain_domain::MetadataChange::default()
        };
        let _ = store.apply_track_metadata_change(track.id, &change);
    }
    if staged.local_file && !original_retained {
        settle_chosen_file_name(
            &canonical_root,
            store,
            &track,
            &location,
            downloaded.metadata.audio_properties(),
            copy.bytes_copied,
            artwork.is_some(),
        );
    }
    Ok(YoutubeAudioReplacementOutcome { original_retained })
}

/// La marca que `lista_youtube.py` pone en el comentario de lo bajado de
/// YouTube; la lista inteligente "Provisionales" la busca.
pub const PROVISIONAL_MARK: &str = "YouTube (calidad provisional)";

fn clears_provisional_mark(track: &Track) -> bool {
    track
        .metadata
        .comments
        .as_deref()
        .is_some_and(|comment| comment.contains(PROVISIONAL_MARK))
}

/// Sustain300e: la duración del archivo elegido debe coincidir con la de la
/// canción (±5 s); si no, probablemente es otra versión. La calidad no se
/// exige aquí: la ventana de confirmación ya la mostró.
const MAX_CHOSEN_DURATION_DIFFERENCE: Duration = Duration::from_secs(5);

fn validate_chosen_audio(
    track: &Track,
    chosen: &sustain_domain::TrackMetadata,
) -> ApplicationRuntimeResult<()> {
    let chosen_duration = chosen
        .duration
        .ok_or(ApplicationRuntimeError::ReplacementUnreadable)?;
    if let Some(original) = track.metadata.duration
        && original.abs_diff(chosen_duration) > MAX_CHOSEN_DURATION_DIFFERENCE
    {
        return Err(ApplicationRuntimeError::ReplacementDurationMismatch);
    }
    Ok(())
}

/// Sustain300e: el archivo elegido se publica junto al original con un
/// nombre provisional; cuando el original ya se borró toma su nombre (con
/// la extensión nueva).
fn chosen_file_destination(
    library_root: &Path,
    store: &dyn LibraryStore,
    track: &Track,
    staged_path: &Path,
) -> ApplicationRuntimeResult<TrackRelativePath> {
    let original = track.location.relative_path.as_path();
    let parent = original.parent().unwrap_or_else(|| Path::new(""));
    let stem = original
        .file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or(ApplicationRuntimeError::YoutubeAudioReplacementFailed)?;
    let extension = staged_path
        .extension()
        .and_then(|extension| extension.to_str())
        .ok_or(ApplicationRuntimeError::YoutubeAudioReplacementFailed)?;
    for suffix in std::iter::once(String::new()).chain((2..10_000).map(|n| format!(" {n}"))) {
        let relative = TrackRelativePath::new(
            parent.join(format!("{stem}.sustain300e-nuevo{suffix}.{extension}")),
        )
        .ok_or(ApplicationRuntimeError::YoutubeAudioReplacementFailed)?;
        if is_free(library_root, store, &relative)? {
            return Ok(relative);
        }
    }
    Err(ApplicationRuntimeError::YoutubeAudioReplacementFailed)
}

/// Quita el ".sustain300e-nuevo" del nombre cuando el nombre final está
/// libre. Si algo falla, la canción queda bien con el nombre provisional.
fn settle_chosen_file_name(
    library_root: &Path,
    store: &dyn LibraryStore,
    track: &Track,
    provisional: &TrackLocation,
    audio: sustain_domain::TrackAudioProperties,
    bytes: u64,
    has_artwork: bool,
) {
    let provisional_path = provisional.relative_path.as_path();
    let Some(extension) = provisional_path.extension().and_then(|e| e.to_str()) else {
        return;
    };
    let original = track.location.relative_path.as_path();
    let Some(stem) = original.file_stem().and_then(|s| s.to_str()) else {
        return;
    };
    let parent = original.parent().unwrap_or_else(|| Path::new(""));
    let Some(final_relative) = TrackRelativePath::new(parent.join(format!("{stem}.{extension}")))
    else {
        return;
    };
    if !is_free(library_root, store, &final_relative).unwrap_or(false) {
        return;
    }
    let from = provisional.relative_path.resolve(library_root);
    let to = final_relative.resolve(library_root);
    if fs::rename(&from, &to).is_err() {
        return;
    }
    let location = TrackLocation::available(final_relative);
    if store
        .replace_track_audio(track.id, &location, audio, bytes, has_artwork)
        .and_then(|()| store.flush_durable())
        .is_err()
    {
        // La base sigue apuntando al nombre provisional: se deshace.
        let _ = fs::rename(&to, &from);
    }
}

fn track_is_eligible(track: &Track) -> bool {
    !track.location.is_missing()
        && track
            .metadata
            .bitrate_kbps
            .is_some_and(|bitrate| bitrate <= MAX_YOUTUBE_REPLACEMENT_SOURCE_BITRATE_KBPS)
        && track
            .metadata
            .duration
            .is_some_and(|duration| duration <= MAX_YOUTUBE_REPLACEMENT_DURATION)
}

fn ensure_track_is_eligible(track: &Track) -> ApplicationRuntimeResult<()> {
    track_is_eligible(track)
        .then_some(())
        .ok_or(ApplicationRuntimeError::YoutubeAudioReplacementNotEligible)
}

fn validate_downloaded_audio(
    track: &Track,
    downloaded: &sustain_domain::TrackMetadata,
) -> ApplicationRuntimeResult<()> {
    let original_duration = track
        .metadata
        .duration
        .ok_or(ApplicationRuntimeError::YoutubeAudioReplacementNotEligible)?;
    let downloaded_duration = downloaded
        .duration
        .ok_or(ApplicationRuntimeError::YoutubeAudioReplacementFailed)?;
    if downloaded_duration > MAX_YOUTUBE_REPLACEMENT_DURATION
        || original_duration.abs_diff(downloaded_duration) > MAX_DURATION_DIFFERENCE
    {
        return Err(ApplicationRuntimeError::YoutubeAudioReplacementFailed);
    }
    let original_bitrate = track
        .metadata
        .bitrate_kbps
        .ok_or(ApplicationRuntimeError::YoutubeAudioReplacementNotEligible)?;
    let downloaded_bitrate = downloaded
        .bitrate_kbps
        .ok_or(ApplicationRuntimeError::YoutubeAudioReplacementFailed)?;
    if downloaded_bitrate < MIN_YOUTUBE_REPLACEMENT_BITRATE_KBPS
        || downloaded_bitrate < original_bitrate
    {
        return Err(ApplicationRuntimeError::YoutubeAudioReplacementFailed);
    }
    Ok(())
}

/// Where the replacement of `track` goes: the first candidate path that no
/// library track, the original included, holds and no file occupies.
fn replacement_destination(
    library_root: &Path,
    management_mode: LibraryManagementMode,
    store: &dyn LibraryStore,
    track: &Track,
    staged_path: &Path,
) -> ApplicationRuntimeResult<TrackRelativePath> {
    match management_mode {
        LibraryManagementMode::ReferenceFilesInPlace => {
            side_by_side_destination(library_root, store, track, staged_path)
        }
        LibraryManagementMode::CopyAddedFilesIntoLibrary => {
            managed_destination(library_root, store, track, staged_path)
        }
    }
}

fn is_free(
    library_root: &Path,
    store: &dyn LibraryStore,
    relative: &TrackRelativePath,
) -> ApplicationRuntimeResult<bool> {
    let holder = store
        .track_id_at(relative)
        .map_err(|_| ApplicationRuntimeError::LibraryStoreFailed)?;
    Ok(holder.is_none() && !relative.resolve(library_root).exists())
}

fn side_by_side_destination(
    library_root: &Path,
    store: &dyn LibraryStore,
    track: &Track,
    staged_path: &Path,
) -> ApplicationRuntimeResult<TrackRelativePath> {
    let parent = track
        .location
        .relative_path
        .as_path()
        .parent()
        .unwrap_or_else(|| Path::new(""));
    let stem = track
        .location
        .relative_path
        .as_path()
        .file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or(ApplicationRuntimeError::YoutubeAudioReplacementFailed)?;
    let extension = staged_path
        .extension()
        .and_then(|extension| extension.to_str())
        .ok_or(ApplicationRuntimeError::YoutubeAudioReplacementFailed)?;
    for suffix in std::iter::once(String::new()).chain((2..10_000).map(|n| format!(" {n}"))) {
        let relative =
            TrackRelativePath::new(parent.join(format!("{stem} (YouTube){suffix}.{extension}")))
                .ok_or(ApplicationRuntimeError::YoutubeAudioReplacementFailed)?;
        if is_free(library_root, store, &relative)? {
            return Ok(relative);
        }
    }
    Err(ApplicationRuntimeError::YoutubeAudioReplacementFailed)
}

fn managed_destination(
    library_root: &Path,
    store: &dyn LibraryStore,
    track: &Track,
    staged_path: &Path,
) -> ApplicationRuntimeResult<TrackRelativePath> {
    let candidates = ManagedTrackPathPlanner::default()
        .candidates(ManagedTrackPathInput {
            metadata: &track.metadata,
            source_path: staged_path,
        })
        .map_err(|_| ApplicationRuntimeError::YoutubeAudioReplacementFailed)?;
    for candidate in candidates {
        let plan = candidate.map_err(|_| ApplicationRuntimeError::YoutubeAudioReplacementFailed)?;
        if is_free(library_root, store, &plan.relative_path)? {
            return Ok(plan.relative_path);
        }
    }
    Err(ApplicationRuntimeError::YoutubeAudioReplacementFailed)
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use sustain_domain::{PlayStatistics, Rating, TrackMetadata};

    use super::*;

    #[test]
    fn eligibility_requires_present_track_at_or_below_threshold() {
        let mut track = sample_track();
        assert!(track_is_eligible(&track));

        track.metadata.bitrate_kbps = Some(MAX_YOUTUBE_REPLACEMENT_SOURCE_BITRATE_KBPS + 1);
        assert!(!track_is_eligible(&track));

        track.metadata.bitrate_kbps = None;
        assert!(!track_is_eligible(&track));

        track.metadata.bitrate_kbps = Some(96);
        track.metadata.duration = Some(MAX_YOUTUBE_REPLACEMENT_DURATION + Duration::from_secs(1));
        assert!(!track_is_eligible(&track));

        track.metadata.duration = Some(Duration::from_secs(180));
        track.location = TrackLocation::missing(relative_path("old.mp3"));
        assert!(!track_is_eligible(&track));
    }

    #[test]
    fn downloaded_audio_must_match_duration_and_not_reduce_quality() {
        let track = sample_track();
        let mut downloaded = TrackMetadata {
            duration: Some(Duration::from_secs(182)),
            bitrate_kbps: Some(128),
            ..TrackMetadata::default()
        };
        assert_eq!(validate_downloaded_audio(&track, &downloaded), Ok(()));

        downloaded.duration = Some(Duration::from_secs(183));
        assert_eq!(
            validate_downloaded_audio(&track, &downloaded),
            Err(ApplicationRuntimeError::YoutubeAudioReplacementFailed)
        );

        downloaded.duration = Some(Duration::from_secs(180));
        downloaded.bitrate_kbps = Some(95);
        assert_eq!(
            validate_downloaded_audio(&track, &downloaded),
            Err(ApplicationRuntimeError::YoutubeAudioReplacementFailed)
        );

        downloaded.duration = Some(MAX_YOUTUBE_REPLACEMENT_DURATION + Duration::from_secs(1));
        downloaded.bitrate_kbps = Some(128);
        assert_eq!(
            validate_downloaded_audio(&track, &downloaded),
            Err(ApplicationRuntimeError::YoutubeAudioReplacementFailed)
        );
    }

    #[test]
    fn reference_mode_publishes_side_by_side_using_downloaded_extension() {
        let root = tempfile::tempdir().expect("tempdir");
        let track = sample_track();
        let store = sustain_library_store::SqliteLibraryStore::open_in_memory().expect("store");
        store.save_track(track.clone()).expect("save track");
        fs::write(root.path().join("old (YouTube).opus"), b"occupied").expect("write collision");

        let relative =
            side_by_side_destination(root.path(), &store, &track, Path::new("/staged/audio.opus"))
                .expect("destination");

        assert_eq!(relative.as_path(), Path::new("old (YouTube) 2.opus"));
    }

    #[test]
    fn an_analysed_tempo_the_download_does_not_carry_still_verifies() {
        use sustain_domain::{Bpm, KeyOrigin, MusicalKey};
        use sustain_metadata::LoftyMetadataService;

        // Four 128 kbps MPEG-1 Layer III frames: a real, if short, MP3.
        let mut frame = vec![0xFF, 0xFB, 0x90, 0x00];
        frame.resize(417, 0);
        let root = tempfile::tempdir().expect("library root");
        fs::write(root.path().join("old.mp3"), frame.repeat(4)).expect("write original");
        let staging = tempfile::tempdir().expect("staging directory");
        let staged_path = staging.path().join("audio.mp3");
        fs::write(&staged_path, frame.repeat(4)).expect("write download");

        // The library holds a measured tempo and key; the download has no
        // analysis tags, and the mirror leaves measured values off it.
        let mut track = sample_track();
        track.metadata.duration = Some(Duration::ZERO);
        track.metadata.title = Some("Kept".to_owned());
        track.metadata.bpm = Bpm::from_whole(120);
        track.metadata.bpm_set_by_user = false;
        track.metadata.key = Some(MusicalKey::CMajor);
        track.metadata.key_origin = KeyOrigin::Measured;
        let store = sustain_library_store::SqliteLibraryStore::open_in_memory().expect("store");
        store.save_track(track.clone()).expect("save track");

        replace_track_audio_from_youtube(
            root.path(),
            LibraryManagementMode::ReferenceFilesInPlace,
            &store,
            &LoftyMetadataService,
            track.id,
            StagedYoutubeAudio {
                _directory: staging,
                path: staged_path,
                local_file: false,
            },
            // Keep the test's files out of every real trash.
            |_original, _capability| Ok(()),
        )
        .expect("a correctly mirrored download verifies");

        let replaced = store
            .track(track.id)
            .expect("load track")
            .expect("track exists");
        assert_eq!(replaced.metadata.bpm, Bpm::from_whole(120));
        assert_eq!(replaced.metadata.title.as_deref(), Some("Kept"));
    }

    /// Sustain300e: "Reemplazar archivo…" conserva la pista (id, reproducciones,
    /// estrellas), borra el archivo viejo y deja el nuevo con el nombre del viejo.
    #[test]
    fn un_archivo_elegido_reemplaza_y_conserva_la_pista() {
        use sustain_metadata::LoftyMetadataService;

        let mut frame = vec![0xFF, 0xFB, 0x90, 0x00];
        frame.resize(417, 0);
        let root = tempfile::tempdir().expect("biblioteca");
        fs::write(root.path().join("old.mp3"), frame.repeat(4)).expect("original");
        let staging = tempfile::tempdir().expect("preparado");
        let staged_path = staging.path().join("audio.mp3");
        let mut nuevo = frame.repeat(4);
        nuevo[100] = 7; // otro contenido
        fs::write(&staged_path, &nuevo).expect("nuevo");

        let mut track = sample_track();
        track.metadata.duration = Some(Duration::ZERO);
        track.metadata.bitrate_kbps = Some(320); // no aplica el límite de YouTube
        track.rating = Rating::new(4).expect("estrellas");
        track.statistics.play_count = 37;
        track.metadata.comments = Some(format!("Sustain300e: {PROVISIONAL_MARK}"));
        let store = sustain_library_store::SqliteLibraryStore::open_in_memory().expect("store");
        store.save_track(track.clone()).expect("pista");

        let outcome = replace_track_audio_from_youtube(
            root.path(),
            LibraryManagementMode::ReferenceFilesInPlace,
            &store,
            &LoftyMetadataService,
            track.id,
            StagedYoutubeAudio {
                _directory: staging,
                path: staged_path,
                local_file: true,
            },
            |path, _capability| fs::remove_file(path),
        )
        .expect("reemplaza");
        assert!(!outcome.original_retained);

        let replaced = store.track(track.id).expect("lee").expect("existe");
        assert_eq!(
            replaced.location.relative_path.as_path(),
            Path::new("old.mp3")
        );
        assert_eq!(replaced.statistics.play_count, 37);
        assert_eq!(replaced.rating.stars(), 4);
        assert_eq!(replaced.metadata.comments, None, "sale de Provisionales");
        // El audio nuevo, con las etiquetas de la biblioteca copiadas delante.
        let publicado = fs::read(root.path().join("old.mp3")).expect("archivo");
        assert!(publicado.ends_with(&nuevo));
        let restos: Vec<_> = fs::read_dir(root.path())
            .expect("carpeta")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name())
            .filter(|name| name != ".sustain-youtube-replacement.journal")
            .collect();
        assert_eq!(restos.len(), 1, "solo queda el archivo nuevo: {restos:?}");
    }

    #[test]
    fn otra_duracion_no_reemplaza() {
        use sustain_metadata::LoftyMetadataService;

        let mut frame = vec![0xFF, 0xFB, 0x90, 0x00];
        frame.resize(417, 0);
        let root = tempfile::tempdir().expect("biblioteca");
        fs::write(root.path().join("old.mp3"), frame.repeat(4)).expect("original");
        let staging = tempfile::tempdir().expect("preparado");
        let staged_path = staging.path().join("audio.mp3");
        fs::write(&staged_path, frame.repeat(4)).expect("nuevo");
        let track = sample_track(); // 180 s; el archivo dura una fracción de segundo
        let store = sustain_library_store::SqliteLibraryStore::open_in_memory().expect("store");
        store.save_track(track.clone()).expect("pista");

        let error = replace_track_audio_from_youtube(
            root.path(),
            LibraryManagementMode::ReferenceFilesInPlace,
            &store,
            &LoftyMetadataService,
            track.id,
            StagedYoutubeAudio {
                _directory: staging,
                path: staged_path,
                local_file: true,
            },
            |path, _capability| fs::remove_file(path),
        )
        .expect_err("no reemplaza");
        assert_eq!(error, ApplicationRuntimeError::ReplacementDurationMismatch);
        assert!(root.path().join("old.mp3").exists(), "el original sigue");
    }

    fn sample_track() -> Track {
        Track {
            id: sustain_domain::TrackId::new(1).expect("track id"),
            location: TrackLocation::available(relative_path("old.mp3")),
            metadata: TrackMetadata {
                duration: Some(Duration::from_secs(180)),
                bitrate_kbps: Some(96),
                ..TrackMetadata::default()
            },
            rating: Rating::unrated(),
            statistics: PlayStatistics::default(),
            file_size_bytes: Some(1),
            has_embedded_artwork: Some(false),
            checked: true,
            file_modified_at: Some(SystemTime::UNIX_EPOCH),
        }
    }

    fn relative_path(path: &str) -> TrackRelativePath {
        TrackRelativePath::new(path).expect("relative path")
    }
}
