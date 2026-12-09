// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Sustain300e: las bases SQLite que lee el iPod nano 6G/7G (`iPod_Control/iTunes/iTunes Library.itlp/`):
//! `Library.itdb`, `Locations.itdb` (+ `Locations.itdb.cbk` firmado con HashAB), `Dynamic.itdb`, `Extras.itdb` y
//! `Genius.itdb`. La iTunesCDB sigue siendo la autoridad; estas bases son su proyección.
//!
//! Traducción de `iPodDB/SQLiteDB` de iOpenPod (John Gibbons y colaboradores,
//! GPL-3.0-or-later; esquema "Nano 6 reference"). Ver `PROVENANCE.md`.
//! Sustain300e conserva las
//! mismas tablas, mismos valores fijos y el mismo orden de navegación (rangos de 100 en 100).

use std::collections::{BTreeSet, HashMap};

use rusqlite::{Connection, params};
use sha1::{Digest, Sha1};

use crate::hash58::FirewireGuid;
use crate::model::{FileType, IpodLibrary, IpodTrack};

/// La carpeta de las bases, dentro de `iPod_Control/iTunes`.
pub const ITLP_RELATIVE_DIR: &str = "iPod_Control/iTunes/iTunes Library.itlp";
/// La iTunesCDB (comprimida) que reemplaza a la iTunesDB en el nano 6G/7G.
pub const ITUNES_CDB_RELATIVE_PATH: &str = "iPod_Control/iTunes/iTunesCDB";

const CORE_DATA_EPOCH: i64 = 978_307_200;
const MEDIA_AUDIO: i64 = 0x01;
const MEDIA_MUSIC_VIDEO: i64 = 0x20;

/// Las seis piezas, listas para escribir con estos nombres dentro de [`ITLP_RELATIVE_DIR`].
pub struct NanoDatabases {
    pub files: Vec<(&'static str, Vec<u8>)>,
}

/// Lo que Genius aporta a las bases: el `genius_cuid` (texto) y las tablas `genius_*` ya hechas (el mismo
/// SQLite que el `Extras.itdb` del classic). Los `genius_id` van en cada pista.
pub struct NanoGenius<'a> {
    pub cuid: &'a str,
    pub tables: &'a [u8],
}

#[derive(Debug)]
pub struct NanoError(pub String);

impl std::fmt::Display for NanoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "no se pudieron generar las bases del iPod nano: {}",
            self.0
        )
    }
}

impl std::error::Error for NanoError {}

fn err(e: impl std::fmt::Display) -> NanoError {
    NanoError(e.to_string())
}

fn core_data(unix: Option<i64>) -> i64 {
    unix.filter(|&t| t > 0).map_or(0, |t| t - CORE_DATA_EPOCH)
}

fn s64(value: u64) -> i64 {
    value as i64
}

fn sort_name(value: &str) -> &str {
    let lower = value.to_lowercase();
    for article in ["the ", "an ", "a "] {
        if lower.starts_with(article) {
            return &value[article.len()..];
        }
    }
    value
}

/// Rangos de navegación como iOpenPod: claves normalizadas en orden, de 100 en 100; vacío = 100.
fn name_ranks<'a>(names: impl IntoIterator<Item = &'a str>) -> HashMap<String, i64> {
    let names: Vec<&str> = names.into_iter().collect();
    let keys: BTreeSet<String> = names
        .iter()
        .filter(|n| !n.is_empty())
        .map(|n| sort_name(n).to_lowercase())
        .collect();
    let rank: HashMap<String, i64> = keys
        .into_iter()
        .enumerate()
        .map(|(i, k)| (k, (i as i64 + 1) * 100))
        .collect();
    names
        .iter()
        .map(|n| {
            (
                (*n).to_owned(),
                rank.get(&sort_name(n).to_lowercase())
                    .copied()
                    .unwrap_or(100),
            )
        })
        .collect()
}

/// Rangos de álbum: los nombres numéricos después de las letras y el vacío al final.
fn album_ranks<'a>(names: impl IntoIterator<Item = &'a str>) -> HashMap<String, i64> {
    let names: Vec<&str> = names.into_iter().collect();
    let mut keys: Vec<String> = names
        .iter()
        .map(|n| n.to_lowercase())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    keys.sort_by_key(|k| {
        (
            if k.is_empty() {
                2
            } else {
                i32::from(k.starts_with(|c: char| c.is_ascii_digit()))
            },
            k.clone(),
        )
    });
    let rank: HashMap<String, i64> = keys
        .into_iter()
        .enumerate()
        .map(|(i, k)| (k, (i as i64 + 1) * 100))
        .collect();
    names
        .iter()
        .map(|n| ((*n).to_owned(), rank[&n.to_lowercase()]))
        .collect()
}

fn album_sort_fallback(name: &str) -> String {
    sort_name(name).to_owned()
}

fn text(value: &Option<String>) -> &str {
    value.as_deref().unwrap_or("")
}

fn none_if_empty(value: &str) -> Option<&str> {
    (!value.is_empty()).then_some(value)
}

/// Extensión, formato de audio y tipo de archivo de `location` (como `_native_file_facts` de iOpenPod).
fn file_facts(track: &IpodTrack) -> (i64, i64, i64) {
    match track.file_type {
        FileType::Mp3 => (0x4D50_3320, 301, 1),
        FileType::Wav => (0x5741_5620, 110, 1),
        FileType::Aiff => (0x4149_4646, 111, 1),
        FileType::Mpeg4Video => (0x4D34_5620, 502, 3),
        FileType::Mpeg4 => {
            // ALAC (sin pérdida) frente a AAC: el ALAC pasa de 400 kbps.
            let alac = track.bitrate_kbps.is_none_or(|k| k > 400);
            (0x4D34_4120, if alac { 503 } else { 502 }, 3)
        }
    }
}

fn media_kind(track: &IpodTrack) -> i64 {
    if track.podcast.is_some() {
        4
    } else if track.options.audiobook {
        8
    } else if track.file_type == FileType::Mpeg4Video {
        MEDIA_MUSIC_VIDEO
    } else {
        MEDIA_AUDIO
    }
}

fn stable_pid(kind: &str, parts: &[&str]) -> i64 {
    let mut payload = kind.to_owned();
    for p in parts {
        payload.push('\u{1f}');
        payload.push_str(p);
    }
    let digest = Sha1::digest(payload.as_bytes());
    let mut b = [0u8; 8];
    b.copy_from_slice(&digest[..8]);
    match i64::from_le_bytes(b) {
        0 => 1,
        v => v,
    }
}

const LIBRARY_SCHEMA: &str = include_str!("nano_schema_library.sql");
const LOCATIONS_SCHEMA: &str = "
CREATE TABLE base_location (id INTEGER NOT NULL PRIMARY KEY, path TEXT);
CREATE TABLE location (item_pid INTEGER NOT NULL, sub_id INTEGER NOT NULL DEFAULT 0,
 base_location_id INTEGER DEFAULT 0, location_type INTEGER, location TEXT,
 extension INTEGER, kind_id INTEGER DEFAULT 0, date_created INTEGER DEFAULT 0,
 file_size INTEGER DEFAULT 0, file_creator INTEGER, file_type INTEGER,
 num_dir_levels_file INTEGER, num_dir_levels_lib INTEGER,
 PRIMARY KEY (item_pid, sub_id));";
const DYNAMIC_SCHEMA: &str = "
CREATE TABLE item_stats (item_pid INTEGER NOT NULL PRIMARY KEY, has_been_played INTEGER DEFAULT 0,
 date_played INTEGER DEFAULT 0, play_count_user INTEGER DEFAULT 0,
 play_count_recent INTEGER DEFAULT 0, date_skipped INTEGER DEFAULT 0,
 skip_count_user INTEGER DEFAULT 0, skip_count_recent INTEGER DEFAULT 0,
 bookmark_time_ms REAL, bookmark_time_ms_common REAL, user_rating INTEGER DEFAULT 0,
 user_rating_common INTEGER DEFAULT 0, rental_expired INTEGER DEFAULT 0,
 play_count_user_original INTEGER DEFAULT 0, skip_count_user_original INTEGER DEFAULT 0,
 genius_id INTEGER DEFAULT 0);
CREATE TABLE container_ui (container_pid INTEGER NOT NULL PRIMARY KEY, play_order INTEGER DEFAULT 0,
 is_reversed INTEGER DEFAULT 0, album_field_order INTEGER DEFAULT 0,
 repeat_mode INTEGER DEFAULT 0, shuffle_items INTEGER DEFAULT 0,
 has_been_shuffled INTEGER DEFAULT 0);
CREATE TABLE rental_info (item_pid INTEGER NOT NULL PRIMARY KEY,
 rental_date_started INTEGER DEFAULT 0, rental_duration INTEGER DEFAULT 0,
 rental_playback_date_started INTEGER DEFAULT 0,
 rental_playback_duration INTEGER DEFAULT 0, is_demo INTEGER DEFAULT 0);";
const EXTRAS_SCHEMA: &str = "
CREATE TABLE chapter (item_pid INTEGER NOT NULL PRIMARY KEY, data BLOB);
CREATE TABLE lyrics (item_pid INTEGER NOT NULL PRIMARY KEY, checksum INTEGER, lyrics TEXT);";
const GENIUS_SCHEMA: &str = "
CREATE TABLE genius_config (id INTEGER NOT NULL PRIMARY KEY, version INTEGER UNIQUE,
 default_num_results INTEGER DEFAULT 0, min_num_results INTEGER DEFAULT 0, data BLOB);
CREATE TABLE genius_metadata (genius_id INTEGER NOT NULL PRIMARY KEY, version INTEGER, data BLOB);
CREATE TABLE genius_similarities (genius_id INTEGER NOT NULL PRIMARY KEY, version INTEGER, data BLOB);";

/// Una base nueva en un archivo temporal (para obtener sus bytes como los escribe SQLite en disco).
struct Db {
    conn: Connection,
    path: std::path::PathBuf,
}

impl Db {
    fn new(schema: &str, name: &str) -> Result<Self, NanoError> {
        let path = std::env::temp_dir().join(format!(
            "sustain300e-nano-{}-{name}-{}.itdb",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = std::fs::remove_file(&path);
        let conn = Connection::open(&path).map_err(err)?;
        conn.execute_batch(
            "PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF; PRAGMA encoding='UTF-8';",
        )
        .map_err(err)?;
        conn.execute_batch(schema).map_err(err)?;
        conn.execute_batch("BEGIN").map_err(err)?;
        Ok(Self { conn, path })
    }

    fn finish(self) -> Result<Vec<u8>, NanoError> {
        self.conn.execute_batch("COMMIT").map_err(err)?;
        self.conn.close().map_err(|(_, e)| err(e))?;
        let bytes = std::fs::read(&self.path).map_err(err)?;
        let _ = std::fs::remove_file(&self.path);
        Ok(bytes)
    }
}

/// El libro de sumas de `Locations.itdb`: firma HashAB (57) + SHA-1 final (20) + SHA-1 de cada bloque de 1 KiB.
pub fn locations_cbk(locations: &[u8], guid: FirewireGuid) -> Vec<u8> {
    let blocks: Vec<u8> = locations
        .chunks(1024)
        .flat_map(|b| Sha1::digest(b).to_vec())
        .collect();
    let last: [u8; 20] = Sha1::digest(&blocks).into();
    let mut out = sustain_hashab::sign(&last, &guid.bytes()).to_vec();
    out.extend_from_slice(&last);
    out.extend_from_slice(&blocks);
    out
}

/// Las bases del nano para `library` (pistas en el orden de la iTunesCDB, listas sin la maestra).
pub fn databases(
    library: &IpodLibrary,
    profile: crate::profile::Profile,
    guid: FirewireGuid,
    genius: Option<NanoGenius<'_>>,
) -> Result<NanoDatabases, NanoError> {
    let lib = Db::new(LIBRARY_SCHEMA, "library")?;
    let loc = Db::new(LOCATIONS_SCHEMA, "locations")?;
    let dynamic = Db::new(DYNAMIC_SCHEMA, "dynamic")?;
    let extras = Db::new(EXTRAS_SCHEMA, "extras")?;
    let tracks = &library.tracks;
    // Sustain300e: los mismos ids que la iTunesCDB y ArtworkDB, incluidas portadas compartidas.
    let images = crate::artwork::Images::new(tracks, profile).map_err(err)?;
    let l = &lib.conn;

    l.execute("INSERT INTO version_info VALUES (1,1,111,0,0,1104,2)", [])
        .map_err(err)?;
    let database_id = s64(library.library_id);
    let user_ids: BTreeSet<i64> = library.playlists.iter().map(|p| s64(p.id)).collect();
    let mut master_pid = s64(library.master_playlist_id);
    let mut salt = 0;
    while master_pid == 0 || user_ids.contains(&master_pid) {
        salt += 1;
        master_pid = stable_pid("master", &[&database_id.to_string(), &salt.to_string()]);
    }
    l.execute(
        "INSERT INTO db_info VALUES (?,?,NULL,-1,-1,?,NULL,NULL)",
        params![database_id, master_pid, genius.as_ref().map(|g| g.cuid)],
    )
    .map_err(err)?;
    l.execute_batch(
        "INSERT INTO location_kind_map VALUES (1,'MPEG audio file');
         INSERT INTO location_kind_map VALUES (2,'Purchased AAC audio file');
         INSERT INTO location_kind_map VALUES (3,'AAC audio file');",
    )
    .map_err(err)?;
    loc.conn
        .execute(
            "INSERT INTO base_location VALUES (1,'iPod_Control/Music')",
            [],
        )
        .map_err(err)?;

    // Géneros: ids estables por orden alfabético.
    let mut genre_names: Vec<&str> = tracks
        .iter()
        .filter_map(|t| t.genre.as_deref())
        .filter(|g| !g.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    genre_names.sort_by_key(|g| (g.to_lowercase(), (*g).to_owned()));
    let genres: HashMap<&str, i64> = genre_names
        .iter()
        .enumerate()
        .map(|(i, g)| (*g, i as i64 + 1))
        .collect();
    for (g, id) in &genres {
        l.execute(
            "INSERT INTO genre_map VALUES (?,?,?,0,1,0,0,0)",
            params![id, g, id],
        )
        .map_err(err)?;
    }

    // Álbumes: (álbum, artista del álbum).
    let album_key = |t: &IpodTrack| {
        let artist = t
            .album_artist
            .as_deref()
            .filter(|a| !a.trim().is_empty())
            .or(t.artist.as_deref())
            .unwrap_or("");
        (text(&t.album).trim().to_owned(), artist.trim().to_owned())
    };
    let mut album_members: Vec<((String, String), Vec<usize>)> = Vec::new();
    let mut album_index: HashMap<(String, String), usize> = HashMap::new();
    for (i, t) in tracks.iter().enumerate() {
        let key = album_key(t);
        let at = *album_index.entry(key.clone()).or_insert_with(|| {
            album_members.push((key, Vec::new()));
            album_members.len() - 1
        });
        album_members[at].1.push(i);
    }
    // Ids de navegación en orden de primera aparición (desde 101).
    let mut album_ids: HashMap<(String, String), i64> = HashMap::new();
    let mut artist_ids: HashMap<String, i64> = HashMap::new();
    let mut track_artist_ids: HashMap<String, i64> = HashMap::new();
    let mut composer_ids: HashMap<String, i64> = HashMap::new();
    let mut order_albums: Vec<(String, String)> = Vec::new();
    let mut order_artists: Vec<String> = Vec::new();
    let mut order_track_artists: Vec<String> = Vec::new();
    let mut order_composers: Vec<String> = Vec::new();
    let mut next = 101i64;
    for t in tracks {
        let key = album_key(t);
        if !album_ids.contains_key(&key) {
            album_ids.insert(key.clone(), next);
            order_albums.push(key.clone());
            next += 1;
        }
        if !key.1.is_empty() && !artist_ids.contains_key(&key.1) {
            artist_ids.insert(key.1.clone(), next);
            order_artists.push(key.1.clone());
            next += 1;
        }
        let artist = text(&t.artist);
        if !artist.is_empty() && !track_artist_ids.contains_key(artist) {
            track_artist_ids.insert(artist.to_owned(), next);
            order_track_artists.push(artist.to_owned());
            next += 1;
        }
        let composer = text(&t.composer);
        if !composer.is_empty() && !composer_ids.contains_key(composer) {
            composer_ids.insert(composer.to_owned(), next);
            order_composers.push(composer.to_owned());
            next += 1;
        }
    }

    // Nombres y rangos de orden.
    let album_sort: Vec<String> = tracks
        .iter()
        .map(|t| {
            t.sort_album
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| album_sort_fallback(text(&t.album)))
        })
        .collect();
    let album_display: HashMap<(String, String), String> = album_members
        .iter()
        .map(|(k, _)| (k.clone(), album_sort_fallback(&k.0)))
        .collect();
    let album_name_ranks = album_ranks(album_display.values().map(String::as_str));
    let album_sort_ranks = album_ranks(album_sort.iter().map(String::as_str));
    let pick = |explicit: &Option<String>, plain: &Option<String>| -> String {
        explicit
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| sort_name(text(plain)).to_owned())
    };
    let titles: Vec<String> = tracks
        .iter()
        .map(|t| pick(&t.sort_title, &t.title))
        .collect();
    let artists: Vec<String> = tracks
        .iter()
        .map(|t| pick(&t.sort_artist, &t.artist))
        .collect();
    let composers: Vec<String> = tracks
        .iter()
        .map(|t| pick(&t.sort_composer, &t.composer))
        .collect();
    let album_artists: Vec<String> = tracks
        .iter()
        .zip(&artists)
        .map(|(t, a)| {
            t.sort_album_artist
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| match t.album_artist.as_deref() {
                    Some(aa) if !aa.is_empty() => sort_name(aa).to_owned(),
                    _ => a.clone(),
                })
        })
        .collect();
    let title_ranks = name_ranks(titles.iter().map(String::as_str));
    let artist_ranks = name_ranks(artists.iter().map(String::as_str));
    let composer_ranks = name_ranks(composers.iter().map(String::as_str));
    let genre_ranks = name_ranks(tracks.iter().map(|t| text(&t.genre)));
    let album_artist_ranks = name_ranks(album_artists.iter().map(String::as_str));

    for key in &order_albums {
        let members = &album_members[album_index[key]].1;
        let first = members[0];
        let sort = &album_sort[first];
        let artwork = members
            .iter()
            .find(|&&i| images.track_links[i] != 0)
            .map(|&i| s64(tracks[i].dbid));
        l.execute(
            "INSERT INTO album (pid,kind,artwork_status,artwork_item_pid,artist_pid,user_rating,name,name_order,
             all_compilations,feed_url,season_number,is_unknown,has_songs,has_music_videos,sort_order,artist_order,
             has_any_compilations,sort_name,artist_count_calc,has_movies,item_count)
             VALUES (?,2,?,?,?,?,?,?,?,NULL,0,?,1,0,?,100,?,?,0,0,?)",
            params![
                album_ids[key],
                i64::from(artwork.is_some()),
                artwork.unwrap_or(0),
                artist_ids.get(&key.1).copied().unwrap_or(0),
                i64::from(tracks[first].album_rating.min(100)),
                none_if_empty(&key.0),
                album_name_ranks[&album_display[key]],
                i64::from(members.iter().all(|&i| tracks[i].compilation)),
                i64::from(key.0.is_empty()),
                album_sort_ranks[sort],
                i64::from(members.iter().any(|&i| tracks[i].compilation)),
                none_if_empty(sort),
                members.len() as i64,
            ],
        )
        .map_err(err)?;
    }
    for name in &order_artists {
        l.execute(
            "INSERT INTO artist VALUES (?,2,0,0,?,100,?, ?,1,0)",
            params![artist_ids[name], name, name, 0],
        )
        .map_err(err)?;
    }
    for name in &order_track_artists {
        l.execute(
            "INSERT INTO track_artist VALUES (?,?,100,?,1,0,1,?,0)",
            params![track_artist_ids[name], name, name, 0],
        )
        .map_err(err)?;
    }
    for name in &order_composers {
        l.execute(
            "INSERT INTO composer VALUES (?,?,100,?,?,1)",
            params![composer_ids[name], name, name, 0],
        )
        .map_err(err)?;
    }

    let mut audio_size = 0i64;
    let mut video_size = 0i64;
    let mut kinds = 0i64;
    for (order, t) in tracks.iter().enumerate() {
        let pid = s64(t.dbid);
        let kind = media_kind(t);
        kinds |= kind;
        if kind & MEDIA_MUSIC_VIDEO != 0 {
            video_size += i64::from(t.size_bytes);
        } else {
            audio_size += i64::from(t.size_bytes);
        }
        let key = album_key(t);
        let added = t.date_added;
        l.execute(
            "INSERT INTO item (pid,media_kind,is_song,is_audio_book,is_music_video,is_movie,is_tv_show,is_home_video,
             is_ringtone,is_tone,is_voice_memo,is_book,is_rental,is_itunes_u,is_digital_booklet,is_podcast,
             date_modified,year,content_rating,is_compilation,is_user_disabled,remember_bookmark,exclude_from_shuffle,
             part_of_gapless_album,artwork_status,artwork_cache_id,start_time_ms,stop_time_ms,total_time_ms,
             track_number,track_count,disc_number,disc_count,bpm,relative_volume,eq_preset,genius_id,genre_id,
             category_id,album_pid,artist_pid,composer_pid,title,artist,album,album_artist,composer,sort_title,
             sort_artist,sort_album,sort_album_artist,sort_composer,title_order,artist_order,album_order,
             genre_order,composer_order,album_artist_order,album_by_artist_order,series_name_order,comment,
             grouping,description,description_long,copyright,track_artist_pid,physical_order,has_lyrics,
             date_released)
             VALUES (?,?,?,0,?,0,0,0,0,0,0,0,0,0,0,0, ?,?,?,?,0,0,0,0,?,?,0,0,?, ?,?,?,?,0,0,NULL,?,?,0,?,?,?,
             ?,?,?,?,?,?,?,?,?,?, ?,?,?,?,?,?,?,100,?,NULL,NULL,NULL,NULL,?,?,?,0)",
            params![
                pid,
                kind,
                i64::from(kind & MEDIA_AUDIO != 0),
                i64::from(kind & MEDIA_MUSIC_VIDEO != 0),
                core_data(added),
                i64::from(t.year.unwrap_or(0)),
                i64::from(t.options.explicit_flag),
                i64::from(t.compilation),
                i64::from(images.track_links[order] != 0),
                i64::from(images.track_links[order]),
                f64::from(t.duration_ms),
                i64::from(t.track_number.unwrap_or(0)),
                i64::from(t.track_total.unwrap_or(0)),
                i64::from(t.disc_number.unwrap_or(0)),
                i64::from(t.disc_total.unwrap_or(0)),
                s64(t.genius_id),
                t.genre.as_deref().and_then(|g| genres.get(g)).copied().unwrap_or(0),
                album_ids[&key],
                artist_ids.get(&key.1).copied().unwrap_or(0),
                composer_ids.get(text(&t.composer)).copied().unwrap_or(0),
                t.title,
                t.artist,
                t.album,
                t.album_artist,
                t.composer,
                none_if_empty(&titles[order]),
                none_if_empty(&artists[order]),
                none_if_empty(&album_sort[order]),
                none_if_empty(&album_artists[order]),
                none_if_empty(&composers[order]),
                title_ranks[&titles[order]],
                artist_ranks[&artists[order]],
                album_sort_ranks[&album_sort[order]],
                genre_ranks[text(&t.genre)],
                composer_ranks[&composers[order]],
                artist_ranks[&artists[order]],
                album_artist_ranks[&album_artists[order]],
                t.comment.as_deref().filter(|c| !c.is_empty()),
                track_artist_ids.get(text(&t.artist)).copied().unwrap_or(0),
                order as i64,
                i64::from(t.lyrics.as_ref().is_some_and(|text| !text.trim().is_empty())),
            ],
        )
        .map_err(err)?;
        // Sustain300e: letra para la base SQLite del nano.
        if let Some(lyrics) = t.lyrics.as_ref().filter(|text| !text.trim().is_empty()) {
            extras
                .conn
                .execute(
                    "INSERT INTO lyrics (item_pid, lyrics) VALUES (?, ?)",
                    params![pid, lyrics],
                )
                .map_err(err)?;
        }
        let (extension, audio_format, kind_id) = file_facts(t);
        let rate = f64::from(t.sample_rate_hz);
        l.execute(
            "INSERT INTO avformat_info VALUES (?,0,?,?,0,?,?,0,0,0,0,0,0,?)",
            params![
                pid,
                audio_format,
                i64::from(t.bitrate_kbps.unwrap_or(0)),
                rate,
                i64::from(t.duration_ms) * i64::from(t.sample_rate_hz) / 1000,
                i64::from(t.sound_check),
            ],
        )
        .map_err(err)?;
        let location = t.location.trim_start_matches('/');
        let relative = location
            .strip_prefix("iPod_Control/Music/")
            .unwrap_or(location);
        loc.conn
            .execute(
                "INSERT INTO location VALUES (?,0,1,?,?,?,?,?,?,NULL,NULL,NULL,NULL)",
                params![
                    pid,
                    0x4649_4C45i64,
                    relative,
                    extension,
                    kind_id,
                    core_data(added),
                    i64::from(t.size_bytes)
                ],
            )
            .map_err(err)?;
        let rating = i64::from(t.rating_stars.min(5)) * 20;
        dynamic
            .conn
            .execute(
                "INSERT INTO item_stats VALUES (?,?,?,?,0,?,?,0,0,0,?,?,0,?,?,?)",
                params![
                    pid,
                    i64::from(t.play_count > 0),
                    core_data(t.last_played),
                    i64::from(t.play_count),
                    core_data(t.last_skipped),
                    i64::from(t.skip_count),
                    rating,
                    rating,
                    i64::from(t.play_count),
                    i64::from(t.skip_count),
                    s64(t.genius_id),
                ],
            )
            .map_err(err)?;
    }
    // Sustain300e: indicadores del firmware y metadatos propios de podcasts.
    for track in tracks {
        l.execute(
            "UPDATE item SET is_audio_book=?2 WHERE pid=?1",
            params![s64(track.dbid), track.options.audiobook],
        )
        .map_err(err)?;
        l.execute("UPDATE item SET remember_bookmark=?2,exclude_from_shuffle=?3,part_of_gapless_album=?4,start_time_ms=?5,stop_time_ms=?6,relative_volume=?7 WHERE pid=?1", params![s64(track.dbid),track.options.remember_position(),track.options.skip_shuffle(),track.options.gapless_album,track.options.start_ms.unwrap_or(0),track.options.stop_ms.unwrap_or(0),i32::from(track.options.volume_percent.clamp(-100, 100))*255/100]).map_err(err)?;
        dynamic.conn.execute("UPDATE item_stats SET bookmark_time_ms=?2,bookmark_time_ms_common=?2 WHERE item_pid=?1",params![s64(track.dbid),f64::from(track.options.bookmark_ms)]).map_err(err)?;
        if let Some(podcast) = &track.podcast {
            let pid = s64(track.dbid);
            l.execute("UPDATE item SET media_kind=4,is_song=0,is_podcast=1,remember_bookmark=1,exclude_from_shuffle=1 WHERE pid=?1", [pid]).map_err(err)?;
            l.execute(
                "INSERT INTO podcast_info(item_pid,external_guid,feed_url) VALUES (?1,?2,?3)",
                params![pid, podcast.guid, podcast.feed_url],
            )
            .map_err(err)?;
            dynamic.conn.execute("UPDATE item_stats SET has_been_played=?2,bookmark_time_ms=?3,bookmark_time_ms_common=?3 WHERE item_pid=?1", params![pid,podcast.listened,f64::from(podcast.bookmark_ms)]).map_err(err)?;
        }
    }
    complete_browse_metadata(l)?;
    l.execute_batch(&format!(
        "INSERT INTO track_size_calc VALUES (1,'audio',{audio_size});
         INSERT INTO track_size_calc VALUES (2,'video',0);
         INSERT INTO track_size_calc VALUES (3,'music_video',{video_size});"
    ))
    .map_err(err)?;

    let now = core_data(tracks.iter().filter_map(|t| t.date_added).max());
    insert_container(l, master_pid, &library.name, now, true, kinds, 100)?;
    for (position, t) in tracks.iter().enumerate() {
        l.execute(
            "INSERT INTO item_to_container VALUES (?,?,?,NULL)",
            params![s64(t.dbid), master_pid, position as i64],
        )
        .map_err(err)?;
    }
    let mut containers = vec![master_pid];
    for playlist in &library.playlists {
        let pid = s64(playlist.id);
        containers.push(pid);
        insert_container(
            l,
            pid,
            &playlist.name,
            now,
            false,
            1,
            containers.len() as i64 * 100,
        )?;
        if !playlist.track_indices.is_empty()
            && playlist.track_indices.iter().all(|index| {
                tracks
                    .get(*index)
                    .is_some_and(|track| track.podcast.is_some())
            })
        {
            l.execute(
                "UPDATE container SET distinguished_kind=11,is_hidden=1,media_kinds=4 WHERE pid=?1",
                [pid],
            )
            .map_err(err)?;
        }
        for (position, &index) in playlist.track_indices.iter().enumerate() {
            if let Some(t) = tracks.get(index) {
                l.execute(
                    "INSERT INTO item_to_container VALUES (?,?,?,NULL)",
                    params![s64(t.dbid), pid, position as i64],
                )
                .map_err(err)?;
            }
        }
    }
    for pid in &containers {
        dynamic
            .conn
            .execute(
                "INSERT INTO container_ui VALUES (?,0,0,1,0,0,0)",
                params![pid],
            )
            .map_err(err)?;
    }
    // Sustain300e: Mezclas Genius como las escribió iTunes en el nano 6G (Kind-32, artistas en `description`,
    // miembros en `item_to_container`, `container_ui.play_order = 1`). docs/GENIUS-MIXES.md.
    for (n, mix) in library.genius_mixes.iter().enumerate() {
        let pid = s64(mix.id);
        insert_container(
            l,
            pid,
            &mix.name,
            now,
            false,
            1,
            (containers.len() + n + 1) as i64 * 100,
        )?;
        l.execute(
            "UPDATE container SET distinguished_kind=?2, description=?3 WHERE pid=?1",
            params![
                pid,
                i64::from(crate::itunesdb::GENIUS_MIX_KIND),
                mix.description
            ],
        )
        .map_err(err)?;
        for (position, &index) in mix.track_indices.iter().enumerate() {
            if let Some(t) = tracks.get(index) {
                l.execute(
                    "INSERT INTO item_to_container VALUES (?,?,?,NULL)",
                    params![s64(t.dbid), pid, position as i64],
                )
                .map_err(err)?;
            }
        }
        dynamic
            .conn
            .execute(
                "INSERT INTO container_ui VALUES (?,1,0,1,0,0,0)",
                params![pid],
            )
            .map_err(err)?;
    }

    let genius_bytes = match genius {
        Some(g) => {
            // Sustain300e: también la generación directa respeta presencia y máximo de 32.
            let presentes: std::collections::HashSet<u64> = tracks
                .iter()
                .map(|t| t.genius_id)
                .filter(|g| *g != 0)
                .collect();
            crate::genius_poda::podar(g.tables, &presentes)
                .map_err(NanoError)?
                .0
        }
        None => Db::new(GENIUS_SCHEMA, "genius")?.finish()?,
    };
    let library_bytes = lib.finish()?;
    let locations_bytes = loc.finish()?;
    let cbk = locations_cbk(&locations_bytes, guid);
    Ok(NanoDatabases {
        files: vec![
            ("Library.itdb", library_bytes),
            ("Locations.itdb", locations_bytes),
            ("Locations.itdb.cbk", cbk),
            ("Dynamic.itdb", dynamic.finish()?),
            ("Extras.itdb", extras.finish()?),
            ("Genius.itdb", genius_bytes),
        ],
    })
}

fn insert_container(
    l: &Connection,
    pid: i64,
    name: &str,
    timestamp: i64,
    hidden: bool,
    media_kinds: i64,
    name_order: i64,
) -> Result<(), NanoError> {
    l.execute(
        "INSERT INTO container (pid,distinguished_kind,date_created,date_modified,name,name_order,parent_pid,
         media_kinds,workout_template_id,is_hidden,smart_is_folder,smart_is_dynamic,smart_is_filtered,smart_is_genius,
         smart_enabled_only,smart_is_limited,smart_limit_kind,smart_limit_order,smart_evaluation_order,
         smart_limit_value,smart_reverse_limit_order,smart_criteria,description)
         VALUES (?,0,?,?,?,?,0,?,0,?,0,NULL,NULL,0,0,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL)",
        params![pid, timestamp, timestamp, name, name_order, media_kinds, i64::from(hidden)],
    )
    .map_err(err)?;
    Ok(())
}

/// Cuentas de navegación por grupo (como `complete_browse_metadata` de iOpenPod).
fn complete_browse_metadata(l: &Connection) -> Result<(), NanoError> {
    #[derive(Default)]
    struct Group {
        artists: BTreeSet<i64>,
        albums: BTreeSet<i64>,
        compilations: BTreeSet<i64>,
        songs: bool,
        videos: bool,
        non_compilation: bool,
        sort_name: String,
    }
    let mut groups: HashMap<&str, HashMap<i64, Group>> = HashMap::new();
    let mut orders: HashMap<&str, Vec<i64>> = HashMap::new();
    let mut stmt = l
        .prepare(
            "SELECT genre_id,album_pid,artist_pid,track_artist_pid,composer_pid,is_song,is_music_video,is_compilation,
             sort_album_artist,sort_artist,sort_composer FROM item ORDER BY physical_order",
        )
        .map_err(err)?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                [
                    r.get::<_, i64>(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                ],
                r.get::<_, i64>(5)? != 0,
                r.get::<_, i64>(6)? != 0,
                r.get::<_, i64>(7)? != 0,
                [
                    String::new(),
                    String::new(),
                    r.get::<_, Option<String>>(8)?.unwrap_or_default(),
                    r.get::<_, Option<String>>(9)?.unwrap_or_default(),
                    r.get::<_, Option<String>>(10)?.unwrap_or_default(),
                ],
            ))
        })
        .map_err(err)?;
    let tables = ["genre_map", "album", "artist", "track_artist", "composer"];
    for row in rows {
        let (ids, song, video, compilation, names) = row.map_err(err)?;
        for (k, table) in tables.iter().enumerate() {
            let map = groups.entry(table).or_default();
            if !map.contains_key(&ids[k]) {
                orders.entry(table).or_default().push(ids[k]);
            }
            let g = map.entry(ids[k]).or_default();
            g.artists
                .insert(if *table == "album" { ids[3] } else { ids[2] });
            g.albums.insert(ids[1]);
            if compilation {
                g.compilations.insert(ids[1]);
            }
            g.songs |= song;
            g.videos |= video;
            g.non_compilation |= !compilation;
            if g.sort_name.is_empty() {
                g.sort_name = names[k].clone();
            }
        }
    }
    drop(stmt);
    let empty = HashMap::new();
    for (id, g) in groups.get("genre_map").unwrap_or(&empty) {
        l.execute(
            "UPDATE genre_map SET has_music=?,artist_count_calc=?,album_count_calc=?,compilation_count_calc=? WHERE id=?",
            params![i64::from(g.songs || g.videos), g.artists.len() as i64, g.albums.len() as i64, g.compilations.len() as i64, id],
        )
        .map_err(err)?;
    }
    for table in ["artist", "track_artist", "composer"] {
        let map = groups.get(table).unwrap_or(&empty);
        let order = orders.get(table).cloned().unwrap_or_default();
        let ranks = name_ranks(order.iter().map(|id| map[id].sort_name.as_str()));
        for id in &order {
            let g = &map[id];
            l.execute(
                &format!("UPDATE {table} SET name_order=?,sort_name=? WHERE pid=?"),
                params![ranks[&g.sort_name], none_if_empty(&g.sort_name), id],
            )
            .map_err(err)?;
            if table == "composer" {
                l.execute(
                    "UPDATE composer SET has_music=? WHERE pid=?",
                    params![i64::from(g.songs || g.videos), id],
                )
                .map_err(err)?;
            } else {
                l.execute(
                    &format!("UPDATE {table} SET has_songs=?,has_music_videos=? WHERE pid=?"),
                    params![i64::from(g.songs), i64::from(g.videos), id],
                )
                .map_err(err)?;
                if table == "track_artist" {
                    l.execute(
                        "UPDATE track_artist SET has_non_compilation_tracks=?,album_count=? WHERE pid=?",
                        params![i64::from(g.non_compilation), g.albums.len() as i64, id],
                    )
                    .map_err(err)?;
                }
            }
        }
    }
    let artist_orders: HashMap<i64, i64> = {
        let mut s = l
            .prepare("SELECT pid,name_order FROM artist")
            .map_err(err)?;
        let rows = s
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let albums: Vec<(i64, i64, i64)> = {
        let mut s = l
            .prepare("SELECT pid,artist_pid,artwork_status FROM album")
            .map_err(err)?;
        let rows = s
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    let album_groups = groups.get("album").unwrap_or(&empty);
    let mut artwork_albums: Vec<(i64, i64)> = Vec::new();
    for (pid, artist, artwork) in albums {
        let Some(g) = album_groups.get(&pid) else {
            continue;
        };
        l.execute(
            "UPDATE album SET has_songs=?,has_music_videos=?,has_movies=0,artist_count_calc=?,artist_order=? WHERE pid=?",
            params![i64::from(g.songs), i64::from(g.videos), g.artists.len() as i64, artist_orders.get(&artist).copied().unwrap_or(100), pid],
        )
        .map_err(err)?;
        if artwork != 0 && !artwork_albums.iter().any(|(a, _)| *a == artist) {
            artwork_albums.push((artist, pid));
        }
    }
    for (artist, album) in artwork_albums {
        l.execute(
            "UPDATE artist SET artwork_status=1,artwork_album_pid=? WHERE pid=?",
            params![album, artist],
        )
        .map_err(err)?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::model::{IpodPlaylist, IpodTrack};

    fn track(dbid: u64, title: &str, artist: &str, album: &str) -> IpodTrack {
        IpodTrack {
            lyrics: None,
            options: Default::default(),
            podcast: None,
            dbid,
            location: format!("iPod_Control/Music/F00/S{dbid}.m4a"),
            file_type: FileType::Mpeg4,
            title: Some(title.to_owned()),
            artist: Some(artist.to_owned()),
            album: Some(album.to_owned()),
            album_artist: None,
            genre: Some("Rock".to_owned()),
            composer: None,
            comment: None,
            sort_title: None,
            sort_artist: None,
            sort_album: None,
            sort_album_artist: None,
            sort_composer: None,
            compilation: false,
            rating_stars: 4,
            album_rating: 0,
            track_number: Some(1),
            track_total: None,
            disc_number: None,
            disc_total: None,
            year: Some(2001),
            duration_ms: 200_000,
            size_bytes: 5_000_000,
            bitrate_kbps: Some(256),
            sample_rate_hz: 44_100,
            date_added: Some(1_700_000_000),
            play_count: 3,
            skip_count: 0,
            last_played: None,
            last_skipped: None,
            sound_check: 0,
            cover: None,
            genius_id: 77,
        }
    }

    // Sustain300e: serialización de medias estrellas sin tocar dispositivos.
    #[test]
    fn genius_directo_recorta_reserva_a_32_presentes() {
        let mut tracks = Vec::new();
        for id in 100..=140 {
            let mut song = track(id, "Song", "Band", "Album");
            song.genius_id = id;
            tracks.push(song);
        }
        let library = IpodLibrary {
            name: "Prueba".into(),
            library_id: 1,
            master_playlist_id: 2,
            tracks,
            playlists: vec![],
            genius: None,
            genius_mixes: vec![],
        };
        let ids: Vec<u64> = (1..=200).collect();
        let tables = crate::genius_poda::tablas_de_prueba(&[(100, &ids)]);
        let output = databases(
            &library,
            crate::profile::Family::Nano6.profile(),
            FirewireGuid::parse("000A27001C0FFEE5").expect("guid sintético"),
            Some(NanoGenius {
                cuid: "00000000000000000000000000000000",
                tables: &tables,
            }),
        )
        .expect("bases sintéticas");
        let bytes = &output
            .files
            .iter()
            .find(|(name, _)| *name == "Genius.itdb")
            .expect("Genius")
            .1;
        assert_eq!(
            crate::genius_poda::leer(bytes).expect("similares"),
            vec![(100, (100..132).collect())]
        );
    }

    #[test]
    fn lyrics_are_serialized_with_nano_presence_flag() {
        let mut song = track(20, "Song", "Band", "Album");
        song.lyrics = Some("Una l\u{00ed}nea\nOtra".into());
        let library = IpodLibrary {
            genius_mixes: vec![],
            name: "Test".into(),
            library_id: 1,
            master_playlist_id: 2,
            genius: None,
            tracks: vec![song, track(21, "Other", "Band", "Album")],
            playlists: vec![],
        };
        let output = databases(
            &library,
            crate::profile::Family::Nano6.profile(),
            FirewireGuid::parse("000A27001C0FFEE5").expect("dato de prueba"),
            None,
        )
        .expect("dato de prueba");
        let extras = Db::new(EXTRAS_SCHEMA, "lyrics-test").expect("dato de prueba");
        let path = extras.path.clone();
        drop(extras);
        for name in ["Library.itdb", "Extras.itdb"] {
            let bytes = &output
                .files
                .iter()
                .find(|(file, _)| *file == name)
                .expect("dato de prueba")
                .1;
            std::fs::write(&path, bytes).expect("dato de prueba");
            let conn = Connection::open(&path).expect("dato de prueba");
            if name == "Library.itdb" {
                let flags: Vec<i64> = conn
                    .prepare("SELECT has_lyrics FROM item ORDER BY pid")
                    .expect("dato de prueba")
                    .query_map([], |row| row.get(0))
                    .expect("dato de prueba")
                    .map(|row| row.expect("fila de prueba"))
                    .collect();
                assert_eq!(flags, vec![1, 0]);
            } else {
                let (pid, lyrics): (i64, String) = conn
                    .query_row("SELECT item_pid, lyrics FROM lyrics", [], |row| {
                        Ok((row.get(0)?, row.get(1)?))
                    })
                    .expect("dato de prueba");
                assert_eq!((pid, lyrics.as_str()), (20, "Una l\u{00ed}nea\nOtra"));
            }
        }
        std::fs::remove_file(path).expect("dato de prueba");
    }

    #[test]
    fn album_rating_serializes_in_nano_album_table() {
        for (value, expected) in [(0, 0), (70, 70), (80, 80), (255, 100)] {
            let mut song = track(20, "Song", "Band", "Album");
            song.album_rating = value;
            let library = IpodLibrary {
                genius_mixes: vec![],
                name: "Test".into(),
                library_id: 1,
                master_playlist_id: 2,
                genius: None,
                tracks: vec![song],
                playlists: vec![],
            };
            let dbs = databases(
                &library,
                crate::profile::Family::Nano6.profile(),
                FirewireGuid::parse("000A27001C0FFEE5").unwrap(),
                None,
            )
            .unwrap();
            let directory = std::env::temp_dir()
                .join(format!("nano-album-rating-{}-{value}", std::process::id()));
            std::fs::create_dir_all(&directory).unwrap();
            let bytes = &dbs
                .files
                .iter()
                .find(|(name, _)| *name == "Library.itdb")
                .unwrap()
                .1;
            std::fs::write(directory.join("Library.itdb"), bytes).unwrap();
            let db = Connection::open(directory.join("Library.itdb")).unwrap();
            let rating: i64 = db
                .query_row("SELECT user_rating FROM album", [], |row| row.get(0))
                .unwrap();
            assert_eq!(rating, expected);
            let dynamic_bytes = &dbs
                .files
                .iter()
                .find(|(name, _)| *name == "Dynamic.itdb")
                .unwrap()
                .1;
            std::fs::write(directory.join("Dynamic.itdb"), dynamic_bytes).unwrap();
            let dynamic = Connection::open(directory.join("Dynamic.itdb")).unwrap();
            let song_rating: i64 = dynamic
                .query_row("SELECT user_rating FROM item_stats", [], |row| row.get(0))
                .unwrap();
            assert_eq!(song_rating, 80);
            drop(dynamic);
            drop(db);
            std::fs::remove_dir_all(directory).unwrap();
        }
    }

    #[test]
    fn genera_las_seis_bases_coherentes() {
        let library = IpodLibrary {
            genius_mixes: Vec::new(),
            name: "IPOD DE PRUEBA".to_owned(),
            library_id: 5,
            master_playlist_id: 6,
            genius: None,
            tracks: vec![
                track(10, "The Song", "Artista Uno", "Álbum Uno"),
                track(11, "Otra", "Artista Dos", "Álbum Dos"),
            ],
            playlists: vec![IpodPlaylist {
                id: 9,
                name: "Lista".to_owned(),
                track_indices: vec![1],
                smart: None,
            }],
        };
        let guid = FirewireGuid::parse("000A27001C0FFEE5").unwrap();
        let dbs = databases(
            &library,
            crate::profile::Family::Nano6.profile(),
            guid,
            None,
        )
        .unwrap();
        assert_eq!(dbs.files.len(), 6);
        let dir = std::env::temp_dir().join(format!("nano-prueba-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, bytes) in &dbs.files {
            std::fs::write(dir.join(name), bytes).unwrap();
        }
        let l = Connection::open(dir.join("Library.itdb")).unwrap();
        let items: i64 = l
            .query_row("SELECT count(*) FROM item", [], |r| r.get(0))
            .unwrap();
        let members: i64 = l
            .query_row("SELECT count(*) FROM item_to_container", [], |r| r.get(0))
            .unwrap();
        let sort: String = l
            .query_row("SELECT sort_title FROM item WHERE pid=10", [], |r| r.get(0))
            .unwrap();
        assert_eq!((items, members, sort.as_str()), (2, 3, "Song"));
        let loc = Connection::open(dir.join("Locations.itdb")).unwrap();
        let path: String = loc
            .query_row("SELECT location FROM location WHERE item_pid=11", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(path, "F00/S11.m4a");
        let cbk = &dbs
            .files
            .iter()
            .find(|(n, _)| *n == "Locations.itdb.cbk")
            .unwrap()
            .1;
        let locations = &dbs
            .files
            .iter()
            .find(|(n, _)| *n == "Locations.itdb")
            .unwrap()
            .1;
        assert_eq!(cbk.len(), 57 + 20 + 20 * locations.len().div_ceil(1024));
        assert_eq!(&cbk[..2], &[3, 0]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn podcast_tables_bookmark_and_distinguished_container() {
        let mut episode = track(20, "Episodio", "Programa", "Programa");
        episode.podcast = Some(crate::PodcastInfo {
            media_url: "https://example.org/episode.m4a".into(),
            feed_url: "https://example.org/rss".into(),
            guid: "episode".into(),
            bookmark_ms: 42_000,
            listened: false,
            published_at: None,
        });
        let library = IpodLibrary {
            genius_mixes: Vec::new(),
            name: "Test".into(),
            library_id: 1,
            master_playlist_id: 2,
            genius: None,
            tracks: vec![episode],
            playlists: vec![IpodPlaylist {
                id: 3,
                name: "Podcasts".into(),
                track_indices: vec![0],
                smart: None,
            }],
        };
        let databases = databases(
            &library,
            crate::profile::Family::Nano6.profile(),
            FirewireGuid::parse("000A27001C0FFEE5").unwrap(),
            None,
        )
        .unwrap();
        let directory =
            std::env::temp_dir().join(format!("nano-podcast-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        for (name, bytes) in &databases.files {
            std::fs::write(directory.join(name), bytes).unwrap();
        }
        let db = Connection::open(directory.join("Library.itdb")).unwrap();
        let flags: (i64,i64,i64,i64) = db.query_row("SELECT media_kind,is_podcast,remember_bookmark,exclude_from_shuffle FROM item WHERE pid=20", [], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?))).unwrap();
        assert_eq!(flags, (4, 1, 1, 1));
        let guid: String = db
            .query_row(
                "SELECT external_guid FROM podcast_info WHERE item_pid=20",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(guid, "episode");
        let kind: i64 = db
            .query_row(
                "SELECT distinguished_kind FROM container WHERE pid=3",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(kind, 11);
        let dynamic = Connection::open(directory.join("Dynamic.itdb")).unwrap();
        let bookmark: f64 = dynamic
            .query_row(
                "SELECT bookmark_time_ms FROM item_stats WHERE item_pid=20",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(bookmark, 42_000.0);
        drop(dynamic);
        drop(db);
        std::fs::remove_dir_all(directory).unwrap();
    }
    #[test]
    fn audiobook_nano_media_and_bookmark() {
        let mut book = track(20, "Libro", "Autor", "Libro");
        book.options = sustain_domain::SongOptions {
            audiobook: true,
            bookmark_ms: 12345,
            ..Default::default()
        };
        let library = IpodLibrary {
            genius_mixes: vec![],
            name: "Test".into(),
            library_id: 1,
            master_playlist_id: 2,
            genius: None,
            tracks: vec![book],
            playlists: vec![],
        };
        let databases = databases(
            &library,
            crate::profile::Family::Nano6.profile(),
            FirewireGuid::parse("000A27001C0FFEE5").unwrap(),
            None,
        )
        .unwrap();
        let directory =
            std::env::temp_dir().join(format!("nano-audiobook-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        for (name, bytes) in databases.files {
            std::fs::write(directory.join(name), bytes).unwrap();
        }
        let db = Connection::open(directory.join("Library.itdb")).unwrap();
        let flags: (i64,i64,i64,i64,i64) = db.query_row("SELECT media_kind,is_audio_book,is_song,remember_bookmark,exclude_from_shuffle FROM item WHERE pid=20", [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).unwrap();
        assert_eq!(flags, (8, 1, 0, 1, 1));
        let dynamic = Connection::open(directory.join("Dynamic.itdb")).unwrap();
        let bookmark: f64 = dynamic
            .query_row(
                "SELECT bookmark_time_ms FROM item_stats WHERE item_pid=20",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(bookmark, 12345.0);
        drop(dynamic);
        drop(db);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn song_options_nano_sqlite_fields() {
        let mut song = track(20, "Canción", "Artista", "Álbum");
        song.options = sustain_domain::SongOptions {
            start_ms: Some(1234),
            stop_ms: Some(9000),
            remember_position: true,
            skip_shuffle: true,
            gapless_album: true,
            volume_percent: -100,
            bookmark_ms: 4567,
            ..Default::default()
        };
        let library = IpodLibrary {
            genius_mixes: Vec::new(),
            name: "Test".into(),
            library_id: 1,
            master_playlist_id: 2,
            genius: None,
            tracks: vec![song],
            playlists: vec![],
        };
        let databases = databases(
            &library,
            crate::profile::Family::Nano6.profile(),
            FirewireGuid::parse("000A27001C0FFEE5").unwrap(),
            None,
        )
        .unwrap();
        let directory =
            std::env::temp_dir().join(format!("sustain-options-nano-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        for (name, bytes) in databases.files {
            std::fs::write(directory.join(name), bytes).unwrap();
        }
        let db = Connection::open(directory.join("Library.itdb")).unwrap();
        let options: (i64,i64,i64,f64,f64,i64) = db.query_row("SELECT remember_bookmark,exclude_from_shuffle,part_of_gapless_album,start_time_ms,stop_time_ms,relative_volume FROM item WHERE pid=20", [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))).unwrap();
        assert_eq!(options, (1, 1, 1, 1234.0, 9000.0, -255));
        drop(db);
        std::fs::remove_dir_all(directory).unwrap();
    }

    /// Sustain300e: Mezclas Genius como las escribió iTunes en el nano 6G (docs/GENIUS-MIXES.md).
    #[test]
    fn mezclas_genius_kind_32() {
        let a = track(20, "Uno", "Artista", "Álbum");
        let b = track(21, "Dos", "Otro", "Otro álbum");
        let mix = crate::IpodGeniusMix {
            id: 99,
            name: "En español".into(),
            description: "Artista,,,Otro".into(),
            track_indices: vec![1, 0],
        };
        let library = IpodLibrary {
            genius_mixes: vec![mix],
            name: "Test".into(),
            library_id: 1,
            master_playlist_id: 2,
            genius: None,
            tracks: vec![a, b],
            playlists: vec![],
        };
        let databases = databases(
            &library,
            crate::profile::Family::Nano6.profile(),
            FirewireGuid::parse("000A27001C0FFEE5").unwrap(),
            None,
        )
        .unwrap();
        let directory =
            std::env::temp_dir().join(format!("nano-mixes-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        for (name, bytes) in &databases.files {
            std::fs::write(directory.join(name), bytes).unwrap();
        }
        let db = Connection::open(directory.join("Library.itdb")).unwrap();
        let row: (i64, String, String, i64, i64) = db.query_row("SELECT distinguished_kind,name,description,media_kinds,is_hidden FROM container WHERE pid=99", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).unwrap();
        assert_eq!(
            row,
            (32, "En español".into(), "Artista,,,Otro".into(), 1, 0)
        );
        let members: Vec<i64> = db.prepare("SELECT item_pid FROM item_to_container WHERE container_pid=99 ORDER BY physical_order").unwrap().query_map([], |r| r.get(0)).unwrap().map(|row| row.expect("fila de prueba")).collect();
        assert_eq!(members, vec![21, 20]);
        let dynamic = Connection::open(directory.join("Dynamic.itdb")).unwrap();
        let order: i64 = dynamic
            .query_row(
                "SELECT play_order FROM container_ui WHERE container_pid=99",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(order, 1);
        drop(dynamic);
        drop(db);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
