// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! The iPod layout: which iPod Sustain may write, where its audio goes,
//! and the catalogue its firmware reads.
//!
//! An iPod's stock firmware plays only what `iPod_Control/iTunes/iTunesDB`
//! lists, so Sustain writes that catalogue whole. As with a Pioneer
//! export, it writes only over a catalogue it left there itself, or over
//! one that lists no tracks — a freshly restored iPod. A library iTunes or
//! Finder wrote is refused, so Sustain never deletes music it did not put
//! there. See `docs/ipod-sync-design.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use sha2::{Digest, Sha256};
use sustain_domain::{
    CatalogueRecord, CollationKey, DeviceRelativePath, SmartPlaylistRuleSet, TrackId,
};
use sustain_ipod::{
    Checksum, CoverId, CoverSet, Family, FileType, FirewireGuid, IpodLibrary, IpodPlaylist,
    IpodTrack, MixShard, Profile, SPL_DATE_IDENTIFIER, Shard, SmartLimit, SmartRule, SmartRules,
    SmartValue, SysInfo,
};

use crate::catalogue;
use crate::journal::ManifestJournal;
use crate::model::{
    Placement, PreparedSyncRequest, SyncBlocker, SyncError, SyncInputTrack, SyncRequest,
};
use crate::transport::DeviceTransport;

const SYSINFO_RELATIVE_PATH: &str = "iPod_Control/Device/SysInfo";
/// `SysInfo` is a few hundred bytes of `Key: value` lines.
const SYSINFO_LIMIT: u64 = 64 * 1024;
/// The largest catalogue read to find out whether it lists any tracks. One
/// that lists none holds only headers and empty lists, a few kilobytes; a
/// larger one Sustain did not record is taken to list tracks, unread.
const EMPTY_CATALOGUE_LIMIT: u64 = 1024 * 1024;
/// The audio lives in this many numbered folders, as iTunes spreads it.
/// One constant: the firmware follows the path the catalogue stores, and a
/// count that changed would move — so re-copy — every track.
const MUSIC_FOLDERS: i64 = 50;
/// The firmware's playable formats top out at 48 kHz.
const MAX_SAMPLE_RATE_HZ: u32 = 48_000;

/// An iPod Sustain can write, identified from the volume being written.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ipod {
    profile: Profile,
    /// The key of the catalogue's signature, for the families that sign it.
    guid: Option<FirewireGuid>,
}

impl Ipod {
    pub(crate) const fn profile(&self) -> Profile {
        self.profile
    }
}

/// Identify the iPod behind `transport`, or refuse it: a Mac-formatted or
/// read-only volume, a model Sustain does not support, or a model whose
/// catalogue must be signed with a key the device does not reveal.
pub(crate) fn identify(transport: &dyn DeviceTransport) -> Result<Ipod, SyncError> {
    let root = DeviceRelativePath::root();
    let volume = transport
        .volume_facts()
        .map_err(|error| SyncError::io(root.as_str(), error))?;
    if volume.hfs_plus {
        return Err(SyncError::Blocked(SyncBlocker::MacFormattedIpod));
    }
    if volume.read_only {
        return Err(SyncError::Blocked(SyncBlocker::ReadOnlyDevice));
    }
    let sysinfo = read_sysinfo(transport)?;
    let profile = sysinfo
        .model_number
        .as_deref()
        .and_then(Family::from_model_number)
        // Sustain300e: el shuffle no tiene SysInfo; se reconoce por su id USB.
        .or_else(|| volume.usb_product_id.and_then(Family::from_usb_product))
        .ok_or(SyncError::Blocked(SyncBlocker::UnsupportedIpod))?
        .profile();
    let guid = match profile.checksum {
        Checksum::None => None,
        Checksum::Hash58 | Checksum::HashAb => Some(
            sysinfo
                .firewire_guid
                .or_else(|| volume.usb_serial.as_deref().and_then(guid_of_serial))
                .ok_or(SyncError::Blocked(SyncBlocker::UnidentifiedIpod))?,
        ),
    };
    Ok(Ipod { profile, guid })
}

/// What the iPod's `SysInfo` says; nothing, when it has none.
fn read_sysinfo(transport: &dyn DeviceTransport) -> Result<SysInfo, SyncError> {
    let path = DeviceRelativePath::new(SYSINFO_RELATIVE_PATH).expect("static SysInfo path is safe");
    let io_error = |error| SyncError::io(path.as_str(), error);
    if transport
        .regular_file_len(&path)
        .map_err(io_error)?
        .is_none()
    {
        return Ok(SysInfo::default());
    }
    let bytes = transport
        .read_file(&path, SYSINFO_LIMIT)
        .map_err(io_error)?;
    Ok(SysInfo::parse(&String::from_utf8_lossy(&bytes)))
}

/// The FireWire GUID a USB serial number carries: its first sixteen hex
/// digits, as libgpod reads it.
fn guid_of_serial(serial: &str) -> Option<FirewireGuid> {
    serial.get(..16).and_then(FirewireGuid::parse)
}

/// Fails with [`SyncBlocker::ForeignIpodLibrary`] unless the iPod's
/// catalogue, if it has one, is one `record` says Sustain left there or
/// lists no tracks.
pub(crate) fn ensure_library_is_ours(
    transport: &dyn DeviceTransport,
    record: &CatalogueRecord,
    profile: Profile,
) -> Result<(), SyncError> {
    let mut path = itunesdb_path();
    // Sustain300e: el nano deja una iTunesDB vacía; la identidad registrada es la CDB.
    if profile.family.uses_sqlite() {
        let cdb = DeviceRelativePath::new(sustain_ipod::nano::ITUNES_CDB_RELATIVE_PATH)
            .expect("static iTunesCDB path is safe");
        if transport
            .regular_file_len(&cdb)
            .map_err(|e| SyncError::io(cdb.as_str(), e))?
            .is_some()
        {
            path = cdb;
        }
    }
    let io_error = |error| SyncError::io(path.as_str(), error);
    let Some(len) = transport.regular_file_len(&path).map_err(io_error)? else {
        return Ok(());
    };
    let recorded_size = record
        .databases
        .iter()
        .any(|database| database.size_bytes == len);
    if recorded_size || len <= EMPTY_CATALOGUE_LIMIT {
        let bytes = transport.read_file(&path, len).map_err(io_error)?;
        if record.databases.contains(&catalogue::identity(&bytes))
            || sustain_ipod::track_count(&bytes) == Some(0)
        {
            return Ok(());
        }
    }
    Err(SyncError::Blocked(SyncBlocker::ForeignIpodLibrary))
}

fn itunesdb_path() -> DeviceRelativePath {
    DeviceRelativePath::new(sustain_ipod::ITUNESDB_RELATIVE_PATH)
        .expect("static iTunesDB path is safe")
}

/// Sustain300e: limpia archivos temporales `.sustain-write-*.tmp` huérfanos que una
/// desconexión previa pudo dejar en los directorios conocidos del iPod (música, bases,
/// carátulas, VoiceOver y fotos). Los directorios inexistentes en un modelo dado se ignoran.
pub(crate) fn cleanup_stale_temporary_files(
    transport: &dyn DeviceTransport,
    cancel: &dyn Fn() -> bool,
) -> Result<(), SyncError> {
    const FIXED_DIRS: &[&str] = &[
        "iPod_Control/iTunes",
        sustain_ipod::nano::ITLP_RELATIVE_DIR,
        sustain_ipod::ARTWORK_DIRECTORY,
        "iPod_Control/Speakable/Tracks",
        "iPod_Control/Speakable/Playlists",
        "Photos",
        "Photos/Thumbs",
    ];
    for dir in FIXED_DIRS {
        let path = DeviceRelativePath::new(*dir).expect("static iPod directory path is safe");
        transport
            .cleanup_stale_temporary_files(&path, cancel)
            .map_err(|error| SyncError::io(path.as_str(), error))?;
    }
    for folder in 0..MUSIC_FOLDERS {
        let path = DeviceRelativePath::new(format!("iPod_Control/Music/F{folder:02}"))
            .expect("static iPod music folder path is safe");
        transport
            .cleanup_stale_temporary_files(&path, cancel)
            .map_err(|error| SyncError::io(path.as_str(), error))?;
    }
    Ok(())
}

/// Whether an iPod plays `track`.
pub(crate) fn plays(track: &SyncInputTrack) -> bool {
    FileType::from_extension(&track.extension).is_some()
        && track.sample_rate_hz <= MAX_SAMPLE_RATE_HZ
}

/// Where each track the iPod plays goes:
/// `iPod_Control/Music/F{id mod 50}/S{id in base 36}.{ext}`, the id padded
/// to six digits. The name comes from the track's id alone, so a track
/// keeps its file however its tags change, and two tracks never share one.
/// It is never one iTunes or libgpod writes — four characters, and
/// `libgpod` and digits — so a file they left in a folder is not written
/// over.
pub(crate) fn placements(req: &SyncRequest) -> Result<Vec<Placement>, SyncError> {
    req.tracks
        .iter()
        .enumerate()
        .filter(|(_, track)| plays(track))
        .map(|(track_index, track)| {
            Ok(Placement {
                track_index,
                rel_path: audio_path(track.track_id, &track.extension)?,
                fingerprint: track.source.fingerprint_token(),
            })
        })
        .collect()
}

fn audio_path(track_id: TrackId, extension: &str) -> Result<DeviceRelativePath, SyncError> {
    let id = track_id.get();
    let folder = id.rem_euclid(MUSIC_FOLDERS);
    DeviceRelativePath::new(format!(
        "iPod_Control/Music/F{folder:02}/S{:0>6}.{extension}",
        base36(id.unsigned_abs())
    ))
    .ok_or_else(|| SyncError::planning("generated an unsafe iPod audio path"))
}

fn base36(mut value: u64) -> String {
    const DIGITS: &[u8; 36] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut digits = Vec::new();
    loop {
        digits.push(DIGITS[(value % 36) as usize]);
        value /= 36;
        if value == 0 {
            break;
        }
    }
    digits.reverse();
    String::from_utf8(digits).expect("base-36 digits are ASCII")
}

/// Publish the library of the placements in `present` (see
/// [`crate::layout::write_m3u_playlists`]) on `ipod`, once their audio is
/// in place: the cover files and their `ArtworkDB`, then the catalogue,
/// then the removal of the cover files no longer used. `record` is kept
/// current, and journaled before each change it covers.
///
/// Until the new catalogue is published the old one stays in place, so a
/// run that stops part-way at worst leaves it showing the wrong covers,
/// which the next sync puts right. The firmware's own event files go just
/// before the catalogue: their rows name tracks by position in the
/// catalogue they were recorded against, and applied to the new one they
/// would credit plays and ratings to the wrong tracks.
pub(crate) fn write_catalogue(
    req: &PreparedSyncRequest,
    transport: &dyn DeviceTransport,
    placements: &[Placement],
    present: &HashSet<usize>,
    ipod: &Ipod,
    record: &mut CatalogueRecord,
    journal: &mut dyn ManifestJournal,
) -> Result<(), SyncError> {
    let covers = req.ipod_covers()?;
    let library = library(req, &covers.tracks, placements, present)?;
    if ipod.profile.family.uses_itunes_sd() {
        return write_shuffle_catalogue(
            &library,
            req.ipod_voiceover_enabled,
            req.ipod_voiceover_language.as_deref(),
            transport,
            record,
            journal,
        );
    }
    let catalogue =
        sustain_ipod::write(&library, ipod.profile, ipod.guid).map_err(SyncError::Ipod)?;
    let stale_covers = if ipod.profile.cover_formats.is_empty() {
        Vec::new()
    } else {
        let artwork = sustain_ipod::artwork::database_with_mixes(
            &library.tracks,
            &library.genius_mixes,
            &covers.covers,
            ipod.profile,
        )
        .map_err(SyncError::Ipod)?;
        write_covers(
            transport,
            &library,
            &covers.covers,
            ipod.profile,
            &artwork,
            record,
            journal,
        )?
    };

    // Sustain300e: también el nano publica las portadas antes de los catálogos que las enlazan.
    if ipod.profile.family.uses_sqlite() {
        write_nano_catalogue(req, &library, &catalogue, transport, ipod, record, journal)?;
    } else {
        for path in sustain_ipod::DEVICE_EVENT_RELATIVE_PATHS {
            let path = DeviceRelativePath::new(path).expect("static iPod event path is safe");
            transport
                .remove_file_if_exists(&path)
                .map_err(|error| SyncError::io(path.as_str(), error))?;
        }
        // Sustain300e: Genius. `Extras.itdb` va antes que la iTunesDB que lo
        // nombra: si la sincronización se corta entre los dos, la iTunesDB
        // anterior no tiene ids Genius (o tiene los mismos) y nada queda colgado.
        if let Some(genius) = &req.ipod_genius {
            let extras = DeviceRelativePath::new("iPod_Control/iTunes/Extras.itdb")
                .expect("static iPod Genius path is safe");
            let podado = genius_presente(&genius.extras_itdb, &library)?;
            transport
                .write_file(&extras, &podado)
                .map_err(|error| SyncError::io(extras.as_str(), error))?;
        }
        let path = itunesdb_path();
        // Until the new catalogue is known to be published, either it or the
        // one it replaces may be what the iPod holds.
        let database = catalogue::identity(&catalogue);
        record.databases.insert(database.clone());
        journal
            .record_catalogue(record)
            .map_err(SyncError::Journal)?;
        transport
            .write_file(&path, &catalogue)
            .map_err(|error| SyncError::io(path.as_str(), error))?;
        record.databases = BTreeSet::from([database]);
        journal
            .record_catalogue(record)
            .map_err(SyncError::Journal)?;
    }
    // Only now that no catalogue on the iPod names them do the cover files
    // the previous one used go.
    if !stale_covers.is_empty() {
        for path in stale_covers {
            transport
                .remove_file_if_exists(&path)
                .map_err(|error| SyncError::io(path.as_str(), error))?;
            record.artwork.remove(&path);
        }
        journal
            .record_catalogue(record)
            .map_err(SyncError::Journal)?;
    }
    // Sustain300e: fotos del iPod Classic después de escribir la música, sin tocar la iTunesDB.
    if ipod.profile.family.is_classic()
        && let Some(folder) = &req.ipod_photos_folder
    {
        write_classic_photos(transport, folder, req.ipod_photos_folders.as_deref())?;
    }
    Ok(())
}

/// Sustain300e: recolecta las fotos (y subcarpetas filtradas como álbumes) desde `folder`.
fn collect_classic_photos(
    folder: &std::path::Path,
    selected_folders: Option<&[String]>,
) -> sustain_ipod::photos::PhotoLibrary {
    let mut photos = sustain_ipod::photos::PhotoLibrary::new();
    if !folder.is_dir() {
        return photos;
    }
    let mut root_files = Vec::new();
    let mut subfolders = Vec::new();
    let Ok(entries) = std::fs::read_dir(folder) else {
        return photos;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            subfolders.push(path);
        } else if is_photo_file(&path) {
            root_files.push(path);
        }
    }
    root_files.sort();
    subfolders.sort();
    let include_root = selected_folders.is_none_or(|allowed| allowed.iter().any(String::is_empty));
    if include_root {
        for path in root_files {
            if let Ok(bytes) = std::fs::read(&path) {
                let _ = photos.add_photo(&bytes, None);
            }
        }
    }
    for sub in subfolders {
        let Some(album_name) = sub.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if let Some(allowed) = selected_folders
            && !allowed.iter().any(|name| name == album_name)
        {
            continue;
        }
        let Ok(sub_entries) = std::fs::read_dir(&sub) else {
            continue;
        };
        let mut files: Vec<std::path::PathBuf> = sub_entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| is_photo_file(p))
            .collect();
        files.sort();
        for path in files {
            if let Ok(bytes) = std::fs::read(&path) {
                let _ = photos.add_photo(&bytes, Some(album_name));
            }
        }
    }
    photos
}

/// Sustain300e: lee fotos (y subcarpetas como álbumes) desde `folder` sin modificar ni borrar
/// nada del origen, y escribe `Photos/Thumbs/F10xx_n.ithmb` y `Photos/Photo Database` en el iPod.
fn write_classic_photos(
    transport: &dyn DeviceTransport,
    folder: &std::path::Path,
    selected_folders: Option<&[String]>,
) -> Result<(), SyncError> {
    let photos = collect_classic_photos(folder, selected_folders);
    if photos.is_empty() {
        return Ok(());
    }
    let thumbs_dir = DeviceRelativePath::new(sustain_ipod::photos::PHOTO_THUMBS_DIRECTORY)
        .expect("static iPod photo thumbs path is safe");
    for shard in photos.shards() {
        let path = thumbs_dir
            .join_component(&shard.file_name())
            .expect("generated iPod photo shard path is safe");
        let bytes = shard.render(&photos);
        transport
            .write_file(&path, &bytes)
            .map_err(|error| SyncError::io(path.as_str(), error))?;
    }
    let db_bytes = photos.database().map_err(SyncError::Ipod)?;
    let db_path = DeviceRelativePath::new(sustain_ipod::photos::PHOTO_DB_RELATIVE_PATH)
        .expect("static iPod photo database path is safe");
    transport
        .write_file(&db_path, &db_bytes)
        .map_err(|error| SyncError::io(db_path.as_str(), error))?;
    Ok(())
}

fn is_photo_file(path: &std::path::Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "jpg" | "jpeg" | "png" | "bmp" | "gif" | "webp" | "tif" | "tiff"
    )
}

/// Write the `.ithmb` cover files of `covers`, one rendered at a time,
/// then `artwork`, their `ArtworkDB`. Each file is recorded as Sustain's
/// before it is written. Returns the cover files `record` holds that this
/// library no longer uses, for removal once the new catalogue is out.
///
/// A cover file already on the iPod under one of these names is written
/// over even if Sustain did not write it: only an iPod whose catalogue is
/// Sustain's or lists no tracks gets here, and beside such a catalogue an
/// older cover file shows nothing.
fn write_covers(
    transport: &dyn DeviceTransport,
    library: &IpodLibrary,
    covers: &CoverSet,
    profile: Profile,
    artwork: &[u8],
    record: &mut CatalogueRecord,
    journal: &mut dyn ManifestJournal,
) -> Result<Vec<DeviceRelativePath>, SyncError> {
    enum ArtworkShard {
        Track(Shard),
        Mix(MixShard),
    }

    let directory = DeviceRelativePath::new(sustain_ipod::ARTWORK_DIRECTORY)
        .expect("static artwork path is safe");
    let shards: BTreeMap<DeviceRelativePath, ArtworkShard> =
        sustain_ipod::artwork::shards(covers, profile)
            .into_iter()
            .map(ArtworkShard::Track)
            .chain(
                sustain_ipod::artwork::mix_shards(
                    &library.tracks,
                    &library.genius_mixes,
                    covers,
                    profile,
                )
                .into_iter()
                .map(ArtworkShard::Mix),
            )
            .map(|shard| {
                let name = match &shard {
                    ArtworkShard::Track(s) => s.file_name(),
                    ArtworkShard::Mix(s) => s.file_name(),
                };
                let path = directory
                    .join_component(&name)
                    .expect("generated cover file name is safe");
                (path, shard)
            })
            .collect();
    let stale = record
        .artwork
        .iter()
        .filter(|path| !shards.contains_key(*path))
        .cloned()
        .collect();
    record.artwork.extend(shards.keys().cloned());
    journal
        .record_catalogue(record)
        .map_err(SyncError::Journal)?;
    for (path, shard) in &shards {
        let bytes = match shard {
            ArtworkShard::Track(s) => s.render(covers),
            ArtworkShard::Mix(s) => s.render(covers),
        }
        .map_err(SyncError::IpodCover)?;
        transport
            .write_file(path, &bytes)
            .map_err(|error| SyncError::io(path.as_str(), error))?;
    }
    let path = DeviceRelativePath::new(sustain_ipod::ARTWORK_DB_RELATIVE_PATH)
        .expect("static ArtworkDB path is safe");
    transport
        .write_file(&path, artwork)
        .map_err(|error| SyncError::io(path.as_str(), error))?;
    Ok(stale)
}

/// About how many more bytes the covers of `placements` need on the iPod
/// than the cover files Sustain already left there hold: one cover per
/// album, the most there can be once the covers are read.
pub(crate) fn cover_bytes_to_write(
    transport: &dyn DeviceTransport,
    req: &SyncRequest,
    placements: &[Placement],
    profile: Profile,
) -> Result<u64, SyncError> {
    let albums: HashSet<(CollationKey, CollationKey)> = placements
        .iter()
        .map(|placement| {
            let track = &req.tracks[placement.track_index];
            let artist = track.album_artist.as_deref().unwrap_or(&track.artist);
            (CollationKey::new(artist), CollationKey::new(&track.album))
        })
        .collect();
    let needed = u64::try_from(albums.len())
        .unwrap_or(u64::MAX)
        .saturating_mul(profile.bytes_per_cover());
    let mut held: u64 = 0;
    for path in &req.previous_catalogue.artwork {
        let len = transport
            .regular_file_len(path)
            .map_err(|error| SyncError::io(path.as_str(), error))?;
        held = held.saturating_add(len.unwrap_or(0));
    }
    Ok(needed.saturating_sub(held))
}

/// Sustain300e: el grafo Genius solo con canciones presentes en este iPod (`sustain_ipod::genius_poda`). Si una
/// similar no está en el aparato, el firmware la elige igual y muestra una canción vacía de 0:00.
fn genius_presente(
    tablas: &[u8],
    library: &sustain_ipod::IpodLibrary,
) -> Result<Vec<u8>, SyncError> {
    let presentes: HashSet<u64> = library
        .tracks
        .iter()
        .map(|t| t.genius_id)
        .filter(|&g| g != 0)
        .collect();
    let (bytes, poda) =
        sustain_ipod::genius_poda::podar(tablas, &presentes).map_err(SyncError::planning)?;
    eprintln!(
        "Sustain300e: Genius podado a lo presente: {} de {} filas, {} de {} similares",
        poda.filas_despues, poda.filas_antes, poda.similares_despues, poda.similares_antes
    );
    Ok(bytes)
}

/// Sustain300e: mínimo de canciones presentes para publicar una Mezcla Genius.
pub const MIN_MIX_TRACKS: usize = 10;

/// The catalogue of the present placements, in placement order, and of
/// the selection's playlists.
fn library(
    req: &SyncRequest,
    covers: &[Option<CoverId>],
    placements: &[Placement],
    present: &HashSet<usize>,
) -> Result<IpodLibrary, SyncError> {
    let mut tracks = Vec::with_capacity(present.len());
    let mut row_for: HashMap<usize, usize> = HashMap::with_capacity(present.len());
    for (index, placement) in placements.iter().enumerate() {
        if !present.contains(&index) {
            continue;
        }
        row_for.insert(placement.track_index, tracks.len());
        let input = &req.tracks[placement.track_index];
        let genius_id = req
            .ipod_genius
            .as_ref()
            .and_then(|genius| genius.track_genius_ids.get(&input.track_id).copied())
            .unwrap_or(0);
        tracks.push(ipod_track(
            input,
            &placement.rel_path,
            covers[placement.track_index],
            genius_id,
        )?);
    }
    let device = req.device.id.as_str();
    let mut occurrences: HashMap<&str, u32> = HashMap::new();
    let playlists = req
        .playlists
        .iter()
        .map(|playlist| {
            let occurrence = occurrences.entry(playlist.name.as_str()).or_default();
            *occurrence += 1;
            IpodPlaylist {
                id: persistent_id(&["playlist", device, &playlist.name, &occurrence.to_string()]),
                name: playlist.name.clone(),
                track_indices: playlist
                    .track_indices
                    .iter()
                    .filter_map(|track_index| row_for.get(track_index).copied())
                    .collect(),
                smart: playlist.smart.as_ref().and_then(smart_rules),
            }
        })
        .collect();
    // Sustain300e: Mezclas Genius. Solo canciones presentes y con Genius id (como iTunes); máximo 100. Con menos
    // de 10 no se publica: medido en el nano (27 nov), una mezcla de 2 deja tandas de 1 canción
    // (herramientas-ipod/genius_mixes_aparato.py, docs/GENIUS-MIXES.md §8).
    let row_of_track: HashMap<_, usize> = req
        .tracks
        .iter()
        .enumerate()
        .filter_map(|(index, input)| Some((input.track_id, *row_for.get(&index)?)))
        .collect();
    let genius_mixes = req
        .ipod_genius
        .iter()
        .flat_map(|genius| genius.mixes.iter())
        .filter_map(|mix| {
            let mut seen = HashSet::new();
            let track_indices: Vec<usize> = mix
                .track_ids
                .iter()
                .filter_map(|id| row_of_track.get(id).copied())
                .filter(|&row| tracks[row].genius_id != 0 && seen.insert(row))
                .take(100)
                .collect();
            (track_indices.len() >= MIN_MIX_TRACKS).then(|| sustain_ipod::IpodGeniusMix {
                id: mix.id,
                name: mix.name.clone(),
                description: mix.description.clone(),
                track_indices,
            })
        })
        .collect();
    Ok(IpodLibrary {
        genius_mixes,
        name: req.device.label.clone(),
        library_id: persistent_id(&["library", device]),
        master_playlist_id: persistent_id(&["master playlist", device]),
        genius: req.ipod_genius.as_ref().map(|genius| genius.header.clone()),
        tracks,
        playlists,
    })
}

fn ipod_track(
    track: &SyncInputTrack,
    location: &DeviceRelativePath,
    cover: Option<CoverId>,
    genius_id: u64,
) -> Result<IpodTrack, SyncError> {
    let out_of_range = |field: &str| {
        SyncError::planning(format!(
            "track {}: {field} out of range for an iPod",
            track.track_id.get()
        ))
    };
    let mut options = track.plays.options.clone();
    options.explicit_flag = track.plays.explicit_flag;
    Ok(IpodTrack {
        lyrics: track.lyrics.clone(),
        options,
        podcast: track.podcast.clone(),
        dbid: track.track_id.get().unsigned_abs(),
        location: location.as_str().to_owned(),
        file_type: FileType::from_extension(&track.extension)
            .ok_or_else(|| out_of_range("format"))?,
        title: Some(track.title.clone()),
        artist: Some(track.artist.clone()),
        album: Some(track.album.clone()),
        album_artist: track.album_artist.clone(),
        genre: track.genre.clone(),
        composer: track.composer.clone(),
        comment: track.comment.clone(),
        sort_title: track.sort_title.clone(),
        sort_artist: track.sort_artist.clone(),
        sort_album: track.sort_album.clone(),
        sort_album_artist: track.sort_album_artist.clone(),
        sort_composer: track.sort_composer.clone(),
        compilation: track.compilation,
        rating_stars: track.rating,
        album_rating: track.album_rating,
        track_number: track.track_number,
        track_total: track.track_total,
        disc_number: track.disc_number,
        disc_total: track.disc_total,
        year: track.year,
        duration_ms: track.duration_ms,
        size_bytes: u32::try_from(track.source.stat.size_bytes)
            .map_err(|_| out_of_range("file size"))?,
        bitrate_kbps: track.bitrate_kbps,
        sample_rate_hz: u16::try_from(track.sample_rate_hz)
            .map_err(|_| out_of_range("sample rate"))?,
        date_added: track.date_added,
        play_count: track.plays.play_count,
        skip_count: track.plays.skip_count,
        last_played: track.plays.last_played,
        last_skipped: track.plays.last_skipped,
        sound_check: track.plays.sound_check,
        cover,
        genius_id,
    })
}

/// A nonzero 64-bit id derived from `parts`, the same on every sync.
fn persistent_id(parts: &[&str]) -> u64 {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part.as_bytes());
        hasher.update([0]);
    }
    let digest = hasher.finalize();
    let id = u64::from_le_bytes(
        digest[..8]
            .try_into()
            .expect("a SHA-256 digest has 8 bytes"),
    );
    id.max(1)
}

/// Sustain300e: las reglas de una lista inteligente de Sustain como reglas
/// que el firmware del iPod evalúa (constantes `ITDB_SPL*` de libgpod).
/// `None` cuando alguna regla no tiene equivalente: la lista va fija, con las
/// pistas que Sustain resolvió.
fn smart_rules(rule_set: &SmartPlaylistRuleSet) -> Option<SmartRules> {
    use sustain_domain::{
        CalendarDate, SmartPlaylistBoolField, SmartPlaylistDateField as D,
        SmartPlaylistLimitSelection as L, SmartPlaylistMatchKind, SmartPlaylistNumberField as N,
        SmartPlaylistNumberOperator as O, SmartPlaylistRule as R, SmartPlaylistTextField as T,
        SmartPlaylistTextOperator as TO,
    };
    const IS_INT: u32 = 0x0000_0001;
    const GREATER: u32 = 0x0000_0010;
    const LESS: u32 = 0x0000_0040;
    const IN_LAST: u32 = 0x0000_0200;
    const NOT: u32 = 0x0200_0000;
    const IS_STRING: u32 = 0x0100_0001;
    const CONTAINS: u32 = 0x0100_0002;
    const STARTS: u32 = 0x0100_0004;
    const ENDS: u32 = 0x0100_0008;
    const IS_NOT: u32 = 0x0300_0001;
    const NOT_CONTAINS: u32 = 0x0300_0002;
    const MAC_EPOCH_OFFSET: i64 = 2_082_844_800;
    let text_field = |field: T| match field {
        T::Title => Some(0x02),
        T::Album => Some(0x03),
        T::Artist => Some(0x04),
        T::Genre => Some(0x08),
        T::Composer => Some(0x12),
        T::AlbumArtist => Some(0x47),
        T::Comment => Some(0x0e),
        _ => None,
    };
    let number = |field, action, value: u64| SmartRule {
        field,
        action,
        value: SmartValue::Number {
            from: value,
            date: 0,
            units: 1,
            to_date: 0,
        },
    };
    // Sustain300e: el firmware Classic solo documenta =, !=, >, < y entre; >= y <= se expresan
    // con > (v - 1) y < (v + 1) sobre enteros sin signo (p. ej. Rating >= 4 -> > 79).
    let number_comparison = |field, operator: O, scaled: i64| -> SmartRule {
        let clamped = scaled.max(0).unsigned_abs();
        match operator {
            O::Equal => number(field, IS_INT, clamped),
            O::NotEqual => number(field, NOT | IS_INT, clamped),
            O::GreaterThan => number(field, GREATER, clamped),
            O::LessThan => number(field, LESS, clamped),
            O::GreaterThanOrEqual => {
                if let Some(prev) = clamped.checked_sub(1) {
                    number(field, GREATER, prev)
                } else {
                    number(field, NOT | LESS, 0)
                }
            }
            O::LessThanOrEqual => {
                if let Some(next) = clamped.checked_add(1) {
                    number(field, LESS, next)
                } else {
                    number(field, NOT | GREATER, u64::MAX)
                }
            }
        }
    };
    let date_field = |field: D| match field {
        D::DateAdded => 0x10,
        D::LastPlayed => 0x17,
        D::LastSkipped => 0x45,
    };
    let calendar_date_to_mac = |date: CalendarDate| -> Option<u64> {
        let month = i64::from(date.month());
        let year = i64::from(date.year()) - i64::from(month <= 2);
        let era = year.div_euclid(400);
        let year_of_era = year - era * 400;
        let day_of_year =
            (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(date.day()) - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        let unix_days = era * 146_097 + day_of_era - 719_468;
        let mac_secs = unix_days
            .checked_mul(86_400)?
            .checked_add(MAC_EPOCH_OFFSET)?;
        u64::try_from(mac_secs).ok()
    };
    let in_last = |field: D, days: u32, not: bool| SmartRule {
        field: date_field(field),
        action: if not { NOT | IN_LAST } else { IN_LAST },
        value: SmartValue::Number {
            from: SPL_DATE_IDENTIFIER,
            date: -i64::from(days),
            units: 86_400,
            // Sustain300e: en reglas relativas el firmware toma to_date = 0 (fin del día actual).
            to_date: 0,
        },
    };
    let mut rules = Vec::new();
    for rule in &rule_set.rules {
        rules.push(match rule {
            R::MediaKind { mask, equals } => number(
                0x3c,
                if *equals { IS_INT } else { NOT | IS_INT },
                u64::from(*mask),
            ),
            R::Text {
                field,
                operator,
                value,
            } => SmartRule {
                field: text_field(*field)?,
                action: match operator {
                    TO::Is => IS_STRING,
                    TO::IsNot => IS_NOT,
                    TO::Contains => CONTAINS,
                    TO::DoesNotContain => NOT_CONTAINS,
                    TO::StartsWith => STARTS,
                    TO::EndsWith => ENDS,
                },
                value: SmartValue::Text(value.clone()),
            },
            R::TextIsEmpty { field } => SmartRule {
                field: text_field(*field)?,
                action: IS_STRING,
                value: SmartValue::Text(String::new()),
            },
            R::TextIsPresent { field } => SmartRule {
                field: text_field(*field)?,
                action: IS_NOT,
                value: SmartValue::Text(String::new()),
            },
            R::Number {
                field,
                operator,
                value,
            } => {
                let (code, scale) = match field {
                    N::PlayCount => (0x16, 1),
                    N::SkipCount => (0x44, 1),
                    N::TrackNumber => (0x0b, 1),
                    N::DiscNumber => (0x18, 1),
                    N::Year => (0x07, 1),
                    N::DurationSeconds => (0x0d, 1000),
                    N::BitrateKbps => (0x05, 1),
                    N::Bpm => (0x23, 1),
                };
                number_comparison(code, *operator, value.saturating_mul(scale))
            }
            R::Rating { operator, value } => {
                number_comparison(0x19, *operator, i64::from(value.stars()) * 20)
            }
            R::DateInLast { field, days } => in_last(*field, days.get(), false),
            R::DateNotInLast { field, days } => in_last(*field, days.get(), true),
            R::DateBefore { field, date } => {
                number(date_field(*field), LESS, calendar_date_to_mac(*date)?)
            }
            R::DateAfter { field, date } => number(
                date_field(*field),
                GREATER,
                calendar_date_to_mac(*date)?.saturating_add(86_399),
            ),
            R::Bool(bool_rule) => match bool_rule.field {
                SmartPlaylistBoolField::Checked => {
                    // Sustain300e: en el Classic 0x1d es "desmarcada"; operando 0 + IS_INT significa "marcada".
                    number(
                        0x1d,
                        if bool_rule.equals {
                            IS_INT
                        } else {
                            NOT | IS_INT
                        },
                        0,
                    )
                }
                SmartPlaylistBoolField::HasLyrics => return None,
            },
            _ => return None,
        });
    }
    let limit = rule_set.limit.map(|limit| SmartLimit {
        sort: match limit.selection {
            L::Random => 0x02,
            L::TitleAscending => 0x03,
            L::AlbumAscending => 0x04,
            L::ArtistAscending => 0x05,
            L::GenreAscending => 0x07,
            L::MostRecentlyAdded => 0x10,
            L::LeastRecentlyAdded => 0x8000_0010,
            L::MostOftenPlayed => 0x14,
            L::LeastOftenPlayed => 0x8000_0014,
            L::MostRecentlyPlayed => 0x15,
            L::LeastRecentlyPlayed => 0x8000_0015,
            L::HighestRating => 0x17,
            L::LowestRating => 0x8000_0017,
        },
        songs: limit.count.get(),
    });
    Some(SmartRules {
        // Sustain300e: conservar la selección fija también en las reglas del iPod.
        live: rule_set.frozen_track_ids.is_none(),
        checked_only: rule_set.checked_only,
        match_any: rule_set.match_kind == SmartPlaylistMatchKind::Any,
        rules,
        limit,
    })
}

// Sustain300e: normalizar cambia las muestras, pero puede conservar el tamaño.
fn write_voiceover_if_changed(
    transport: &dyn DeviceTransport,
    path: &DeviceRelativePath,
    wav: &[u8],
) -> Result<(), SyncError> {
    let io_error = |error| SyncError::io(path.as_str(), error);
    let len = wav.len() as u64;
    if transport.regular_file_len(path).map_err(io_error)? != Some(len)
        || transport.read_file(path, len).map_err(io_error)? != wav
    {
        transport.write_file(path, wav).map_err(io_error)?;
    }
    Ok(())
}

/// Sustain300e: el shuffle 3G/4G. Primero las voces de VoiceOver (un WAV por pista y por lista; los que ya
/// son idénticos no se reescriben), luego se borran los archivos del firmware que cuentan por
/// posición y al final `iTunesSD`. VoiceOver se activa solo si hubo voz para todas las pistas.
fn write_shuffle_catalogue(
    library: &sustain_ipod::IpodLibrary,
    voiceover_enabled: bool,
    voiceover_language: Option<&str>,
    transport: &dyn DeviceTransport,
    record: &mut CatalogueRecord,
    journal: &mut dyn ManifestJournal,
) -> Result<(), SyncError> {
    let mut spoken = 0usize;
    if voiceover_enabled {
        let speak = |folder: &str, id: u64, text: &str| -> Result<bool, SyncError> {
            let Some(wav) = crate::voiceover::speak_with_language(text, voiceover_language) else {
                return Ok(false);
            };
            let path = DeviceRelativePath::new(format!(
                "iPod_Control/Speakable/{folder}/{}.wav",
                sustain_ipod::shuffle::voiceover_file_name(id)
            ))
            .ok_or_else(|| SyncError::planning("generated an unsafe VoiceOver path"))?;
            write_voiceover_if_changed(transport, &path, &wav)?;
            Ok(true)
        };
        for track in &library.tracks {
            let title = track.title.as_deref().unwrap_or_default();
            let text = match track.artist.as_deref() {
                Some(artist) if !artist.is_empty() => format!("{title}. {artist}"),
                _ => title.to_owned(),
            };
            if speak("Tracks", track.dbid, &text)? {
                spoken += 1;
            }
        }
        for playlist in &library.playlists {
            speak("Playlists", playlist.id, &playlist.name)?;
        }
    }
    let voiceover =
        voiceover_enabled && !library.tracks.is_empty() && spoken == library.tracks.len();
    let database = sustain_ipod::shuffle::write_itunes_sd(library, voiceover);
    for path in sustain_ipod::shuffle::SHUFFLE_EVENT_RELATIVE_PATHS {
        let path = DeviceRelativePath::new(path).expect("static shuffle event path is safe");
        transport
            .remove_file_if_exists(&path)
            .map_err(|error| SyncError::io(path.as_str(), error))?;
    }
    let path = DeviceRelativePath::new(sustain_ipod::shuffle::ITUNES_SD_RELATIVE_PATH)
        .expect("static iTunesSD path is safe");
    let identity = catalogue::identity(&database);
    record.databases.insert(identity.clone());
    journal
        .record_catalogue(record)
        .map_err(SyncError::Journal)?;
    transport
        .write_file(&path, &database)
        .map_err(|error| SyncError::io(path.as_str(), error))?;
    record.databases = BTreeSet::from([identity]);
    journal
        .record_catalogue(record)
        .map_err(SyncError::Journal)?;
    Ok(())
}

/// Sustain300e: el nano 6G/7G. Las bases SQLite de `iTunes Library.itlp` (con `Locations.itdb.cbk` firmado),
/// luego la iTunesCDB comprimida y firmada con HashAB, y una iTunesDB vacía (con las dos, el firmware se confunde,
/// como advierte libgpod). Genius: las mismas tablas que el `Extras.itdb` del classic, como `Genius.itdb`.
fn write_nano_catalogue(
    req: &PreparedSyncRequest,
    library: &sustain_ipod::IpodLibrary,
    catalogue: &[u8],
    transport: &dyn DeviceTransport,
    ipod: &Ipod,
    record: &mut CatalogueRecord,
    journal: &mut dyn ManifestJournal,
) -> Result<(), SyncError> {
    let guid = ipod
        .guid
        .ok_or(SyncError::Blocked(SyncBlocker::UnidentifiedIpod))?;
    let cuid = req
        .ipod_genius
        .as_ref()
        .map(|genius| String::from_utf8_lossy(&genius.header.cuid).into_owned());
    let podado = match &req.ipod_genius {
        Some(genius) => Some(genius_presente(&genius.extras_itdb, library)?),
        None => None,
    };
    let genius = podado
        .as_deref()
        .zip(cuid.as_deref())
        .map(|(tables, cuid)| sustain_ipod::nano::NanoGenius { cuid, tables });
    let databases = sustain_ipod::nano::databases(library, ipod.profile, guid, genius)
        .map_err(|error| SyncError::planning(error.to_string()))?;
    for path in sustain_ipod::DEVICE_EVENT_RELATIVE_PATHS {
        let path = DeviceRelativePath::new(path).expect("static iPod event path is safe");
        transport
            .remove_file_if_exists(&path)
            .map_err(|error| SyncError::io(path.as_str(), error))?;
    }
    for (name, bytes) in &databases.files {
        let path =
            DeviceRelativePath::new(format!("{}/{name}", sustain_ipod::nano::ITLP_RELATIVE_DIR))
                .expect("static nano database path is safe");
        transport
            .write_file(&path, bytes)
            .map_err(|error| SyncError::io(path.as_str(), error))?;
    }
    let path = DeviceRelativePath::new(sustain_ipod::nano::ITUNES_CDB_RELATIVE_PATH)
        .expect("static iTunesCDB path is safe");
    let identity = catalogue::identity(catalogue);
    record.databases.insert(identity.clone());
    journal
        .record_catalogue(record)
        .map_err(SyncError::Journal)?;
    transport
        .write_file(&path, catalogue)
        .map_err(|error| SyncError::io(path.as_str(), error))?;
    let empty = itunesdb_path();
    transport
        .write_file(&empty, &[])
        .map_err(|error| SyncError::io(empty.as_str(), error))?;
    record.databases = BTreeSet::from([identity]);
    journal
        .record_catalogue(record)
        .map_err(SyncError::Journal)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::collect_classic_photos;

    #[test]
    fn voiceover_reemplaza_mismo_tamano_y_preserva_mensajes_y_sistema() {
        use crate::DeviceRoot;
        use sustain_domain::DeviceRelativePath;
        let dir = tempfile::tempdir().expect("tmp");
        let root = DeviceRoot::open(dir.path()).expect("root");
        for folder in ["Tracks", "Playlists", "Messages", "System"] {
            let path =
                DeviceRelativePath::new(format!("iPod_Control/Speakable/{folder}/1.wav")).unwrap();
            root.write_file(&path, b"viejo").unwrap();
        }
        for folder in ["Tracks", "Playlists"] {
            let path =
                DeviceRelativePath::new(format!("iPod_Control/Speakable/{folder}/1.wav")).unwrap();
            super::write_voiceover_if_changed(&root, &path, b"nuevo").unwrap();
            assert_eq!(root.read_file(&path, 5).unwrap(), b"nuevo");
            super::write_voiceover_if_changed(&root, &path, b"nuevo").unwrap();
        }
        for folder in ["Messages", "System"] {
            let path =
                DeviceRelativePath::new(format!("iPod_Control/Speakable/{folder}/1.wav")).unwrap();
            assert_eq!(root.read_file(&path, 5).unwrap(), b"viejo");
        }
    }

    const TEST_PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02, 0x08, 0x02, 0x00, 0x00, 0x00, 0xfd,
        0xd4, 0x9a, 0x73, 0x00, 0x00, 0x00, 0x0f, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0x60,
        0xf8, 0xcf, 0x00, 0x42, 0x10, 0x0a, 0x00, 0x1b, 0xf2, 0x03, 0xfd, 0xd4, 0x2f, 0x04, 0x80,
        0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    #[test]
    fn collect_classic_photos_respects_selected_folders() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("root.png"), TEST_PNG).expect("root");
        std::fs::create_dir(dir.path().join("Viaje")).expect("viaje");
        std::fs::write(dir.path().join("Viaje/a.png"), TEST_PNG).expect("viaje a");
        std::fs::create_dir(dir.path().join("Familia")).expect("familia");
        std::fs::write(dir.path().join("Familia/b.png"), TEST_PNG).expect("familia b");

        let all = collect_classic_photos(dir.path(), None);
        assert_eq!(all.photo_count(), 3);
        let all_albums: Vec<String> = all
            .albums()
            .into_iter()
            .filter(|a| !a.is_master)
            .map(|a| a.name)
            .collect();
        assert_eq!(all_albums, vec!["Familia".to_owned(), "Viaje".to_owned()]);

        let only_viaje = collect_classic_photos(dir.path(), Some(&["Viaje".to_owned()]));
        assert_eq!(only_viaje.photo_count(), 1);
        let viaje_albums: Vec<String> = only_viaje
            .albums()
            .into_iter()
            .filter(|a| !a.is_master)
            .map(|a| a.name)
            .collect();
        assert_eq!(viaje_albums, vec!["Viaje".to_owned()]);
    }
}
