// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Sustain300e: lo escuchado en el iPod pasa a la biblioteca antes de
//! sincronizar.
//!
//! El firmware anota en `iPod_Control/iTunes/Play Counts` lo reproducido,
//! saltado y calificado desde la última sincronización. Escribir un catálogo
//! nuevo borra ese archivo, así que se lee primero: se suma a la base, se
//! deja la marca `Play Counts.leido-sustain300e` con su SHA-256 (la que exige
//! el motor de sincronización). El trabajador Last.fm integrado envía después
//! los eventos pendientes de la base, junto con lo escuchado en la laptop.
//!
//! El iPod guarda las horas en su hora local ("hora Mac": segundos desde
//! 1904); aquí se pasan a UTC con la zona horaria del sistema.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use sustain_domain::{Rating, TrackId};
use sustain_i18n::{gettext, tr_format};
use sustain_library_store::LibraryStore;

const MAC_EPOCH_OFFSET: i64 = 2_082_844_800;
const PLAY_COUNTS: &str = "iPod_Control/iTunes/Play Counts";
const MARK: &str = "iPod_Control/iTunes/Play Counts.leido-sustain300e";
const CATALOGUE: &str = "iPod_Control/iTunes/iTunesDB";
/// Lo ya sumado de cada pista para el catálogo actual: si una sincronización
/// se corta después de leer, `Play Counts` se queda y el iPod sigue sumando
/// en él lo que se escuche; al volver a leerlo solo se suma la diferencia.
const APPLIED: &str = "iPod_Control/iTunes/Play Counts.aplicado-sustain300e";

/// `(reproducciones, saltos)` ya sumados por dbid, si el registro es del
/// catálogo `catalogue_digest`.
fn read_applied(path: &Path, catalogue_digest: &str) -> std::collections::HashMap<u64, (u32, u32)> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Default::default();
    };
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some(catalogue_digest) {
        return Default::default();
    }
    lines
        .filter_map(|line| {
            let mut parts = line.split_whitespace().map(str::parse::<u64>);
            let dbid = parts.next()?.ok()?;
            let plays = u32::try_from(parts.next()?.ok()?).ok()?;
            let skips = u32::try_from(parts.next()?.ok()?).ok()?;
            Some((dbid, (plays, skips)))
        })
        .collect()
}

/// Lo que se aplicó a la biblioteca.
#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) struct IpodPlaysRead {
    pub(crate) plays: u64,
    pub(crate) skips: u64,
    pub(crate) ratings: usize,
    /// Sustain300e: pistas cuyas estadísticas o calificación cambiaron en SQLite,
    /// para refrescar solo esas en memoria sin escanear toda la biblioteca en el hilo de GTK.
    pub(crate) updated_tracks: Vec<TrackId>,
}

/// Lee `Play Counts` del iPod montado en `mount_path` y lo suma a la base.
/// No hace nada si no hay `Play Counts` o si ya se leyó (marca vigente). Un
/// `Play Counts` que no corresponde al catálogo es un error: sincronizar lo
/// borraría sin poder leerlo.
#[cfg(test)]
pub(crate) fn read_into_store(
    store: &dyn LibraryStore,
    mount_path: &Path,
) -> Result<IpodPlaysRead, String> {
    read_with_manifest(store, mount_path, None)
}

// Sustain300e: el manifiesto identifica las pistas que escribió esta biblioteca.
pub(crate) fn read_with_manifest(
    store: &dyn LibraryStore,
    mount_path: &Path,
    manifest: Option<&[sustain_domain::SyncManifestEntry]>,
) -> Result<IpodPlaysRead, String> {
    // Sustain300e: el shuffle referencia posiciones de iTunesSD, no de iTunesDB.
    if mount_path
        .join(sustain_ipod::shuffle::ITUNES_SD_RELATIVE_PATH)
        .exists()
        || mount_path.join("iPod_Control/iTunes/iTunesStats").exists()
    {
        return read_shuffle(store, mount_path, manifest).map_err(|e| {
            tr_format!(
                gettext("Cannot sync this iPod shuffle without preserving iTunesStats: {error}"),
                error = e
            )
        });
    }
    let itlp = mount_path.join("iPod_Control/iTunes/iTunes Library.itlp");
    if itlp.exists() || mount_path.join("iPod_Control/iTunes/iTunesCDB").exists() {
        let read = read_nano(store, mount_path, manifest).map_err(|error| {
            tr_format!(
                gettext("Cannot sync this iPod nano without preserving its listening statistics: {error}"),
                error = error
            )
        })?;
        // Sustain300e: en el nano las estadísticas buenas son las de Dynamic.itdb (ya leídas); el
        // firmware también deja un `Play Counts`, que se marca como leído para que el motor permita
        // escribir sin sumarlo dos veces.
        if let Ok(counts) = std::fs::read(mount_path.join(PLAY_COUNTS)) {
            std::fs::write(
                mount_path.join(MARK),
                format!(
                    "{}
",
                    hex_sha256(&counts)
                ),
            )
            .map_err(|error| {
                format!("no pude marcar el Play Counts del nano como leído: {error}")
            })?;
        }
        return Ok(read);
    }
    let counts_path = mount_path.join(PLAY_COUNTS);
    let Ok(counts) = std::fs::read(&counts_path) else {
        return Ok(IpodPlaysRead::default());
    };
    let digest = hex_sha256(&counts);
    let mark_path = mount_path.join(MARK);
    if std::fs::read_to_string(&mark_path).is_ok_and(|mark| mark.trim() == digest) {
        return Ok(IpodPlaysRead::default());
    }
    let catalogue = load_catalogue(mount_path)?;
    let entries = sustain_ipod::read_play_counts(&catalogue, &counts).ok_or_else(|| {
        "el Play Counts del iPod no corresponde a su catálogo; no se sincroniza para no perder \
         reproducciones"
            .to_owned()
    })?;

    let catalogue_digest = hex_sha256(&catalogue);
    let applied_path = mount_path.join(APPLIED);
    let applied = read_applied(&applied_path, &catalogue_digest);
    let (read, ledger) = apply_entries(store, entries, &catalogue_digest, &applied)?;
    std::fs::write(&applied_path, ledger)
        .map_err(|error| format!("no pude anotar lo sumado del Play Counts: {error}"))?;
    std::fs::write(&mark_path, format!("{digest}\n"))
        .map_err(|error| format!("no pude marcar el Play Counts como leído: {error}"))?;
    Ok(read)
}

// Sustain300e: comparte la aplicación de diferencias con Classic.
fn apply_entries(
    store: &dyn LibraryStore,
    entries: Vec<sustain_ipod::DevicePlays>,
    catalogue_digest: &str,
    applied: &std::collections::HashMap<u64, (u32, u32)>,
) -> Result<(IpodPlaysRead, String), String> {
    apply_entries_at(store, entries, catalogue_digest, applied, None)
}

// Sustain300e: un shuffle sin reloj usa una única hora de lectura para toda la importación.
fn apply_entries_at(
    store: &dyn LibraryStore,
    entries: Vec<sustain_ipod::DevicePlays>,
    catalogue_digest: &str,
    applied: &std::collections::HashMap<u64, (u32, u32)>,
    estimated_at: Option<SystemTime>,
) -> Result<(IpodPlaysRead, String), String> {
    let mut ledger = format!("{catalogue_digest}\n");
    let mut read = IpodPlaysRead::default();
    for entry in entries {
        let (done_plays, done_skips) = applied.get(&entry.dbid).copied().unwrap_or((0, 0));
        if entry.plays > 0 || entry.skips > 0 {
            ledger.push_str(&format!("{} {} {}\n", entry.dbid, entry.plays, entry.skips));
        }
        let new_plays = entry.plays.saturating_sub(done_plays);
        let new_skips = entry.skips.saturating_sub(done_skips);
        let Some(track_id) = i64::try_from(entry.dbid).ok().and_then(TrackId::new) else {
            continue;
        };
        let Ok(Some(track)) = store.track(track_id) else {
            continue;
        };
        let mut statistics = track.statistics.clone();
        if new_plays > 0 {
            statistics.play_count += u64::from(new_plays);
            read.plays += u64::from(new_plays);
        }
        if new_skips > 0 {
            statistics.skip_count += u64::from(new_skips);
            read.skips += u64::from(new_skips);
        }
        if let Some(when) = mac_local_to_system_time(entry.last_played_mac_local)
            .or(estimated_at.filter(|_| new_plays > 0))
            && statistics.last_played_at.is_none_or(|last| when > last)
        {
            statistics.last_played_at = Some(when);
        }
        if let Some(when) = mac_local_to_system_time(entry.last_skipped_mac_local)
            .or(estimated_at.filter(|_| new_skips > 0))
            && statistics.last_skipped_at.is_none_or(|last| when > last)
        {
            statistics.last_skipped_at = Some(when);
        }
        let mut track_changed = false;
        if statistics != track.statistics {
            store
                .update_track_statistics(track_id, &statistics)
                .map_err(|error| format!("no pude guardar las reproducciones: {error:?}"))?;
            track_changed = true;
        }
        // Sustain300e: registra evento de reproducción del iPod para estadísticas.
        if new_plays > 0 {
            let played_at = mac_local_to_system_time(entry.last_played_mac_local)
                .or(estimated_at)
                .unwrap_or_else(SystemTime::now);
            if let Ok(dur) = played_at.duration_since(UNIX_EPOCH)
                && let Ok(unix) = i64::try_from(dur.as_secs())
            {
                store
                    .record_play_event(
                        track_id,
                        unix,
                        sustain_domain::PlaySource::Ipod,
                        u64::from(new_plays),
                    )
                    .map_err(|error| {
                        format!("no pude guardar el evento de reproducción: {error:?}")
                    })?;
            }
        }
        if let Some(stars) = entry.rating_stars
            && stars != track.rating.stars()
            && let Some(rating) = Rating::new(stars)
        {
            store
                .update_track_rating(track_id, rating)
                .map_err(|error| format!("no pude guardar la calificación: {error:?}"))?;
            read.ratings += 1;
            track_changed = true;
        }
        if track_changed {
            read.updated_tracks.push(track_id);
        }
    }
    Ok((read, ledger))
}

// Sustain300e: SQLite se abre sin crear ni modificar el itlp; una lectura fallida
// impide preparar el catálogo nuevo. Las fechas Core Data son locales desde 2001.
fn read_nano(
    store: &dyn LibraryStore,
    mount: &Path,
    manifest: Option<&[sustain_domain::SyncManifestEntry]>,
) -> Result<IpodPlaysRead, String> {
    use rusqlite::{Connection, OpenFlags};
    let root = mount.join("iPod_Control/iTunes/iTunes Library.itlp");
    let conn =
        Connection::open_with_flags(root.join("Dynamic.itdb"), OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| format!("no pude leer Dynamic.itdb: {e}"))?;
    let catalogue = std::fs::read(root.join("Library.itdb"))
        .map_err(|e| format!("no pude leer Library.itdb: {e}"))?;
    let mut generation = catalogue;
    if mount.join("iPod_Control/iTunes/iTunesCDB").exists() {
        generation.extend(
            std::fs::read(mount.join("iPod_Control/iTunes/iTunesCDB"))
                .map_err(|e| format!("no pude leer iTunesCDB: {e}"))?,
        );
    }
    let digest = hex_sha256(&generation);
    let library =
        Connection::open_with_flags(root.join("Library.itdb"), OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| format!("no pude abrir Library.itdb: {e}"))?;
    let mut items = library
        .prepare("SELECT pid, artist, title, CAST(total_time_ms AS INTEGER) FROM item")
        .map_err(|e| e.to_string())?;
    let pids = items
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                (
                    row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    row.get::<_, Option<i64>>(3)?,
                ),
            ))
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<std::collections::HashMap<_, _>, _>>()
        .map_err(|e| e.to_string())?;
    let path = root.join("Dynamic.aplicado-sustain300e");
    let previous = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("no pude leer el registro del nano: {e}")),
    };
    let mut ratings = std::collections::HashMap::new();
    if previous.lines().next() == Some(&digest) {
        for line in previous.lines().skip(1) {
            let fields = line.split_whitespace().collect::<Vec<_>>();
            if fields.len() != 4 {
                return Err("registro del nano inválido".to_owned());
            }
            let pid = fields[0].parse::<u64>().map_err(|e| e.to_string())?;
            fields[1].parse::<u32>().map_err(|e| e.to_string())?;
            fields[2].parse::<u32>().map_err(|e| e.to_string())?;
            let rating = fields[3].parse::<i64>().map_err(|e| e.to_string())?;
            if ratings.insert(pid, rating).is_some() {
                return Err("pid duplicado en el registro del nano".to_owned());
            }
        }
    }
    let mut ledger = format!("{digest}\n");
    let mut query = conn
        .prepare(
            "SELECT item_pid, play_count_user, play_count_user_original,
        skip_count_user, skip_count_user_original, date_played, date_skipped,
        user_rating, user_rating_common FROM item_stats ORDER BY item_pid",
        )
        .map_err(|e| format!("item_stats no se puede leer: {e}"))?;
    let rows = query
        .query_map([], |row| {
            let mut values = [0i64; 9];
            for (index, value) in values.iter_mut().enumerate() {
                *value = row.get(index)?;
            }
            Ok(values)
        })
        .map_err(|e| e.to_string())?;
    let applied = read_applied(&path, &digest);
    let mut entries = Vec::new();
    let mut candidates = None;
    for row in rows {
        let [
            pid,
            plays,
            original,
            skips,
            skipped_original,
            played,
            skipped,
            rating,
            common,
        ] = row.map_err(|e| e.to_string())?;
        let count = |value: i64| {
            u32::try_from(value).map_err(|_| "contador inválido en item_stats".to_owned())
        };
        count(plays)?;
        count(original)?;
        count(skips)?;
        count(skipped_original)?;
        let date = |value: i64| -> Result<u32, String> {
            if value == 0 {
                return Ok(0);
            }
            value
                .checked_add(978_307_200 + MAC_EPOCH_OFFSET)
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| "fecha inválida en item_stats".to_owned())
        };
        if !(0..=100).contains(&rating) || rating % 20 != 0 {
            return Err("valoración inválida en item_stats".to_owned());
        }
        let new_plays = count((plays - original).max(0))?;
        let new_skips = count((skips - skipped_original).max(0))?;
        ledger.push_str(&format!("{pid} {new_plays} {new_skips} {rating}\n"));
        let rating_stars = (ratings.get(&pid.unsigned_abs()).copied().unwrap_or(common) != rating)
            .then_some((rating / 20) as u8);
        let direct = TrackId::new(pid)
            .filter(|id| manifest.is_some_and(|m| m.iter().any(|entry| entry.track_id == *id)));
        let direct = direct.and_then(|id| store.track(id).ok().flatten().map(|track| track.id));
        let metadata = pids.get(&pid);
        let id = if direct.is_some() {
            direct
        } else if let Some((artist, title, Some(duration))) = metadata {
            // Sustain300e: una fusión puede retirar el id; solo aceptar una pareja inequívoca.
            if candidates.is_none() {
                candidates = Some(
                    store
                        .tracks()
                        .map_err(|e| format!("no pude leer la biblioteca: {e:?}"))?,
                );
            }
            let normalize = sustain_domain::normalize_search_text;
            let mut matches = candidates
                .as_ref()
                .expect("candidatas cargadas")
                .iter()
                .filter(|track| {
                    !artist.is_empty()
                        && !title.is_empty()
                        && normalize(track.metadata.artist.as_deref().unwrap_or(""))
                            == normalize(artist)
                        && normalize(track.metadata.title.as_deref().unwrap_or(""))
                            == normalize(title)
                        && track.metadata.duration.is_some_and(|d| {
                            i64::try_from(d.as_millis())
                                .is_ok_and(|ms| ms.abs_diff(*duration) <= 2000)
                        })
                });
            let first = matches.next().map(|track| track.id);
            if matches.next().is_none() {
                first
            } else {
                None
            }
        } else {
            None
        };
        let Some(id) = id else {
            let done = applied
                .get(&pid.unsigned_abs())
                .copied()
                .unwrap_or_default();
            let pending = new_plays.saturating_sub(done.0);
            if pending > 0 || rating_stars.is_some() {
                let (artist, title) = metadata
                    .map(|(a, t, _)| (a.as_str(), t.as_str()))
                    .unwrap_or(("", ""));
                let date = mac_local_to_system_time(date(played)?)
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs().to_string())
                    .unwrap_or_default();
                let csv = |value: &str| format!("\"{}\"", value.replace('"', "\"\""));
                let record = format!(
                    "{},{},{pending},{date},{}\n",
                    csv(artist),
                    csv(title),
                    rating_stars.map(|s| s.to_string()).unwrap_or_default()
                );
                eprintln!("Sustain300e: nano sin pareja (pid {pid}): {record}");
                use std::io::Write as _;
                let report = root.join("Dynamic.sin-pareja-sustain300e.csv");
                let result = (|| -> std::io::Result<()> {
                    let mut file = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(report)?;
                    if file.metadata()?.len() == 0 {
                        file.write_all(b"artista,titulo,reproducciones,fecha_unix,estrellas\n")?;
                    }
                    file.write_all(record.as_bytes())
                })();
                if let Err(error) = result {
                    eprintln!("Sustain300e: no pude guardar canciones sin pareja: {error}");
                }
            }
            continue;
        };
        entries.push((
            pid.unsigned_abs(),
            sustain_ipod::DevicePlays {
                dbid: id.get() as u64,
                plays: new_plays,
                skips: new_skips,
                last_played_mac_local: date(played)?,
                last_skipped_mac_local: date(skipped)?,
                rating_stars,
            },
        ));
    }
    let mut read = IpodPlaysRead::default();
    for (pid, entry) in entries {
        let done = applied.get(&pid).copied().unwrap_or_default();
        let mapped = std::collections::HashMap::from([(entry.dbid, done)]);
        let (part, _) = apply_entries(store, vec![entry], &digest, &mapped)?;
        read.plays += part.plays;
        read.skips += part.skips;
        read.ratings += part.ratings;
        read.updated_tracks.extend(part.updated_tracks);
    }
    std::fs::write(path, ledger)
        .map_err(|e| format!("no pude guardar lo importado del nano: {e}"))?;
    Ok(read)
}

// Sustain300e: formatos contrastados con itunesstats_read y el escritor iTunesSD
// de libgpod (src/itdb_itunesdb.c). Todos los accesos se acotan al archivo.
fn shuffle_word(bytes: &[u8], offset: usize, width: usize, big: bool) -> Option<u32> {
    let data = bytes.get(offset..offset.checked_add(width)?)?;
    Some(if big {
        data.iter().fold(0, |n, b| (n << 8) | u32::from(*b))
    } else {
        data.iter().rev().fold(0, |n, b| (n << 8) | u32::from(*b))
    })
}

fn shuffle_paths(sd: &[u8]) -> Option<(bool, Vec<String>)> {
    let modern = sd.starts_with(b"bdhs");
    let word = |at| shuffle_word(sd, at, if modern { 4 } else { 3 }, !modern);
    let count = word(if modern { 12 } else { 0 })? as usize;
    let mut position = word(if modern { 36 } else { 6 })? as usize;
    if modern {
        if sd.get(position..position.checked_add(4)?)? != b"hths"
            || word(position + 8)? as usize != count
        {
            return None;
        }
        // Validar toda la tabla antes de reservar memoria.
        sd.get(position..position.checked_add(20 + count.checked_mul(4)?)?)?;
    } else {
        if position < 18 {
            return None;
        }
        sd.get(position..position.checked_add(count.checked_mul(558)?)?)?;
    }
    let mut paths = Vec::new();
    for index in 0..count {
        let start = if modern {
            word(position + 20 + index * 4)? as usize
        } else {
            position
        };
        let length = word(start + usize::from(modern) * 4)? as usize;
        let record = sd.get(start..start.checked_add(length)?)?;
        let path = if modern {
            if length < 0x174 || !record.starts_with(b"rths") {
                return None;
            }
            let name = record.get(24..280)?;
            let end = name.iter().position(|b| *b == 0)?;
            std::str::from_utf8(&name[..end]).ok()?.to_owned()
        } else {
            if length < 558 {
                return None;
            }
            let name = record
                .get(33..555)?
                .chunks_exact(2)
                .map(|p| u16::from_le_bytes([p[0], p[1]]))
                .take_while(|c| *c != 0)
                .collect::<Vec<_>>();
            String::from_utf16(&name).ok()?
        };
        if path.is_empty() {
            return None;
        }
        paths.push(path);
        if !modern {
            position = start.checked_add(length)?;
        }
    }
    Some((modern, paths))
}

fn shuffle_stats(
    bytes: &[u8],
    modern: bool,
    count: usize,
) -> Option<Vec<sustain_ipod::DevicePlays>> {
    let width = if modern { 4 } else { 3 };
    let word = |at| shuffle_word(bytes, at, width, false);
    if word(0)? as usize != count {
        return None;
    }
    let mut position: usize = if modern { 8 } else { 6 };
    bytes.get(..position)?;
    let mut entries = Vec::new();
    for index in 0..count {
        let length = word(position)? as usize;
        if length < if modern { 32 } else { 18 } {
            return None;
        }
        bytes.get(position..position.checked_add(length)?)?;
        entries.push(sustain_ipod::DevicePlays {
            dbid: index as u64,
            plays: word(position + if modern { 8 } else { 12 })?,
            skips: word(position + if modern { 16 } else { 15 })?,
            last_played_mac_local: if modern { word(position + 12)? } else { 0 },
            last_skipped_mac_local: if modern { word(position + 20)? } else { 0 },
            rating_stars: None,
        });
        position = position.checked_add(length)?;
    }
    (position == bytes.len()).then_some(entries)
}

fn shuffle_path(path: &str) -> String {
    path.replace(':', "/")
        .trim_start_matches('/')
        .to_ascii_lowercase()
}

fn read_shuffle(
    store: &dyn LibraryStore,
    mount: &Path,
    manifest: Option<&[sustain_domain::SyncManifestEntry]>,
) -> Result<IpodPlaysRead, String> {
    use std::io::Write as _;
    let root = mount.join("iPod_Control/iTunes");
    let sd = std::fs::read(root.join("iTunesSD")).map_err(|e| format!("iTunesSD: {e}"))?;
    let (modern, paths) = shuffle_paths(&sd).ok_or("iTunesSD inválido")?;
    // Sustain300e: tras sincronizar se borra iTunesStats y el shuffle no lo recrea hasta usarse. Que no
    // exista significa que no hay nada que importar; sin esto no se podía volver a sincronizar.
    let stats = match std::fs::read(root.join("iTunesStats")) {
        Ok(bytes) => bytes,
        // Solo si hay registro nuestro: si nunca se leyó este aparato, la ausencia sigue bloqueando.
        Err(e)
            if e.kind() == std::io::ErrorKind::NotFound
                && root.join("iTunesStats.aplicado-sustain300e").exists() =>
        {
            return Ok(IpodPlaysRead::default());
        }
        Err(e) => return Err(format!("iTunesStats: {e}")),
    };
    let entries = shuffle_stats(&stats, modern, paths.len())
        .ok_or("iTunesStats inválido o no corresponde a iTunesSD")?;
    // Sustain300e: iTunesSD puede quedar idéntico tras escribirlo; la iTunesDB
    // auxiliar lleva los nuevos contadores base y distingue esa sincronización.
    let mut generation = sd.clone();
    let catalogue = match std::fs::read(mount.join(CATALOGUE)) {
        Ok(bytes) if !bytes.is_empty() => {
            generation.extend_from_slice(&bytes);
            Some(sustain_ipod::read_contents(&bytes).ok_or("iTunesDB inválida")?)
        }
        Ok(_) => None,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("iTunesDB: {e}")),
    };
    let digest = hex_sha256(&generation);
    let ledger_path = root.join("iTunesStats.aplicado-sustain300e");
    let previous = match std::fs::read_to_string(&ledger_path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("registro del shuffle: {e}")),
    };
    let mut applied = std::collections::HashMap::new();
    if !previous.is_empty()
        && previous
            .lines()
            .next()
            .is_none_or(|line| line.len() != 64 || !line.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err("cabecera del registro del shuffle inválida".to_owned());
    }
    if previous.lines().next() == Some(&digest) {
        for line in previous.lines().skip(1) {
            let fields = line
                .split_whitespace()
                .map(str::parse::<u32>)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("registro del shuffle inválido: {e}"))?;
            if fields.len() != 3
                || fields[0] as usize >= paths.len()
                || applied
                    .insert(u64::from(fields[0]), (fields[1], fields[2]))
                    .is_some()
            {
                return Err("registro del shuffle inválido".to_owned());
            }
        }
    }
    // El catálogo auxiliar aporta los metadatos; nunca se presupone su orden.
    let candidates = store.tracks().map_err(|e| format!("biblioteca: {e:?}"))?;
    let now = SystemTime::now();
    let unix = now
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let mut read = IpodPlaysRead::default();
    for (index, mut entry) in entries.into_iter().enumerate() {
        let key = index as u64;
        let done = applied.get(&key).copied().unwrap_or_default();
        let plays = entry.plays.saturating_sub(done.0);
        let skips = entry.skips.saturating_sub(done.1);
        if plays == 0 && skips == 0 {
            continue;
        }
        let path = shuffle_path(&paths[index]);
        let metadata = catalogue
            .as_ref()
            .and_then(|c| c.tracks.iter().find(|t| shuffle_path(&t.path) == path));
        let mut direct = manifest
            .unwrap_or_default()
            .iter()
            .filter(|m| shuffle_path(m.on_device_path.as_str()) == path)
            .filter_map(|m| candidates.iter().find(|t| t.id == m.track_id));
        let first = direct.next();
        let mut id = if direct.next().is_none() {
            first.map(|t| t.id)
        } else {
            None
        };
        if id.is_none()
            && let Some(meta) = metadata
        {
            let normalize = sustain_domain::normalize_search_text;
            let mut matches = candidates.iter().filter(|t| {
                !meta.artist.is_empty()
                    && !meta.title.is_empty()
                    && normalize(t.metadata.artist.as_deref().unwrap_or(""))
                        == normalize(&meta.artist)
                    && normalize(t.metadata.title.as_deref().unwrap_or(""))
                        == normalize(&meta.title)
                    && t.metadata.duration.is_some_and(|d| {
                        d.as_millis().abs_diff(u128::from(meta.duration_ms)) <= 2000
                    })
            });
            let first = matches.next();
            if matches.next().is_none() {
                id = first.map(|t| t.id);
            }
        }
        let estimated =
            mac_local_to_system_time(entry.last_played_mac_local).is_none() && plays > 0;
        let skipped_estimated =
            mac_local_to_system_time(entry.last_skipped_mac_local).is_none() && skips > 0;
        // La marca de fecha estimada se conserva fuera de play_events (su esquema no tiene ese campo).
        let report_name = if id.is_none() {
            "iTunesStats.sin-pareja-sustain300e.csv"
        } else {
            "iTunesStats.fechas-estimadas-sustain300e.csv"
        };
        if id.is_none() || estimated || skipped_estimated {
            let csv = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(root.join(report_name))
                .map_err(|e| format!("no pude preservar el informe del shuffle: {e}"))?;
            if file.metadata().map_err(|e| e.to_string())?.len() == 0 {
                writeln!(file, "indice,ruta,artista,titulo,reproducciones,saltos,fecha_lectura_unix,fecha_reproduccion_estimada,fecha_salto_estimada,pista_biblioteca,fecha_reproduccion_unix,fecha_salto_unix,catalogo_sha256")
                    .map_err(|e| e.to_string())?;
            }
            let date = |mac, count| {
                if count == 0 {
                    return String::new();
                }
                mac_local_to_system_time(mac)
                    .unwrap_or(now)
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs().to_string())
                    .unwrap_or_default()
            };
            writeln!(
                file,
                "{index},{},{},{},{plays},{skips},{unix},{estimated},{},{},{},{},{digest}",
                csv(&paths[index]),
                csv(metadata.map_or("", |m| &m.artist)),
                csv(metadata.map_or("", |m| &m.title)),
                skipped_estimated,
                id.map(|id| id.get().to_string()).unwrap_or_default(),
                date(entry.last_played_mac_local, plays),
                date(entry.last_skipped_mac_local, skips)
            )
            .map_err(|e| e.to_string())?;
        }
        if let Some(id) = id {
            entry.dbid = id.get() as u64;
            let mapped = std::collections::HashMap::from([(entry.dbid, done)]);
            let (part, _) = apply_entries_at(store, vec![entry], &digest, &mapped, Some(now))?;
            read.plays += part.plays;
            read.skips += part.skips;
            read.updated_tracks.extend(part.updated_tracks);
        } else {
            eprintln!(
                "Sustain300e: shuffle sin pareja, pista {index}; estadísticas conservadas en {report_name}"
            );
        }
        applied.insert(key, (entry.plays, entry.skips));
        let mut ledger = format!("{digest}\n");
        for (index, (plays, skips)) in &applied {
            ledger.push_str(&format!("{index} {plays} {skips}\n"));
        }
        std::fs::write(&ledger_path, ledger).map_err(|e| format!("registro del shuffle: {e}"))?;
    }
    Ok(read)
}

/// `unix` (UTC) como lo guarda el iPod: segundos Unix en la hora local.
pub(crate) fn to_ipod_local(unix: Option<i64>) -> Option<i64> {
    unix.map(|seconds| seconds + i64::from(local_offset_at(seconds)))
}

fn mac_local_to_system_time(mac_local: u32) -> Option<SystemTime> {
    if mac_local == 0 {
        return None;
    }
    let local_unix = i64::from(mac_local) - MAC_EPOCH_OFFSET;
    let unix = local_unix - i64::from(local_offset_at(local_unix));
    u64::try_from(unix)
        .ok()
        .map(|seconds| UNIX_EPOCH + Duration::from_secs(seconds))
}

fn local_offset_at(unix: i64) -> i32 {
    let zone = glib::TimeZone::local();
    let interval = zone.find_interval(glib::TimeType::Universal, unix);
    zone.offset(interval)
}

fn hex_sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Sustain300e: el catálogo del iPod. En el nano 6G/7G la iTunesDB queda vacía y el catálogo es la iTunesCDB: la
/// cabecera `mhbd` sin comprimir seguida del resto comprimido con zlib; se devuelve descomprimida.
fn load_catalogue(mount_path: &Path) -> Result<Vec<u8>, String> {
    let plain = std::fs::read(mount_path.join(CATALOGUE)).unwrap_or_default();
    if !plain.is_empty() {
        return Ok(plain);
    }
    let compressed = std::fs::read(mount_path.join("iPod_Control/iTunes/iTunesCDB"))
        .map_err(|error| format!("no pude leer el catálogo del iPod: {error}"))?;
    inflate_cdb(&compressed)
        .ok_or_else(|| "la iTunesCDB del iPod no se pudo descomprimir".to_owned())
}

fn inflate_cdb(bytes: &[u8]) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let header_len = usize::try_from(u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?)).ok()?;
    let mut body = Vec::new();
    flate2::read::ZlibDecoder::new(bytes.get(header_len..)?)
        .read_to_end(&mut body)
        .ok()?;
    let mut out = bytes.get(..header_len)?.to_vec();
    out.extend_from_slice(&body);
    let total = u32::try_from(out.len()).ok()?;
    out[8..12].copy_from_slice(&total.to_le_bytes());
    if let Some(flag) = out.get_mut(0xa8) {
        *flag = 0;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::{MAC_EPOCH_OFFSET, hex_sha256, mac_local_to_system_time, read_into_store};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use sustain_domain::{
        PlayStatistics, Rating, Track, TrackId, TrackLocation, TrackMetadata, TrackRelativePath,
    };
    use sustain_ipod::{FileType, IpodLibrary, IpodTrack};
    use sustain_library_store::{LibraryStore, SqliteLibraryStore};

    fn pista(id: i64, plays: u64) -> Track {
        Track {
            id: TrackId::new(id).expect("id"),
            location: TrackLocation::available(
                TrackRelativePath::new(format!("{id}.mp3")).expect("ruta"),
            ),
            metadata: TrackMetadata {
                duration: Some(Duration::from_secs(180)),
                ..TrackMetadata::default()
            },
            rating: Rating::unrated(),
            statistics: PlayStatistics {
                play_count: plays,
                last_played_at: Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000)),
                ..PlayStatistics::default()
            },
            file_size_bytes: Some(1),
            has_embedded_artwork: Some(false),
            checked: true,
            file_modified_at: Some(SystemTime::UNIX_EPOCH),
        }
    }

    fn ipod_track(dbid: u64) -> IpodTrack {
        IpodTrack {
            lyrics: None,
            options: Default::default(),
            podcast: None,
            dbid,
            location: format!("iPod_Control/Music/F00/{dbid}.mp3"),
            file_type: FileType::Mp3,
            title: Some(format!("t{dbid}")),
            artist: None,
            album: None,
            album_artist: None,
            genre: None,
            composer: None,
            comment: None,
            sort_title: None,
            sort_artist: None,
            sort_album: None,
            sort_album_artist: None,
            sort_composer: None,
            compilation: false,
            rating_stars: 0,
            album_rating: 0,
            track_number: None,
            track_total: None,
            disc_number: None,
            disc_total: None,
            year: None,
            duration_ms: 180_000,
            size_bytes: 1,
            bitrate_kbps: None,
            sample_rate_hz: 44_100,
            date_added: None,
            play_count: 0,
            skip_count: 0,
            last_played: None,
            last_skipped: None,
            sound_check: 0,
            cover: None,
            genius_id: 0,
        }
    }

    #[test]
    fn lo_escuchado_en_el_ipod_se_suma_una_sola_vez() {
        let store = SqliteLibraryStore::open_in_memory().expect("store");
        store.save_track(pista(1, 5)).expect("pista 1");
        store.save_track(pista(2, 0)).expect("pista 2");
        let ipod = tempfile::tempdir().expect("tmp");
        let itunes = ipod.path().join("iPod_Control/iTunes");
        std::fs::create_dir_all(&itunes).expect("carpetas");
        let library = IpodLibrary {
            genius_mixes: Vec::new(),
            name: "iPod".to_owned(),
            library_id: 7,
            master_playlist_id: 8,
            genius: None,
            tracks: vec![ipod_track(1), ipod_track(2)],
            playlists: Vec::new(),
        };
        let catalogue = sustain_ipod::write(
            &library,
            sustain_ipod::Family::from_model_number("xA147")
                .expect("modelo")
                .profile(),
            None,
        )
        .expect("catálogo");
        std::fs::write(itunes.join("iTunesDB"), catalogue).expect("iTunesDB");
        // Pista 1: 3 reproducciones nuevas y 4 estrellas; pista 2: un salto.
        let reciente = u32::try_from(1_800_000_000 + MAC_EPOCH_OFFSET).expect("mac");
        let mut counts = b"mhdp".to_vec();
        for word in [96u32, 28, 2] {
            counts.extend_from_slice(&word.to_le_bytes());
        }
        counts.resize(96, 0);
        for entry in [[3, reciente, 0, 80, 0, 0, 0], [0, 0, 0, 0, 0, 1, reciente]] {
            for word in entry {
                counts.extend_from_slice(&u32::to_le_bytes(word));
            }
        }
        std::fs::write(itunes.join("Play Counts"), &counts).expect("Play Counts");

        let leido = read_into_store(&store, ipod.path()).expect("lee");
        assert_eq!((leido.plays, leido.skips, leido.ratings), (3, 1, 1));
        let uno = store
            .track(TrackId::new(1).expect("prueba"))
            .expect("prueba")
            .expect("prueba");
        assert_eq!(uno.statistics.play_count, 8);
        assert_eq!(uno.rating.stars(), 4);
        assert!(
            uno.statistics.last_played_at > Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000))
        );
        let dos = store
            .track(TrackId::new(2).expect("prueba"))
            .expect("prueba")
            .expect("prueba");
        assert_eq!(dos.statistics.skip_count, 1);
        assert!(dos.statistics.last_skipped_at.is_some());
        let marca =
            std::fs::read_to_string(itunes.join("Play Counts.leido-sustain300e")).expect("prueba");
        assert_eq!(marca.trim(), hex_sha256(&counts));

        // Leer otra vez el mismo Play Counts no suma de nuevo.
        assert_eq!(
            read_into_store(&store, ipod.path()).expect("lee"),
            Default::default()
        );
        let uno = store
            .track(TrackId::new(1).expect("prueba"))
            .expect("prueba")
            .expect("prueba");
        assert_eq!(uno.statistics.play_count, 8);

        // La sincronización se cortó (el catálogo no cambió) y luego se
        // escucharon 2 más: el iPod reescribe Play Counts con 3 + 2 = 5.
        // Solo se suman las 2 nuevas.
        let mut counts = b"mhdp".to_vec();
        for word in [96u32, 28, 2] {
            counts.extend_from_slice(&word.to_le_bytes());
        }
        counts.resize(96, 0);
        for entry in [[5, reciente, 0, 80, 0, 0, 0], [0, 0, 0, 0, 0, 1, reciente]] {
            for word in entry {
                counts.extend_from_slice(&u32::to_le_bytes(word));
            }
        }
        std::fs::write(itunes.join("Play Counts"), &counts).expect("Play Counts");
        let leido = read_into_store(&store, ipod.path()).expect("lee");
        assert_eq!((leido.plays, leido.skips), (2, 0), "leído: {leido:?}");
        let uno = store
            .track(TrackId::new(1).expect("prueba"))
            .expect("prueba")
            .expect("prueba");
        assert_eq!(uno.statistics.play_count, 10);
    }

    // Sustain300e: itlp sintético, sin dispositivos ni datos reales.
    fn nano_fixture() -> (
        tempfile::TempDir,
        SqliteLibraryStore,
        Vec<sustain_domain::SyncManifestEntry>,
    ) {
        let temp = tempfile::tempdir().expect("prueba");
        let root = temp.path().join("iPod_Control/iTunes/iTunes Library.itlp");
        std::fs::create_dir_all(&root).expect("prueba");
        std::fs::write(root.parent().expect("iTunes").join("iTunesDB"), []).expect("prueba");
        std::fs::write(
            root.parent().expect("iTunes").join("iTunesCDB"),
            b"catalogo sintetico",
        )
        .expect("prueba");
        let library = rusqlite::Connection::open(root.join("Library.itdb")).expect("prueba");
        library
            .execute_batch(
                "CREATE TABLE item(pid INTEGER PRIMARY KEY, artist TEXT, title TEXT, total_time_ms INTEGER); INSERT INTO item VALUES(1,'ARTISTA','CANCION',180000);",
            )
            .expect("prueba");
        let dynamic = rusqlite::Connection::open(root.join("Dynamic.itdb")).expect("prueba");
        dynamic.execute_batch("CREATE TABLE item_stats(item_pid INTEGER PRIMARY KEY,
            play_count_user INTEGER, play_count_user_original INTEGER,
            skip_count_user INTEGER, skip_count_user_original INTEGER,
            date_played INTEGER, date_skipped INTEGER, user_rating INTEGER, user_rating_common INTEGER);
            INSERT INTO item_stats VALUES(1,8,5,4,2,821692800,821692800,80,0);").expect("prueba");
        let store = SqliteLibraryStore::open_in_memory().expect("prueba");
        store.save_track(pista(1, 5)).expect("prueba");
        let manifest = vec![sustain_domain::SyncManifestEntry {
            track_id: TrackId::new(1).expect("prueba"),
            on_device_path: sustain_domain::DeviceRelativePath::new("iPod_Control/Music/F00/1.mp3")
                .expect("prueba"),
            fingerprint: "prueba".to_owned(),
            anlz: None,
            source_state: None,
        }];
        (temp, store, manifest)
    }

    #[test]
    fn nano_importa_diferencias_y_reintenta_sin_duplicar() {
        let (temp, store, manifest) = nano_fixture();
        let read = super::read_with_manifest(&store, temp.path(), Some(&manifest)).expect("prueba");
        assert_eq!((read.plays, read.skips, read.ratings), (3, 2, 1));
        let track = store
            .track(TrackId::new(1).expect("prueba"))
            .expect("prueba")
            .expect("prueba");
        assert_eq!(track.statistics.play_count, 8);
        assert_eq!(track.statistics.skip_count, 2);
        assert_eq!(
            track.statistics.last_skipped_at,
            mac_local_to_system_time(3_882_844_800)
        );
        assert_eq!(
            track.statistics.last_played_at,
            mac_local_to_system_time(3_882_844_800)
        );
        assert_eq!(track.rating.stars(), 4);
        assert_eq!(
            super::read_with_manifest(&store, temp.path(), Some(&manifest)).expect("prueba"),
            Default::default()
        );
        // Un cambio local de estrellas no se sobrescribe por releer la misma valoración.
        store
            .update_track_rating(track.id, Rating::new(2).expect("prueba"))
            .expect("prueba");
        let root = temp.path().join("iPod_Control/iTunes/iTunes Library.itlp");
        let conn = rusqlite::Connection::open(root.join("Dynamic.itdb")).expect("prueba");
        conn.execute_batch("UPDATE item_stats SET play_count_user=10,skip_count_user=5")
            .expect("prueba");
        let read = super::read_with_manifest(&store, temp.path(), Some(&manifest)).expect("prueba");
        assert_eq!((read.plays, read.skips, read.ratings), (2, 1, 0));
        assert_eq!(
            store
                .track(track.id)
                .expect("prueba")
                .expect("pista")
                .statistics
                .skip_count,
            3
        );
        conn.execute_batch("UPDATE item_stats SET user_rating=0")
            .expect("prueba");
        assert_eq!(
            super::read_with_manifest(&store, temp.path(), Some(&manifest))
                .expect("prueba")
                .ratings,
            1
        );
        assert_eq!(
            store
                .track(track.id)
                .expect("prueba")
                .expect("prueba")
                .rating
                .stars(),
            0
        );
        // Un catálogo nuevo reinicia el registro de diferencias.
        let library = rusqlite::Connection::open(root.join("Library.itdb")).expect("prueba");
        library
            .execute_batch("CREATE TABLE nueva_generacion(x);")
            .expect("prueba");
        conn.execute_batch(
            "UPDATE item_stats SET play_count_user=11,play_count_user_original=10,
            skip_count_user_original=5,user_rating_common=0",
        )
        .expect("prueba");
        assert_eq!(
            super::read_with_manifest(&store, temp.path(), Some(&manifest))
                .expect("prueba")
                .plays,
            1
        );
    }

    #[test]
    fn nano_empareja_por_metadatos_y_conserva_eventos_con_fecha() {
        let (temp, store, _) = nano_fixture();
        let mut replacement = pista(2, 0);
        replacement.metadata.artist = Some("Ártista".to_owned());
        replacement.metadata.title = Some("Canción".to_owned());
        replacement.metadata.duration = Some(Duration::from_secs(182));
        store.save_track(replacement).expect("pareja");
        // Sin manifiesto, no debe confiar en el id 1 aunque todav?a exista.
        let read = super::read_with_manifest(&store, temp.path(), Some(&[])).expect("lee");
        assert_eq!((read.plays, read.ratings), (3, 1));
        assert_eq!(read.updated_tracks, vec![TrackId::new(2).expect("id")]);
        let events = store.play_events().expect("eventos");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].track_id, TrackId::new(2).expect("id"));
        assert_eq!(events[0].play_count, 3);
        assert_eq!(events[0].source, sustain_domain::PlaySource::Ipod);
        assert_eq!(
            events[0].played_at_unix as u64,
            mac_local_to_system_time(3_882_844_800)
                .expect("fecha")
                .duration_since(UNIX_EPOCH)
                .expect("unix")
                .as_secs()
        );
        assert_eq!(
            super::read_with_manifest(&store, temp.path(), Some(&[])).expect("reintenta"),
            Default::default()
        );
        assert_eq!(store.play_events().expect("eventos"), events);
    }

    #[test]
    fn nano_registra_sin_pareja_y_continua_con_las_demas() {
        let (temp, store, manifest) = nano_fixture();
        let root = temp.path().join("iPod_Control/iTunes/iTunes Library.itlp");
        let library = rusqlite::Connection::open(root.join("Library.itdb")).expect("base");
        library
            .execute_batch(
                "INSERT INTO item VALUES(99,'Artista, \"otro\"','Perdida',180000);
            INSERT INTO item VALUES(100,'Artista','Solo estrellas',180000);
            INSERT INTO item VALUES(101,'Artista','Sin cambios',180000);",
            )
            .expect("pistas");
        let dynamic = rusqlite::Connection::open(root.join("Dynamic.itdb")).expect("base");
        dynamic
            .execute_batch(
                "INSERT INTO item_stats VALUES(99,2,0,0,0,821692800,0,0,0);
            INSERT INTO item_stats VALUES(100,0,0,0,0,0,0,60,0);
            INSERT INTO item_stats VALUES(101,0,0,0,0,0,0,0,0);",
            )
            .expect("estadísticas");
        let read =
            super::read_with_manifest(&store, temp.path(), Some(&manifest)).expect("contin?a");
        assert_eq!((read.plays, read.ratings), (3, 1));
        let report_path = root.join("Dynamic.sin-pareja-sustain300e.csv");
        let report = std::fs::read_to_string(&report_path).expect("csv");
        assert!(report.contains("\"Artista, \"\"otro\"\"\",\"Perdida\",2,"));
        assert!(report.contains("\"Solo estrellas\",0,,3"));
        assert!(!report.contains("Sin cambios"));
        assert_eq!(store.play_events().expect("eventos")[0].play_count, 3);
        assert_eq!(
            super::read_with_manifest(&store, temp.path(), Some(&manifest)).expect("reintenta"),
            Default::default()
        );
        assert_eq!(std::fs::read_to_string(report_path).expect("csv"), report);
    }

    #[test]
    fn nano_bloquea_si_no_puede_preservar_estadisticas() {
        let (temp, store, manifest) = nano_fixture();
        let root = temp.path().join("iPod_Control/iTunes/iTunes Library.itlp");
        std::fs::write(root.join("Dynamic.itdb"), b"corrupta").expect("prueba");
        assert!(
            super::read_with_manifest(&store, temp.path(), Some(&manifest))
                .expect_err("debe bloquear")
                .contains("nano")
        );
        std::fs::remove_file(root.join("Dynamic.itdb")).expect("prueba");
        assert!(super::read_with_manifest(&store, temp.path(), Some(&manifest)).is_err());
        assert!(!root.join("Dynamic.itdb").exists());
        assert_eq!(
            store
                .track(TrackId::new(1).expect("prueba"))
                .expect("prueba")
                .expect("prueba")
                .statistics
                .play_count,
            5
        );
    }

    #[test]
    fn cero_es_sin_fecha() {
        assert_eq!(mac_local_to_system_time(0), None);
    }

    // Sustain300e: los dos formatos se generan en memoria, sin iPods reales.
    fn shuffle_fixture(
        modern: bool,
    ) -> (
        tempfile::TempDir,
        SqliteLibraryStore,
        Vec<sustain_domain::SyncManifestEntry>,
    ) {
        let (temp, store, manifest) = nano_fixture();
        let root = temp.path().join("iPod_Control/iTunes");
        std::fs::remove_dir_all(root.join("iTunes Library.itlp")).expect("fixture");
        std::fs::remove_file(root.join("iTunesCDB")).expect("fixture");
        let library = IpodLibrary {
            genius_mixes: Vec::new(),
            name: "shuffle sintético".to_owned(),
            library_id: 7,
            master_playlist_id: 8,
            genius: None,
            // El orden de iTunesDB es deliberadamente distinto de iTunesSD.
            tracks: vec![ipod_track(99), ipod_track(1)],
            playlists: Vec::new(),
        };
        let db = sustain_ipod::write(
            &library,
            sustain_ipod::Family::from_model_number("xA147")
                .expect("modelo")
                .profile(),
            None,
        )
        .expect("db");
        std::fs::write(root.join("iTunesDB"), db).expect("db");
        let mut ordered = library;
        ordered.tracks.reverse();
        let sd = if modern {
            sustain_ipod::shuffle::write_itunes_sd(&ordered, false)
        } else {
            let mut bytes = vec![0u8; 18];
            bytes[2] = 2;
            bytes[8] = 18;
            for track in &ordered.tracks {
                let mut record = vec![0u8; 558];
                record[..3].copy_from_slice(&[0, 2, 46]);
                for (index, ch) in format!("/{}", track.location).encode_utf16().enumerate() {
                    record[33 + index * 2..35 + index * 2].copy_from_slice(&ch.to_le_bytes());
                }
                bytes.extend(record);
            }
            bytes
        };
        std::fs::write(root.join("iTunesSD"), sd).expect("sd");
        shuffle_write_stats(&root, modern, 3, 2, 0);
        (temp, store, manifest)
    }

    fn shuffle_write_stats(
        root: &std::path::Path,
        modern: bool,
        plays: u32,
        skips: u32,
        date: u32,
    ) {
        let mut bytes = if modern {
            vec![2, 0, 0, 0, 0, 0, 0, 0]
        } else {
            vec![2, 0, 0, 0, 0, 0]
        };
        for words in if modern {
            vec![
                vec![32, 0, plays, date, skips, date, 0, 0],
                vec![32, 0, 2, 0, 1, 0, 0, 0],
            ]
        } else {
            vec![vec![18, 0, 0, 0, plays, skips], vec![18, 0, 0, 0, 2, 1]]
        } {
            for word in words {
                bytes.extend_from_slice(&word.to_le_bytes()[..if modern { 4 } else { 3 }]);
            }
        }
        std::fs::write(root.join("iTunesStats"), bytes).expect("stats");
    }

    #[test]
    fn shuffle_importa_2g_y_4g_por_orden_sd_y_solo_diferencias() {
        for modern in [false, true] {
            let (temp, store, manifest) = shuffle_fixture(modern);
            let root = temp.path().join("iPod_Control/iTunes");
            let before = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("hora")
                .as_secs() as i64;
            let read =
                super::read_with_manifest(&store, temp.path(), Some(&manifest)).expect("lee");
            assert_eq!((read.plays, read.skips), (3, 2));
            assert_eq!(read.updated_tracks, vec![TrackId::new(1).expect("id")]);
            let track = store
                .track(read.updated_tracks[0])
                .expect("base")
                .expect("pista");
            assert_eq!(track.statistics.play_count, 8);
            assert!(track.statistics.last_skipped_at.is_some());
            let events = store.play_events().expect("eventos");
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].play_count, 3);
            assert_eq!(events[0].source, sustain_domain::PlaySource::Ipod);
            assert!(events[0].played_at_unix >= before);
            let report =
                std::fs::read_to_string(root.join("iTunesStats.sin-pareja-sustain300e.csv"))
                    .expect("csv");
            assert!(report.contains("99.mp3"));
            assert!(report.contains(",2,1,"));
            let estimated =
                std::fs::read_to_string(root.join("iTunesStats.fechas-estimadas-sustain300e.csv"))
                    .expect("fechas");
            assert!(estimated.contains(",true,true"));
            assert_eq!(
                super::read_with_manifest(&store, temp.path(), Some(&manifest)).expect("relee"),
                Default::default()
            );
            assert_eq!(store.play_events().expect("eventos"), events);
            assert_eq!(
                std::fs::read_to_string(root.join("iTunesStats.sin-pareja-sustain300e.csv"))
                    .expect("csv"),
                report
            );
            shuffle_write_stats(&root, modern, 5, 3, 0);
            let read =
                super::read_with_manifest(&store, temp.path(), Some(&manifest)).expect("nuevas");
            assert_eq!((read.plays, read.skips), (2, 1));
            // Cambiar catálogo permite una nueva generación de contadores.
            let mut sd = std::fs::read(root.join("iTunesSD")).expect("sd");
            sd[if modern { 28 } else { 9 }] ^= 1;
            std::fs::write(root.join("iTunesSD"), sd).expect("sd");
            shuffle_write_stats(&root, modern, 1, 0, 0);
            assert_eq!(
                super::read_with_manifest(&store, temp.path(), Some(&manifest))
                    .expect("generación")
                    .plays,
                1
            );
        }
    }

    #[test]
    fn shuffle_respaldo_metadatos_fecha_real_y_ambiguedad() {
        let (temp, store, _) = shuffle_fixture(true);
        let root = temp.path().join("iPod_Control/iTunes");
        let mut replacement = pista(2, 0);
        replacement.metadata.title = Some("T1".to_owned());
        replacement.metadata.artist = Some("ARTISTA".to_owned());
        // La ausencia de artista nunca permite una coincidencia de respaldo.
        store.save_track(replacement.clone()).expect("pista");
        assert_eq!(
            super::read_with_manifest(&store, temp.path(), Some(&[]))
                .expect("sin artista")
                .plays,
            0
        );
        let bytes = std::fs::read(root.join("iTunesDB")).expect("db");
        // Sustituir el catálogo auxiliar por uno con metadatos completos.
        let mut t = ipod_track(1);
        t.artist = Some("Ártista".to_owned());
        let library = IpodLibrary {
            genius_mixes: vec![],
            name: "prueba".to_owned(),
            library_id: 7,
            master_playlist_id: 8,
            genius: None,
            tracks: vec![t],
            playlists: vec![],
        };
        let db = sustain_ipod::write(
            &library,
            sustain_ipod::Family::from_model_number("xA147")
                .expect("modelo")
                .profile(),
            None,
        )
        .expect("db");
        assert_ne!(db, bytes);
        std::fs::write(root.join("iTunesDB"), db).expect("db");
        let date = 3_882_844_800;
        shuffle_write_stats(&root, true, 4, 3, date);
        let read = super::read_with_manifest(&store, temp.path(), Some(&[])).expect("metadatos");
        assert_eq!((read.plays, read.skips), (4, 3));
        let event = &store.play_events().expect("eventos")[0];
        assert_eq!(event.track_id, replacement.id);
        assert_eq!(
            event.played_at_unix as u64,
            mac_local_to_system_time(date)
                .expect("fecha")
                .duration_since(UNIX_EPOCH)
                .expect("unix")
                .as_secs()
        );
        replacement.id = TrackId::new(3).expect("id");
        replacement.location = pista(3, 0).location;
        store.save_track(replacement).expect("duplicada");
        shuffle_write_stats(&root, true, 5, 3, date);
        assert_eq!(
            super::read_with_manifest(&store, temp.path(), Some(&[]))
                .expect("ambigua")
                .plays,
            0
        );
        assert_eq!(store.play_events().expect("eventos").len(), 1);
    }

    #[test]
    fn shuffle_bloquea_archivos_truncados_ausentes_y_registro_corrupto() {
        for modern in [false, true] {
            let (temp, store, manifest) = shuffle_fixture(modern);
            let root = temp.path().join("iPod_Control/iTunes");
            let stats = std::fs::read(root.join("iTunesStats")).expect("stats");
            for len in 0..stats.len() {
                std::fs::write(root.join("iTunesStats"), &stats[..len]).expect("trunca");
                assert!(
                    super::read_with_manifest(&store, temp.path(), Some(&manifest))
                        .expect_err("bloquea")
                        .contains("iTunesStats")
                );
            }
            std::fs::remove_file(root.join("iTunesStats")).expect("quita");
            assert!(super::read_with_manifest(&store, temp.path(), Some(&manifest)).is_err());
            std::fs::write(root.join("iTunesStats"), stats).expect("stats");
            let sd = std::fs::read(root.join("iTunesSD")).expect("sd");
            std::fs::write(
                root.join("iTunesStats.aplicado-sustain300e"),
                format!(
                    "{}\nrota\n",
                    hex_sha256(
                        &[
                            sd.clone(),
                            std::fs::read(root.join("iTunesDB")).expect("db")
                        ]
                        .concat()
                    )
                ),
            )
            .expect("registro");
            assert!(super::read_with_manifest(&store, temp.path(), Some(&manifest)).is_err());
            assert!(store.play_events().expect("eventos").is_empty());
            assert_eq!(
                store
                    .track(TrackId::new(1).expect("id"))
                    .expect("base")
                    .expect("pista")
                    .statistics
                    .play_count,
                5
            );
            assert!(super::shuffle_paths(&sd[..sd.len().min(100)]).is_none());
            assert!(super::shuffle_paths(&[255; 64]).is_none());
        }
    }

    #[test]
    fn hora_mac_local_a_utc() {
        let when = mac_local_to_system_time(3_862_540_728).expect("fecha");
        let unix = when
            .duration_since(std::time::UNIX_EPOCH)
            .expect("después de 1970")
            .as_secs();
        let local = 3_862_540_728 - MAC_EPOCH_OFFSET;
        // Con cualquier zona del mundo, a menos de 14 horas de la hora local.
        assert!((i64::try_from(unix).expect("prueba") - local).abs() <= 14 * 3600);
    }

    #[test]
    fn sha256_en_hexadecimal() {
        assert_eq!(
            hex_sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
