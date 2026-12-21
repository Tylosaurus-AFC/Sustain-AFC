// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Runtime glue for device sync (issues #23 / #24).
//!
//! The durable format crates ([`sustain_device_sync`] and the
//! `sustain-pioneer` crate it builds on) do the work; this module
//! connects them to the runtime's state: it
//! discovers connected devices, resolves a device's saved playlist
//! selection (smart playlists re-evaluated every time) into the engine's
//! neutral inputs, drives the background sync scheduler, and reports
//! progress through the [`crate::NotificationCenter`].

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use sustain_device_mtp::MtpTransport;
use sustain_device_sync::{
    ConnectedDevice, DeviceCapacity, DeviceRoot, DeviceTarget, DeviceTransport, JournalError,
    ManifestJournal, PioneerTrackAnalysis, PreparedAssets, PreparedSyncRequest, SourceSnapshot,
    SyncFailure, SyncInputPlaylist, SyncInputTrack, SyncOutcome, SyncProgress, SyncRequest,
    SyncStage, engine, resolve_source_fingerprint, source_file_stat,
};
use sustain_domain::{
    CatalogueRecord, Clock, DeviceAlbumSelection, DeviceLayout, DeviceRelativePath,
    DeviceSyncOptions, DeviceVideoSyncMode, FilesPerFolderCap, FrozenClock, MediaType, Playlist,
    PlaylistItem, SmartPlaylist, SyncDevice, SyncDeviceId, SyncManifestEntry, Track, TrackId,
};
use sustain_i18n::{gettext, tr_format};
use sustain_library_store::{AnalysisCapabilities, LibraryStore};
use sustain_metadata::MetadataService;

use crate::device_plan_scheduler::{
    DeviceMountIdentity, DevicePlanGeneration, DevicePlanResult, DevicePlanSnapshot,
};
use crate::device_sync_scheduler::{DeviceSyncEvent, DeviceSyncFailure, DeviceSyncStartOutcome};
use crate::{
    AnalysisRunRequest, ApplicationRuntime, ApplicationRuntimeError, ApplicationRuntimeResult,
    CollationKey, NotificationCategory, NotificationSeverity, notifications, track_album_selection,
    track_artist_name,
};

/// Per-device analysis coverage for the ticked playlists/artists, shown in
/// the Pioneer export panel. `analyzable` is how many tracks an analysis run
/// would still touch (distinguishes "not yet attempted" from "attempted,
/// no confident result": a track counted in `missing_bpm` but not in
/// `analyzable` was already attempted and produced nothing).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DeviceAnalysisReadiness {
    pub total: usize,
    pub missing_bpm: usize,
    pub missing_key: usize,
    pub missing_waveform: usize,
    /// Tracks that will reach the player without a beat grid: none was
    /// measured, or the library's BPM no longer agrees with it.
    pub missing_beat_grid: usize,
    pub analyzable: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DeviceSyncPlanState {
    Pending,
    Ready(DevicePlanSnapshot),
    Unavailable,
}

/// Sustain300e: estado de sincronización para la pantalla LCD superior (en curso o terminado, como iTunes).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DeviceSyncDisplay {
    Syncing {
        label: String,
        is_ipod: bool,
        progress: Option<SyncProgress>,
    },
    Completed {
        label: String,
        is_ipod: bool,
        cancelled: bool,
        failed: Option<String>,
        summary: String,
    },
}

/// The outcome of one asynchronous MTP discovery probe, sent from the
/// worker thread back to the runtime. `generation` lets the runtime drop a
/// result that a newer refresh has already superseded.
#[derive(Debug)]
pub struct MtpDiscoveryResult {
    generation: u64,
    devices: Vec<ConnectedDevice>,
}

pub(crate) struct DevicePlanCache {
    generation: DevicePlanGeneration,
    mount: DeviceMountIdentity,
    state: DeviceSyncPlanState,
}

impl ApplicationRuntime {
    /// Sustain300e: permiso persistente explícito; conectarlo nunca autoriza escribir.
    pub fn ipod_writes_allowed(&self) -> bool {
        self.settings.safety.allow_ipod_writes
            || std::env::var_os("SUSTAIN300E_PERMITIR_ESCRIBIR_IPOD").is_some_and(|v| v == "1")
    }

    pub fn set_ipod_writes_allowed(&mut self, allowed: bool) -> ApplicationRuntimeResult<()> {
        self.settings.safety.allow_ipod_writes = allowed;
        self.persist_settings_with_visible_failure()?;
        self.invalidate_device_sync_plan();
        Ok(())
    }
    /// Enumerate currently-connected devices, resolved against the saved
    /// device configuration: block-mounted drives probed inline (cheap,
    /// reads `/proc/mounts`) followed by the cached Android-over-MTP
    /// devices. The MTP probe is slow, so it never runs here — it is
    /// refreshed asynchronously by [`Self::refresh_mtp_devices`] and its
    /// result merged in from the cache. Call lazily (never during the
    /// cold-start window).
    pub fn connected_devices(&self) -> Vec<ConnectedDevice> {
        let known = self.known_sync_devices();
        let mut devices = sustain_device_sync::discover(&known);
        devices.extend(self.mtp_devices.iter().cloned());
        devices
    }

    /// The saved device configuration, used to recognise connected devices.
    fn known_sync_devices(&self) -> Vec<SyncDevice> {
        self.library_store
            .as_ref()
            .and_then(|store| store.sync_devices().ok())
            .unwrap_or_default()
    }

    /// Refresh the cache of connected Android-over-MTP devices.
    ///
    /// Cheap on the main thread: it reads gio's volume monitor for
    /// candidate volumes (no device I/O) and hands the slow per-candidate
    /// storage + identity-marker probe to a one-shot worker thread. The
    /// worker's result arrives on [`Self::mtp_discovery_receiver`] and is
    /// applied by [`Self::apply_mtp_discovery`]; until then the previous
    /// cache stays in effect. When no candidate is present (the phone was
    /// unplugged) the cache is cleared synchronously so the device list
    /// updates immediately, with no worker spawned.
    pub fn refresh_mtp_devices(&mut self) {
        self.mtp_discovery_generation = self
            .mtp_discovery_generation
            .checked_add(1)
            .expect("mtp-discovery generation space exhausted");
        let generation = self.mtp_discovery_generation;

        let candidates = sustain_device_mtp::candidates();
        if candidates.is_empty() {
            self.mtp_devices.clear();
            return;
        }

        let known = self.known_sync_devices();
        let sink = self.mtp_discovery_sink.clone();
        // A one-shot detached worker: gio objects are `!Send`, so the probe
        // reconstructs them on this thread from the plain candidate data and
        // never shares them with the main loop. The closure captures only
        // owned, `Send` data (candidates, known config, the channel sender),
        // so it is safe to outlive this call. Spawn failure (resource
        // exhaustion) simply leaves the existing cache in place.
        let spawn = std::thread::Builder::new()
            .name("sustain-mtp-discovery".to_owned())
            .spawn(move || {
                let devices = candidates
                    .iter()
                    .filter_map(|candidate| sustain_device_mtp::resolve(candidate, &known))
                    .collect();
                // The receiver lives as long as the runtime; a send error
                // only means the app is shutting down, so dropping the
                // result is the right thing to do.
                let _ = sink.send_blocking(MtpDiscoveryResult {
                    generation,
                    devices,
                });
            });
        if let Err(error) = spawn {
            self.push_ephemeral_notification(
                NotificationCategory::DeviceSync,
                NotificationSeverity::Error,
                tr_format!(
                    gettext("Could not scan for Android devices: {error}"),
                    error = error
                ),
            );
        }
    }

    /// The channel the UI shell drains on idle, feeding each MTP discovery
    /// result back into [`Self::apply_mtp_discovery`].
    pub fn mtp_discovery_receiver(&self) -> async_channel::Receiver<MtpDiscoveryResult> {
        self.mtp_discovery_source.clone()
    }

    /// Apply an MTP discovery result from the worker. Stale results (from a
    /// probe a newer refresh has superseded) are dropped. Returns `true`
    /// when the cache changed and the device list should be re-rendered.
    pub fn apply_mtp_discovery(&mut self, result: MtpDiscoveryResult) -> bool {
        if result.generation != self.mtp_discovery_generation {
            return false;
        }
        if self.mtp_devices == result.devices {
            return false;
        }
        self.mtp_devices = result.devices;
        true
    }

    /// The saved configuration for a device, if Sustain has it.
    pub fn device_config(&self, id: &SyncDeviceId) -> Option<SyncDevice> {
        self.library_store
            .as_ref()
            .and_then(|store| store.sync_device(id).ok().flatten())
    }

    /// The saved ticked-playlist selection for a device.
    pub fn device_selection(&self, id: &SyncDeviceId) -> Vec<PlaylistItem> {
        self.library_store
            .as_ref()
            .and_then(|store| store.device_selection(id).ok())
            .unwrap_or_default()
    }

    /// The saved ticked-artist selection for a device.
    pub fn device_artist_selection(&self, id: &SyncDeviceId) -> Vec<String> {
        self.library_store
            .as_ref()
            .and_then(|store| store.device_artist_selection(id).ok())
            .unwrap_or_default()
    }

    /// Sustain300e: si el dispositivo se administra manualmente (arrastrando canciones/listas).
    pub fn device_manual_manage(&self, id: &SyncDeviceId) -> bool {
        self.settings
            .ui
            .device_manual_manage
            .get(id.as_str())
            .copied()
            .unwrap_or(false)
    }

    /// Sustain300e: canciones seleccionadas manualmente para este dispositivo.
    pub fn device_manual_track_ids(&self, id: &SyncDeviceId) -> Vec<TrackId> {
        self.settings
            .ui
            .device_manual_tracks
            .get(id.as_str())
            .map(|ids| ids.iter().filter_map(|&raw| TrackId::new(raw)).collect())
            .unwrap_or_default()
    }

    /// Sustain300e: activa o desactiva la administración manual del dispositivo y guarda la preferencia.
    pub fn set_device_manual_manage(&mut self, id: &SyncDeviceId, enabled: bool) {
        // Sustain300e (Claude): como iTunes, al pasar a manual se conserva lo que el iPod ya lleva: la lista manual
        // empieza con la selección automática actual. Si empezara vacía o incompleta, la siguiente sincronización
        // quitaría del iPod todo lo demás.
        let seed: Vec<i64> = if enabled
            && !self.device_manual_manage(id)
            && self.device_manual_track_ids(id).is_empty()
        {
            self.device_selected_tracks(id)
                .iter()
                .map(|track| track.id.get())
                .collect()
        } else {
            Vec::new()
        };
        let mut ui = self.settings.ui.clone();
        if !seed.is_empty() {
            ui.device_manual_tracks.insert(id.as_str().to_owned(), seed);
        }
        if enabled {
            ui.device_manual_manage.insert(id.as_str().to_owned(), true);
        } else {
            ui.device_manual_manage.remove(id.as_str());
        }
        let _ = self.save_ui_settings(ui);
        self.invalidate_device_sync_plan();
    }

    /// Sustain300e: añade canciones (sin duplicados) a la selección manual del dispositivo.
    /// Devuelve cuántas canciones nuevas se agregaron.
    pub fn add_device_manual_tracks(&mut self, id: &SyncDeviceId, track_ids: &[TrackId]) -> usize {
        let mut ui = self.settings.ui.clone();
        let entry = ui
            .device_manual_tracks
            .entry(id.as_str().to_owned())
            .or_default();
        let mut added = 0usize;
        for &tid in track_ids {
            let raw = tid.get();
            if !entry.contains(&raw) {
                entry.push(raw);
                added += 1;
            }
        }
        if added > 0 {
            let _ = self.save_ui_settings(ui);
            self.invalidate_device_sync_plan();
        }
        added
    }

    /// Sustain300e: quita una canción de la selección manual del dispositivo (nunca de la biblioteca).
    pub fn remove_device_manual_track(&mut self, id: &SyncDeviceId, track_id: TrackId) -> bool {
        let mut ui = self.settings.ui.clone();
        let removed = if let Some(entry) = ui.device_manual_tracks.get_mut(id.as_str()) {
            let before = entry.len();
            entry.retain(|&raw| raw != track_id.get());
            entry.len() != before
        } else {
            false
        };
        if removed {
            let _ = self.save_ui_settings(ui);
            self.invalidate_device_sync_plan();
        }
        removed
    }

    /// Sustain300e: opciones detalladas por dispositivo (Música, Podcasts, Películas, Fotos).
    pub fn device_sync_options(&self, id: &SyncDeviceId) -> DeviceSyncOptions {
        self.settings
            .ui
            .device_sync_options
            .get(id.as_str())
            .cloned()
            .unwrap_or_default()
    }

    /// Sustain300e: actualiza y persiste las opciones detalladas de un dispositivo.
    pub fn update_device_sync_options(
        &mut self,
        id: &SyncDeviceId,
        update: impl FnOnce(&mut DeviceSyncOptions),
    ) -> ApplicationRuntimeResult<()> {
        let mut ui = self.settings.ui.clone();
        let entry = ui
            .device_sync_options
            .entry(id.as_str().to_owned())
            .or_default();
        update(entry);
        self.save_ui_settings(ui)?;
        self.invalidate_device_sync_plan();
        Ok(())
    }

    /// Sustain300e: rellena automáticamente la lista manual del dispositivo desde `source`
    /// (`None` = toda la biblioteca musical) ordenando por valoración descendente sin rebasar `capacity_bytes`.
    pub fn autofill_device_manual_tracks(
        &mut self,
        id: &SyncDeviceId,
        source: Option<PlaylistItem>,
        capacity_bytes: Option<u64>,
    ) -> usize {
        let non_music = self.non_music_track_ids(true);
        let checked_only = self.device_config(id).is_some_and(|d| d.checked_only);
        let compact_kbps = self
            .settings
            .ui
            .device_convert_kbps
            .get(id.as_str())
            .copied();
        let existing_ids = self.device_manual_track_ids(id);
        let existing: HashSet<TrackId> = existing_ids.iter().copied().collect();

        let used_bytes: u64 = existing_ids
            .iter()
            .filter_map(|tid| self.library_track(*tid))
            .map(|track| {
                let raw = track.file_size_bytes.unwrap_or(0);
                estimate_track_device_bytes(track, raw, compact_kbps)
            })
            .sum();

        let mut remaining = capacity_bytes.map(|cap| {
            let reserve = if cap >= 1_000_000_000 {
                (cap / 20).max(64 * 1024 * 1024)
            } else {
                cap / 10
            };
            cap.saturating_sub(reserve).saturating_sub(used_bytes)
        });

        let candidate_ids: Vec<TrackId> = match source {
            Some(item) => self.playlist_item_track_ids(item).unwrap_or_default(),
            None => self.library_tracks.iter().map(|t| t.id).collect(),
        };
        let mut candidates: Vec<&Track> = candidate_ids
            .into_iter()
            .filter(|tid| !existing.contains(tid) && !non_music.contains(tid))
            .filter_map(|tid| self.library_track(tid))
            .filter(|track| !checked_only || track.checked)
            .filter(|track| !track.location.is_missing())
            .collect();
        candidates.sort_by(|a, b| {
            b.rating
                .stars()
                .cmp(&a.rating.stars())
                .then_with(|| a.id.cmp(&b.id))
        });

        let mut to_add = Vec::new();
        for track in candidates {
            let est = estimate_track_device_bytes(
                track,
                track.file_size_bytes.unwrap_or(0),
                compact_kbps,
            );
            if let Some(budget) = remaining.as_mut() {
                if est > *budget {
                    continue;
                }
                *budget = budget.saturating_sub(est);
            }
            to_add.push(track.id);
        }
        self.add_device_manual_tracks(id, &to_add)
    }

    fn non_music_track_ids(&self, include_music_videos: bool) -> HashSet<TrackId> {
        let mut excluded = HashSet::new();
        for media_type in [
            MediaType::Movie,
            MediaType::TvShow,
            MediaType::HomeVideo,
            MediaType::VoiceMemo,
        ] {
            excluded.extend(self.tracks_by_media_type(media_type));
        }
        if !include_music_videos {
            excluded.extend(self.tracks_by_media_type(MediaType::MusicVideo));
        }
        excluded
    }

    /// The deduplicated set of library tracks the device's ticked
    /// playlists and artists resolve to, in first-seen order — a track in
    /// several selected sources counts once. Smart playlists and artist
    /// names are evaluated live. Drives the status-bar track/duration/size
    /// summary while the device view is shown.
    pub fn device_selected_tracks(&self, id: &SyncDeviceId) -> Vec<Track> {
        if self.device_manual_manage(id) {
            return self
                .device_manual_track_ids(id)
                .into_iter()
                .filter_map(|tid| self.library_track(tid).cloned())
                .collect();
        }
        let tracks: Vec<Track> = self
            .device_selection_track_ids(id)
            .into_iter()
            .filter_map(|tid| self.library_track(tid).cloned())
            .collect();
        if self
            .device_config(id)
            .is_some_and(|device| device.checked_only)
        {
            return tracks.into_iter().filter(|track| track.checked).collect();
        }
        tracks
    }

    /// True while a device sync is running on the background worker.
    pub fn device_sync_in_progress(&self) -> bool {
        self.device_sync_scheduler.is_syncing()
            || self
                .ipod_info_worker
                .as_ref()
                .is_some_and(|(_, worker)| !worker.is_finished())
    }

    /// Sustain300e: exclusión entre escritura y expulsión asíncrona de GIO.
    pub fn begin_device_eject(&mut self) -> bool {
        if self.device_sync_in_progress() || self.device_ejecting {
            return false;
        }
        self.device_ejecting = true;
        true
    }

    pub fn finish_device_eject(&mut self) {
        self.device_ejecting = false;
    }

    /// Sustain300e: inicia Info fuera de GTK y comparte la exclusión con música y expulsión.
    pub fn start_ipod_info_sync(
        &mut self,
        id: SyncDeviceId,
        root: PathBuf,
        config: sustain_device_sync::IpodInfoSyncConfig,
    ) -> std::io::Result<
        async_channel::Receiver<std::io::Result<sustain_device_sync::IpodInfoOutcome>>,
    > {
        if !self.ipod_writes_allowed() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                gettext("Enable iPod writing in the device summary before making changes."),
            ));
        }
        if self.device_sync_in_progress() || self.device_ejecting {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                gettext("A device sync or eject is already running."),
            ));
        }
        let known = self.known_sync_devices();
        let worker_id = id.clone();
        let store = self.library_store.clone();
        let library = self.settings.library.path.clone();
        let (sender, receiver) = async_channel::bounded(1);
        let worker = std::thread::Builder::new()
            .name("sustain-ipod-info".into())
            .spawn(move || {
                // Sustain300e: verificar el montaje fuera de GTK; la pestaña puede ser antigua.
                let connected = sustain_device_sync::discover(&known).iter().any(|device| {
                    device.id == worker_id
                        && matches!(&device.target, DeviceTarget::Filesystem { mount_path } if mount_path == &root)
                });
                let result = if connected {
                    let in_library = store.as_ref().map_or_else(Default::default, |store| {
                        crate::ipod_backup::music_in_library(store.as_ref(), &worker_id, library.as_deref())
                    });
                    crate::ipod_backup::complete_backup(
                        &root, &sustain_domain::identity::auxiliary_data_dir().join("ipod-backups"), &in_library, &|| false,
                    ).and_then(|_| sustain_device_sync::sync_ipod_info(&root, &config))
                } else {
                    Err(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        gettext("That device is no longer connected."),
                    ))
                };
                let _ = sender.send_blocking(result);
            })?;
        self.ipod_info_worker = Some((id, worker));
        Ok(receiver)
    }

    /// The device a running sync is writing to, if one runs.
    pub fn syncing_device(&self) -> Option<&SyncDeviceId> {
        if let Some((id, worker)) = &self.ipod_info_worker
            && !worker.is_finished()
        {
            return Some(id);
        }
        self.syncing_device.as_ref()
    }

    /// Sustain300e: estado actual de la sincronización para la pantalla LCD superior
    /// (`Syncing` mientras corre, `Completed` al terminar hasta que se descarta).
    pub fn device_sync_display(&self) -> Option<DeviceSyncDisplay> {
        self.device_sync_display.clone()
    }

    /// Sustain300e: cierra el aviso de sincronización terminada en el LCD (botón ⓧ o temporizador).
    pub fn dismiss_device_sync_display(&mut self) {
        if matches!(
            self.device_sync_display,
            Some(DeviceSyncDisplay::Completed { .. })
        ) {
            self.device_sync_display = None;
        }
    }

    /// Sustain300e: si ya se pidió cancelar la sincronización en curso.
    pub fn device_sync_cancelling(&self) -> bool {
        self.background_task_cancellation_requested()
    }

    pub fn request_device_sync_cancellation(&self) {
        self.device_sync_scheduler.request_cancellation();
        self.notify_notification_observer();
    }

    /// Cancel and join an in-flight sync before runtime teardown returns.
    pub fn shutdown_device_sync_scheduler(&mut self) {
        if let Some((_, worker)) = self.ipod_info_worker.take() {
            let _ = worker.join();
        }
        if let Some(id) = self.device_sync_notification_id.take() {
            self.dismiss_notification(id);
        }
        self.syncing_device = None;
        self.device_sync_scheduler.shutdown();
    }

    /// Event channel the UI shell drains on idle, feeding each event back
    /// into [`Self::apply_device_sync_event`].
    pub fn device_sync_event_receiver(&self) -> async_channel::Receiver<DeviceSyncEvent> {
        self.device_sync_scheduler.event_receiver()
    }

    pub fn device_plan_result_receiver(&self) -> async_channel::Receiver<DevicePlanResult> {
        self.device_plan_scheduler.result_receiver()
    }

    pub fn shutdown_device_plan_scheduler(&mut self) {
        self.device_plan_scheduler.shutdown();
        self.device_plan_cache = None;
    }

    /// Ensure a saved-config row exists for a connected device, creating
    /// one with sensible defaults (and refreshing its volume id) if not.
    /// The UI calls this when a device panel opens, so subsequent
    /// configuration commands have a row to update.
    pub fn ensure_device_config(
        &self,
        connected: &ConnectedDevice,
    ) -> ApplicationRuntimeResult<SyncDevice> {
        let store = self
            .library_store
            .as_ref()
            .ok_or(ApplicationRuntimeError::LibraryStoreFailed)?;
        if let Some(mut existing) = store
            .sync_device(&connected.id)
            .map_err(|_| ApplicationRuntimeError::LibraryStoreFailed)?
        {
            let mut changed = false;
            // Keep the volume id fresh for marker-loss fallback recognition.
            if existing.volume_id != connected.volume_id && connected.volume_id.is_some() {
                existing.volume_id = connected.volume_id.clone();
                changed = true;
            }
            // A device configured before Sustain told iPods apart is stored
            // as a plain drive; a layout its kind is not offered goes back
            // to the kind's default.
            if existing.kind != connected.kind {
                existing.kind = connected.kind;
                if !DeviceLayout::offered_for(existing.kind).contains(&existing.layout) {
                    existing.layout = DeviceLayout::default_for(existing.kind);
                }
                changed = true;
            }
            if changed {
                store
                    .save_sync_device(&existing)
                    .map_err(|_| ApplicationRuntimeError::LibraryStoreFailed)?;
            }
            return Ok(existing);
        }
        let device = SyncDevice {
            checked_only: false,
            id: connected.id.clone(),
            label: connected.label.clone(),
            kind: connected.kind,
            layout: DeviceLayout::default_for(connected.kind),
            sub_path: DeviceRelativePath::new(connected.kind.default_sub_path())
                .expect("static device default sub-path is safe"),
            files_per_folder_cap: FilesPerFolderCap::Unlimited,
            volume_id: connected.volume_id.clone(),
        };
        store
            .save_sync_device(&device)
            .map_err(|_| ApplicationRuntimeError::LibraryStoreFailed)?;
        Ok(device)
    }

    // --- Configuration command handlers ---

    pub(crate) fn set_device_checked_only(
        &mut self,
        id: SyncDeviceId,
        checked_only: bool,
    ) -> ApplicationRuntimeResult<()> {
        let mut device = self.device_config_or_default(&id);
        device.checked_only = checked_only;
        self.persist_device(&device)?;
        self.invalidate_device_sync_plan();
        Ok(())
    }

    pub(crate) fn set_device_layout(
        &mut self,
        id: SyncDeviceId,
        layout: DeviceLayout,
    ) -> ApplicationRuntimeResult<()> {
        let mut device = self.device_config_or_default(&id);
        device.layout = layout;
        self.persist_device(&device)?;
        self.invalidate_device_sync_plan();
        Ok(())
    }

    pub(crate) fn set_device_sub_path(
        &mut self,
        id: SyncDeviceId,
        sub_path: DeviceRelativePath,
    ) -> ApplicationRuntimeResult<()> {
        let mut device = self.device_config_or_default(&id);
        device.sub_path = sub_path;
        self.persist_device(&device)?;
        self.invalidate_device_sync_plan();
        Ok(())
    }

    pub(crate) fn set_device_files_per_folder_cap(
        &mut self,
        id: SyncDeviceId,
        cap: FilesPerFolderCap,
    ) -> ApplicationRuntimeResult<()> {
        let mut device = self.device_config_or_default(&id);
        device.files_per_folder_cap = cap;
        self.persist_device(&device)?;
        self.invalidate_device_sync_plan();
        Ok(())
    }

    pub(crate) fn rename_device(
        &mut self,
        id: SyncDeviceId,
        label: String,
    ) -> ApplicationRuntimeResult<()> {
        // Sustain300e: un dispositivo que aún no se sincronizó no tiene config ni marca; se registra con su
        // tipo, formato e id de volumen (como al abrir su panel), así el nombre lo sigue reconociendo.
        if self.device_config(&id).is_none()
            && let Some(connected) = self
                .connected_devices()
                .into_iter()
                .find(|device| device.id == id)
        {
            self.ensure_device_config(&connected)?;
        }
        let mut device = self.device_config_or_default(&id);
        device.label = label;
        self.persist_device(&device)?;
        self.invalidate_device_sync_plan();
        Ok(())
    }

    pub(crate) fn set_device_selection(
        &mut self,
        id: SyncDeviceId,
        selection: Vec<PlaylistItem>,
    ) -> ApplicationRuntimeResult<()> {
        let store = self
            .library_store
            .as_ref()
            .ok_or(ApplicationRuntimeError::LibraryStoreFailed)?;
        store
            .save_device_selection(&id, &selection)
            .map_err(|_| ApplicationRuntimeError::LibraryStoreFailed)?;
        self.invalidate_device_sync_plan();
        Ok(())
    }

    pub(crate) fn set_device_artist_selection(
        &mut self,
        id: SyncDeviceId,
        artists: Vec<String>,
    ) -> ApplicationRuntimeResult<()> {
        let store = self
            .library_store
            .as_ref()
            .ok_or(ApplicationRuntimeError::LibraryStoreFailed)?;
        store
            .save_device_artist_selection(&id, &artists)
            .map_err(|_| ApplicationRuntimeError::LibraryStoreFailed)?;
        self.invalidate_device_sync_plan();
        Ok(())
    }

    pub(crate) fn forget_device(&mut self, id: SyncDeviceId) -> ApplicationRuntimeResult<()> {
        let store = self
            .library_store
            .as_ref()
            .ok_or(ApplicationRuntimeError::LibraryStoreFailed)?;
        store
            .delete_sync_device(&id)
            .map_err(|_| ApplicationRuntimeError::LibraryStoreFailed)?;
        self.invalidate_device_sync_plan();
        self.push_ephemeral_notification(
            NotificationCategory::DeviceSync,
            NotificationSeverity::Info,
            gettext(
                "Device forgotten. Its saved playlists, artists, and sync history were cleared.",
            ),
        );
        Ok(())
    }

    fn device_config_or_default(&self, id: &SyncDeviceId) -> SyncDevice {
        self.device_config(id).unwrap_or_else(|| SyncDevice {
            checked_only: false,
            id: id.clone(),
            label: gettext("Device"),
            kind: sustain_domain::DeviceKind::UsbDrive,
            layout: DeviceLayout::M3u,
            sub_path: DeviceRelativePath::root(),
            files_per_folder_cap: FilesPerFolderCap::Unlimited,
            volume_id: None,
        })
    }

    fn persist_device(&self, device: &SyncDevice) -> ApplicationRuntimeResult<()> {
        self.library_store
            .as_ref()
            .ok_or(ApplicationRuntimeError::LibraryStoreFailed)?
            .save_sync_device(device)
            .map_err(|_| ApplicationRuntimeError::LibraryStoreFailed)
    }

    // --- Analysis readiness (Pioneer panel) ---

    /// Analysis coverage over the tracks in a device's ticked playlists/artists.
    pub fn device_analysis_readiness(&self, id: &SyncDeviceId) -> DeviceAnalysisReadiness {
        let track_ids = self.device_selection_track_ids(id);
        let total = track_ids.len();
        let mut readiness = DeviceAnalysisReadiness {
            total,
            ..Default::default()
        };
        let beat_grids = self
            .library_store
            .as_ref()
            .and_then(|store| store.load_beat_grids(&track_ids).ok());
        for tid in &track_ids {
            if let Some(track) = self.library_track(*tid) {
                if track.metadata.bpm.is_none() {
                    readiness.missing_bpm += 1;
                }
                if track.metadata.key.is_none() {
                    readiness.missing_key += 1;
                }
                if let Some(grids) = beat_grids.as_ref()
                    && grids
                        .get(tid)
                        .and_then(|grid| grid.for_library_tempo(track.metadata.bpm))
                        .is_none()
                {
                    readiness.missing_beat_grid += 1;
                }
            }
        }
        if let Some(store) = self.library_store.as_ref() {
            let versions = sustain_analysis::ANALYZER_VERSIONS;
            let audio_only = AnalysisCapabilities {
                bpm: false,
                key: false,
                audio: true,
            };
            readiness.missing_waveform = store
                .filter_tracks_needing_analysis(&track_ids, audio_only, versions)
                .map(|v| v.len())
                .unwrap_or(0);
            readiness.analyzable = store
                .filter_tracks_needing_analysis(&track_ids, AnalysisCapabilities::all(), versions)
                .map(|v| v.len())
                .unwrap_or(0);
        }
        readiness
    }

    pub(crate) fn analyze_device_tracks(
        &mut self,
        id: SyncDeviceId,
    ) -> ApplicationRuntimeResult<()> {
        let track_ids = self.device_selection_track_ids(&id);
        if track_ids.is_empty() {
            self.push_ephemeral_notification(
                NotificationCategory::DeviceSync,
                NotificationSeverity::Info,
                gettext("This device's selection is empty."),
            );
            return Ok(());
        }
        // Reuse the shared analysis pipeline; it pushes its own
        // queued/already-complete notifications.
        self.request_tracks_analysis_run(track_ids, AnalysisRunRequest::All);
        Ok(())
    }

    // --- Plan + sync ---

    pub fn request_device_sync_plan(&mut self, connected: &ConnectedDevice) {
        let generation = self.next_device_plan_generation();
        let mount = mount_identity(connected);
        self.withdraw_device_plan_failure();
        self.device_plan_cache = Some(DevicePlanCache {
            generation,
            mount: mount.clone(),
            state: DeviceSyncPlanState::Pending,
        });

        let Some(store) = self.library_store.clone() else {
            self.fail_device_plan(generation, &mount, gettext("the library is not open"));
            return;
        };
        let manual_tracks = self
            .device_manual_manage(&mount.device_id)
            .then(|| self.device_manual_track_ids(&mount.device_id));
        let sync_options = self.device_sync_options(&mount.device_id);
        let sync_movies = self
            .settings
            .ui
            .device_sync_movies
            .get(mount.device_id.as_str())
            .copied()
            .unwrap_or(false);
        let sync_unwatched_tv_shows = self
            .settings
            .ui
            .device_sync_unwatched_tv_shows
            .get(mount.device_id.as_str())
            .copied()
            .unwrap_or(false);
        let preparation = DevicePlanPreparation {
            mount: mount.clone(),
            store,
            library_path: self.settings.library.path.clone(),
            clock: self.clock.clone(),
            export_date: sustain_device_sync::calendar_date(self.clock_unix_secs()),
            convert_kbps: self
                .settings
                .ui
                .device_convert_kbps
                .get(mount.device_id.as_str())
                .copied(),
            manual_tracks,
            sync_options,
            sync_movies,
            sync_unwatched_tv_shows,
        };
        if let Err(error) = self.device_plan_scheduler.request_plan(
            generation,
            mount.clone(),
            Box::new(move |cancelled| preparation.run(cancelled)),
        ) {
            self.fail_device_plan(generation, &mount, error);
        }
    }

    pub fn invalidate_device_sync_plan(&mut self) {
        let generation = self.next_device_plan_generation();
        self.device_plan_scheduler.cancel_before(generation);
        self.device_plan_cache = None;
        self.withdraw_device_plan_failure();
    }

    /// Take back the warning of a plan that could not be made, once that
    /// plan is dropped or another takes its place: why it failed no
    /// longer holds — the device is gone, another is planned, or what is
    /// planned for it changed — and the plan made next says for itself.
    fn withdraw_device_plan_failure(&mut self) {
        if let Some(id) = self.device_plan_failure_notification_id.take() {
            self.dismiss_notification(id);
        }
    }

    pub fn device_sync_plan_state(&self, connected: &ConnectedDevice) -> DeviceSyncPlanState {
        let mount = mount_identity(connected);
        self.device_plan_cache
            .as_ref()
            .filter(|cache| cache.mount == mount)
            .map(|cache| cache.state.clone())
            .unwrap_or(DeviceSyncPlanState::Unavailable)
    }

    pub fn apply_device_plan_result(&mut self, result: DevicePlanResult) -> bool {
        let Some(cache) = self.device_plan_cache.as_mut() else {
            return false;
        };
        if cache.generation != result.generation || cache.mount != result.mount {
            return false;
        }
        match result.result {
            Ok(snapshot) => cache.state = DeviceSyncPlanState::Ready(snapshot),
            Err(error) => self.fail_device_plan(result.generation, &result.mount, error),
        }
        true
    }

    fn next_device_plan_generation(&mut self) -> DevicePlanGeneration {
        self.next_device_plan_generation = self
            .next_device_plan_generation
            .checked_add(1)
            .expect("device-plan generation space exhausted");
        DevicePlanGeneration::new(self.next_device_plan_generation)
    }

    /// The plan of `generation` for `mount` could not be made, for
    /// `error`: if it still is the plan asked for, it is unavailable, and
    /// the user is told why. A plan is made again after each change the
    /// user makes, and each one that fails says so.
    fn fail_device_plan(
        &mut self,
        generation: DevicePlanGeneration,
        mount: &DeviceMountIdentity,
        error: String,
    ) {
        let Some(cache) = self.device_plan_cache.as_mut() else {
            return;
        };
        if cache.generation != generation || cache.mount != *mount {
            return;
        }
        cache.state = DeviceSyncPlanState::Unavailable;
        let id = self.push_ephemeral_notification(
            NotificationCategory::DeviceSyncPlanning,
            NotificationSeverity::Warning,
            tr_format!(
                gettext("Could not plan the device sync: {detail}"),
                detail = error
            ),
        );
        self.device_plan_failure_notification_id = Some(id);
    }

    pub(crate) fn start_device_sync(
        &mut self,
        id: SyncDeviceId,
        remove_stale: bool,
    ) -> ApplicationRuntimeResult<()> {
        self.ensure_library_hydrated()?;
        if self.device_sync_in_progress() || self.device_ejecting {
            self.push_ephemeral_notification(
                NotificationCategory::DeviceSync,
                NotificationSeverity::Info,
                gettext("A device sync is already running."),
            );
            return Ok(());
        }
        let Some(connected) = self.connected_devices().into_iter().find(|d| d.id == id) else {
            self.push_ephemeral_notification(
                NotificationCategory::DeviceSync,
                NotificationSeverity::Warning,
                gettext("That device is no longer connected."),
            );
            return Ok(());
        };
        let device = self.ensure_device_config(&connected)?;
        if device.layout == DeviceLayout::Ipod && !self.ipod_writes_allowed() {
            self.push_ephemeral_notification(
                NotificationCategory::DeviceSync,
                NotificationSeverity::Warning,
                gettext("Enable iPod writing in the device summary before making changes."),
            );
            return Ok(());
        }
        let manual_manage = self.device_manual_manage(&id);
        let manual_tracks = manual_manage.then(|| self.device_manual_track_ids(&id));
        let sync_options = self.device_sync_options(&id);
        let sync_movies = self
            .settings
            .ui
            .device_sync_movies
            .get(mount_identity(&connected).device_id.as_str())
            .copied()
            .unwrap_or(false);
        let sync_unwatched_tv_shows = self
            .settings
            .ui
            .device_sync_unwatched_tv_shows
            .get(mount_identity(&connected).device_id.as_str())
            .copied()
            .unwrap_or(false);
        if manual_manage {
            if manual_tracks.as_ref().is_none_or(Vec::is_empty)
                && !(device.layout == DeviceLayout::Ipod && self.podcast_sync_enabled(id.as_str()))
            {
                self.push_ephemeral_notification(
                    NotificationCategory::DeviceSync,
                    NotificationSeverity::Info,
                    gettext("Drag songs or playlists to this device to add music manually."),
                );
                return Ok(());
            }
        } else {
            let has_music = sync_options.sync_music
                && (sync_options.entire_music_library
                    || !self.device_selection(&id).is_empty()
                    || !self.device_artist_selection(&id).is_empty()
                    || !sync_options.selected_genres.is_empty()
                    || !sync_options.selected_albums.is_empty()
                    || sync_options.fill_free_space);
            let has_ipod_extras = device.layout == DeviceLayout::Ipod
                && (self.podcast_sync_enabled(id.as_str())
                    || sync_movies
                    || sync_unwatched_tv_shows);
            if !has_music && !has_ipod_extras {
                self.push_ephemeral_notification(
                    NotificationCategory::DeviceSync,
                    NotificationSeverity::Info,
                    gettext("Pick at least one playlist or artist to sync to this device."),
                );
                return Ok(());
            }
        }
        let store = self
            .library_store
            .clone()
            .ok_or(ApplicationRuntimeError::LibraryStoreFailed)?;
        let metadata_service = self
            .metadata_service
            .clone()
            .ok_or(ApplicationRuntimeError::LibraryServicesUnavailable)?;
        let convert_kbps = self
            .settings
            .ui
            .device_convert_kbps
            .get(mount_identity(&connected).device_id.as_str())
            .copied();
        let photos_folder = self
            .settings
            .ui
            .device_photos_folder
            .get(mount_identity(&connected).device_id.as_str())
            .map(PathBuf::from);
        let voiceover_enabled = self
            .settings
            .ui
            .device_voiceover_enabled
            .get(mount_identity(&connected).device_id.as_str())
            .copied()
            .unwrap_or(true);
        let voiceover_language = self
            .settings
            .ui
            .device_voiceover_language
            .get(mount_identity(&connected).device_id.as_str())
            .cloned();
        if let Ok(mut updated) = self.device_sync_updated_tracks.lock() {
            updated.clear();
        }
        let is_ipod = device.layout == DeviceLayout::Ipod;
        let preparation = DeviceSyncPreparation {
            ipod_write_authorized: self.ipod_writes_allowed(),
            convert_kbps,
            manual_tracks,
            sync_options,
            photos_folder,
            sync_movies,
            sync_unwatched_tv_shows,
            voiceover_enabled,
            voiceover_language,
            mount: mount_identity(&connected),
            store,
            metadata_service,
            library_path: self.settings.library.path.clone(),
            clock: self.clock.clone(),
            export_date: sustain_device_sync::calendar_date(self.clock_unix_secs()),
            remove_stale,
            is_ipod,
            updated_tracks: self.device_sync_updated_tracks.clone(),
        };
        match self
            .device_sync_scheduler
            .start(move |progress, cancel| preparation.run(progress, cancel))
        {
            DeviceSyncStartOutcome::Started(_) => {
                self.syncing_device = Some(id);
                self.device_sync_display = Some(DeviceSyncDisplay::Syncing {
                    label: device.label.clone(),
                    is_ipod,
                    progress: None,
                });
                let notification = self.push_persistent_notification(
                    NotificationCategory::DeviceSync,
                    NotificationSeverity::Info,
                    notifications::device_sync_running_text(&device.label),
                    true,
                );
                self.device_sync_notification_id = Some(notification);
            }
            DeviceSyncStartOutcome::AlreadyRunning => {
                self.push_ephemeral_notification(
                    NotificationCategory::DeviceSync,
                    NotificationSeverity::Info,
                    gettext("A device sync is already running."),
                );
            }
            DeviceSyncStartOutcome::SpawnFailed(detail) => {
                self.push_ephemeral_notification(
                    NotificationCategory::DeviceSync,
                    NotificationSeverity::Error,
                    tr_format!(
                        gettext("Device sync failed to start: {detail}"),
                        detail = detail
                    ),
                );
            }
        }
        Ok(())
    }

    /// Apply a sync event drained from the worker channel: update the
    /// progress notification, or on completion publish the outcome.
    pub fn apply_device_sync_event(&mut self, event: DeviceSyncEvent) {
        match event {
            // The runtime marked the device when the run was accepted;
            // the event only tells the shell to show it.
            DeviceSyncEvent::Started { .. } => {}
            DeviceSyncEvent::Progress { run_id, progress } => {
                if !self.device_sync_scheduler.is_active_run(run_id) {
                    return;
                }
                let changed = if let Some(DeviceSyncDisplay::Syncing { progress: last, .. }) =
                    self.device_sync_display.as_mut()
                {
                    let changed = *last != Some(progress);
                    *last = Some(progress);
                    changed
                } else {
                    true
                };
                if changed && let Some(id) = self.device_sync_notification_id {
                    self.update_notification_body(
                        id,
                        notifications::device_sync_progress_text(progress),
                    );
                }
            }
            DeviceSyncEvent::Finished { run_id, result } => {
                if !self.device_sync_scheduler.is_active_run(run_id) {
                    return;
                }
                if let Some(id) = self.device_sync_notification_id.take() {
                    self.dismiss_notification(id);
                }
                // Sustain300e: el CSV sobrevive al catálogo nuevo; avisar también
                // en reintentos mientras queden estadísticas sin pareja conservadas.
                if let Some(device) = self
                    .connected_devices()
                    .into_iter()
                    .find(|d| Some(&d.id) == self.syncing_device.as_ref())
                    && let DeviceTarget::Filesystem { mount_path } = device.target
                {
                    let report = mount_path
                        .join("iPod_Control/iTunes/iTunesStats.sin-pareja-sustain300e.csv");
                    if report.is_file() {
                        self.push_ephemeral_notification(
                            NotificationCategory::DeviceSync,
                            NotificationSeverity::Warning,
                            tr_format!(
                                gettext("Unmatched iPod shuffle statistics were saved in {path}."),
                                path = report.display()
                            ),
                        );
                    }
                }
                self.syncing_device = None;
                let previous = self.device_sync_display.take();
                let (label, is_ipod) = match previous {
                    Some(DeviceSyncDisplay::Syncing { label, is_ipod, .. })
                    | Some(DeviceSyncDisplay::Completed { label, is_ipod, .. }) => (label, is_ipod),
                    None => (String::new(), false),
                };
                // Sustain300e: la corrida pudo sumar a la base lo escuchado
                // en el iPod; refrescamos solo las pistas modificadas para no
                // bloquear el hilo de GTK recorriendo toda la biblioteca.
                let updated_tracks = self
                    .device_sync_updated_tracks
                    .lock()
                    .map(|mut ids| std::mem::take(&mut *ids))
                    .unwrap_or_default();
                self.refresh_statistics_from_store(&updated_tracks);
                // The run changed the device: a plan made before or during
                // it describes a drive that is no longer there.
                self.invalidate_device_sync_plan();
                match result {
                    Ok(outcome) => {
                        let summary = notifications::device_sync_outcome_text(&outcome);
                        let severity = if outcome.cancelled || !outcome.copy_failures.is_empty() {
                            NotificationSeverity::Warning
                        } else {
                            NotificationSeverity::Info
                        };
                        if !label.is_empty() {
                            self.device_sync_display = Some(DeviceSyncDisplay::Completed {
                                label,
                                is_ipod,
                                cancelled: outcome.cancelled,
                                failed: None,
                                summary: summary.clone(),
                            });
                        }
                        self.push_ephemeral_notification(
                            NotificationCategory::DeviceSync,
                            severity,
                            summary,
                        );
                    }
                    Err(failure) => {
                        let message = tr_format!(
                            gettext("Device sync failed: {detail}"),
                            detail = failure.message
                        );
                        if !label.is_empty() {
                            self.device_sync_display = Some(DeviceSyncDisplay::Completed {
                                label,
                                is_ipod,
                                cancelled: false,
                                failed: Some(failure.message.clone()),
                                summary: message.clone(),
                            });
                        }
                        self.push_ephemeral_notification(
                            NotificationCategory::DeviceSync,
                            NotificationSeverity::Error,
                            message,
                        );
                    }
                }
                self.device_sync_scheduler.acknowledge_completion(run_id);
            }
        }
    }

    /// Sustain300e: trae de la base las estadísticas y calificaciones que
    /// cambiaron fuera de la copia en memoria (lectura del iPod).
    /// Solo consulta las pistas realmente modificadas por `ipod_plays` para no
    /// bloquear el hilo principal de GTK.
    fn refresh_statistics_from_store(&mut self, updated_track_ids: &[TrackId]) {
        if updated_track_ids.is_empty() {
            return;
        }
        let Some(store) = self.library_store.clone() else {
            return;
        };
        let mut by_id: HashMap<TrackId, usize> = HashMap::with_capacity(updated_track_ids.len());
        let wanted: std::collections::HashSet<TrackId> =
            updated_track_ids.iter().copied().collect();
        for (index, track) in self.library_tracks.iter().enumerate() {
            if wanted.contains(&track.id) {
                by_id.insert(track.id, index);
            }
        }
        for &track_id in updated_track_ids {
            let Some(&index) = by_id.get(&track_id) else {
                continue;
            };
            let Ok(Some(stored)) = store.track(track_id) else {
                continue;
            };
            let current = &self.library_tracks[index];
            if stored.statistics != current.statistics || stored.rating != current.rating {
                let mut updated = current.clone();
                updated.statistics = stored.statistics;
                updated.rating = stored.rating;
                self.store_library_track(index, updated);
            }
        }
        // Sustain300e: despertar los remitentes tras leer reproducciones del iPod.
        if let Some(service) = self.lastfm() {
            service.queue_changed();
        }
        if let Some(service) = self.koito() {
            service.queue_changed();
        }
    }

    // --- Resolution helpers ---

    /// Distinct track ids across a device's ticked playlists/artists/genres/albums
    /// (or the entire music library when configured), order-preserving.
    fn device_selection_track_ids(&self, id: &SyncDeviceId) -> Vec<sustain_domain::TrackId> {
        let opts = self.device_sync_options(id);
        if !opts.sync_music {
            return Vec::new();
        }
        if opts.entire_music_library {
            let excluded = self.non_music_track_ids(opts.include_music_videos);
            return self
                .library_tracks
                .iter()
                .map(|track| track.id)
                .filter(|tid| !excluded.contains(tid))
                .collect();
        }
        let mut seen = std::collections::HashSet::new();
        let mut ids = Vec::new();
        // Sustain300e: las notas de voz nunca se sincronizan como música al iPod.
        let mut excluded: HashSet<TrackId> = self
            .tracks_by_media_type(MediaType::VoiceMemo)
            .into_iter()
            .collect();
        if !opts.include_music_videos {
            excluded.extend(self.tracks_by_media_type(MediaType::MusicVideo));
        }
        for item in self.device_selection(id) {
            let Some(track_ids) = self.playlist_item_track_ids(item) else {
                continue;
            };
            for tid in track_ids {
                if !excluded.contains(&tid) && seen.insert(tid) {
                    ids.push(tid);
                }
            }
        }
        let by_artist = ArtistTracks::of(&self.library_tracks);
        for artist in self.device_artist_selection(id) {
            for &tid in by_artist.by(&artist) {
                if !excluded.contains(&tid) && seen.insert(tid) {
                    ids.push(tid);
                }
            }
        }
        if !opts.selected_genres.is_empty() {
            let by_genre = GenreTracks::of(&self.library_tracks);
            for genre in &opts.selected_genres {
                for &tid in by_genre.by(genre) {
                    if !excluded.contains(&tid) && seen.insert(tid) {
                        ids.push(tid);
                    }
                }
            }
        }
        if !opts.selected_albums.is_empty() {
            let by_album = AlbumTracks::of(&self.library_tracks);
            for album in &opts.selected_albums {
                for &tid in by_album.by(album) {
                    if !excluded.contains(&tid) && seen.insert(tid) {
                        ids.push(tid);
                    }
                }
            }
        }
        ids
    }

    fn clock_unix_secs(&self) -> i64 {
        self.clock
            .now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }
}

fn mount_identity(connected: &ConnectedDevice) -> DeviceMountIdentity {
    DeviceMountIdentity {
        device_id: connected.id.clone(),
        target: connected.target.clone(),
        volume_id: connected.volume_id.clone(),
    }
}

/// Open the transport for a device target. Called on the sync/plan worker
/// thread, so the (thread-affine) gio MTP transport is created and used on
/// the same thread and never crosses back.
fn open_transport(target: &DeviceTarget) -> std::io::Result<Box<dyn DeviceTransport>> {
    match target {
        DeviceTarget::Filesystem { mount_path } => Ok(Box::new(DeviceRoot::open(mount_path)?)),
        DeviceTarget::Mtp(mtp) => Ok(Box::new(MtpTransport::open(mtp))),
    }
}

struct DevicePlanPreparation {
    mount: DeviceMountIdentity,
    store: Arc<dyn LibraryStore>,
    library_path: Option<PathBuf>,
    clock: Arc<dyn Clock>,
    export_date: String,
    convert_kbps: Option<u32>,
    manual_tracks: Option<Vec<TrackId>>,
    sync_options: DeviceSyncOptions,
    sync_movies: bool,
    sync_unwatched_tv_shows: bool,
}

struct DeviceSyncPreparation {
    ipod_write_authorized: bool,
    mount: DeviceMountIdentity,
    store: Arc<dyn LibraryStore>,
    metadata_service: Arc<dyn MetadataService>,
    library_path: Option<PathBuf>,
    clock: Arc<dyn Clock>,
    export_date: String,
    remove_stale: bool,
    convert_kbps: Option<u32>,
    manual_tracks: Option<Vec<TrackId>>,
    sync_options: DeviceSyncOptions,
    photos_folder: Option<PathBuf>,
    sync_movies: bool,
    sync_unwatched_tv_shows: bool,
    voiceover_enabled: bool,
    voiceover_language: Option<String>,
    is_ipod: bool,
    updated_tracks: Arc<std::sync::Mutex<Vec<TrackId>>>,
}

impl DeviceSyncPreparation {
    fn run(
        self,
        progress: &mut dyn FnMut(SyncProgress),
        cancelled: &dyn Fn() -> bool,
    ) -> Result<SyncOutcome, DeviceSyncFailure> {
        // Sustain300e: lo escuchado en el iPod entra a la base antes de que
        // el catálogo nuevo (que lo lleva) borre su Play Counts.
        if self.is_ipod
            && let DeviceTarget::Filesystem { mount_path } = &self.mount.target
        {
            progress(SyncProgress {
                stage: SyncStage::BackingUp,
                completed: 0,
                total: 0,
            });
            // Sustain300e: se respalda todo (juegos y Play Counts incluidos), salvo la
            // música que ya está en la biblioteca, antes de cualquier escritura.
            let in_library = crate::ipod_backup::music_in_library(
                self.store.as_ref(),
                &self.mount.device_id,
                self.library_path.as_deref(),
            );
            crate::ipod_backup::complete_backup(
                mount_path,
                &sustain_domain::identity::auxiliary_data_dir().join("ipod-backups"),
                &in_library,
                cancelled,
            )
            .map_err(|error| {
                DeviceSyncFailure::new(tr_format!(
                    gettext("The iPod backup failed; nothing was written: {error}"),
                    error = error,
                ))
            })?;
            let manifest = self
                .store
                .device_manifest(&self.mount.device_id)
                .map_err(|error| {
                    DeviceSyncFailure::new(tr_format!(
                        gettext("Could not read the iPod sync manifest: {error}"),
                        error = format!("{error:?}")
                    ))
                })?;
            match crate::ipod_plays::read_with_manifest(
                self.store.as_ref(),
                mount_path,
                Some(&manifest),
            ) {
                Ok(read) => {
                    if !read.updated_tracks.is_empty()
                        && let Ok(mut ids) = self.updated_tracks.lock()
                    {
                        ids.extend(read.updated_tracks.iter().copied());
                    }
                    if read.plays > 0 || read.skips > 0 || read.ratings > 0 {
                        eprintln!(
                            "Sustain300e: del iPod: {} reproducciones, {} saltos, {} calificaciones",
                            read.plays, read.skips, read.ratings
                        );
                    }
                }
                Err(error) => return Err(DeviceSyncFailure::new(error)),
            }
        }
        let capacity = if self.manual_tracks.is_none()
            && self.sync_options.fill_free_space
            && self.sync_options.sync_music
            && !self.sync_options.entire_music_library
        {
            open_transport(&self.mount.target)
                .ok()
                .and_then(|transport| transport.capacity().ok())
        } else {
            None
        };
        let mut request = match build_worker_sync_request(
            self.store.as_ref(),
            &self.mount,
            self.library_path.as_deref(),
            self.clock.as_ref(),
            self.export_date,
            self.remove_stale,
            cancelled,
            self.convert_kbps,
            self.manual_tracks.as_deref(),
            &self.sync_options,
            capacity,
        ) {
            Ok(Some(request)) => request,
            Ok(None) => return Ok(cancelled_outcome()),
            Err(error) => return Err(DeviceSyncFailure::new(error)),
        };
        request.ipod_photos_folder = self.photos_folder;
        request.ipod_write_authorized = self.ipod_write_authorized;
        request.ipod_photos_folders = if self.sync_options.photos_selected_only {
            Some(self.sync_options.selected_photo_folders.clone())
        } else {
            None
        };
        request.ipod_voiceover_enabled = self.voiceover_enabled;
        request.ipod_voiceover_language = self.voiceover_language;
        // Sustain300e: añadir películas y series según las opciones de la pestaña Películas.
        if request.device.layout == sustain_domain::DeviceLayout::Ipod
            && (self.sync_movies || self.sync_unwatched_tv_shows)
        {
            append_ipod_videos(
                self.store.as_ref(),
                self.library_path.as_deref(),
                self.sync_movies,
                self.sync_options.movies_mode,
                &self.sync_options.selected_movie_ids,
                self.sync_unwatched_tv_shows,
                self.sync_options.tv_shows_mode,
                &self.sync_options.selected_tv_shows,
                &mut request.tracks,
            )
            .map_err(DeviceSyncFailure::new)?;
        }
        if request.tracks.is_empty() && request.playlists.is_empty() {
            return Err(DeviceSyncFailure::new(
                sustain_device_sync::SyncError::Empty.to_string(),
            ));
        }
        let transport = open_transport(&self.mount.target).map_err(|error| {
            DeviceSyncFailure::new(tr_format!(
                gettext("could not open the device: {error}"),
                error = error
            ))
        })?;
        // Sustain300e: el shuffle recibe AAC (cabe más) y solo el audio de los videos.
        let compact = request.compact_kbps;
        let _cache_session = crate::ipod_transcode::CacheSession::new();
        let original_tracks = request.tracks.clone();
        let mut prepared = match prepare_sync_request(
            request,
            self.store.as_ref(),
            self.metadata_service.as_ref(),
            Some(transport.as_ref()),
            progress,
            cancelled,
            compact,
        ) {
            Ok(Some(request)) => request,
            Ok(None) => return Ok(cancelled_outcome()),
            Err(error) => return Err(DeviceSyncFailure::new(error.to_string())),
        };
        // Sustain300e: recuperar preparados desaparecidos antes de empezar las copias.
        for (index, original) in original_tracks.iter().enumerate() {
            let track = &prepared.tracks[index];
            if cancelled() {
                return Ok(cancelled_outcome());
            }
            if track.source_path != original.source_path && !track.source_path.is_file() {
                let mut recovered = track.clone();
                recovered.source_path = original.source_path.clone();
                recovered.extension = original.extension.clone();
                recovered.sample_rate_hz = original.sample_rate_hz;
                recovered.bit_depth = original.bit_depth;
                recovered.bitrate_kbps = original.bitrate_kbps;
                let conversion = if is_shuffle_transport(transport.as_ref()) {
                    let lufs = self
                        .store
                        .load_all_acoustics(sustain_analysis::ANALYZER_VERSIONS)
                        .unwrap_or_default()
                        .into_iter()
                        .find(|(id, _)| *id == recovered.track_id)
                        .map(|(_, features)| features.integrated_lufs);
                    crate::ipod_transcode::convert_for_shuffle(&mut recovered, compact, lufs)
                } else {
                    crate::ipod_transcode::convert_for_ipod(&mut recovered, compact)
                };
                match conversion
                    .and_then(|_| crate::ipod_transcode::prepare_lyrics(&mut recovered))
                    .and_then(|()| {
                        resolve_source_fingerprint(&recovered.source_path, None)
                            .map_err(|error| error.to_string())
                    }) {
                    Ok(fingerprint) => {
                        recovered.source = SourceSnapshot::resolved(fingerprint);
                        recovered.manifest_source_state = track.manifest_source_state.clone();
                        recovered.plays.sound_check = track.plays.sound_check;
                        prepared.replace_recovered_track(index, recovered);
                    }
                    Err(error) => eprintln!(
                        "Sustain300e: no se pudo recuperar {}: {error}",
                        track.source_path.display()
                    ),
                }
            }
        }
        let device_id = &self.mount.device_id;
        let mut journal = StoreManifestJournal {
            store: self.store.as_ref(),
            device_id,
        };
        let synced = engine::sync(
            transport.as_ref(),
            &prepared,
            &mut journal,
            progress,
            cancelled,
        );
        // Sustain300e: ajusta el reloj del iPod al terminar la sincronización (como iTunes).
        if self.is_ipod
            && synced.as_ref().is_ok_and(|outcome| !outcome.cancelled)
            && let DeviceTarget::Filesystem { mount_path } = &self.mount.target
        {
            crate::ipod_clock::sync(mount_path);
        }
        save_synced_manifest(self.store.as_ref(), device_id, synced)
    }
}

/// Records each change a sync makes to the device in the device's saved
/// manifest and catalogue record as it is made, so that a run the
/// process does not survive leaves the next one knowing which files are
/// already there, and which are Sustain's.
struct StoreManifestJournal<'a> {
    store: &'a dyn LibraryStore,
    device_id: &'a SyncDeviceId,
}

impl ManifestJournal for StoreManifestJournal<'_> {
    fn record(&mut self, entry: &SyncManifestEntry) -> Result<(), JournalError> {
        self.store
            .record_device_manifest_entry(self.device_id, entry)
            .map_err(JournalError::from)
    }

    fn forget(&mut self, path: &DeviceRelativePath) -> Result<(), JournalError> {
        self.store
            .forget_device_manifest_entry(self.device_id, path)
            .map_err(JournalError::from)
    }

    // Sustain300e: el commit SQLite conserva el catálogo sin forzar un checkpoint por entrada.
    fn record_catalogue(&mut self, record: &CatalogueRecord) -> Result<(), JournalError> {
        self.store
            .save_device_catalogue(self.device_id, record)
            .map_err(JournalError::from)
    }
}

/// Save the manifest, playlist files and catalogue record a sync
/// reports — however it ended, they describe what the device holds — in
/// place of what the journal pieced together.
fn save_synced_manifest(
    store: &dyn LibraryStore,
    device_id: &SyncDeviceId,
    synced: Result<SyncOutcome, Box<SyncFailure>>,
) -> Result<SyncOutcome, DeviceSyncFailure> {
    let save = |manifest: &[SyncManifestEntry],
                playlist_files: &[DeviceRelativePath],
                catalogue: &CatalogueRecord|
     -> sustain_library_store::StoreResult<()> {
        store
            .save_device_manifest(device_id, manifest)
            .and_then(|()| store.save_device_playlist_files(device_id, playlist_files))
            .and_then(|()| store.save_device_catalogue(device_id, catalogue))?;
        // Sustain300e: el commit ya conserva los datos ante desconexiones del iPod.
        // Un checkpoint ocupado por lectores no debe abortar la sincronización.
        if let Err(error) = store.flush_durable() {
            eprintln!("Sustain300e: aviso al completar el checkpoint de sincronización: {error}");
        }
        Ok(())
    };
    match synced {
        Ok(outcome) => match save(
            &outcome.manifest,
            &outcome.playlist_files,
            &outcome.catalogue,
        ) {
            Ok(()) => Ok(outcome),
            Err(error) => Err(DeviceSyncFailure::new(format!(
                "could not save the on-device manifest: {error}"
            ))),
        },
        Err(failure) => {
            let message = match failure.error {
                sustain_device_sync::SyncError::Blocked(blocker) => {
                    notifications::sync_blocker_text(blocker)
                }
                ref error => error.to_string(),
            };
            Err(DeviceSyncFailure::new(
                match save(
                    &failure.manifest,
                    &failure.playlist_files,
                    &failure.catalogue,
                ) {
                    Ok(()) => message,
                    Err(_) => format!("{message}; could not save the on-device manifest"),
                },
            ))
        }
    }
}

fn cancelled_outcome() -> SyncOutcome {
    SyncOutcome {
        cancelled: true,
        ..SyncOutcome::default()
    }
}

impl DevicePlanPreparation {
    fn run(self, cancelled: &dyn Fn() -> bool) -> Option<Result<DevicePlanSnapshot, String>> {
        if cancelled() {
            return None;
        }
        let transport = match open_transport(&self.mount.target) {
            Ok(transport) => transport,
            Err(error) => {
                return Some(Err(tr_format!(
                    gettext("could not open the device: {error}"),
                    error = error
                )));
            }
        };
        let capacity = match transport.capacity() {
            Ok(capacity) => capacity,
            Err(error) => {
                return Some(Err(tr_format!(
                    gettext("device capacity probe failed: {error}"),
                    error = error
                )));
            }
        };
        if cancelled() {
            return None;
        }
        let mut request = match build_worker_sync_request(
            self.store.as_ref(),
            &self.mount,
            self.library_path.as_deref(),
            self.clock.as_ref(),
            self.export_date,
            false,
            cancelled,
            self.convert_kbps,
            self.manual_tracks.as_deref(),
            &self.sync_options,
            Some(capacity),
        ) {
            Ok(Some(request)) => request,
            Ok(None) => return None,
            Err(error) => return Some(Err(error)),
        };
        if request.device.layout == sustain_domain::DeviceLayout::Ipod
            && (self.sync_movies || self.sync_unwatched_tv_shows)
            && let Err(error) = append_ipod_videos(
                self.store.as_ref(),
                self.library_path.as_deref(),
                self.sync_movies,
                self.sync_options.movies_mode,
                &self.sync_options.selected_movie_ids,
                self.sync_unwatched_tv_shows,
                self.sync_options.tv_shows_mode,
                &self.sync_options.selected_tv_shows,
                &mut request.tracks,
            )
        {
            return Some(Err(error));
        }
        if cancelled() {
            return None;
        }
        // Sustain300e: vista previa sin audio, carátulas ni escrituras de caché.
        if request.device.layout == DeviceLayout::Ipod {
            let shuffle = is_shuffle_transport(transport.as_ref());
            let levels: HashMap<_, _> = self
                .store
                .load_all_acoustics(sustain_analysis::ANALYZER_VERSIONS)
                .unwrap_or_default()
                .into_iter()
                .map(|(id, features)| (id, features.integrated_lufs))
                .collect();
            let compact = request.compact_kbps;
            let profile_key = ipod_prep_profile_key(request.device.layout, shuffle, compact);
            let prepared = self
                .store
                .load_sync_prep_cache(&profile_key)
                .unwrap_or_default();
            let on_ipod: HashMap<_, _> = request
                .previous_manifest
                .iter()
                .map(|entry| (entry.track_id, entry.clone()))
                .collect();
            for track in &mut request.tracks {
                if cancelled() {
                    return None;
                }
                if let Err(error) = resolve_ipod_track_options(track, self.store.as_ref()) {
                    return Some(Err(error.to_string()));
                }
                // Se decide antes de proyectar (las opciones salen del archivo
                // original) y se aplica después, que fija frecuencia y formato.
                let mut kept = None;
                if track.podcast.is_none()
                    && let Some(entry) = on_ipod.get(&track.track_id)
                    && let Ok(stat) = source_file_stat(&track.source_path)
                {
                    let (measured_level, options_hash) = prep_options(
                        &profile_key,
                        track,
                        levels.get(&track.track_id).copied(),
                        compact,
                        true,
                    );
                    kept = unchanged_on_ipod(
                        transport.as_ref(),
                        entry,
                        stat,
                        &options_hash,
                        measured_level,
                        prepared.get(&track.track_id),
                    );
                }
                // Un episodio del mismo tamaño ya está en el iPod; la
                // sincronización lo confirma después por su contenido.
                if track.podcast.is_some()
                    && let Some(entry) = on_ipod.get(&track.track_id)
                    && let Ok(stat) = source_file_stat(&track.source_path)
                    && transport
                        .regular_file_len(&entry.on_device_path)
                        .ok()
                        .flatten()
                        == Some(stat.size_bytes)
                    && let Some(snapshot) =
                        source_snapshot_from_manifest(&entry.fingerprint, stat.size_bytes)
                {
                    kept = Some((snapshot, track.extension.clone()));
                }
                let projection = if shuffle {
                    crate::ipod_transcode::plan_for_shuffle(
                        track,
                        request.compact_kbps,
                        levels.get(&track.track_id).copied(),
                    )
                } else {
                    crate::ipod_transcode::plan_for_ipod(track, request.compact_kbps)
                };
                if let Err(error) = projection {
                    return Some(Err(error));
                }
                if let Some((snapshot, extension)) = kept {
                    track.extension = extension;
                    track.source = snapshot;
                }
            }
        }
        let plan = if request.tracks.is_empty() && request.playlists.is_empty() {
            None
        } else {
            match engine::plan(transport.as_ref(), &request) {
                Ok(plan) => Some(plan),
                Err(error) => return Some(Err(error.to_string())),
            }
        };
        Some(Ok(DevicePlanSnapshot { plan, capacity }))
    }
}

#[allow(clippy::too_many_arguments)]
fn build_worker_sync_request(
    store: &dyn LibraryStore,
    mount: &DeviceMountIdentity,
    library_path: Option<&std::path::Path>,
    clock: &dyn Clock,
    export_date: String,
    remove_stale: bool,
    cancelled: &dyn Fn() -> bool,
    convert_kbps: Option<u32>,
    manual_tracks: Option<&[TrackId]>,
    sync_options: &DeviceSyncOptions,
    capacity: Option<DeviceCapacity>,
) -> Result<Option<SyncRequest>, String> {
    let device = store
        .sync_device(&mount.device_id)
        .map_err(|error| {
            tr_format!(
                gettext("could not load device configuration: {error}"),
                error = format!("{error:?}")
            )
        })?
        .ok_or_else(|| gettext("device configuration is unavailable"))?;
    let selection =
        if manual_tracks.is_some() || !sync_options.sync_music || sync_options.entire_music_library
        {
            Vec::new()
        } else {
            store.device_selection(&mount.device_id).map_err(|error| {
                tr_format!(
                    gettext("could not load device selection: {error}"),
                    error = format!("{error:?}")
                )
            })?
        };
    let artist_selection =
        if manual_tracks.is_some() || !sync_options.sync_music || sync_options.entire_music_library
        {
            Vec::new()
        } else {
            store
                .device_artist_selection(&mount.device_id)
                .map_err(|error| {
                    tr_format!(
                        gettext("could not load device artist selection: {error}"),
                        error = format!("{error:?}")
                    )
                })?
        };
    let empty_selection = match manual_tracks {
        Some(ids) => ids.is_empty(),
        None => {
            !sync_options.sync_music
                || (!sync_options.entire_music_library
                    && selection.is_empty()
                    && artist_selection.is_empty()
                    && sync_options.selected_genres.is_empty()
                    && sync_options.selected_albums.is_empty()
                    && !sync_options.fill_free_space)
        }
    };
    if empty_selection && device.layout != sustain_domain::DeviceLayout::Ipod {
        return Ok(Some(SyncRequest {
            ipod_genius: None,
            compact_kbps: None,
            ipod_photos_folder: None,
            ipod_photos_folders: None,
            ipod_write_authorized: false,
            ipod_voiceover_enabled: true,
            ipod_voiceover_language: None,
            device,
            tracks: Vec::new(),
            playlists: Vec::new(),
            previous_manifest: Vec::new(),
            previous_playlist_files: Vec::new(),
            previous_catalogue: CatalogueRecord::default(),
            remove_stale,
            export_date,
        }));
    }
    let library_tracks = store.tracks().map_err(|error| {
        tr_format!(
            gettext("could not load library tracks: {error}"),
            error = format!("{error:?}")
        )
    })?;
    let playlists = store.playlists().map_err(|error| {
        tr_format!(
            gettext("could not load playlists: {error}"),
            error = format!("{error:?}")
        )
    })?;
    let smart_playlists = store.smart_playlists().map_err(|error| {
        tr_format!(
            gettext("could not load smart playlists: {error}"),
            error = format!("{error:?}")
        )
    })?;
    let previous_manifest = store.device_manifest(&mount.device_id).map_err(|error| {
        tr_format!(
            gettext("could not load device manifest: {error}"),
            error = format!("{error:?}")
        )
    })?;
    let previous_playlist_files =
        store
            .device_playlist_files(&mount.device_id)
            .map_err(|error| {
                tr_format!(
                    gettext("could not load device playlist files: {error}"),
                    error = format!("{error:?}")
                )
            })?;
    let previous_catalogue = store.device_catalogue(&mount.device_id).map_err(|error| {
        tr_format!(
            gettext("could not load the device's catalogue record: {error}"),
            error = format!("{error:?}")
        )
    })?;
    if cancelled() {
        return Ok(None);
    }

    // Sustain300e: el shuffle y el nano reciben AAC 256k; se calcula antes para estimar rellenado.
    let compact_kbps = convert_kbps.or_else(|| {
        matches!(&mount.target, DeviceTarget::Filesystem { mount_path }
            if crate::ipod_transcode::is_compact_ipod(mount_path))
        .then_some(256)
    });

    let by_id: HashMap<_, _> = library_tracks
        .iter()
        .filter(|track| manual_tracks.is_some() || !device.checked_only || track.checked)
        .map(|track| (track.id, track))
        .collect();
    let mut index_of: HashMap<TrackId, usize> = HashMap::new();
    let mut tracks = Vec::new();
    let mut resolved_playlists = Vec::new();

    if let Some(manual_track_ids) = manual_tracks {
        // Sustain300e: en modo manual solo entran las canciones elegidas a mano (ni listas ni artistas).
        if resolve_sync_track_indices(
            store,
            &by_id,
            &mut index_of,
            &mut tracks,
            library_path,
            manual_track_ids.to_vec(),
            cancelled,
        )?
        .is_none()
        {
            return Ok(None);
        }
    } else if sync_options.sync_music {
        let mut non_music: HashSet<TrackId> = HashSet::new();
        for media_type in [
            MediaType::Movie,
            MediaType::TvShow,
            MediaType::HomeVideo,
            MediaType::VoiceMemo,
        ] {
            if let Ok(ids) = store.tracks_by_media_type(media_type) {
                non_music.extend(ids);
            }
        }
        if !sync_options.include_music_videos
            && let Ok(ids) = store.tracks_by_media_type(MediaType::MusicVideo)
        {
            non_music.extend(ids);
        }
        let clock = FrozenClock::new(clock);
        if sync_options.entire_music_library {
            // Sustain300e: «Toda la biblioteca» real — todas las canciones musicales y todas las listas.
            let music_ids: Vec<TrackId> = library_tracks
                .iter()
                .map(|track| track.id)
                .filter(|tid| !non_music.contains(tid))
                .collect();
            if resolve_sync_track_indices(
                store,
                &by_id,
                &mut index_of,
                &mut tracks,
                library_path,
                music_ids,
                cancelled,
            )?
            .is_none()
            {
                return Ok(None);
            }
            let all_items = playlists
                .iter()
                .map(|p| PlaylistItem::Playlist(p.id))
                .chain(
                    smart_playlists
                        .iter()
                        .map(|p| PlaylistItem::SmartPlaylist(p.id)),
                );
            for item in all_items {
                if cancelled() {
                    return Ok(None);
                }
                let Some(mut track_ids) = snapshot_playlist_track_ids(
                    item,
                    &library_tracks,
                    &playlists,
                    &smart_playlists,
                    &clock,
                    store,
                ) else {
                    continue;
                };
                track_ids.retain(|tid| !non_music.contains(tid));
                let name = snapshot_playlist_name(item, &playlists, &smart_playlists)
                    .unwrap_or_else(|| gettext("Playlist"));
                let Some(indices) = resolve_sync_track_indices(
                    store,
                    &by_id,
                    &mut index_of,
                    &mut tracks,
                    library_path,
                    track_ids,
                    cancelled,
                )?
                else {
                    return Ok(None);
                };
                let smart = match item {
                    PlaylistItem::SmartPlaylist(id) => smart_playlists
                        .iter()
                        .find(|playlist| playlist.id == id)
                        .map(|playlist| playlist.rules.clone()),
                    _ => None,
                };
                resolved_playlists.push(SyncInputPlaylist {
                    name,
                    track_indices: indices,
                    smart,
                });
            }
        } else {
            for item in selection {
                if cancelled() {
                    return Ok(None);
                }
                let Some(mut track_ids) = snapshot_playlist_track_ids(
                    item,
                    &library_tracks,
                    &playlists,
                    &smart_playlists,
                    &clock,
                    store,
                ) else {
                    continue;
                };
                // Sustain300e: non_music ya excluye VoiceMemo (y MusicVideo solo si include_music_videos es falso).
                track_ids.retain(|tid| !non_music.contains(tid));
                let name = snapshot_playlist_name(item, &playlists, &smart_playlists)
                    .unwrap_or_else(|| gettext("Playlist"));
                let Some(indices) = resolve_sync_track_indices(
                    store,
                    &by_id,
                    &mut index_of,
                    &mut tracks,
                    library_path,
                    track_ids,
                    cancelled,
                )?
                else {
                    return Ok(None);
                };
                let smart = match item {
                    PlaylistItem::SmartPlaylist(id) => smart_playlists
                        .iter()
                        .find(|playlist| playlist.id == id)
                        .map(|playlist| playlist.rules.clone()),
                    _ => None,
                };
                resolved_playlists.push(SyncInputPlaylist {
                    name,
                    track_indices: indices,
                    smart,
                });
            }
            let by_artist = ArtistTracks::of(&library_tracks);
            for artist in artist_selection {
                if cancelled() {
                    return Ok(None);
                }
                let mut track_ids = by_artist.by(&artist).to_vec();
                track_ids.retain(|tid| !non_music.contains(tid));
                if track_ids.is_empty() {
                    continue;
                }
                let Some(indices) = resolve_sync_track_indices(
                    store,
                    &by_id,
                    &mut index_of,
                    &mut tracks,
                    library_path,
                    track_ids,
                    cancelled,
                )?
                else {
                    return Ok(None);
                };
                resolved_playlists.push(SyncInputPlaylist {
                    name: artist,
                    track_indices: indices,
                    smart: None,
                });
            }
            if !sync_options.selected_genres.is_empty() {
                let by_genre = GenreTracks::of(&library_tracks);
                for genre in &sync_options.selected_genres {
                    if cancelled() {
                        return Ok(None);
                    }
                    let mut track_ids = by_genre.by(genre).to_vec();
                    track_ids.retain(|tid| !non_music.contains(tid));
                    if track_ids.is_empty() {
                        continue;
                    }
                    if resolve_sync_track_indices(
                        store,
                        &by_id,
                        &mut index_of,
                        &mut tracks,
                        library_path,
                        track_ids,
                        cancelled,
                    )?
                    .is_none()
                    {
                        return Ok(None);
                    }
                }
            }
            if !sync_options.selected_albums.is_empty() {
                let by_album = AlbumTracks::of(&library_tracks);
                for album in &sync_options.selected_albums {
                    if cancelled() {
                        return Ok(None);
                    }
                    let mut track_ids = by_album.by(album).to_vec();
                    track_ids.retain(|tid| !non_music.contains(tid));
                    if track_ids.is_empty() {
                        continue;
                    }
                    if resolve_sync_track_indices(
                        store,
                        &by_id,
                        &mut index_of,
                        &mut tracks,
                        library_path,
                        track_ids,
                        cancelled,
                    )?
                    .is_none()
                    {
                        return Ok(None);
                    }
                }
            }
            // Sustain300e: rellenar espacio libre con canciones mejor valoradas que quepan en el iPod.
            if sync_options.fill_free_space
                && let Some(cap) = capacity
            {
                let on_device: HashSet<TrackId> = previous_manifest
                    .iter()
                    .map(|entry| entry.track_id)
                    .collect();
                let already_needed: u64 = tracks
                    .iter()
                    .filter(|t| !on_device.contains(&t.track_id))
                    .map(|t| {
                        let size = t.source.stat.size_bytes;
                        match compact_kbps {
                            Some(kbps) => {
                                size.min(u64::from(t.duration_ms) * u64::from(kbps) / 8 + 64 * 1024)
                            }
                            None => size,
                        }
                    })
                    .sum();
                let reserve = if cap.total_bytes >= 1_000_000_000 {
                    (cap.total_bytes / 20).max(64 * 1024 * 1024)
                } else {
                    cap.total_bytes / 10
                };
                let mut remaining_budget = cap
                    .available_bytes
                    .saturating_sub(reserve)
                    .saturating_sub(already_needed);
                let mut candidates: Vec<&Track> = by_id
                    .values()
                    .copied()
                    .filter(|t| {
                        !index_of.contains_key(&t.id)
                            && !non_music.contains(&t.id)
                            && !t.location.is_missing()
                    })
                    .collect();
                candidates.sort_by(|a, b| {
                    b.rating
                        .stars()
                        .cmp(&a.rating.stars())
                        .then_with(|| a.id.cmp(&b.id))
                });
                for track in candidates {
                    if cancelled() {
                        return Ok(None);
                    }
                    let Some(lib_root) = library_path else {
                        break;
                    };
                    let source_path = track.location.absolute_path(lib_root);
                    let est_hint = track
                        .file_size_bytes
                        .map(|sz| estimate_track_device_bytes(track, sz, compact_kbps));
                    if !on_device.contains(&track.id)
                        && let Some(hint) = est_hint
                        && hint > remaining_budget
                    {
                        continue;
                    }
                    let Some(source) =
                        source_snapshot(store, track.id, &source_path).map_err(|error| {
                            tr_format!(
                                gettext("could not inspect source track: {error}"),
                                error = format!("{error:?}")
                            )
                        })?
                    else {
                        continue;
                    };
                    let est =
                        estimate_track_device_bytes(track, source.stat.size_bytes, compact_kbps);
                    if !on_device.contains(&track.id) {
                        if est > remaining_budget {
                            continue;
                        }
                        remaining_budget = remaining_budget.saturating_sub(est);
                    }
                    let index = tracks.len();
                    tracks.push(sync_input_track(track, source_path, source));
                    index_of.insert(track.id, index);
                }
            }
        }
    }
    if device.layout == sustain_domain::DeviceLayout::Ipod {
        let selected_podcasts = sync_options
            .podcasts_selected_only
            .then_some(sync_options.selected_podcast_ids.as_slice());
        crate::podcasts::append_sync_podcasts(
            store,
            device.id.as_str(),
            selected_podcasts,
            &mut tracks,
            &mut resolved_playlists,
        )?;
    }
    let explicit_album_ratings = store
        .album_ratings()
        .map_err(|error| format!("{error:?}"))?;
    let album_ratings = sustain_domain::album_ratings(&library_tracks, &explicit_album_ratings);
    for track in &mut tracks {
        if let Some(source) = by_id.get(&track.track_id) {
            track.album_rating = album_ratings
                .get(&sustain_domain::AlbumRatingKey::from_metadata(
                    &source.metadata,
                ))
                .copied()
                .unwrap_or_default()
                .ipod_value();
        }
    }
    // Sustain300e: Genius del iPod, si está preparado (docs/GENIUS.md).
    let mut ipod_genius = crate::ipod_genius::load(&device);
    // Sustain300e: los libros no participan aunque el catálogo Genius sea anterior al cambio de tipo.
    if let Some(genius) = &mut ipod_genius {
        let books: std::collections::HashSet<_> = tracks
            .iter()
            .filter(|track| track.plays.options.audiobook)
            .map(|track| track.track_id)
            .collect();
        genius.track_genius_ids.retain(|id, _| !books.contains(id));
        for mix in &mut genius.mixes {
            mix.track_ids.retain(|id| !books.contains(id));
        }
    }
    Ok(Some(SyncRequest {
        device,
        tracks,
        playlists: resolved_playlists,
        previous_manifest,
        previous_playlist_files,
        previous_catalogue,
        remove_stale,
        export_date,
        ipod_genius,
        compact_kbps,
        ipod_photos_folder: None,
        ipod_photos_folders: None,
        ipod_write_authorized: false,
        ipod_voiceover_enabled: true,
        ipod_voiceover_language: None,
    }))
}

/// Sustain300e: añade a la sincronización las películas y series según el modo elegido en la pestaña Películas.
#[allow(clippy::too_many_arguments)]
fn append_ipod_videos(
    store: &dyn LibraryStore,
    library_path: Option<&std::path::Path>,
    sync_movies: bool,
    movies_mode: DeviceVideoSyncMode,
    selected_movie_ids: &[i64],
    sync_tv_shows: bool,
    tv_shows_mode: DeviceVideoSyncMode,
    selected_tv_shows: &[String],
    tracks: &mut Vec<SyncInputTrack>,
) -> Result<(), String> {
    let mut existing: HashSet<TrackId> = tracks.iter().map(|t| t.track_id).collect();
    let mut candidate_ids = Vec::new();
    if sync_movies {
        candidate_ids.extend(
            store
                .tracks_by_media_type(MediaType::Movie)
                .map_err(|e| format!("{e:?}"))?,
        );
        candidate_ids.extend(
            store
                .tracks_by_media_type(MediaType::HomeVideo)
                .map_err(|e| format!("{e:?}"))?,
        );
    }
    if sync_tv_shows {
        candidate_ids.extend(
            store
                .tracks_by_media_type(MediaType::TvShow)
                .map_err(|e| format!("{e:?}"))?,
        );
    }
    if candidate_ids.is_empty() {
        return Ok(());
    }
    let library_tracks = store.tracks().map_err(|e| format!("{e:?}"))?;
    let by_id: HashMap<TrackId, &Track> = library_tracks.iter().map(|t| (t.id, t)).collect();
    let mut index_of: HashMap<TrackId, usize> = tracks
        .iter()
        .enumerate()
        .map(|(i, t)| (t.track_id, i))
        .collect();
    let selected_movies: HashSet<i64> = selected_movie_ids.iter().copied().collect();
    let selected_shows: HashSet<CollationKey> = selected_tv_shows
        .iter()
        .map(|s| CollationKey::new(s))
        .collect();
    let filtered: Vec<TrackId> = candidate_ids
        .into_iter()
        .filter(|id| {
            if !existing.insert(*id) {
                return false;
            }
            let Some(track) = by_id.get(id) else {
                return false;
            };
            let opts = store.song_options(*id).unwrap_or_default();
            if opts.media_type == MediaType::TvShow {
                match tv_shows_mode {
                    DeviceVideoSyncMode::All => true,
                    DeviceVideoSyncMode::Unwatched => track.statistics.play_count == 0,
                    DeviceVideoSyncMode::Selected => {
                        let show = opts
                            .tv_show
                            .as_deref()
                            .or(track.metadata.album.as_deref())
                            .unwrap_or("")
                            .trim();
                        !show.is_empty() && selected_shows.contains(&CollationKey::new(show))
                    }
                }
            } else {
                match movies_mode {
                    DeviceVideoSyncMode::All => true,
                    DeviceVideoSyncMode::Unwatched => track.statistics.play_count == 0,
                    DeviceVideoSyncMode::Selected => selected_movies.contains(&id.get()),
                }
            }
        })
        .collect();
    if !filtered.is_empty() {
        let _ = resolve_sync_track_indices(
            store,
            &by_id,
            &mut index_of,
            tracks,
            library_path,
            filtered,
            &|| false,
        )?;
    }
    Ok(())
}

fn resolve_sync_track_indices(
    store: &dyn LibraryStore,
    by_id: &HashMap<TrackId, &Track>,
    index_of: &mut HashMap<TrackId, usize>,
    tracks: &mut Vec<SyncInputTrack>,
    library_path: Option<&std::path::Path>,
    track_ids: Vec<TrackId>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<Vec<usize>>, String> {
    let mut indices = Vec::with_capacity(track_ids.len());
    for track_id in track_ids {
        if cancelled() {
            return Ok(None);
        }
        let index = match index_of.get(&track_id) {
            Some(&index) => Some(index),
            None => {
                let Some(track) = by_id.get(&track_id) else {
                    continue;
                };
                if track.location.is_missing() {
                    continue;
                }
                let Some(library_path) = library_path else {
                    continue;
                };
                let source_path = track.location.absolute_path(library_path);
                let Some(source) =
                    source_snapshot(store, track.id, &source_path).map_err(|error| {
                        tr_format!(
                            gettext("could not inspect source track: {error}"),
                            error = format!("{error:?}")
                        )
                    })?
                else {
                    continue;
                };
                let index = tracks.len();
                tracks.push(sync_input_track(track, source_path, source));
                index_of.insert(track_id, index);
                Some(index)
            }
        };
        if let Some(index) = index {
            indices.push(index);
        }
    }
    Ok(Some(indices))
}

/// Sustain300e: versión del formato de la caché incremental de preparación de sincronización.
const SYNC_PREP_CACHE_VERSION: u32 = 2;
// Sustain300e: independiente de la receta de audio y del formato de caché.
// Solo cambia las opciones de pistas cuyo Sound Check usaba el nivel equivocado.
const MEASURED_SOUND_CHECK_VERSION: u32 = 2;

fn sync_prep_profile_key(layout: DeviceLayout, compact: Option<u32>) -> String {
    match (layout, compact) {
        (DeviceLayout::Ipod, Some(kbps)) => format!("ipod-compact-{kbps}-margen3d"),
        (DeviceLayout::Ipod, None) => "ipod".to_owned(),
        (DeviceLayout::Pioneer, _) => "pioneer".to_owned(),
        (DeviceLayout::M3u, _) => "m3u".to_owned(),
        (DeviceLayout::FolderPerPlaylist, _) => "folder".to_owned(),
    }
}

fn ipod_prep_profile_key(layout: DeviceLayout, shuffle: bool, compact: Option<u32>) -> String {
    // Sustain300e: el motor nuevo es para los aparatos que recomprimen (shuffle y nano). En el Classic las
    // canciones van tal cual: su clave no cambia y lo ya sincronizado no se vuelve a preparar.
    let engine = layout == DeviceLayout::Ipod && (shuffle || compact.is_some());
    if !engine {
        return sync_prep_profile_key(layout, compact);
    }
    let recipe_id = crate::ipod_transcode::active_audio_recipe_id();
    if shuffle {
        format!("ipod-shuffle-{}-{}", compact.unwrap_or(256), recipe_id)
    } else {
        format!("{}-{}", sync_prep_profile_key(layout, compact), recipe_id)
    }
}

// Sustain300e: invalida solo el cálculo afectado, sin cambiar la receta
// ni la huella de las conversiones. ALAC y copias no necesitan migración.
fn prep_options(
    profile_key: &str,
    track: &SyncInputTrack,
    loudness_lufs: Option<f32>,
    compact: Option<u32>,
    is_ipod: bool,
) -> (bool, String) {
    let measured_level = is_ipod
        && loudness_lufs.is_some()
        && crate::ipod_transcode::attenuates_for_ipod(track, compact);
    let version = if measured_level {
        MEASURED_SOUND_CHECK_VERSION
    } else {
        1
    };
    (
        measured_level,
        sync_prep_options_hash_version(profile_key, track, loudness_lufs, version),
    )
}

// Sustain300e: regla como iTunes, compartida por la vista previa y la sincronización.
fn unchanged_on_ipod(
    transport: &dyn sustain_device_sync::DeviceTransport,
    entry: &SyncManifestEntry,
    stat: sustain_domain::SourceFileStat,
    options_hash: &str,
    measured_level: bool,
    prepared: Option<&sustain_library_store::SyncPrepCacheEntry>,
) -> Option<(SourceSnapshot, String)> {
    let state = entry.source_state.as_ref()?;
    // Sin el Sound Check preparado vigente hay que medir la copia; el LUFS
    // original no describe un AAC atenuado.
    if measured_level
        && !prepared.is_some_and(|prepared| {
            prepared.format_version == SYNC_PREP_CACHE_VERSION
                && prepared.options_hash == options_hash
        })
    {
        return None;
    }
    if state.size_bytes != stat.size_bytes
        || state.modified_at_ns != stat.modified_at_ns
        || state.options_hash != options_hash
    {
        return None;
    }
    let on_device_size = transport
        .regular_file_len(&entry.on_device_path)
        .ok()
        .flatten()?;
    let snapshot = source_snapshot_from_manifest(&entry.fingerprint, on_device_size)?;
    let extension = std::path::Path::new(entry.on_device_path.as_str())
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)?;
    Some((snapshot, extension))
}

#[cfg(test)]
fn sync_prep_options_hash(
    profile_key: &str,
    track: &SyncInputTrack,
    loudness_lufs: Option<f32>,
) -> String {
    sync_prep_options_hash_version(profile_key, track, loudness_lufs, 1)
}

fn sync_prep_options_hash_version(
    profile_key: &str,
    track: &SyncInputTrack,
    loudness_lufs: Option<f32>,
    version: u32,
) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(version.to_le_bytes());
    hasher.update(profile_key.as_bytes());
    hasher.update(b"\0");
    hasher.update(track.extension.to_ascii_lowercase().as_bytes());
    hasher.update(b"\0");
    hasher.update(track.sample_rate_hz.to_le_bytes());
    hasher.update(track.bit_depth.to_le_bytes());
    match track.bitrate_kbps {
        Some(kbps) => {
            hasher.update([1]);
            hasher.update(kbps.to_le_bytes());
        }
        None => hasher.update([0]),
    }
    hasher.update(format!("{:?}", track.plays.options.media_type).as_bytes());
    // Sustain300e: el audio de los videos se recodifica sin PNS y con margen (antes sonaba mal en el iPod).
    if matches!(
        track.plays.options.media_type,
        sustain_domain::MediaType::Movie
            | sustain_domain::MediaType::HomeVideo
            | sustain_domain::MediaType::TvShow
            | sustain_domain::MediaType::MusicVideo
    ) {
        hasher.update(b"video-aac-v2");
    }
    hasher.update(b"\0");
    hasher.update(track.lyrics.as_deref().unwrap_or("").as_bytes());
    hasher.update(b"\0");
    match loudness_lufs {
        Some(lufs) => {
            hasher.update([1]);
            hasher.update(lufs.to_bits().to_le_bytes());
        }
        None => hasher.update([0]),
    }
    hasher.update([u8::from(track.podcast.is_some())]);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

/// Sustain300e: reconstruye un `SourceSnapshot` a partir de la huella guardada
/// en `sync_manifest` y el tamaño verificado del archivo en el iPod, para que
/// `compute_diff` lo reconozca sin abrir el archivo de origen ni la caché local.
fn source_snapshot_from_manifest(fingerprint: &str, on_device_size: u64) -> Option<SourceSnapshot> {
    let sha256 = fingerprint.strip_prefix("sha256:")?;
    let content_hash = sustain_domain::TrackContentHash::new(sha256)?;
    let stat = sustain_domain::SourceFileStat {
        device: 0,
        inode: 0,
        size_bytes: on_device_size,
        modified_at_ns: 0,
        changed_at_ns: 0,
    };
    Some(SourceSnapshot::resolved(
        sustain_domain::SourceFingerprint { stat, content_hash },
    ))
}

// Sustain300e: mismas opciones y letras de la base para planear y sincronizar.
fn resolve_ipod_track_options(
    track: &mut SyncInputTrack,
    store: &dyn LibraryStore,
) -> Result<(), sustain_device_sync::SyncError> {
    if track.podcast.is_some() {
        return Ok(());
    }
    track.plays.options = store
        .song_options(track.track_id)
        .map_err(|error| sustain_device_sync::SyncError::Preparation(format!("{error:?}")))?;
    if track
        .lyrics
        .as_ref()
        .is_none_or(|text| text.trim().is_empty())
    {
        track.lyrics = store
            .load_synced_lyrics(track.track_id)
            .map_err(|error| sustain_device_sync::SyncError::Preparation(format!("{error:?}")))?
            .map(|stored| {
                stored
                    .lyrics
                    .lines
                    .iter()
                    .map(|line| line.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .filter(|text| !text.trim().is_empty());
    }
    Ok(())
}

// Sustain300e: el shuffle sin SysInfo se identifica por USB, también en transportes de prueba.
fn is_shuffle_transport(transport: &dyn sustain_device_sync::DeviceTransport) -> bool {
    transport
        .volume_facts()
        .ok()
        .and_then(|facts| facts.usb_product_id)
        .and_then(sustain_ipod::Family::from_usb_product)
        .is_some_and(|family| family.uses_itunes_sd())
}

fn prepare_sync_request(
    mut request: SyncRequest,
    store: &dyn LibraryStore,
    metadata_service: &dyn MetadataService,
    transport: Option<&dyn sustain_device_sync::DeviceTransport>,
    progress: &mut dyn FnMut(SyncProgress),
    cancelled: &dyn Fn() -> bool,
    compact: Option<u32>,
) -> Result<Option<PreparedSyncRequest>, sustain_device_sync::SyncError> {
    let mut assets = PreparedAssets::for_layout(request.device.layout);
    let total = request.tracks.len();
    let is_ipod = request.device.layout == DeviceLayout::Ipod;
    let compact = compact.filter(|_| is_ipod);
    let use_prep_cache = request.device.layout != DeviceLayout::Pioneer;
    let shuffle = is_ipod && transport.is_some_and(is_shuffle_transport);
    let profile_key = ipod_prep_profile_key(request.device.layout, shuffle, compact);

    // Sustain300e: sonoridad medida (análisis de audio), para Sound Check.
    let loudness: std::collections::HashMap<_, _> = if is_ipod {
        store
            .load_all_acoustics(sustain_analysis::ANALYZER_VERSIONS)
            .unwrap_or_default()
            .into_iter()
            .map(|(track_id, features)| (track_id, features.integrated_lufs))
            .collect()
    } else {
        std::collections::HashMap::new()
    };

    if use_prep_cache && total > 0 {
        progress(SyncProgress {
            stage: SyncStage::CheckingChanges,
            completed: 0,
            total,
        });
    }

    let prep_cache = if use_prep_cache {
        store.load_sync_prep_cache(&profile_key).unwrap_or_default()
    } else {
        HashMap::new()
    };
    let cover_edge = match &assets {
        PreparedAssets::Ipod(covers) => Some(covers.cover_edge()),
        _ => None,
    };
    let cover_cache = if let Some(edge) = cover_edge {
        store.load_sync_cover_cache(edge).unwrap_or_default()
    } else {
        HashMap::new()
    };

    // Sustain300e: mapa rápido del manifiesto del iPod (track_id -> entrada)
    // para decidir si la pista ya está en el iPod sin depender de la caché local.
    let previous_manifest_by_track: HashMap<TrackId, SyncManifestEntry> = if is_ipod {
        request
            .previous_manifest
            .iter()
            .map(|entry| (entry.track_id, entry.clone()))
            .collect()
    } else {
        HashMap::new()
    };

    // Sustain300e: fase 1 — revisión rápida de cambios (solo stat del archivo y opciones en base).
    enum TrackPrepSlot {
        Cached(Option<[u8; 32]>),
        // Sustain300e: la copia no cambió, pero su carátula preparada no está en caché.
        ReadCover(PathBuf),
        Dirty {
            original_path: PathBuf,
            options_hash: String,
            source_size_bytes: u64,
            source_modified_at_ns: i64,
        },
    }

    let mut slots = Vec::with_capacity(total);
    let mut dirty_total = 0usize;

    for track in &mut request.tracks {
        if cancelled() {
            return Ok(None);
        }
        if is_ipod {
            resolve_ipod_track_options(track, store)?;
        }
        let original_path = track.source_path.clone();
        let (measured_level, options_hash) = if use_prep_cache {
            prep_options(
                &profile_key,
                track,
                loudness.get(&track.track_id).copied(),
                compact,
                is_ipod,
            )
        } else {
            (false, String::new())
        };
        let stat = if use_prep_cache {
            source_file_stat(&original_path).ok()
        } else {
            None
        };
        if use_prep_cache
            && track.podcast.is_none()
            && let Some(st) = stat
        {
            track.manifest_source_state = Some(sustain_domain::SyncManifestSourceState {
                size_bytes: st.size_bytes,
                modified_at_ns: st.modified_at_ns,
                options_hash: options_hash.clone(),
            });
        }

        // Sustain300e: regla como iTunes — si la pista ya está en el iPod según
        // `sync_manifest` (tamaño, mtime y opciones iguales) y el archivo existe
        // en el iPod, se deja tal cual: no se abre, no se convierte, no se copia.
        let on_ipod_unchanged = if is_ipod && track.podcast.is_none() {
            stat.and_then(|st| {
                unchanged_on_ipod(
                    transport?,
                    previous_manifest_by_track.get(&track.track_id)?,
                    st,
                    &options_hash,
                    measured_level,
                    prep_cache.get(&track.track_id),
                )
            })
        } else {
            None
        };

        if let Some((snapshot, extension)) = on_ipod_unchanged {
            track.extension = extension;
            track.source = snapshot;
            if let Some(entry) = prep_cache.get(&track.track_id).filter(|e| {
                e.format_version == SYNC_PREP_CACHE_VERSION && e.options_hash == options_hash
            }) {
                track.sample_rate_hz = entry.prepared_sample_rate_hz;
                track.bit_depth = entry.prepared_bit_depth;
                track.bitrate_kbps = entry.prepared_bitrate_kbps;
                track.plays.sound_check = entry.sound_check;
            } else if crate::ipod_transcode::is_lossy(track) {
                track.plays.sound_check = loudness
                    .get(&track.track_id)
                    .map_or(0, |lufs| crate::ipod_transcode::sound_check(*lufs));
            }
            // Sustain300e: la carátula depende solo del archivo de origen. Una entrada de
            // otra versión u opciones sigue sirviendo; sin ella se lee del archivo, porque
            // el catálogo de carátulas del iPod se reescribe entero en cada sincronización.
            let known_cover = prep_cache
                .get(&track.track_id)
                .filter(|e| {
                    stat.is_some_and(|st| {
                        e.source_path == original_path
                            && e.source_size_bytes == st.size_bytes
                            && e.source_modified_at_ns == st.modified_at_ns
                    }) && e.cover_hash.is_none_or(|h| cover_cache.contains_key(&h))
                })
                .map(|e| e.cover_hash);
            slots.push(match known_cover {
                Some(cover_hash) => TrackPrepSlot::Cached(cover_hash),
                None => TrackPrepSlot::ReadCover(original_path),
            });
            continue;
        }

        let cached_entry = if use_prep_cache && track.podcast.is_none() {
            stat.and_then(|st| {
                let entry = prep_cache.get(&track.track_id)?;
                let valid = entry.format_version == SYNC_PREP_CACHE_VERSION
                    && entry.options_hash == options_hash
                    && entry.source_path == original_path
                    && entry.source_size_bytes == st.size_bytes
                    && entry.source_modified_at_ns == st.modified_at_ns
                    && (entry.prepared_path == original_path || entry.prepared_path.exists())
                    && (!is_ipod
                        || entry
                            .cover_hash
                            .is_none_or(|h| cover_cache.contains_key(&h)));
                valid.then(|| entry.clone())
            })
        } else {
            None
        };

        if let Some(entry) = cached_entry {
            crate::ipod_transcode::protect_cached(&entry.prepared_path);
            track.source_path = entry.prepared_path.clone();
            track.extension = entry.prepared_extension.clone();
            track.sample_rate_hz = entry.prepared_sample_rate_hz;
            track.bit_depth = entry.prepared_bit_depth;
            track.bitrate_kbps = entry.prepared_bitrate_kbps;
            track.plays.sound_check = entry.sound_check;
            track.source = SourceSnapshot::resolved(entry.fingerprint.clone());
            slots.push(TrackPrepSlot::Cached(entry.cover_hash));
        } else {
            dirty_total += 1;
            slots.push(TrackPrepSlot::Dirty {
                original_path,
                options_hash,
                source_size_bytes: stat.map_or(0, |s| s.size_bytes),
                source_modified_at_ns: stat.map_or(0, |s| s.modified_at_ns),
            });
        }
    }

    // Sustain300e: fase 2 — preparar solo las pistas que cambiaron y ensamblar las carátulas en orden.
    let mut dirty_done = 0usize;
    let mut new_prep_entries = Vec::new();
    let mut new_covers: HashMap<[u8; 32], sustain_library_store::CachedPreparedCover> =
        HashMap::new();
    let mut audio_report = crate::ipod_audio_engine::AudioConversionReport::default();
    let mut excluded_tracks: HashSet<TrackId> = HashSet::new();

    for (track, slot) in request.tracks.iter_mut().zip(slots) {
        if cancelled() {
            return Ok(None);
        }
        match slot {
            TrackPrepSlot::Cached(cover_hash) => {
                if let PreparedAssets::Ipod(covers) = &mut assets {
                    let cover = cover_hash.and_then(|hash| {
                        cover_cache
                            .get(&hash)
                            .map(|c| (hash, c.source_bytes, c.prepared_jpeg.clone()))
                    });
                    covers.push_prepared_track(cover);
                }
            }
            TrackPrepSlot::ReadCover(original_path) => {
                if let PreparedAssets::Ipod(covers) = &mut assets {
                    let cover_art = metadata_service
                        .read_artwork(&original_path)
                        .ok()
                        .flatten()
                        .or_else(|| {
                            track
                                .fallback_artwork_path
                                .as_deref()
                                .and_then(|path| std::fs::read(path).ok())
                        });
                    covers.push_track(cover_art.as_deref());
                    if let (Some(raw_bytes), Some((source_bytes, prepared_jpeg))) =
                        (cover_art.as_deref(), covers.last_prepared_cover())
                    {
                        use sha2::{Digest, Sha256};
                        new_covers.insert(
                            Sha256::digest(raw_bytes).into(),
                            sustain_library_store::CachedPreparedCover {
                                source_bytes,
                                prepared_jpeg: prepared_jpeg.to_vec(),
                            },
                        );
                    }
                }
            }
            TrackPrepSlot::Dirty {
                original_path,
                options_hash,
                source_size_bytes,
                source_modified_at_ns,
            } => {
                // Sustain300e: lo que el iPod no reproduce se convierte (ALAC o AAC)
                // a una caché, antes de tomar la huella, y se sincroniza desde ahí.
                // Si la conversión o verificación falla, se excluye la pista con error visible
                // y nunca se copia silenciosamente el original incompatible.
                let original_track = track.clone();
                let conversion_result = if shuffle {
                    crate::ipod_transcode::convert_for_shuffle_with_options(
                        track,
                        compact,
                        loudness.get(&track.track_id).copied(),
                        cancelled,
                        Some(&mut audio_report),
                    )
                } else if is_ipod {
                    crate::ipod_transcode::convert_for_ipod_with_options(
                        track,
                        compact,
                        cancelled,
                        Some(&mut audio_report),
                    )
                } else {
                    Ok(false)
                };
                if let Err(error) = conversion_result {
                    if cancelled() {
                        return Ok(None);
                    }
                    eprintln!(
                        "Sustain300e: pista excluida por error de conversión ({}): {error}",
                        original_path.display()
                    );
                    excluded_tracks.insert(track.track_id);
                    dirty_done += 1;
                    progress(SyncProgress {
                        stage: SyncStage::Preparing,
                        completed: dirty_done,
                        total: dirty_total,
                    });
                    continue;
                }
                // Sustain300e: la base manda; el LRC sirve como alternativa sin tiempos.
                if is_ipod
                    && track.podcast.is_none()
                    && let Err(error) = crate::ipod_transcode::prepare_lyrics(track)
                {
                    eprintln!("Sustain300e: se copia sin letra: {error}");
                }
                // Sustain300e: Sound Check en la base. Solo se mide una copia cuyo audio se recodificó; las demás
                // (tal cual o con la letra añadida) usan el análisis de la biblioteca. Medir nunca aborta.
                if is_ipod && !shuffle {
                    let recoded = track.source_path != original_path
                        && (compact.is_some()
                            || (loudness.contains_key(&track.track_id)
                                && crate::ipod_transcode::attenuates_for_ipod(
                                    &original_track,
                                    compact,
                                )));
                    let from_library = loudness
                        .get(&track.track_id)
                        .map(|lufs| crate::ipod_transcode::sound_check(*lufs));
                    if recoded {
                        track.plays.sound_check =
                            crate::ipod_transcode::measured_sound_check(&track.source_path)
                                .unwrap_or_else(|error| {
                                    eprintln!("Sustain300e: sin medir la copia: {error}");
                                    from_library.unwrap_or(0)
                                });
                    } else if crate::ipod_transcode::is_lossy(&original_track) {
                        track.plays.sound_check = from_library.unwrap_or(0);
                    }
                }
                let cached = store.source_fingerprint(track.track_id).map_err(|error| {
                    sustain_device_sync::SyncError::Preparation(format!("{error:?}"))
                })?;
                let fingerprint = resolve_source_fingerprint(&track.source_path, cached.as_ref())
                    .map_err(|error| {
                    sustain_device_sync::SyncError::io(&track.source_path, error)
                })?;
                if track.podcast.is_none() {
                    store
                        .save_source_fingerprint(track.track_id, &fingerprint)
                        .map_err(|error| {
                            sustain_device_sync::SyncError::Preparation(format!("{error:?}"))
                        })?;
                }
                track.source = SourceSnapshot::resolved(fingerprint.clone());

                let mut cover_hash = None;
                match &mut assets {
                    PreparedAssets::Pioneer(assets) => {
                        let waveform = store.load_waveform(track.track_id).map_err(|error| {
                            sustain_device_sync::SyncError::Preparation(format!("{error:?}"))
                        })?;
                        let beat_grid = store.load_beat_grid(track.track_id).map_err(|error| {
                            sustain_device_sync::SyncError::Preparation(format!("{error:?}"))
                        })?;
                        let timeline_delay = sustain_pioneer::timeline::device_delay(
                            &track.source_path,
                        )
                        .map_err(|error| {
                            sustain_device_sync::SyncError::io(&track.source_path, error)
                        })?;
                        if cancelled() {
                            return Ok(None);
                        }
                        let cover_art = metadata_service
                            .read_artwork(&track.source_path)
                            .ok()
                            .flatten();
                        if cancelled() {
                            return Ok(None);
                        }
                        let (waveform_preview, waveform_detail) = match waveform {
                            Some(waveform) => (Some(waveform.preview), Some(waveform.detail)),
                            None => (None, None),
                        };
                        assets.push_track(
                            PioneerTrackAnalysis {
                                waveform_preview,
                                waveform_detail,
                                beat_grid,
                                timeline_delay,
                            },
                            cover_art.as_deref(),
                        );
                    }
                    PreparedAssets::Ipod(covers) => {
                        let cover_art = metadata_service
                            .read_artwork(&original_path)
                            .ok()
                            .flatten()
                            .or_else(|| {
                                track
                                    .fallback_artwork_path
                                    .as_deref()
                                    .and_then(|path| std::fs::read(path).ok())
                            });
                        if cancelled() {
                            return Ok(None);
                        }
                        covers.push_track(cover_art.as_deref());
                        if let (Some(raw_bytes), Some((source_bytes, prepared_jpeg))) =
                            (cover_art.as_deref(), covers.last_prepared_cover())
                        {
                            use sha2::{Digest, Sha256};
                            let hash: [u8; 32] = Sha256::digest(raw_bytes).into();
                            cover_hash = Some(hash);
                            if !cover_cache.contains_key(&hash) && !new_covers.contains_key(&hash) {
                                new_covers.insert(
                                    hash,
                                    sustain_library_store::CachedPreparedCover {
                                        source_bytes,
                                        prepared_jpeg: prepared_jpeg.to_vec(),
                                    },
                                );
                            }
                        }
                    }
                    PreparedAssets::None => {}
                }

                if use_prep_cache && track.podcast.is_none() {
                    new_prep_entries.push(sustain_library_store::SyncPrepCacheEntry {
                        track_id: track.track_id,
                        profile_key: profile_key.clone(),
                        format_version: SYNC_PREP_CACHE_VERSION,
                        options_hash,
                        source_path: original_path,
                        source_size_bytes,
                        source_modified_at_ns,
                        prepared_path: track.source_path.clone(),
                        prepared_extension: track.extension.clone(),
                        prepared_sample_rate_hz: track.sample_rate_hz,
                        prepared_bit_depth: track.bit_depth,
                        prepared_bitrate_kbps: track.bitrate_kbps,
                        sound_check: track.plays.sound_check,
                        fingerprint,
                        cover_hash,
                    });
                }

                dirty_done += 1;
                progress(SyncProgress {
                    stage: SyncStage::Preparing,
                    completed: dirty_done,
                    total: dirty_total,
                });
            }
        }
    }

    if !excluded_tracks.is_empty() {
        let mut new_index = 0usize;
        let mut index_map = Vec::with_capacity(request.tracks.len());
        request.tracks.retain(|track| {
            if excluded_tracks.contains(&track.track_id) {
                index_map.push(None);
                false
            } else {
                index_map.push(Some(new_index));
                new_index += 1;
                true
            }
        });
        for playlist in &mut request.playlists {
            playlist.track_indices = playlist
                .track_indices
                .iter()
                .filter_map(|&old| index_map.get(old).copied().flatten())
                .collect();
        }
    }

    if is_ipod && !audio_report.records.is_empty() {
        let report_path =
            crate::ipod_audio_engine::default_report_path(&crate::ipod_transcode::cache_dir());
        if let Err(error) = audio_report.save_atomic(&report_path) {
            eprintln!("Sustain300e: no se pudo guardar informe de audio: {error}");
        }
    }

    if let Some(edge) = cover_edge
        && !new_covers.is_empty()
    {
        let batch: Vec<_> = new_covers.into_iter().collect();
        let _ = store.save_sync_cover_cache_batch(edge, &batch);
    }
    if !new_prep_entries.is_empty() {
        let _ = store.save_sync_prep_cache_batch(&new_prep_entries);
    }

    PreparedSyncRequest::new(request, assets).map(Some)
}

/// The library's tracks under each artist, however their tags spell the
/// name: the artist checklist lists "Daft Punk" and "DAFT PUNK" as one
/// artist. Built in one pass over the library, so resolving a selection
/// costs the same whether one artist is ticked or all of them.
struct ArtistTracks(HashMap<CollationKey, Vec<TrackId>>);

impl ArtistTracks {
    fn of(tracks: &[Track]) -> Self {
        let mut by_artist = HashMap::<CollationKey, Vec<TrackId>>::new();
        for track in tracks {
            if let Some(artist) = track_artist_name(track) {
                by_artist
                    .entry(CollationKey::new(artist))
                    .or_default()
                    .push(track.id);
            }
        }
        Self(by_artist)
    }

    /// The tracks by `artist`, in library order; none for a blank name.
    fn by(&self, artist: &str) -> &[TrackId] {
        self.0
            .get(&CollationKey::new(artist))
            .map_or(&[], Vec::as_slice)
    }
}

/// Sustain300e: índice por género normalizado para selección por géneros en el iPod.
struct GenreTracks(HashMap<CollationKey, Vec<TrackId>>);

impl GenreTracks {
    fn of(tracks: &[Track]) -> Self {
        let mut by_genre = HashMap::<CollationKey, Vec<TrackId>>::new();
        for track in tracks {
            if let Some(genre) = track
                .metadata
                .genre
                .as_deref()
                .map(str::trim)
                .filter(|g| !g.is_empty())
            {
                by_genre
                    .entry(CollationKey::new(genre))
                    .or_default()
                    .push(track.id);
            }
        }
        Self(by_genre)
    }

    fn by(&self, genre: &str) -> &[TrackId] {
        self.0
            .get(&CollationKey::new(genre))
            .map_or(&[], Vec::as_slice)
    }
}

/// Sustain300e: índice por álbum + artista del álbum normalizado para selección por álbumes en el iPod.
struct AlbumTracks(HashMap<(CollationKey, CollationKey), Vec<TrackId>>);

impl AlbumTracks {
    fn of(tracks: &[Track]) -> Self {
        let mut by_album = HashMap::<(CollationKey, CollationKey), Vec<TrackId>>::new();
        for track in tracks {
            if let Some(sel) = track_album_selection(&track.metadata) {
                by_album
                    .entry((
                        CollationKey::new(&sel.album),
                        CollationKey::new(&sel.artist),
                    ))
                    .or_default()
                    .push(track.id);
            }
        }
        Self(by_album)
    }

    fn by(&self, album: &DeviceAlbumSelection) -> &[TrackId] {
        self.0
            .get(&(
                CollationKey::new(&album.album),
                CollationKey::new(&album.artist),
            ))
            .map_or(&[], Vec::as_slice)
    }
}

fn estimate_track_device_bytes(track: &Track, source_size: u64, compact_kbps: Option<u32>) -> u64 {
    let duration_ms = track
        .metadata
        .duration
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0);
    match compact_kbps {
        Some(kbps) => source_size.min(duration_ms.saturating_mul(u64::from(kbps)) / 8 + 64 * 1024),
        None => source_size,
    }
}

pub(super) fn snapshot_playlist_track_ids(
    item: PlaylistItem,
    tracks: &[Track],
    playlists: &[Playlist],
    smart_playlists: &[SmartPlaylist],
    clock: &dyn Clock,
    store: &dyn sustain_library_store::LibraryStore,
) -> Option<Vec<TrackId>> {
    match item {
        PlaylistItem::Playlist(id) => {
            playlists
                .iter()
                .find(|playlist| playlist.id == id)
                .map(|playlist| {
                    playlist
                        .entries
                        .iter()
                        .map(|entry| entry.track_id)
                        .collect()
                })
        }
        PlaylistItem::SmartPlaylist(id) => smart_playlists
            .iter()
            .find(|playlist| playlist.id == id)
            .map(|playlist| {
                sustain_domain::SmartPlaylistMatcher::new(&playlist.rules, clock)
                    .with_media_kind(|track| {
                        crate::song_options::smart_media_kind(Some(store), track)
                    })
                    .select(tracks)
                    .into_iter()
                    .map(|track| track.id)
                    .collect()
            }),
        PlaylistItem::Folder(_) => None,
    }
}

fn snapshot_playlist_name(
    item: PlaylistItem,
    playlists: &[Playlist],
    smart_playlists: &[SmartPlaylist],
) -> Option<String> {
    match item {
        PlaylistItem::Playlist(id) => playlists
            .iter()
            .find(|playlist| playlist.id == id)
            .map(|playlist| playlist.name.clone()),
        PlaylistItem::SmartPlaylist(id) => smart_playlists
            .iter()
            .find(|playlist| playlist.id == id)
            .map(|playlist| playlist.name.clone()),
        PlaylistItem::Folder(_) => None,
    }
}

fn unix_seconds(instant: Option<std::time::SystemTime>) -> Option<i64> {
    instant
        .and_then(|instant| instant.duration_since(UNIX_EPOCH).ok())
        .and_then(|since| i64::try_from(since.as_secs()).ok())
}

fn sync_input_track(track: &Track, source_path: PathBuf, source: SourceSnapshot) -> SyncInputTrack {
    let metadata = &track.metadata;
    let extension = source_path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    SyncInputTrack {
        fallback_artwork_path: None,
        lyrics: metadata.lyrics.clone(),
        podcast: None,
        track_id: track.id,
        source_path,
        title: metadata.title.clone().unwrap_or_default(),
        artist: metadata.artist.clone().unwrap_or_default(),
        album: metadata.album.clone().unwrap_or_default(),
        genre: metadata.genre.clone(),
        composer: metadata.composer.clone(),
        comment: metadata.comments.clone(),
        album_artist: metadata.album_artist.clone(),
        compilation: metadata.compilation.unwrap_or(false),
        sort_title: metadata.title_sort.clone(),
        sort_artist: metadata.artist_sort.clone(),
        sort_album: metadata.album_sort.clone(),
        sort_album_artist: metadata.album_artist_sort.clone(),
        sort_composer: metadata.composer_sort.clone(),
        track_number: metadata.track_number,
        track_total: metadata.track_total,
        disc_number: metadata.disc_number,
        disc_total: metadata.disc_total,
        year: metadata.year.map(|y| y.max(0) as u32),
        duration_ms: metadata.duration.map(|d| d.as_millis() as u32).unwrap_or(0),
        rating: track.rating.stars(),
        album_rating: 0,
        bpm: metadata.bpm,
        key: metadata.key,
        bitrate_kbps: metadata.bitrate_kbps,
        sample_rate_hz: metadata.sample_rate_hz.unwrap_or(44_100),
        bit_depth: metadata.bit_depth.map_or(16, u16::from),
        source,
        // Sustain300e: el iPod guarda las horas en su hora local.
        date_added: crate::ipod_plays::to_ipod_local(unix_seconds(track.statistics.date_added_at)),
        plays: sustain_device_sync::PlayHistory {
            options: Default::default(),
            play_count: u32::try_from(track.statistics.play_count).unwrap_or(u32::MAX),
            skip_count: u32::try_from(track.statistics.skip_count).unwrap_or(u32::MAX),
            last_played: crate::ipod_plays::to_ipod_local(unix_seconds(
                track.statistics.last_played_at,
            )),
            last_skipped: crate::ipod_plays::to_ipod_local(unix_seconds(
                track.statistics.last_skipped_at,
            )),
            sound_check: 0,
            explicit_flag: metadata.content_advisory.ipod_flag(),
        },
        extension,
        manifest_source_state: None,
    }
}

/// Observe a source for the request. `Ok(None)` means the file could not be
/// stat'd — it vanished after the library marked it available, so the caller
/// skips it exactly like an `is_missing()` track rather than failing the whole
/// plan/sync. A store error is a genuine infrastructure failure and aborts.
fn source_snapshot(
    store: &dyn sustain_library_store::LibraryStore,
    track_id: sustain_domain::TrackId,
    source_path: &std::path::Path,
) -> ApplicationRuntimeResult<Option<SourceSnapshot>> {
    let Ok(stat) = source_file_stat(source_path) else {
        return Ok(None);
    };
    let cached = store
        .source_fingerprint(track_id)
        .map_err(|_| ApplicationRuntimeError::LibraryStoreFailed)?;
    Ok(Some(match cached {
        Some(fingerprint) if fingerprint.stat == stat => SourceSnapshot::resolved(fingerprint),
        _ => SourceSnapshot::provisional(stat),
    }))
}

#[cfg(test)]
mod tests {
    mod disconnections {
        include!("sync_disconnection_tests.rs");
    }
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use sustain_device_sync::{
        DeviceCapacity, DeviceTarget, SourceSnapshot, SyncInputTrack, SyncProgress, SyncRequest,
        SyncStage, source_file_stat,
    };
    use sustain_domain::{
        DeviceAlbumSelection, DeviceKind, DeviceLayout, DeviceRelativePath, DeviceSyncOptions,
        FilesPerFolderCap, MediaType, MetadataChange, PlayStatistics, Rating, SyncDevice,
        SyncDeviceId, Track, TrackId, TrackLocation, TrackMetadata, TrackRelativePath,
    };
    use sustain_library_store::{LibraryStore, SqliteLibraryStore};
    use sustain_metadata::{InitialTags, MetadataResult, MetadataService};

    use std::collections::BTreeSet;
    use sustain_device_sync::{ManifestJournal, SyncBlocker, SyncError, SyncFailure, SyncOutcome};
    use sustain_domain::SyncManifestEntry;
    use sustain_domain::{CatalogueDatabase, CatalogueRecord};

    use super::{
        ArtistTracks, ConnectedDevice, DeviceMountIdentity, DevicePlanResult, DevicePlanSnapshot,
        DeviceSyncPlanState, StoreManifestJournal, build_worker_sync_request, mount_identity,
        prepare_sync_request, save_synced_manifest, sync_input_track,
    };
    use crate::ApplicationRuntime;

    fn connected(id: &str, mount_path: &str) -> ConnectedDevice {
        ConnectedDevice {
            id: SyncDeviceId::new(id).expect("device id"),
            kind: DeviceKind::UsbDrive,
            target: DeviceTarget::Filesystem {
                mount_path: mount_path.into(),
            },
            volume_id: Some(format!("{id}-volume")),
            label: id.to_owned(),
            is_known: true,
            has_marker: true,
        }
    }

    fn library_track(id: i64, relative_path: &str, artist: &str) -> Track {
        Track {
            id: TrackId::new(id).expect("track id"),
            location: TrackLocation::available(
                TrackRelativePath::new(relative_path).expect("relative path"),
            ),
            metadata: TrackMetadata {
                title: Some(format!("Track {id}")),
                artist: Some(artist.to_owned()),
                ..TrackMetadata::default()
            },
            rating: Rating::unrated(),
            statistics: PlayStatistics::default(),
            file_size_bytes: None,
            has_embedded_artwork: None,
            checked: true,
            file_modified_at: None,
        }
    }

    #[derive(Default)]
    struct CountingMetadataService {
        artwork_reads: AtomicUsize,
    }

    impl CountingMetadataService {
        fn artwork_reads(&self) -> usize {
            self.artwork_reads.load(Ordering::Acquire)
        }
    }

    impl MetadataService for CountingMetadataService {
        fn read_initial_tags(&self, _path: &Path) -> MetadataResult<InitialTags> {
            Ok(InitialTags {
                metadata: TrackMetadata::default(),
                rating: Rating::unrated(),
                has_embedded_artwork: false,
            })
        }

        fn write_metadata(&self, _path: &Path, _change: MetadataChange) -> MetadataResult<()> {
            Ok(())
        }

        fn write_rating(&self, _path: &Path, _rating: Rating) -> MetadataResult<()> {
            Ok(())
        }

        fn read_artwork(&self, _path: &Path) -> MetadataResult<Option<Vec<u8>>> {
            self.artwork_reads.fetch_add(1, Ordering::AcqRel);
            Ok(None)
        }

        fn write_artwork(&self, _path: &Path, _artwork: Option<Vec<u8>>) -> MetadataResult<()> {
            Ok(())
        }
    }

    /// A store holding a library track for each track of `request`: a sync's
    /// tracks come from the library.
    fn store_with_tracks_of(request: &SyncRequest) -> SqliteLibraryStore {
        let store = SqliteLibraryStore::open_in_memory().expect("in-memory SQLite store");
        for track in &request.tracks {
            let id = track.track_id.get();
            store
                .save_track(library_track(id, &format!("{id}.mp3"), &track.artist))
                .expect("save library track");
        }
        store
    }

    fn pioneer_request(source_paths: &[&Path]) -> SyncRequest {
        SyncRequest {
            device: SyncDevice {
                checked_only: false,
                id: SyncDeviceId::new("pioneer-device").expect("device id"),
                label: "Pioneer".to_owned(),
                kind: DeviceKind::UsbDrive,
                layout: DeviceLayout::Pioneer,
                sub_path: DeviceRelativePath::root(),
                files_per_folder_cap: FilesPerFolderCap::Unlimited,
                volume_id: None,
            },
            tracks: source_paths
                .iter()
                .enumerate()
                .map(|(index, path)| SyncInputTrack {
                    fallback_artwork_path: None,
                    lyrics: None,
                    podcast: None,
                    track_id: TrackId::new(index as i64 + 1).expect("track id"),
                    source_path: (*path).to_path_buf(),
                    title: format!("Track {}", index + 1),
                    artist: "Artist".to_owned(),
                    album: "Album".to_owned(),
                    genre: None,
                    composer: None,
                    comment: None,
                    album_artist: None,
                    compilation: false,
                    sort_title: None,
                    sort_artist: None,
                    sort_album: None,
                    sort_album_artist: None,
                    sort_composer: None,
                    track_total: None,
                    disc_total: None,
                    track_number: None,
                    disc_number: None,
                    year: None,
                    duration_ms: 1_000,
                    rating: 0,
                    album_rating: 0,
                    bpm: None,
                    key: None,
                    bitrate_kbps: None,
                    sample_rate_hz: 44_100,
                    bit_depth: 16,
                    source: SourceSnapshot::provisional(
                        source_file_stat(path).expect("source stat"),
                    ),
                    date_added: None,
                    plays: Default::default(),
                    extension: "mp3".to_owned(),
                    manifest_source_state: None,
                })
                .collect(),
            playlists: Vec::new(),
            previous_manifest: Vec::new(),
            previous_playlist_files: Vec::new(),
            previous_catalogue: sustain_domain::CatalogueRecord::default(),
            remove_stale: false,
            export_date: "2026-06-01".to_owned(),
            ipod_genius: None,
            compact_kbps: None,
            ipod_photos_folder: None,
            ipod_photos_folders: None,
            ipod_write_authorized: false,
            ipod_voiceover_enabled: true,
            ipod_voiceover_language: None,
        }
    }

    #[test]
    fn sync_tracks_carry_the_library_bit_depth_and_lossy_tracks_carry_sixteen() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("track.flac");
        std::fs::write(&path, b"audio").expect("source file");
        let source = || SourceSnapshot::provisional(source_file_stat(&path).expect("stat"));

        let mut hi_res = library_track(1, "track.flac", "Artist");
        hi_res.metadata.bit_depth = Some(24);
        let lossy = library_track(2, "track.flac", "Artist");

        assert_eq!(
            sync_input_track(&hi_res, path.clone(), source()).bit_depth,
            24
        );
        assert_eq!(
            sync_input_track(&lossy, path.clone(), source()).bit_depth,
            16
        );
    }

    #[test]
    fn readiness_counts_tracks_the_player_will_get_without_a_grid() {
        use sustain_domain::{BeatGrid, Bpm, TrackAnalysis, WaveformSegments};
        use sustain_library_store::{AnalysisCapabilities, AnalysisContext};

        let store = SqliteLibraryStore::open_in_memory().expect("in-memory SQLite store");
        let device = SyncDevice {
            checked_only: false,
            id: SyncDeviceId::new("xdj").expect("device id"),
            label: "USB".to_owned(),
            kind: DeviceKind::UsbDrive,
            layout: DeviceLayout::Pioneer,
            sub_path: DeviceRelativePath::root(),
            files_per_folder_cap: FilesPerFolderCap::Unlimited,
            volume_id: None,
        };
        store.save_sync_device(&device).expect("save device");
        store
            .save_device_artist_selection(&device.id, &["Artist A".to_owned()])
            .expect("save artist selection");
        let tempo = |hundredths| Bpm::from_hundredths(hundredths).expect("tempo");
        let empty = WaveformSegments::empty();
        // 1: measured, so the grid agrees with the BPM analysis set.
        // 2: measured, but the user typed half the tempo, so the grid no
        // longer describes it. 3: never measured.
        for (id, typed_bpm, measured) in [(1, None, true), (2, Some(6_400), true), (3, None, false)]
        {
            let mut track = library_track(id, &format!("{id}.mp3"), "Artist A");
            track.metadata.bpm = typed_bpm.map(tempo);
            track.metadata.bpm_set_by_user = typed_bpm.is_some();
            store.save_track(track.clone()).expect("save track");
            if measured {
                let analysis = TrackAnalysis {
                    bpm: Some(tempo(12_800)),
                    key: None,
                    beat_grid: Some(
                        BeatGrid::new(tempo(12_800), std::time::Duration::ZERO, 1).expect("grid"),
                    ),
                    waveform_preview: empty.clone(),
                    waveform_detail: empty.clone(),
                    acoustics: None,
                };
                let bpm_only = AnalysisCapabilities {
                    bpm: true,
                    key: false,
                    audio: false,
                };
                store
                    .record_analysis(
                        track.id,
                        &analysis,
                        bpm_only,
                        AnalysisContext {
                            versions: sustain_analysis::ANALYZER_VERSIONS,
                            now_unix: 0,
                        },
                    )
                    .expect("record analysis");
            }
        }
        let runtime = ApplicationRuntime::new()
            .with_library_services(
                std::sync::Arc::new(store),
                std::sync::Arc::new(CountingMetadataService::default()),
            )
            .expect("library services");

        let readiness = runtime.device_analysis_readiness(&device.id);
        assert_eq!(readiness.total, 3);
        assert_eq!(readiness.missing_bpm, 1);
        assert_eq!(readiness.missing_beat_grid, 2);
    }

    #[test]
    fn a_ticked_artist_selects_the_tracks_of_every_spelling_of_the_name() {
        let tracks = [
            library_track(1, "a.mp3", "Daft Punk"),
            library_track(2, "b.mp3", " DAFT PUNK "),
            library_track(3, "c.mp3", "Daft Punk feat. Pharrell"),
            library_track(4, "d.mp3", "Bjo\u{308}rk"),
            library_track(5, "e.mp3", "Bjork"),
            library_track(6, "f.mp3", " "),
        ];
        let by_artist = ArtistTracks::of(&tracks);
        let ids = |artist: &str| -> Vec<i64> {
            by_artist
                .by(artist)
                .iter()
                .map(|track_id| track_id.get())
                .collect()
        };

        assert_eq!(ids("daft punk"), [1, 2]);
        // A composed and a decomposed accent spell one name; a missing
        // accent spells another.
        assert_eq!(ids("Bj\u{f6}rk"), [4]);
        assert_eq!(ids(" "), Vec::<i64>::new());
    }

    #[test]
    fn checked_only_sync_filters_tracks_and_playlist_indices() {
        let temp = tempfile::tempdir().expect("sources");
        let (store, id) = store_with_manifest();
        let mut device = store.sync_device(&id).expect("read").expect("device");
        device.layout = DeviceLayout::M3u;
        store
            .save_device_artist_selection(&id, &["Artist".into()])
            .expect("artist");
        for (number, path) in [(1, "a.mp3"), (2, "b.mp3")] {
            std::fs::write(temp.path().join(path), b"audio").expect("audio");
            let mut track = library_track(number, path, "Artist");
            track.checked = number == 1;
            store.save_track(track).expect("track");
        }
        let playlist_id = sustain_domain::PlaylistId::new(1).expect("playlist id");
        store
            .save_playlist(sustain_domain::Playlist {
                id: playlist_id,
                name: "Mix".into(),
                parent_folder_id: None,
                position: 0,
                entries: vec![
                    sustain_domain::PlaylistEntry {
                        playlist_id,
                        track_id: TrackId::new(1).expect("id"),
                        position: 0,
                    },
                    sustain_domain::PlaylistEntry {
                        playlist_id,
                        track_id: TrackId::new(2).expect("id"),
                        position: 1,
                    },
                ],
            })
            .expect("playlist");
        store
            .save_device_selection(&id, &[sustain_domain::PlaylistItem::Playlist(playlist_id)])
            .expect("selection");
        let mount = DeviceMountIdentity {
            device_id: id.clone(),
            target: DeviceTarget::Filesystem {
                mount_path: temp.path().join("unused-device"),
            },
            volume_id: None,
        };
        for (checked_only, count) in [(true, 1), (false, 2)] {
            device.checked_only = checked_only;
            store.save_sync_device(&device).expect("device");
            let request = build_worker_sync_request(
                &store,
                &mount,
                Some(temp.path()),
                &crate::LocalClock,
                "2026-11-27".into(),
                false,
                &|| false,
                None,
                None,
                &DeviceSyncOptions::default(),
                None,
            )
            .expect("request")
            .expect("not cancelled");
            assert_eq!(request.tracks.len(), count);
            assert_eq!(request.playlists.len(), 2);
            assert!(
                request
                    .playlists
                    .iter()
                    .all(|playlist| playlist.track_indices.len() == count)
            );
            assert_eq!(request.tracks[0].track_id, TrackId::new(1).expect("id"));
            if checked_only {
                assert_eq!(request.playlists[0].track_indices, vec![0]);
            }
        }
    }

    #[test]
    fn artist_selection_resolves_to_an_artist_playlist() {
        let temp = tempfile::tempdir().expect("tempdir");
        std::fs::write(temp.path().join("artist-track.mp3"), b"audio").expect("source file");
        std::fs::write(temp.path().join("other-track.mp3"), b"audio").expect("source file");

        let store = SqliteLibraryStore::open_in_memory().expect("in-memory SQLite store");
        let device = SyncDevice {
            checked_only: false,
            id: SyncDeviceId::new("artist-device").expect("device id"),
            label: "USB".to_owned(),
            kind: DeviceKind::UsbDrive,
            layout: DeviceLayout::M3u,
            sub_path: DeviceRelativePath::root(),
            files_per_folder_cap: FilesPerFolderCap::Unlimited,
            volume_id: None,
        };
        store.save_sync_device(&device).expect("save device");
        store
            .save_device_artist_selection(&device.id, &["Artist A".to_owned()])
            .expect("save artist selection");
        store
            .save_track(library_track(1, "artist-track.mp3", "Artist A"))
            .expect("save selected track");
        store
            .save_track(library_track(2, "other-track.mp3", "Other Artist"))
            .expect("save unselected track");

        let request = build_worker_sync_request(
            &store,
            &DeviceMountIdentity {
                device_id: device.id,
                target: DeviceTarget::Filesystem {
                    mount_path: "/tmp/device".into(),
                },
                volume_id: None,
            },
            Some(temp.path()),
            &crate::LocalClock,
            "2026-06-14".to_owned(),
            false,
            &|| false,
            None,
            None,
            &DeviceSyncOptions::default(),
            None,
        )
        .expect("request result")
        .expect("not cancelled");

        assert_eq!(request.tracks.len(), 1);
        assert_eq!(request.playlists.len(), 1);
        assert_eq!(request.playlists[0].name, "Artist A");
        assert_eq!(request.playlists[0].track_indices, vec![0]);
        assert_eq!(
            request.tracks[0].track_id,
            TrackId::new(1).expect("track id")
        );
    }

    #[test]
    fn removal_preview_never_invokes_ffmpeg_for_uncached_audio() {
        use std::sync::Arc;
        let temp = tempfile::tempdir().expect("carpeta de prueba");
        // Sustain300e: audio deliberadamente no convertible. El plan solo necesita stat.
        std::fs::write(temp.path().join("source.flac"), b"not audio").expect("fuente");
        let store = Arc::new(SqliteLibraryStore::open_in_memory().expect("base"));
        let device = SyncDevice {
            checked_only: false,
            id: SyncDeviceId::new("preview-no-ffmpeg").expect("id"),
            label: "Prueba".into(),
            kind: DeviceKind::Ipod,
            layout: DeviceLayout::Ipod,
            sub_path: DeviceRelativePath::root(),
            files_per_folder_cap: FilesPerFolderCap::Unlimited,
            volume_id: None,
        };
        store.save_sync_device(&device).expect("dispositivo");
        store
            .save_track(library_track(1, "source.flac", "Prueba"))
            .expect("pista");
        let calls = crate::ipod_transcode::ffmpeg_calls();
        for compact in [None, Some(128)] {
            let snapshot = super::DevicePlanPreparation {
                mount: DeviceMountIdentity {
                    device_id: device.id.clone(),
                    target: DeviceTarget::Filesystem {
                        mount_path: temp.path().into(),
                    },
                    volume_id: None,
                },
                store: store.clone(),
                library_path: Some(temp.path().into()),
                clock: Arc::new(crate::LocalClock),
                export_date: "2026-11-29".into(),
                convert_kbps: compact,
                manual_tracks: None,
                sync_options: DeviceSyncOptions {
                    entire_music_library: true,
                    ..Default::default()
                },
                sync_movies: false,
                sync_unwatched_tv_shows: false,
            }
            .run(&|| false)
            .expect("sin cancelar")
            .expect("solo plan");
            assert!(snapshot.plan.is_some());
        }
        assert_eq!(crate::ipod_transcode::ffmpeg_calls(), calls);
        assert_eq!(
            std::fs::read(temp.path().join("source.flac")).expect("fuente"),
            b"not audio"
        );
    }

    #[test]
    fn removal_preview_uses_prepared_music_and_podcast_paths() {
        use std::sync::Arc;
        use sustain_device_sync::{DeviceRoot, engine};
        use sustain_library_store::podcasts::PodcastStoreCommand;

        // Sustain300e: WAV a 96 kHz no entra al plan crudo; la copia lo convierte
        // a M4A. También comprobamos el perfil AAC que usan los iPods compactos.
        for compact in [None, Some(128)] {
            let temp = tempfile::tempdir().expect("carpeta de prueba");
            let audio = temp.path().join("source.wav");
            let status = std::process::Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:sample_rate=96000:duration=0.1",
                ])
                .arg(&audio)
                .status()
                .expect("ffmpeg");
            assert!(status.success());
            let store = Arc::new(SqliteLibraryStore::open_in_memory().expect("base"));
            let device = SyncDevice {
                checked_only: false,
                id: SyncDeviceId::new("preview-test").expect("id"),
                label: "Prueba".into(),
                kind: DeviceKind::Ipod,
                layout: DeviceLayout::Ipod,
                sub_path: DeviceRelativePath::root(),
                files_per_folder_cap: FilesPerFolderCap::Unlimited,
                volume_id: None,
            };
            store.save_sync_device(&device).expect("dispositivo");
            let mut music = library_track(1, "source.wav", "Prueba");
            music.metadata = sustain_metadata::LoftyMetadataService
                .read_initial_tags(&audio)
                .expect("etiquetas")
                .metadata;
            music.metadata.lyrics = Some("Letra de prueba".into());
            store.save_track(music).expect("música");
            let feed = sustain_metadata_remote::podcasts::parse_feed(
                    "<rss><channel><title>Prueba</title><item><guid>one</guid><enclosure url=\"https://example.org/one.wav\"/></item></channel></rss>"
                ).expect("feed");
            let subscription = store
                .save_podcast_feed("https://example.org/rss", &feed, 1)
                .expect("suscripción");
            store
                .set_podcast_download(subscription, "one", audio.to_str())
                .expect("descarga");
            store
                .podcast_command(PodcastStoreCommand::SetDevicePolicy {
                    device: device.id.as_str().into(),
                    mode: -1,
                })
                .expect("política");
            let mount = DeviceMountIdentity {
                device_id: device.id.clone(),
                target: DeviceTarget::Filesystem {
                    mount_path: temp.path().into(),
                },
                volume_id: None,
            };
            let options = DeviceSyncOptions {
                entire_music_library: true,
                ..Default::default()
            };
            let request = || {
                let mut request = build_worker_sync_request(
                    store.as_ref(),
                    &mount,
                    Some(temp.path()),
                    &crate::LocalClock,
                    "2026-11-29".into(),
                    true,
                    &|| false,
                    compact,
                    None,
                    &options,
                    None,
                )
                .expect("solicitud")
                .expect("sin cancelar");
                for track in &mut request.tracks {
                    track.lyrics = Some("Letra de prueba".into());
                }
                request
            };
            let mut planned = request();
            let calls = crate::ipod_transcode::ffmpeg_calls();
            for track in &mut planned.tracks {
                crate::ipod_transcode::plan_for_ipod(track, compact).expect("solo plan");
                assert_eq!(track.extension, "m4a");
                assert_eq!(
                    track.sample_rate_hz,
                    if compact.is_some() { 44_100 } else { 48_000 }
                );
            }
            assert_eq!(crate::ipod_transcode::ffmpeg_calls(), calls);
            let transport = DeviceRoot::open(temp.path()).expect("transporte");
            let prepared = prepare_sync_request(
                request(),
                store.as_ref(),
                &sustain_metadata::LoftyMetadataService,
                Some(&transport),
                &mut |_| {},
                &|| false,
                compact,
            )
            .expect("preparación")
            .expect("sin cancelar");
            assert_eq!(prepared.tracks.len(), 2);
            for (planned, actual) in planned.tracks.iter().zip(&prepared.tracks) {
                assert_eq!(planned.source_path, actual.source_path);
                assert_eq!(planned.extension, actual.extension);
                assert_eq!(planned.sample_rate_hz, actual.sample_rate_hz);
                assert_eq!(planned.bit_depth, actual.bit_depth);
                assert_eq!(planned.bitrate_kbps, actual.bitrate_kbps);
            }
            let paths = [
                "iPod_Control/Music/F01/S000001.m4a",
                "iPod_Control/Music/F05/SZ1CI99JJ7475.m4a",
            ];
            let manifest: Vec<_> = prepared
                .tracks
                .iter()
                .zip(paths)
                .map(|(track, relative)| {
                    assert_eq!(track.extension, "m4a");
                    let path = temp.path().join(relative);
                    std::fs::create_dir_all(path.parent().expect("carpeta")).expect("carpetas");
                    std::fs::copy(&track.source_path, path).expect("audio simulado");
                    SyncManifestEntry {
                        track_id: track.track_id,
                        on_device_path: DeviceRelativePath::new(relative).expect("ruta"),
                        fingerprint: track.source.fingerprint_token(),
                        anlz: None,
                        source_state: track.manifest_source_state.clone(),
                    }
                })
                .collect();
            store
                .save_device_manifest(&device.id, &manifest)
                .expect("manifiesto");
            assert_eq!(
                engine::plan(&transport, &request())
                    .expect("plan crudo")
                    .to_remove
                    .len(),
                2
            );
            let preview = || {
                super::DevicePlanPreparation {
                    mount: mount.clone(),
                    store: store.clone(),
                    library_path: Some(temp.path().into()),
                    clock: Arc::new(crate::LocalClock),
                    export_date: "2026-11-29".into(),
                    convert_kbps: compact,
                    manual_tracks: None,
                    sync_options: options.clone(),
                    sync_movies: false,
                    sync_unwatched_tv_shows: false,
                }
                .run(&|| false)
                .expect("sin cancelar")
                .expect("vista previa")
                .plan
                .expect("plan")
            };
            let calls = crate::ipod_transcode::ffmpeg_calls();
            let first = preview();
            assert!(
                first.to_remove.is_empty(),
                "{compact:?} quita {:?}",
                first.to_remove
            );
            assert_eq!(
                first.to_update, 1,
                "la música sin cambios no cuenta; solo el episodio convertido, que se confirma al sincronizar"
            );
            assert!(
                preview().to_remove.is_empty(),
                "no vuelve a pedir quitar los mismos archivos"
            );
            store
                .mark_podcast_listened(subscription, "one", true, 1)
                .expect("escuchado");
            let removals = preview().to_remove;
            assert_eq!(
                crate::ipod_transcode::ffmpeg_calls(),
                calls,
                "la vista previa no invoca ffmpeg"
            );
            assert_eq!(removals.len(), 1);
            assert_eq!(removals[0], manifest[1].on_device_path);
        }
    }

    #[test]
    fn manual_manage_uses_manual_tracks_instead_of_playlists_and_artists() {
        let temp = tempfile::tempdir().expect("tempdir");
        std::fs::write(temp.path().join("artist-track.mp3"), b"audio").expect("source file");
        std::fs::write(temp.path().join("manual-track.mp3"), b"audio").expect("source file");

        let store = SqliteLibraryStore::open_in_memory().expect("in-memory SQLite store");
        let device = SyncDevice {
            checked_only: true,
            id: SyncDeviceId::new("manual-device").expect("device id"),
            label: "iPod".to_owned(),
            kind: DeviceKind::Ipod,
            layout: DeviceLayout::Ipod,
            sub_path: DeviceRelativePath::root(),
            files_per_folder_cap: FilesPerFolderCap::Unlimited,
            volume_id: None,
        };
        store.save_sync_device(&device).expect("save device");
        store
            .save_device_artist_selection(&device.id, &["Artist A".to_owned()])
            .expect("save artist selection");
        store
            .save_track(library_track(1, "artist-track.mp3", "Artist A"))
            .expect("save artist track");
        let mut manual_track = library_track(2, "manual-track.mp3", "Other Artist");
        manual_track.checked = false;
        store.save_track(manual_track).expect("save manual track");

        let manual_ids = [TrackId::new(2).expect("id")];
        let request = build_worker_sync_request(
            &store,
            &DeviceMountIdentity {
                device_id: device.id,
                target: DeviceTarget::Filesystem {
                    mount_path: temp.path().join("unused-ipod"),
                },
                volume_id: None,
            },
            Some(temp.path()),
            &crate::LocalClock,
            "2026-11-28".to_owned(),
            false,
            &|| false,
            None,
            Some(&manual_ids),
            &DeviceSyncOptions::default(),
            None,
        )
        .expect("request result")
        .expect("not cancelled");

        assert_eq!(request.tracks.len(), 1);
        assert_eq!(request.tracks[0].track_id, TrackId::new(2).expect("id"));
        assert!(request.playlists.is_empty());
    }

    /// A drive first seen before Sustain told iPods apart is an iPod once
    /// discovery says so: it keeps an M3U layout, which an iPod running
    /// Rockbox reads, and trades a Pioneer one for the iPod layout.
    #[test]
    fn a_device_found_to_be_an_ipod_is_offered_the_ipod_layouts() {
        let runtime = ApplicationRuntime::new()
            .with_library_services(
                std::sync::Arc::new(SqliteLibraryStore::open_in_memory().expect("store")),
                std::sync::Arc::new(CountingMetadataService::default()),
            )
            .expect("library services");
        let new_ipod = ConnectedDevice {
            kind: DeviceKind::Ipod,
            ..connected("new-ipod", "/mnt/new-ipod")
        };
        let config = runtime.ensure_device_config(&new_ipod).expect("config");
        assert_eq!(config.layout, DeviceLayout::Ipod);

        for (before, after) in [
            (DeviceLayout::M3u, DeviceLayout::M3u),
            (DeviceLayout::Pioneer, DeviceLayout::Ipod),
        ] {
            let drive = connected("old-ipod", "/mnt/old-ipod");
            let mut stored = runtime.ensure_device_config(&drive).expect("config");
            stored.layout = before;
            runtime.persist_device(&stored).expect("persist");
            let ipod = ConnectedDevice {
                kind: DeviceKind::Ipod,
                ..drive
            };
            let config = runtime.ensure_device_config(&ipod).expect("config");
            assert_eq!((config.kind, config.layout), (DeviceKind::Ipod, after));
            assert_eq!(runtime.device_config(&ipod.id), Some(config));
            runtime
                .library_store
                .as_ref()
                .expect("store")
                .delete_sync_device(&ipod.id)
                .expect("forget");
        }
    }

    /// Each plan the planner could not make is reported with what
    /// stopped it, apart from the sync outcomes; the plan dropped, or
    /// another asked for, takes back a report still waiting to be read
    /// (#348, A8-28).
    #[test]
    fn a_planning_failure_is_reported_until_its_plan_is_replaced() {
        let mut runtime = ApplicationRuntime::new()
            .with_library_services(
                std::sync::Arc::new(SqliteLibraryStore::open_in_memory().expect("store")),
                std::sync::Arc::new(CountingMetadataService::default()),
            )
            .expect("library services");
        let device = connected("stick", "/mnt/stick");
        // Plans the device to `result`, as a selection change does.
        let plan = |runtime: &mut ApplicationRuntime, result| {
            runtime.invalidate_device_sync_plan();
            runtime.request_device_sync_plan(&device);
            let generation = runtime
                .device_plan_cache
                .as_ref()
                .expect("plan requested")
                .generation;
            assert!(runtime.apply_device_plan_result(DevicePlanResult {
                generation,
                mount: mount_identity(&device),
                result,
            }));
        };
        let reports = |runtime: &ApplicationRuntime| -> Vec<(crate::NotificationCategory, String)> {
            runtime
                .notifications()
                .ephemeral_queue()
                .iter()
                .map(|notification| (notification.category, notification.body.clone()))
                .collect()
        };
        let planning = |detail: &str| {
            (
                crate::NotificationCategory::DeviceSyncPlanning,
                format!("Could not plan the device sync: {detail}"),
            )
        };
        let too_long = "/mnt/stick/Music/Mix.m3u8: File name too long";
        let made = || {
            Ok(DevicePlanSnapshot {
                plan: None,
                capacity: DeviceCapacity::default(),
            })
        };
        // An earlier report holds the lane, as a sync outcome would.
        runtime.push_ephemeral_notification(
            crate::NotificationCategory::DeviceSync,
            crate::NotificationSeverity::Info,
            "Synced".to_owned(),
        );
        let synced = (crate::NotificationCategory::DeviceSync, "Synced".to_owned());

        plan(&mut runtime, Err(too_long.to_owned()));
        assert_eq!(
            runtime.device_sync_plan_state(&device),
            DeviceSyncPlanState::Unavailable
        );
        assert_eq!(reports(&runtime), [synced.clone(), planning(too_long)]);
        plan(&mut runtime, Err(too_long.to_owned()));
        assert_eq!(reports(&runtime), [synced.clone(), planning(too_long)]);
        plan(&mut runtime, made());
        assert_eq!(reports(&runtime), std::slice::from_ref(&synced));
        plan(&mut runtime, Err(too_long.to_owned()));
        runtime.invalidate_device_sync_plan();
        assert_eq!(reports(&runtime), std::slice::from_ref(&synced));
        // Another device planned takes back what the last one's said.
        plan(&mut runtime, Err(too_long.to_owned()));
        runtime.request_device_sync_plan(&connected("card", "/mnt/card"));
        assert_eq!(reports(&runtime), [synced]);
    }

    /// A plan that cannot even be asked for says why, as one the planner
    /// fails does.
    #[test]
    fn a_plan_without_a_library_is_reported() {
        let mut runtime = ApplicationRuntime::new();

        runtime.request_device_sync_plan(&connected("stick", "/mnt/stick"));

        let reported = runtime
            .notifications()
            .current_ephemeral()
            .expect("the failure is reported");
        assert_eq!(
            reported.category,
            crate::NotificationCategory::DeviceSyncPlanning
        );
        assert_eq!(
            reported.body,
            "Could not plan the device sync: the library is not open"
        );
    }

    #[test]
    fn runtime_discards_stale_plan_generation() {
        let mut runtime = ApplicationRuntime::new();
        let first = connected("first", "/mnt/first");
        runtime.request_device_sync_plan(&first);
        let generation = runtime
            .device_plan_cache
            .as_ref()
            .expect("first cache")
            .generation;
        let mount = DeviceMountIdentity {
            device_id: first.id.clone(),
            target: first.target.clone(),
            volume_id: first.volume_id.clone(),
        };
        let second = connected("second", "/mnt/second");
        runtime.request_device_sync_plan(&second);

        assert!(!runtime.apply_device_plan_result(DevicePlanResult {
            generation,
            mount,
            result: Ok(DevicePlanSnapshot {
                plan: None,
                capacity: DeviceCapacity::default(),
            }),
        }));
        assert_eq!(
            runtime.device_sync_plan_state(&second),
            DeviceSyncPlanState::Unavailable
        );
    }

    #[test]
    fn ipod_preparation_reads_each_tracks_cover() {
        let sources = tempfile::tempdir().expect("source directory");
        let first = sources.path().join("first.mp3");
        let second = sources.path().join("second.mp3");
        std::fs::write(&first, b"first source").expect("write first source");
        std::fs::write(&second, b"second source").expect("write second source");
        let mut request = pioneer_request(&[&first, &second]);
        request.device.kind = DeviceKind::Ipod;
        request.device.layout = DeviceLayout::Ipod;
        let store = store_with_tracks_of(&request);
        let metadata = CountingMetadataService::default();

        prepare_sync_request(
            request,
            &store,
            &metadata,
            None,
            &mut |_| {},
            &|| false,
            None,
        )
        .expect("preparation succeeds")
        .expect("preparation is not cancelled");

        assert_eq!(metadata.artwork_reads(), 2);
    }

    #[test]
    fn podcast_cover_is_prepared_separately_and_embedded_art_wins() {
        let temp = tempfile::tempdir().expect("carpeta");
        let audio = temp.path().join("episode.mp3");
        assert!(
            std::process::Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:sample_rate=44100:duration=0.1",
                ])
                .arg(&audio)
                .status()
                .expect("ffmpeg")
                .success()
        );
        let png: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 2, 0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 80, 112,
            104, 0, 0, 1, 100, 0, 225, 199, 19, 201, 246, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96,
            130,
        ];
        let cover = temp.path().join("program.png");
        std::fs::write(&cover, png).expect("portada");
        let mut request = pioneer_request(&[&audio]);
        request.device.kind = DeviceKind::Ipod;
        request.device.layout = DeviceLayout::Ipod;
        request.tracks[0].podcast = Some(sustain_ipod::PodcastInfo {
            media_url: "https://example.org/episode.mp3".into(),
            feed_url: "https://example.org/rss".into(),
            guid: "one".into(),
            bookmark_ms: 0,
            listened: false,
            published_at: None,
        });
        request.tracks[0].fallback_artwork_path = Some(cover.clone());
        let store = SqliteLibraryStore::open_in_memory().expect("base");
        let prepare = |request| {
            prepare_sync_request(
                request,
                &store,
                &sustain_metadata::LoftyMetadataService,
                None,
                &mut |_| {},
                &|| false,
                None,
            )
            .expect("preparar")
            .expect("sin cancelar")
        };
        let original = std::fs::read(&audio).expect("audio");
        let first = prepare(request.clone());
        let sustain_device_sync::PreparedAssets::Ipod(covers) = first.assets() else {
            unreachable!()
        };
        assert_eq!(covers.cover_count(), 1);
        let mut expected = sustain_device_sync::PreparedIpodCovers::new();
        expected.push_track(Some(png));
        assert!(covers.same_contents(&expected));
        assert_eq!(std::fs::read(&audio).expect("original intacto"), original);

        // La imagen puede aparecer después: cambia el catálogo, nunca la huella del audio.
        std::fs::remove_file(&cover).expect("retirar portada");
        let missing = prepare(request.clone());
        let sustain_device_sync::PreparedAssets::Ipod(covers) = missing.assets() else {
            unreachable!()
        };
        assert_eq!(covers.cover_count(), 0);
        assert_eq!(
            first.tracks[0].source.fingerprint_token(),
            missing.tracks[0].source.fingerprint_token()
        );

        sustain_metadata::LoftyMetadataService
            .write_artwork(&audio, Some(png.to_vec()))
            .expect("etiqueta de prueba");
        std::fs::write(&cover, b"imagen alternativa invalida").expect("alternativa");
        let embedded = std::fs::read(&audio).expect("audio con etiqueta");
        let prepared = prepare(request);
        let sustain_device_sync::PreparedAssets::Ipod(covers) = prepared.assets() else {
            unreachable!()
        };
        assert!(
            covers.same_contents(&expected),
            "la etiqueta tiene prioridad"
        );
        assert_eq!(std::fs::read(&audio).expect("audio intacto"), embedded);
    }

    #[test]
    fn ipod_incremental_preparation_matches_full_and_is_fast_on_hundreds_of_tracks() {
        const COUNT: usize = 300;
        let sources = tempfile::tempdir().expect("source directory");
        let mut paths = Vec::with_capacity(COUNT);
        for index in 0..COUNT {
            let path = sources.path().join(format!("track_{index:04}.mp3"));
            std::fs::write(&path, format!("synthetic audio payload #{index}"))
                .expect("write synthetic track");
            paths.push(path);
        }
        let path_refs: Vec<&std::path::Path> =
            paths.iter().map(std::path::PathBuf::as_path).collect();
        let make_request = || {
            let mut req = pioneer_request(&path_refs);
            req.device.kind = DeviceKind::Ipod;
            req.device.layout = DeviceLayout::Ipod;
            req
        };

        let store = store_with_tracks_of(&make_request());
        let metadata = CountingMetadataService::default();

        // 1.ª pasada: preparación completa (caché fría).
        let mut first_ticks = Vec::new();
        let full = prepare_sync_request(
            make_request(),
            &store,
            &metadata,
            None,
            &mut |tick| first_ticks.push(tick),
            &|| false,
            None,
        )
        .expect("full preparation succeeds")
        .expect("not cancelled");
        assert_eq!(metadata.artwork_reads(), COUNT);
        assert_eq!(
            first_ticks.first(),
            Some(&SyncProgress {
                stage: SyncStage::CheckingChanges,
                completed: 0,
                total: COUNT,
            })
        );
        assert_eq!(
            first_ticks.last(),
            Some(&SyncProgress {
                stage: SyncStage::Preparing,
                completed: COUNT,
                total: COUNT,
            })
        );

        // 2.ª pasada sin cambios: debe reutilizar la caché sin abrir archivos ni leer carátulas.
        let mut second_ticks = Vec::new();
        let started = std::time::Instant::now();
        let incremental = prepare_sync_request(
            make_request(),
            &store,
            &metadata,
            None,
            &mut |tick| second_ticks.push(tick),
            &|| false,
            None,
        )
        .expect("incremental preparation succeeds")
        .expect("not cancelled");
        let elapsed = started.elapsed();

        assert_eq!(
            metadata.artwork_reads(),
            COUNT,
            "second pass must not re-read artwork"
        );
        assert_eq!(
            second_ticks,
            vec![SyncProgress {
                stage: SyncStage::CheckingChanges,
                completed: 0,
                total: COUNT,
            }]
        );
        assert_eq!(incremental.tracks.len(), full.tracks.len());
        for (inc, orig) in incremental.tracks.iter().zip(&full.tracks) {
            assert_eq!(inc.track_id, orig.track_id);
            assert_eq!(inc.source_path, orig.source_path);
            assert_eq!(inc.extension, orig.extension);
            assert_eq!(inc.sample_rate_hz, orig.sample_rate_hz);
            assert_eq!(inc.bit_depth, orig.bit_depth);
            assert_eq!(inc.bitrate_kbps, orig.bitrate_kbps);
            assert_eq!(inc.plays.sound_check, orig.plays.sound_check);
            assert_eq!(inc.source, orig.source);
        }
        let (
            sustain_device_sync::PreparedAssets::Ipod(inc_covers),
            sustain_device_sync::PreparedAssets::Ipod(full_covers),
        ) = (incremental.assets(), full.assets())
        else {
            unreachable!("expected iPod prepared assets");
        };
        assert!(inc_covers.same_contents(full_covers));
        eprintln!(
            "Sustain300e: segunda preparación incremental de {COUNT} pistas sin cambios: {elapsed:?}"
        );
        assert!(
            elapsed < std::time::Duration::from_secs(5),
            "incremental preparation took too long: {elapsed:?}"
        );
    }

    #[test]
    fn ipod_incremental_preparation_invalidates_only_changed_tracks() {
        let sources = tempfile::tempdir().expect("source directory");
        let first = sources.path().join("first.mp3");
        let second = sources.path().join("second.mp3");
        let third = sources.path().join("third.mp3");
        std::fs::write(&first, b"first audio").expect("write first");
        std::fs::write(&second, b"second audio").expect("write second");
        std::fs::write(&third, b"third audio").expect("write third");
        let make_request = || {
            let mut req = pioneer_request(&[&first, &second, &third]);
            req.device.kind = DeviceKind::Ipod;
            req.device.layout = DeviceLayout::Ipod;
            req
        };
        let store = store_with_tracks_of(&make_request());
        let metadata = CountingMetadataService::default();

        prepare_sync_request(
            make_request(),
            &store,
            &metadata,
            None,
            &mut |_| {},
            &|| false,
            None,
        )
        .expect("first pass")
        .expect("not cancelled");
        assert_eq!(metadata.artwork_reads(), 3);

        // Cambiamos solo el segundo archivo (cambia tamaño y contenido).
        std::fs::write(&second, b"second audio updated with more bytes").expect("rewrite second");
        let mut ticks = Vec::new();
        let updated = prepare_sync_request(
            make_request(),
            &store,
            &metadata,
            None,
            &mut |tick| ticks.push(tick),
            &|| false,
            None,
        )
        .expect("second pass")
        .expect("not cancelled");

        assert_eq!(
            metadata.artwork_reads(),
            4,
            "only the changed track is re-read"
        );
        assert_eq!(
            ticks,
            vec![
                SyncProgress {
                    stage: SyncStage::CheckingChanges,
                    completed: 0,
                    total: 3,
                },
                SyncProgress {
                    stage: SyncStage::Preparing,
                    completed: 1,
                    total: 1,
                },
            ]
        );
        assert_eq!(updated.tracks.len(), 3);
    }

    #[test]
    fn sound_check_mide_aac_reutilizado_sin_reconvertir() {
        // Sustain300e: señal sintética; no usa biblioteca ni dispositivos reales.
        let dir = tempfile::tempdir().expect("temporal");
        let source = dir.path().join("tone.wav");
        assert!(
            std::process::Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=997:duration=2",
                    "-af",
                    "volume=8dB"
                ])
                .arg(&source)
                .status()
                .expect("ffmpeg")
                .success()
        );
        let req = pioneer_request(&[&source]);
        let mut original = req.tracks[0].clone();
        original.extension = "wav".to_owned();
        let mut converted = original.clone();
        let profile = super::sync_prep_profile_key(DeviceLayout::Ipod, Some(128));
        let old_hash = super::sync_prep_options_hash(&profile, &original, Some(-9.1));
        let new_hash = super::sync_prep_options_hash_version(&profile, &original, Some(-9.1), 2);
        assert_ne!(old_hash, new_hash, "invalida el Sound Check anterior");
        assert!(crate::ipod_transcode::attenuates_for_ipod(
            &original,
            Some(128)
        ));
        assert!(!crate::ipod_transcode::attenuates_for_ipod(&original, None));
        crate::ipod_transcode::convert_for_ipod(&mut converted, Some(128)).expect("convierte");
        let before = crate::ipod_transcode::measured_sound_check(&source).expect("origen");
        let after =
            crate::ipod_transcode::measured_sound_check(&converted.source_path).expect("copia");
        let compensation = 10.0 * (f64::from(before) / f64::from(after)).log10();
        assert!(
            // Sustain300e: esta señal deja margen; la receta nueva aplica -2 dB,
            // y Sound Check debe compensar esa ganancia medida en la copia final.
            (compensation - 2.0).abs() < 0.4,
            "compensación: {compensation}"
        );
        let bytes = std::fs::read(&converted.source_path).expect("AAC");
        let mtime = std::fs::metadata(&converted.source_path)
            .expect("stat")
            .modified()
            .expect("mtime");
        let mut reused = original;
        crate::ipod_transcode::convert_for_ipod(&mut reused, Some(128)).expect("reutiliza");
        assert_eq!(reused.source_path, converted.source_path);
        assert_eq!(std::fs::read(&reused.source_path).expect("AAC"), bytes);
        assert_eq!(
            std::fs::metadata(&reused.source_path)
                .expect("stat")
                .modified()
                .expect("mtime"),
            mtime
        );
        assert_eq!(
            crate::ipod_transcode::measured_sound_check(&reused.source_path).expect("mide caché"),
            after
        );
        std::fs::remove_file(&reused.source_path).expect("limpia caché sintética");
    }

    #[test]
    fn shuffle_sound_check_en_audio_y_cache_independiente() {
        use crate::ipod_transcode as audio;
        let dir = tempfile::tempdir().expect("temporal");
        // Sustain300e: señales sintéticas, incluida una con cresta que limita la ganancia.
        for (index, signal) in [
            "sine=frequency=997:duration=3",
            "aevalsrc=0.8*sin(2*PI*997*t)*lt(mod(t\\,1)\\,0.01):s=44100:d=3",
        ]
        .iter()
        .enumerate()
        {
            let source = dir.path().join(format!("shuffle-{index}.wav"));
            assert!(
                std::process::Command::new("ffmpeg")
                    .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", signal])
                    .arg(&source)
                    .status()
                    .expect("ffmpeg")
                    .success()
            );
            let original_bytes = std::fs::read(&source).expect("lee original");
            let mut track = pioneer_request(&[&source]).tracks.remove(0);
            track.extension = "wav".into();
            let original = track.clone();
            let mut projected = original.clone();
            audio::plan_for_shuffle(&mut projected, Some(128), None).expect("proyecta");
            assert!(audio::convert_for_shuffle(&mut track, Some(128), None).expect("convierte"));
            assert_eq!(track.source_path, projected.source_path);
            assert_eq!(track.bitrate_kbps, Some(128), "respeta la tasa elegida");
            assert_eq!(track.plays.sound_check, 0);
            assert_eq!(
                std::fs::read(&source).expect("original intacto"),
                original_bytes
            );
            let peak = std::process::Command::new("ffmpeg")
                .args(["-nostdin", "-hide_banner", "-i"])
                .arg(&track.source_path)
                .args(["-af", "ebur128=peak=true", "-f", "null", "-"])
                .output()
                .expect("mide");
            let report = String::from_utf8_lossy(&peak.stderr);
            let peak = report
                .lines()
                .filter_map(|line| line.trim().strip_prefix("Peak:"))
                .filter_map(|value| value.split_whitespace().next()?.parse::<f64>().ok())
                .next_back()
                .expect("pico");
            assert!(peak <= -0.3, "pico {peak}");
            if index == 0 {
                let sc = audio::measured_sound_check(&track.source_path).expect("LUFS");
                assert!((-10.0 * (f64::from(sc) / 1000.0).log10()).abs() < 0.3);
            } else {
                assert!(
                    audio::measured_sound_check(&track.source_path).expect("LUFS") < 900,
                    "la cresta impide llegar a -16 LUFS"
                );
            }
            let modified = std::fs::metadata(&track.source_path)
                .expect("stat")
                .modified()
                .expect("mtime");
            let mut reused = original.clone();
            audio::convert_for_shuffle(&mut reused, Some(128), None).expect("caché");
            assert_eq!(reused.source_path, track.source_path);
            assert_eq!(
                std::fs::metadata(&reused.source_path)
                    .expect("stat")
                    .modified()
                    .expect("mtime"),
                modified
            );
            let old_profile = super::sync_prep_profile_key(DeviceLayout::Ipod, Some(128));
            assert_ne!(
                super::sync_prep_options_hash(&old_profile, &original, None),
                super::sync_prep_options_hash("ipod-shuffle-sc1", &original, None)
            );
        }
    }

    #[test]
    fn shuffle_mp3_aac_directos_respetan_umbral_de_un_db() {
        use crate::ipod_transcode as audio;
        let dir = tempfile::tempdir().expect("temporal");
        for extension in ["mp3", "m4a"] {
            let source = dir.path().join(format!("tone.{extension}"));
            assert!(
                std::process::Command::new("ffmpeg")
                    .args([
                        "-nostdin",
                        "-v",
                        "error",
                        "-f",
                        "lavfi",
                        "-i",
                        "sine=frequency=997:duration=2",
                        "-b:a",
                        "192k"
                    ])
                    .arg(&source)
                    .status()
                    .expect("ffmpeg")
                    .success()
            );
            let bytes = std::fs::read(&source).expect("lee fuente");
            let mut original = pioneer_request(&[&source]).tracks.remove(0);
            original.extension = extension.into();
            original.bitrate_kbps = Some(192);
            for level in [-15.0, -16.0, -17.0] {
                let mut track = original.clone();
                assert!(
                    !audio::convert_for_shuffle(&mut track, Some(256), Some(level)).expect("copia")
                );
                assert_eq!(track.source_path, source);
            }
            for level in [-11.1, -13.9, -13.5, -17.1] {
                let mut track = original.clone();
                let mut projected = original.clone();
                audio::plan_for_shuffle(&mut projected, Some(256), Some(level)).expect("plan");
                assert!(
                    audio::convert_for_shuffle(&mut track, Some(256), Some(level)).expect("AAC")
                );
                assert_eq!(track.source_path, projected.source_path);
                assert_ne!(track.source_path, source);
                assert_eq!(track.extension, "m4a");
                assert_eq!(track.bitrate_kbps, Some(256));
            }
            assert_eq!(std::fs::read(&source).expect("original"), bytes);
        }
    }

    // Sustain300e: audio decodificable para probar manifiestos y Sound Check sin datos reales.
    fn write_audio_fixture(path: &std::path::Path, codec: &str) {
        assert!(
            std::process::Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=997:sample_rate=44100:duration=1",
                    "-c:a",
                    codec,
                ])
                .arg(path)
                .status()
                .expect("ffmpeg sintético")
                .success()
        );
    }

    #[test]
    fn ipod_manifest_skips_unchanged_video_and_alac_without_transcode_cache() {
        let sources = tempfile::tempdir().expect("source directory");
        let ipod_dir = tempfile::tempdir().expect("ipod directory");
        let video_src = sources.path().join("movie.mkv");
        let flac_src = sources.path().join("lossless.flac");
        write_audio_fixture(&video_src, "flac");
        write_audio_fixture(&flac_src, "flac");

        // Archivos ya presentes en el iPod (convertidos previamente a m4v y m4a/ALAC).
        let video_on_ipod = "iPod_Control/Music/F01/S000001.m4v";
        let alac_on_ipod = "iPod_Control/Music/F02/S000002.m4a";
        let video_ipod_full = ipod_dir.path().join(video_on_ipod);
        let alac_ipod_full = ipod_dir.path().join(alac_on_ipod);
        std::fs::create_dir_all(video_ipod_full.parent().expect("parent")).expect("mkdir F01");
        std::fs::create_dir_all(alac_ipod_full.parent().expect("parent")).expect("mkdir F02");
        write_audio_fixture(&video_ipod_full, "aac");
        write_audio_fixture(&alac_ipod_full, "alac");

        let make_request = |previous_manifest: Vec<SyncManifestEntry>,
                            compact_kbps: Option<u32>| {
            let mut req = pioneer_request(&[&video_src, &flac_src]);
            req.device.kind = DeviceKind::Ipod;
            req.device.layout = DeviceLayout::Ipod;
            req.compact_kbps = compact_kbps;
            req.tracks[0].extension = "mkv".to_owned();
            req.tracks[1].extension = "flac".to_owned();
            req.previous_manifest = previous_manifest;
            req
        };

        let store = store_with_tracks_of(&make_request(Vec::new(), None));
        let profile_key = super::sync_prep_profile_key(DeviceLayout::Ipod, None);
        let base_req = make_request(Vec::new(), None);
        let video_stat = source_file_stat(&video_src).expect("video stat");
        let flac_stat = source_file_stat(&flac_src).expect("flac stat");
        let video_opts = super::sync_prep_options_hash(&profile_key, &base_req.tracks[0], None);
        let flac_opts = super::sync_prep_options_hash(&profile_key, &base_req.tracks[1], None);

        let manifest = vec![
            SyncManifestEntry {
                track_id: base_req.tracks[0].track_id,
                on_device_path: DeviceRelativePath::new(video_on_ipod).expect("safe path"),
                fingerprint: format!("sha256:{:064x}", 1u64),
                anlz: None,
                source_state: Some(sustain_domain::SyncManifestSourceState {
                    size_bytes: video_stat.size_bytes,
                    modified_at_ns: video_stat.modified_at_ns,
                    options_hash: video_opts,
                }),
            },
            SyncManifestEntry {
                track_id: base_req.tracks[1].track_id,
                on_device_path: DeviceRelativePath::new(alac_on_ipod).expect("safe path"),
                fingerprint: format!("sha256:{:064x}", 2u64),
                anlz: None,
                source_state: Some(sustain_domain::SyncManifestSourceState {
                    size_bytes: flac_stat.size_bytes,
                    modified_at_ns: flac_stat.modified_at_ns,
                    options_hash: flac_opts,
                }),
            },
        ];

        let transport = super::DeviceRoot::open(ipod_dir.path()).expect("open fake ipod");
        let metadata = CountingMetadataService::default();
        let mut ticks = Vec::new();

        // Caché de conversiones y sync_prep_cache completamente vacías:
        // el manifiesto + existencia en el iPod bastan para no lanzar ffmpeg; las carátulas sí
        // se leen, porque el catálogo del iPod se reescribe entero.
        let prepared = prepare_sync_request(
            make_request(manifest.clone(), None),
            &store,
            &metadata,
            Some(&transport),
            &mut |tick| ticks.push(tick),
            &|| false,
            None,
        )
        .expect("preparation succeeds")
        .expect("not cancelled");

        assert_eq!(
            metadata.artwork_reads(),
            2,
            "covers must be read when not cached"
        );
        assert_eq!(
            ticks,
            vec![SyncProgress {
                stage: SyncStage::CheckingChanges,
                completed: 0,
                total: 2,
            }],
            "must not enter Preparing stage (no ffmpeg/transcode)"
        );
        assert_eq!(prepared.tracks[0].extension, "m4v");
        assert_eq!(prepared.tracks[1].extension, "m4a");
        assert_eq!(
            prepared.tracks[0].manifest_source_state,
            manifest[0].source_state
        );
        assert_eq!(
            prepared.tracks[1].manifest_source_state,
            manifest[1].source_state
        );

        // Si el archivo desaparece del iPod, debe detectarlo y volver a preparar solo ese.
        std::fs::remove_file(&video_ipod_full).expect("remove video from ipod");
        let mut missing_ticks = Vec::new();
        let _ = prepare_sync_request(
            make_request(manifest.clone(), None),
            &store,
            &metadata,
            Some(&transport),
            &mut |tick| missing_ticks.push(tick),
            &|| false,
            None,
        )
        .expect("preparation with missing ipod file succeeds")
        .expect("not cancelled");
        assert_eq!(
            missing_ticks,
            vec![
                SyncProgress {
                    stage: SyncStage::CheckingChanges,
                    completed: 0,
                    total: 2,
                },
                SyncProgress {
                    stage: SyncStage::Preparing,
                    completed: 1,
                    total: 1,
                },
            ]
        );
        assert_eq!(
            metadata.artwork_reads(),
            4,
            "one re-prepared track plus the other cover, still not cached"
        );
    }

    #[test]
    fn ipod_unchanged_track_keeps_cover_cached_by_an_older_format() {
        let sources = tempfile::tempdir().expect("source directory");
        let ipod = tempfile::tempdir().expect("ipod directory");
        let source = sources.path().join("song.mp3");
        write_audio_fixture(&source, "libmp3lame");
        let on_ipod = "iPod_Control/Music/F00/SONG.mp3";
        std::fs::create_dir_all(ipod.path().join("iPod_Control/Music/F00")).expect("dirs");
        std::fs::copy(&source, ipod.path().join(on_ipod)).expect("write copy");
        let stat = source_file_stat(&source).expect("stat");
        let make_request = || {
            let mut req = pioneer_request(&[&source]);
            req.device.kind = DeviceKind::Ipod;
            req.device.layout = DeviceLayout::Ipod;
            req
        };
        let store = store_with_tracks_of(&make_request());
        let profile_key = super::sync_prep_profile_key(DeviceLayout::Ipod, None);
        let mut request = make_request();
        let options_hash = super::sync_prep_options_hash(&profile_key, &request.tracks[0], None);
        request.previous_manifest = vec![SyncManifestEntry {
            track_id: request.tracks[0].track_id,
            on_device_path: DeviceRelativePath::new(on_ipod).expect("safe path"),
            fingerprint: format!("sha256:{:064x}", 1u64),
            anlz: None,
            source_state: Some(sustain_domain::SyncManifestSourceState {
                size_bytes: stat.size_bytes,
                modified_at_ns: stat.modified_at_ns,
                options_hash,
            }),
        }];
        let hash = [7u8; 32];
        let edge = sustain_device_sync::PreparedIpodCovers::new().cover_edge();
        store
            .save_sync_cover_cache_batch(
                edge,
                &[(
                    hash,
                    sustain_library_store::CachedPreparedCover {
                        source_bytes: 10,
                        prepared_jpeg: vec![1, 2, 3],
                    },
                )],
            )
            .expect("save cover");
        store
            .save_sync_prep_cache_batch(&[sustain_library_store::SyncPrepCacheEntry {
                track_id: request.tracks[0].track_id,
                profile_key,
                format_version: super::SYNC_PREP_CACHE_VERSION - 1,
                options_hash: "older".to_owned(),
                source_path: source.clone(),
                source_size_bytes: stat.size_bytes,
                source_modified_at_ns: stat.modified_at_ns,
                prepared_path: source.clone(),
                prepared_extension: "mp3".to_owned(),
                prepared_sample_rate_hz: 44_100,
                prepared_bit_depth: 16,
                prepared_bitrate_kbps: None,
                sound_check: 0,
                fingerprint: super::resolve_source_fingerprint(&source, None).expect("fingerprint"),
                cover_hash: Some(hash),
            }])
            .expect("save entry");
        let transport = super::DeviceRoot::open(ipod.path()).expect("open fake ipod");
        let metadata = CountingMetadataService::default();

        let prepared = prepare_sync_request(
            request,
            &store,
            &metadata,
            Some(&transport),
            &mut |_| {},
            &|| false,
            None,
        )
        .expect("preparation succeeds")
        .expect("not cancelled");

        assert_eq!(metadata.artwork_reads(), 0);
        let sustain_device_sync::PreparedAssets::Ipod(covers) = prepared.assets() else {
            unreachable!("expected iPod prepared assets");
        };
        let mut expected = sustain_device_sync::PreparedIpodCovers::new();
        expected.push_prepared_track(Some((hash, 10, vec![1, 2, 3])));
        assert!(covers.same_contents(&expected), "the track lost its cover");
    }

    #[test]
    fn pioneer_preparation_reads_assets_and_reports_progress() {
        let sources = tempfile::tempdir().expect("source directory");
        let first = sources.path().join("first.mp3");
        let second = sources.path().join("second.mp3");
        std::fs::write(&first, b"first source").expect("write first source");
        std::fs::write(&second, b"second source").expect("write second source");
        let request = pioneer_request(&[&first, &second]);
        let store = store_with_tracks_of(&request);
        let metadata = CountingMetadataService::default();
        let mut ticks = Vec::new();

        let prepared = prepare_sync_request(
            request,
            &store,
            &metadata,
            None,
            &mut |tick| ticks.push(tick),
            &|| false,
            None,
        )
        .expect("preparation succeeds")
        .expect("preparation is not cancelled");

        assert_eq!(metadata.artwork_reads(), 2);
        assert_eq!(
            ticks,
            vec![
                SyncProgress {
                    stage: SyncStage::Preparing,
                    completed: 1,
                    total: 2,
                },
                SyncProgress {
                    stage: SyncStage::Preparing,
                    completed: 2,
                    total: 2,
                },
            ]
        );
        assert!(
            prepared
                .tracks
                .iter()
                .all(|track| track.source.content_hash.is_some())
        );
    }

    #[test]
    fn pioneer_preparation_observes_cancellation_after_artwork_read() {
        let sources = tempfile::tempdir().expect("source directory");
        let first = sources.path().join("first.mp3");
        let second = sources.path().join("second.mp3");
        std::fs::write(&first, b"first source").expect("write first source");
        std::fs::write(&second, b"second source").expect("write second source");
        let request = pioneer_request(&[&first, &second]);
        let store = store_with_tracks_of(&request);
        let metadata = CountingMetadataService::default();
        let mut ticks = Vec::new();

        let prepared = prepare_sync_request(
            request,
            &store,
            &metadata,
            None,
            &mut |tick| ticks.push(tick),
            &|| metadata.artwork_reads() >= 1,
            None,
        )
        .expect("cancellation is not an error");

        assert!(prepared.is_none());
        assert_eq!(metadata.artwork_reads(), 1);
        assert!(ticks.is_empty());
    }

    /// A store knowing a USB drive that holds `a.mp3` and `b.mp3`.
    fn store_with_manifest() -> (SqliteLibraryStore, SyncDeviceId) {
        let store = SqliteLibraryStore::open_in_memory().expect("in-memory SQLite store");
        let device = SyncDevice {
            checked_only: false,
            id: SyncDeviceId::new("usb").expect("device id"),
            label: "USB".to_owned(),
            kind: DeviceKind::UsbDrive,
            layout: DeviceLayout::Pioneer,
            sub_path: DeviceRelativePath::root(),
            files_per_folder_cap: FilesPerFolderCap::Unlimited,
            volume_id: None,
        };
        store.save_sync_device(&device).expect("save device");
        store
            .save_device_manifest(
                &device.id,
                &[manifest_entry(1, "a.mp3"), manifest_entry(2, "b.mp3")],
            )
            .expect("save manifest");
        (store, device.id)
    }

    fn database(size_bytes: u64) -> CatalogueDatabase {
        CatalogueDatabase {
            size_bytes,
            sha256: format!("{size_bytes:064x}"),
        }
    }

    fn manifest_entry(track: i64, path: &str) -> SyncManifestEntry {
        SyncManifestEntry {
            track_id: TrackId::new(track).expect("track id"),
            on_device_path: DeviceRelativePath::new(path).expect("device path"),
            fingerprint: format!("fingerprint-{track}"),
            anlz: None,
            source_state: None,
        }
    }

    #[test]
    fn the_journal_keeps_the_saved_manifest_in_step_with_the_device() {
        let (store, device_id) = store_with_manifest();
        let mut journal = StoreManifestJournal {
            store: &store,
            device_id: &device_id,
        };
        journal
            .record(&manifest_entry(3, "c.mp3"))
            .expect("record a copy");
        journal
            .forget(&DeviceRelativePath::new("a.mp3").expect("device path"))
            .expect("record a removal");

        assert_eq!(
            store.device_manifest(&device_id).expect("load manifest"),
            vec![manifest_entry(2, "b.mp3"), manifest_entry(3, "c.mp3")]
        );
    }

    #[test]
    fn the_journal_saves_the_pioneer_export_without_checkpointing() {
        let (backing, device_id) = store_with_manifest();
        let store = crate::test_store::FaultyStore::new(std::sync::Arc::new(backing));
        let record = CatalogueRecord {
            databases: BTreeSet::from([database(1), database(2)]),
            artwork: BTreeSet::from([
                DeviceRelativePath::new("PIONEER/Artwork/00001/a1.jpg").expect("device path")
            ]),
        };
        let mut journal = StoreManifestJournal {
            store: &store,
            device_id: &device_id,
        };
        journal
            .record_catalogue(&record)
            .expect("record the export");
        assert_eq!(
            store
                .device_catalogue(&device_id)
                .expect("load Pioneer export"),
            record
        );
        assert_eq!(store.flush_durable_calls(), 0);

        store.set_fail_flush_durable(true);
        journal
            .record_catalogue(&record)
            .expect("commit sin checkpoint");
        assert_eq!(store.flush_durable_calls(), 0);
    }

    #[test]
    fn a_blocked_sync_explains_itself_in_the_user_language() {
        let (store, device_id) = store_with_manifest();
        let failure = SyncFailure {
            error: SyncError::Blocked(SyncBlocker::ForeignPioneerExport),
            manifest: Vec::new(),
            playlist_files: Vec::new(),
            catalogue: CatalogueRecord::default(),
        };
        let failed = save_synced_manifest(&store, &device_id, Err(Box::new(failure)))
            .expect_err("the sync was refused");
        assert_eq!(
            failed.message,
            crate::notifications::sync_blocker_text(SyncBlocker::ForeignPioneerExport)
        );
    }

    #[test]
    fn a_finished_sync_discards_the_plan_made_while_it_ran() {
        let mut runtime = ApplicationRuntime::new();
        let receiver = runtime.device_sync_event_receiver();
        let device = connected("stick", "/mnt/stick");
        runtime.request_device_sync_plan(&device);
        let generation = runtime
            .device_plan_cache
            .as_ref()
            .expect("plan requested")
            .generation;
        assert!(matches!(
            runtime
                .device_sync_scheduler
                .start_test_task(|_progress, _cancel| Ok(SyncOutcome::default())),
            crate::DeviceSyncStartOutcome::Started(_)
        ));
        loop {
            let event = receiver.recv_blocking().expect("sync event");
            let finished = matches!(event, crate::DeviceSyncEvent::Finished { .. });
            runtime.apply_device_sync_event(event);
            if finished {
                break;
            }
        }

        assert!(!runtime.apply_device_plan_result(DevicePlanResult {
            generation,
            mount: mount_identity(&device),
            result: Ok(DevicePlanSnapshot {
                plan: None,
                capacity: DeviceCapacity::default(),
            }),
        }));
        assert_eq!(
            runtime.device_sync_plan_state(&device),
            DeviceSyncPlanState::Unavailable
        );
    }

    #[test]
    fn the_manifest_a_sync_reports_is_saved_however_it_ended() {
        let (store, device_id) = store_with_manifest();
        let playlist = |path: &str| DeviceRelativePath::new(path).expect("device path");
        let outcome = SyncOutcome {
            copied: 1,
            manifest: vec![manifest_entry(3, "c.mp3")],
            playlist_files: vec![playlist("Mix.m3u8")],
            catalogue: CatalogueRecord {
                databases: BTreeSet::from([database(1)]),
                artwork: BTreeSet::from([playlist("PIONEER/Artwork/00001/a1.jpg")]),
            },
            ..SyncOutcome::default()
        };
        let saved = save_synced_manifest(&store, &device_id, Ok(outcome.clone()));
        assert_eq!(saved.expect("the sync succeeded"), outcome);
        assert_eq!(
            store.device_manifest(&device_id).expect("load manifest"),
            vec![manifest_entry(3, "c.mp3")]
        );
        assert_eq!(
            store
                .device_playlist_files(&device_id)
                .expect("load playlist files"),
            vec![playlist("Mix.m3u8")]
        );
        assert_eq!(
            store
                .device_catalogue(&device_id)
                .expect("load Pioneer export"),
            outcome.catalogue
        );

        let failure = SyncFailure {
            error: SyncError::io("d.mp3", std::io::Error::other("No space left on device")),
            manifest: vec![manifest_entry(4, "d.mp3")],
            playlist_files: vec![playlist("Chill.m3u8")],
            catalogue: CatalogueRecord {
                databases: BTreeSet::from([database(1), database(2)]),
                artwork: BTreeSet::from([playlist("PIONEER/Artwork/00001/a2.jpg")]),
            },
        };
        let failed_export = failure.catalogue.clone();
        let failed = save_synced_manifest(&store, &device_id, Err(Box::new(failure)))
            .expect_err("the sync failed");
        assert_eq!(failed.message, "d.mp3: No space left on device");
        assert_eq!(
            store.device_manifest(&device_id).expect("load manifest"),
            vec![manifest_entry(4, "d.mp3")]
        );
        assert_eq!(
            store
                .device_playlist_files(&device_id)
                .expect("load playlist files"),
            vec![playlist("Chill.m3u8")]
        );
        assert_eq!(
            store
                .device_catalogue(&device_id)
                .expect("load Pioneer export"),
            failed_export
        );
    }

    #[test]
    fn a_manifest_that_cannot_be_saved_fails_the_sync() {
        let (backing, device_id) = store_with_manifest();
        let store = crate::test_store::FaultyStore::new(std::sync::Arc::new(backing));
        store.set_fail_device_manifest(true);

        let failed = save_synced_manifest(&store, &device_id, Ok(SyncOutcome::default()))
            .expect_err("an unsaved manifest fails the sync");
        assert!(
            failed
                .message
                .starts_with("could not save the on-device manifest"),
            "{}",
            failed.message
        );

        let failure = SyncFailure {
            error: SyncError::Empty,
            manifest: Vec::new(),
            playlist_files: Vec::new(),
            catalogue: CatalogueRecord::default(),
        };
        let failed = save_synced_manifest(&store, &device_id, Err(Box::new(failure)))
            .expect_err("the sync failed");
        assert_eq!(
            failed.message,
            "the selection contains no tracks; could not save the on-device manifest"
        );
        assert_eq!(store.device_manifest_calls(), 2);
    }

    #[test]
    fn entire_music_library_exports_all_music_and_playlists_and_excludes_videos() {
        let temp = tempfile::tempdir().expect("tempdir");
        for name in ["song1.mp3", "song2.mp3", "mv.mp4", "movie.mp4"] {
            std::fs::write(temp.path().join(name), b"data").expect("file");
        }
        let store = SqliteLibraryStore::open_in_memory().expect("store");
        let device = SyncDevice {
            checked_only: false,
            id: SyncDeviceId::new("ipod-entire").expect("id"),
            label: "Classic".to_owned(),
            kind: DeviceKind::Ipod,
            layout: DeviceLayout::Ipod,
            sub_path: DeviceRelativePath::root(),
            files_per_folder_cap: FilesPerFolderCap::Unlimited,
            volume_id: None,
        };
        store.save_sync_device(&device).expect("device");
        store
            .save_track(library_track(1, "song1.mp3", "Artist 1"))
            .expect("t1");
        store
            .save_track(library_track(2, "song2.mp3", "Artist 2"))
            .expect("t2");
        store
            .save_track(library_track(3, "mv.mp4", "Artist 1"))
            .expect("t3");
        store
            .save_track(library_track(4, "movie.mp4", "Director"))
            .expect("t4");
        store
            .save_track(library_track(5, "memo.m4a", "Yo"))
            .expect("t5");
        store
            .save_song_options(
                TrackId::new(3).expect("id"),
                sustain_domain::SongOptions {
                    media_type: MediaType::MusicVideo,
                    ..Default::default()
                },
            )
            .expect("mv");
        store
            .save_song_options(
                TrackId::new(4).expect("id"),
                sustain_domain::SongOptions {
                    media_type: MediaType::Movie,
                    ..Default::default()
                },
            )
            .expect("movie");
        store
            .save_song_options(
                TrackId::new(5).expect("id"),
                sustain_domain::SongOptions {
                    media_type: MediaType::VoiceMemo,
                    ..Default::default()
                },
            )
            .expect("voice memo");
        let playlist_id = sustain_domain::PlaylistId::new(1).expect("pid");
        store
            .save_playlist(sustain_domain::Playlist {
                id: playlist_id,
                name: "Lista 1".into(),
                parent_folder_id: None,
                position: 0,
                entries: vec![
                    sustain_domain::PlaylistEntry {
                        playlist_id,
                        track_id: TrackId::new(1).expect("id"),
                        position: 0,
                    },
                    sustain_domain::PlaylistEntry {
                        playlist_id,
                        track_id: TrackId::new(4).expect("id"),
                        position: 1,
                    },
                    sustain_domain::PlaylistEntry {
                        playlist_id,
                        track_id: TrackId::new(5).expect("id"),
                        position: 2,
                    },
                ],
            })
            .expect("playlist");

        let mount = DeviceMountIdentity {
            device_id: device.id.clone(),
            target: DeviceTarget::Filesystem {
                mount_path: temp.path().join("unused"),
            },
            volume_id: None,
        };
        let mut opts = DeviceSyncOptions {
            sync_music: true,
            entire_music_library: true,
            include_music_videos: false,
            ..Default::default()
        };
        let req = build_worker_sync_request(
            &store,
            &mount,
            Some(temp.path()),
            &crate::LocalClock,
            "2026-11-28".into(),
            false,
            &|| false,
            None,
            None,
            &opts,
            None,
        )
        .expect("ok")
        .expect("some");
        assert_eq!(req.tracks.len(), 2);
        let lista_1 = req
            .playlists
            .iter()
            .find(|p| p.name == "Lista 1")
            .expect("Lista 1 exported");
        assert_eq!(lista_1.track_indices.len(), 1);

        opts.include_music_videos = true;
        let req_mv = build_worker_sync_request(
            &store,
            &mount,
            Some(temp.path()),
            &crate::LocalClock,
            "2026-11-28".into(),
            false,
            &|| false,
            None,
            None,
            &opts,
            None,
        )
        .expect("ok")
        .expect("some");
        assert_eq!(req_mv.tracks.len(), 3);

        opts.sync_music = false;
        let req_off = build_worker_sync_request(
            &store,
            &mount,
            Some(temp.path()),
            &crate::LocalClock,
            "2026-11-28".into(),
            false,
            &|| false,
            None,
            None,
            &opts,
            None,
        )
        .expect("ok")
        .expect("some");
        assert!(req_off.tracks.is_empty());
        assert!(req_off.playlists.is_empty());
    }

    #[test]
    fn genres_albums_fill_free_space_and_autofill_work() {
        let temp = tempfile::tempdir().expect("tempdir");
        for name in ["rock.mp3", "jazz.mp3", "bonus.mp3"] {
            std::fs::write(temp.path().join(name), vec![b'a'; 1_000]).expect("file");
        }
        let store = std::sync::Arc::new(SqliteLibraryStore::open_in_memory().expect("store"));
        let device = SyncDevice {
            checked_only: false,
            id: SyncDeviceId::new("ipod-sel").expect("id"),
            label: "Classic".to_owned(),
            kind: DeviceKind::Ipod,
            layout: DeviceLayout::Ipod,
            sub_path: DeviceRelativePath::root(),
            files_per_folder_cap: FilesPerFolderCap::Unlimited,
            volume_id: None,
        };
        store.save_sync_device(&device).expect("device");

        let mut t1 = library_track(1, "rock.mp3", "A1");
        t1.metadata.genre = Some("Rock".to_owned());
        t1.metadata.album = Some("Disco Uno".to_owned());
        t1.file_size_bytes = Some(1_000);
        let mut t2 = library_track(2, "jazz.mp3", "A2");
        t2.metadata.genre = Some("Jazz".to_owned());
        t2.metadata.album = Some("Álbum Dos".to_owned());
        t2.file_size_bytes = Some(1_000);
        let mut t3 = library_track(3, "bonus.mp3", "A3");
        t3.metadata.genre = Some("Pop".to_owned());
        t3.metadata.album = Some("Extra".to_owned());
        t3.rating = sustain_domain::Rating::new(5).expect("rating");
        t3.file_size_bytes = Some(1_000);

        store.save_track(t1).expect("t1");
        store.save_track(t2).expect("t2");
        store.save_track(t3).expect("t3");

        let mount = DeviceMountIdentity {
            device_id: device.id.clone(),
            target: DeviceTarget::Filesystem {
                mount_path: temp.path().join("unused"),
            },
            volume_id: None,
        };
        let opts = DeviceSyncOptions {
            sync_music: true,
            selected_genres: vec!["ROCK".to_owned()],
            selected_albums: vec![DeviceAlbumSelection {
                album: "album dos".to_owned(),
                artist: "a2".to_owned(),
            }],
            fill_free_space: true,
            ..Default::default()
        };
        let req = build_worker_sync_request(
            store.as_ref(),
            &mount,
            Some(temp.path()),
            &crate::LocalClock,
            "2026-11-28".into(),
            false,
            &|| false,
            None,
            None,
            &opts,
            Some(DeviceCapacity {
                total_bytes: 10_000,
                available_bytes: 5_000,
            }),
        )
        .expect("ok")
        .expect("some");
        // t1 por género, t2 por álbum, t3 por fill_free_space
        assert_eq!(req.tracks.len(), 3);

        let mut runtime = ApplicationRuntime::new()
            .with_library_services(
                store,
                std::sync::Arc::new(CountingMetadataService::default()),
            )
            .expect("runtime");
        let added = runtime.autofill_device_manual_tracks(&device.id, None, Some(2_500));
        assert_eq!(added, 2);
        let manual = runtime.device_manual_track_ids(&device.id);
        assert_eq!(manual[0], TrackId::new(3).expect("highest rated first"));
    }
}
