// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Caché incremental de preparación de sincronización (huella, conversión y carátulas).

use std::collections::HashMap;
use std::path::PathBuf;

use rusqlite::{Connection, params};
use sustain_domain::{SourceFileStat, SourceFingerprint, TrackContentHash, TrackId};

use super::*;

pub(super) fn load_sync_prep_cache(
    connection: &Connection,
    profile_key: &str,
) -> StoreResult<HashMap<TrackId, SyncPrepCacheEntry>> {
    let mut statement = connection
        .prepare(
            r#"
            SELECT
                track_id,
                profile_key,
                format_version,
                options_hash,
                source_path,
                source_size_bytes,
                source_modified_at_ns,
                prepared_path,
                prepared_extension,
                prepared_sample_rate_hz,
                prepared_bit_depth,
                prepared_bitrate_kbps,
                sound_check,
                fp_device,
                fp_inode,
                fp_size_bytes,
                fp_modified_at_ns,
                fp_changed_at_ns,
                fp_sha256,
                cover_hash
            FROM sync_prep_cache
            WHERE profile_key = ?1
            "#,
        )
        .map_err(StoreError::from)?;
    let rows = statement
        .query_map(params![profile_key], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, u32>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, String>(8)?,
                row.get::<_, u32>(9)?,
                row.get::<_, u16>(10)?,
                row.get::<_, Option<u32>>(11)?,
                row.get::<_, u32>(12)?,
                row.get::<_, i64>(13)?,
                row.get::<_, i64>(14)?,
                row.get::<_, i64>(15)?,
                row.get::<_, i64>(16)?,
                row.get::<_, i64>(17)?,
                row.get::<_, String>(18)?,
                row.get::<_, Option<Vec<u8>>>(19)?,
            ))
        })
        .map_err(StoreError::from)?;
    let mut map = HashMap::new();
    for row in rows {
        let (
            raw_track_id,
            profile_key,
            format_version,
            options_hash,
            source_path,
            source_size_bytes,
            source_modified_at_ns,
            prepared_path,
            prepared_extension,
            prepared_sample_rate_hz,
            prepared_bit_depth,
            prepared_bitrate_kbps,
            sound_check,
            fp_device,
            fp_inode,
            fp_size_bytes,
            fp_modified_at_ns,
            fp_changed_at_ns,
            fp_sha256,
            raw_cover_hash,
        ) = row.map_err(StoreError::from)?;
        let Some(track_id) = TrackId::new(raw_track_id) else {
            continue;
        };
        let Some(content_hash) = TrackContentHash::new(fp_sha256) else {
            continue;
        };
        let cover_hash = match raw_cover_hash {
            Some(bytes) => match <[u8; 32]>::try_from(bytes.as_slice()) {
                Ok(hash) => Some(hash),
                Err(_) => continue,
            },
            None => None,
        };
        let Ok(source_size_bytes) = u64::try_from(source_size_bytes) else {
            continue;
        };
        let (Ok(device), Ok(inode), Ok(size_bytes)) = (
            u64::try_from(fp_device),
            u64::try_from(fp_inode),
            u64::try_from(fp_size_bytes),
        ) else {
            continue;
        };
        map.insert(
            track_id,
            SyncPrepCacheEntry {
                track_id,
                profile_key,
                format_version,
                options_hash,
                source_path: PathBuf::from(source_path),
                source_size_bytes,
                source_modified_at_ns,
                prepared_path: PathBuf::from(prepared_path),
                prepared_extension,
                prepared_sample_rate_hz,
                prepared_bit_depth,
                prepared_bitrate_kbps,
                sound_check,
                fingerprint: SourceFingerprint {
                    stat: SourceFileStat {
                        device,
                        inode,
                        size_bytes,
                        modified_at_ns: fp_modified_at_ns,
                        changed_at_ns: fp_changed_at_ns,
                    },
                    content_hash,
                },
                cover_hash,
            },
        );
    }
    Ok(map)
}

pub(super) fn save_sync_prep_cache_batch(
    connection: &mut Connection,
    entries: &[SyncPrepCacheEntry],
) -> StoreResult<()> {
    if entries.is_empty() {
        return Ok(());
    }
    let tx = connection.transaction().map_err(StoreError::from)?;
    {
        let mut statement = tx
            .prepare(
                r#"
                INSERT INTO sync_prep_cache (
                    track_id,
                    profile_key,
                    format_version,
                    options_hash,
                    source_path,
                    source_size_bytes,
                    source_modified_at_ns,
                    prepared_path,
                    prepared_extension,
                    prepared_sample_rate_hz,
                    prepared_bit_depth,
                    prepared_bitrate_kbps,
                    sound_check,
                    fp_device,
                    fp_inode,
                    fp_size_bytes,
                    fp_modified_at_ns,
                    fp_changed_at_ns,
                    fp_sha256,
                    cover_hash
                )
                SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20
                WHERE EXISTS (SELECT 1 FROM tracks WHERE id = ?1)
                ON CONFLICT(track_id, profile_key) DO UPDATE SET
                    format_version = excluded.format_version,
                    options_hash = excluded.options_hash,
                    source_path = excluded.source_path,
                    source_size_bytes = excluded.source_size_bytes,
                    source_modified_at_ns = excluded.source_modified_at_ns,
                    prepared_path = excluded.prepared_path,
                    prepared_extension = excluded.prepared_extension,
                    prepared_sample_rate_hz = excluded.prepared_sample_rate_hz,
                    prepared_bit_depth = excluded.prepared_bit_depth,
                    prepared_bitrate_kbps = excluded.prepared_bitrate_kbps,
                    sound_check = excluded.sound_check,
                    fp_device = excluded.fp_device,
                    fp_inode = excluded.fp_inode,
                    fp_size_bytes = excluded.fp_size_bytes,
                    fp_modified_at_ns = excluded.fp_modified_at_ns,
                    fp_changed_at_ns = excluded.fp_changed_at_ns,
                    fp_sha256 = excluded.fp_sha256,
                    cover_hash = excluded.cover_hash
                "#,
            )
            .map_err(StoreError::from)?;
        for entry in entries {
            let source_path = entry.source_path.to_string_lossy();
            let prepared_path = entry.prepared_path.to_string_lossy();
            statement
                .execute(params![
                    entry.track_id.get(),
                    &entry.profile_key,
                    entry.format_version,
                    &entry.options_hash,
                    source_path.as_ref(),
                    signed_i64(entry.source_size_bytes, "sync prep source size")?,
                    entry.source_modified_at_ns,
                    prepared_path.as_ref(),
                    &entry.prepared_extension,
                    entry.prepared_sample_rate_hz,
                    entry.prepared_bit_depth,
                    entry.prepared_bitrate_kbps,
                    entry.sound_check,
                    signed_i64(entry.fingerprint.stat.device, "sync prep fp device")?,
                    signed_i64(entry.fingerprint.stat.inode, "sync prep fp inode")?,
                    signed_i64(entry.fingerprint.stat.size_bytes, "sync prep fp size")?,
                    entry.fingerprint.stat.modified_at_ns,
                    entry.fingerprint.stat.changed_at_ns,
                    entry.fingerprint.content_hash.as_str(),
                    entry.cover_hash.as_ref().map(|h| h.as_slice()),
                ])
                .map_err(StoreError::from)?;
        }
    }
    tx.commit().map_err(StoreError::from)
}

fn signed_i64(value: u64, label: &str) -> StoreResult<i64> {
    i64::try_from(value).map_err(|_| StoreError::InvalidStoredEnum(label.to_owned()))
}

pub(super) fn load_sync_cover_cache(
    connection: &Connection,
    edge: u32,
) -> StoreResult<HashMap<[u8; 32], CachedPreparedCover>> {
    let mut statement = connection
        .prepare(
            r#"
            SELECT cover_hash, source_bytes, prepared_jpeg
            FROM sync_cover_cache
            WHERE edge = ?1
            "#,
        )
        .map_err(StoreError::from)?;
    let rows = statement
        .query_map(params![edge], |row| {
            Ok((
                row.get::<_, Vec<u8>>(0)?,
                row.get::<_, u32>(1)?,
                row.get::<_, Vec<u8>>(2)?,
            ))
        })
        .map_err(StoreError::from)?;
    let mut map = HashMap::new();
    for row in rows {
        let (raw_hash, source_bytes, prepared_jpeg) = row.map_err(StoreError::from)?;
        let Ok(hash) = <[u8; 32]>::try_from(raw_hash.as_slice()) else {
            continue;
        };
        map.insert(
            hash,
            CachedPreparedCover {
                source_bytes,
                prepared_jpeg,
            },
        );
    }
    Ok(map)
}

pub(super) fn save_sync_cover_cache_batch(
    connection: &mut Connection,
    edge: u32,
    covers: &[([u8; 32], CachedPreparedCover)],
) -> StoreResult<()> {
    if covers.is_empty() {
        return Ok(());
    }
    let tx = connection.transaction().map_err(StoreError::from)?;
    {
        let mut statement = tx
            .prepare(
                r#"
                INSERT INTO sync_cover_cache (cover_hash, edge, source_bytes, prepared_jpeg)
                VALUES (?1, ?2, ?3, ?4)
                ON CONFLICT(cover_hash, edge) DO UPDATE SET
                    source_bytes = excluded.source_bytes,
                    prepared_jpeg = excluded.prepared_jpeg
                "#,
            )
            .map_err(StoreError::from)?;
        for (hash, cover) in covers {
            statement
                .execute(params![
                    hash.as_slice(),
                    edge,
                    cover.source_bytes,
                    cover.prepared_jpeg.as_slice(),
                ])
                .map_err(StoreError::from)?;
        }
    }
    tx.commit().map_err(StoreError::from)
}
