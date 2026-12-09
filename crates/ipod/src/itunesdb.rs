// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! The `iTunesDB` catalogue.
//!
//! The file is a tree of records. Each starts with a four-letter tag, its
//! header length and either its total length (children included) or, for a
//! list, its child count; numbers are little-endian, text is UTF-16LE. The
//! root `mhbd` holds eight datasets (`mhsd`), in libgpod's order:
//!
//! | type | holds |
//! |---|---|
//! | 1 | the tracks (`mhlt` → `mhit` → `mhod`) |
//! | 3 | the playlists, in the layout podcasts once needed |
//! | 2 | the playlists (`mhlp` → `mhyp` → `mhip`) |
//! | 4 | the albums (`mhla` → `mhia`) |
//! | 8 | the artists (`mhli` → `mhii`) |
//! | 6, 10 | empty track lists |
//! | 5 | an empty playlist list |
//!
//! The master playlist comes first in both playlist datasets. It lists
//! every track, and carries the browse indexes and jump tables (the `sort` module).
//! Every record's header is written at its full libgpod size, and every
//! field at its libgpod offset; a field Sustain has no value for is zero.

use std::collections::{HashMap, HashSet};

use crate::artwork::Images;
use crate::hash58::{self, FirewireGuid};
use crate::model::{FileType, IpodLibrary, IpodPlaylist, IpodTrack, SmartRules, SmartValue};
use crate::profile::{Checksum, Profile};
use crate::record::{Header, Open, Out, WriteError, u32_len};
use crate::sort::{BrowseIndexes, Menu};

/// The catalogue format version: iTunes 9.2's, the one libgpod writes.
const DATABASE_VERSION: u32 = 0x30;
/// libgpod numbers tracks from 52 when it rewrites a catalogue.
const FIRST_TRACK_ID: u32 = 52;
/// Seconds from the Mac epoch (1904-01-01) to the Unix epoch.
const MAC_EPOCH_OFFSET: i64 = 2_082_844_800;
/// libgpod's rating step: one star is 20.
const RATING_PER_STAR: u8 = 20;

// Text record types.
const TITLE: u32 = 1;
const PATH: u32 = 2;
const ALBUM: u32 = 3;
const ARTIST: u32 = 4;
const GENRE: u32 = 5;
const KIND: u32 = 6;
const COMMENT: u32 = 8;
const COMPOSER: u32 = 12;
const TVSHOW: u32 = 18;
const TVEPISODE: u32 = 19;
const ALBUM_ARTIST: u32 = 22;
const SORT_ARTIST: u32 = 23;
const SORT_TITLE: u32 = 27;
const SORT_ALBUM: u32 = 28;
const SORT_ALBUM_ARTIST: u32 = 29;
const SORT_COMPOSER: u32 = 30;
const BROWSE_INDEX: u32 = 52;
const JUMP_TABLE: u32 = 53;
const PLAYLIST_ENTRY: u32 = 100;
const ALBUM_LIST_ALBUM: u32 = 200;
const ALBUM_LIST_ARTIST: u32 = 201;
const ALBUM_LIST_SORT_ARTIST: u32 = 202;
const ALBUM_LIST_PODCAST_URL: u32 = 203;
const ARTIST_LIST_ARTIST: u32 = 300;
const PLAYLIST_SETTINGS: u32 = 102;
/// Sustain300e: marca y orden nativos de la lista especial de Podcasts (ADR-0152).
const PODCAST_PLAYLIST_KIND: u16 = 0x010b;
const PODCAST_SORT_RELEASE_DATE: u32 = 24;
const FALLBACK_PODCAST_MAC_TIME: u32 = 3_800_000_000;

/// Write `library` as the catalogue of a device with `profile`, signed when
/// the profile requires it (`guid` must then be given).
pub fn write(
    library: &IpodLibrary,
    profile: Profile,
    guid: Option<FirewireGuid>,
) -> Result<Vec<u8>, WriteError> {
    validate(library)?;
    let guid = match profile.checksum {
        Checksum::None => None,
        Checksum::Hash58 | Checksum::HashAb => Some(guid.ok_or(WriteError::MissingFirewireGuid)?),
    };
    let groups = Groups::new(&library.tracks);
    let images = Images::new(&library.tracks, profile)?;
    let mut out = Out::default();
    let root = out.open_record(&mhbd_header(library));
    write_tracks(&mut out, library, &groups, &images.track_links, profile)?;
    write_playlists(&mut out, library, 3)?;
    write_playlists(&mut out, library, 2)?;
    write_albums(&mut out, library, &groups)?;
    write_artists(&mut out, library, &groups)?;
    write_empty_track_list(&mut out, 6)?;
    write_empty_track_list(&mut out, 10)?;
    write_empty_playlist_list(&mut out)?;
    if let Some(genius) = &library.genius {
        // Sustain300e: dataset 9, el `genius_cuid` (como iTunes: al final).
        let dataset = open_dataset(&mut out, 9);
        out.extend(&genius.cuid);
        out.close_record(dataset)?;
    }
    out.close_record(root)?;
    let mut bytes = out.bytes;
    match (profile.checksum, guid) {
        (Checksum::Hash58, Some(guid)) => hash58::sign_written(&mut bytes, guid),
        (Checksum::HashAb, Some(guid)) => bytes = compress_and_sign_hashab(&bytes, guid)?,
        _ => {}
    }
    Ok(bytes)
}

/// Sustain300e: la iTunesCDB del nano 6G/7G, como libgpod (`itdb_zlib_check_compress_fexp` y
/// `itdb_hashAB_write_hash`): todo lo que sigue a la cabecera `mhbd` va comprimido con zlib (nivel 1), la cabecera
/// marca la compresión (`+0xA8`) y el tamaño nuevo, y lleva la firma HashAB en `+0xAB` sobre el SHA-1 del archivo
/// con `db_id`, hash58, hash72 y hashAB en cero.
fn compress_and_sign_hashab(bytes: &[u8], guid: FirewireGuid) -> Result<Vec<u8>, WriteError> {
    use std::io::Write as _;
    let header_len = usize::try_from(u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]))
        .map_err(|_| WriteError::TooLarge)?;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(1));
    encoder
        .write_all(&bytes[header_len..])
        .map_err(|_| WriteError::TooLarge)?;
    let body = encoder.finish().map_err(|_| WriteError::TooLarge)?;
    let mut out = Vec::with_capacity(header_len + body.len());
    out.extend_from_slice(&bytes[..header_len]);
    out.extend_from_slice(&body);
    let total = u32::try_from(out.len()).map_err(|_| WriteError::TooLarge)?;
    out[8..12].copy_from_slice(&total.to_le_bytes());
    out[0x0c..0x10].copy_from_slice(&2u32.to_le_bytes()); // base comprimida (libgpod: 2 en el nano 5G+)
    out[0x30..0x32].copy_from_slice(&3u16.to_le_bytes()); // esquema de firma: HashAB
    out[0x70..0x72].copy_from_slice(&4u16.to_le_bytes());
    out[0xa8] = 1; // comprimida
    let mut zeroed = out.clone();
    zeroed[0x18..0x20].fill(0); // db_id
    zeroed[0x58..0x6c].fill(0); // hash58
    zeroed[0x72..0xa0].fill(0); // hash72
    zeroed[0xab..0xab + 57].fill(0); // hashAB
    let sha1: [u8; 20] = {
        use sha1::Digest as _;
        sha1::Sha1::digest(&zeroed).into()
    };
    let signature = sustain_hashab::sign(&sha1, &guid.bytes());
    out[0xab..0xab + 57].copy_from_slice(&signature);
    Ok(out)
}

fn validate(library: &IpodLibrary) -> Result<(), WriteError> {
    let mut dbids = HashSet::with_capacity(library.tracks.len());
    for track in &library.tracks {
        if track.dbid == 0 || !dbids.insert(track.dbid) {
            return Err(WriteError::InvalidTrackId { dbid: track.dbid });
        }
    }
    let mut ids = HashSet::with_capacity(library.playlists.len() + 1);
    for id in std::iter::once(library.master_playlist_id)
        .chain(library.playlists.iter().map(|playlist| playlist.id))
    {
        if id == 0 || !ids.insert(id) {
            return Err(WriteError::InvalidPlaylistId { id });
        }
    }
    for playlist in &library.playlists {
        if let Some(&index) = playlist
            .track_indices
            .iter()
            .find(|&&index| index >= library.tracks.len())
        {
            return Err(WriteError::UnknownTrack {
                playlist: playlist.name.clone(),
                index,
            });
        }
    }
    // Every count and position the records hold is 32-bit.
    if u32::try_from(library.tracks.len())
        .ok()
        .and_then(|count| count.checked_add(FIRST_TRACK_ID))
        .is_none()
    {
        return Err(WriteError::TooLarge);
    }
    Ok(())
}

// ---------------------------------------------------------------------
// Records
// ---------------------------------------------------------------------

fn mhbd_header(library: &IpodLibrary) -> Vec<u8> {
    let mut header = Header::new(b"mhbd", 0xf4);
    header
        // Not compressed: 1. The late Classic rejects 2.
        .u32(0x0c, 1)
        .u32(0x10, DATABASE_VERSION)
        .u32(0x14, if library.genius.is_some() { 9 } else { 8 })
        .u64(0x18, library.library_id)
        // The platform that wrote the catalogue: 1 is a Mac, 2 Windows.
        // libgpod writes 1 for a catalogue it creates, whatever the
        // volume's format, and a Mac syncing a Windows-formatted iPod
        // writes the same, so 1 is the value known to work on FAT32.
        .u16(0x20, 1)
        // The language, "en" as libgpod writes it.
        .u16(0x46, 0x656e)
        .u64(0x48, library.library_id);
    if let Some(genius) = &library.genius {
        // Sustain300e: largo por omisión y mínimo de las listas Genius.
        header.u16(0xa4, genius.target).u16(0xa6, genius.minimum);
    }
    header.0
}

/// A dataset of `kind`; its children follow.
fn open_dataset(out: &mut Out, kind: u32) -> Open {
    let mut header = Header::new(b"mhsd", 0x60);
    header.u32(0x0c, kind);
    out.open_record(&header.0)
}

/// A list header (`mhlt`, `mhlp`, `mhla`, `mhli`): it holds its child
/// count where other records hold their total length.
fn list_header(tag: &[u8; 4], count: usize) -> Result<Vec<u8>, WriteError> {
    let mut header = Header::new(tag, 0x5c);
    header.u32(0x08, u32_len(count)?);
    Ok(header.0)
}

/// A text record: a 24-byte header, then the encoding (1, UTF-16), the
/// text's byte length, two words libgpod writes as 1 and 0, and the text
/// without a terminator.
fn text_record(kind: u32, text: &str) -> Result<Vec<u8>, WriteError> {
    let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let text_length = u32_len(utf16.len())?;
    let mut header = Header::new(b"mhod", 0x18);
    header
        .u32(
            0x08,
            text_length.checked_add(40).ok_or(WriteError::TooLarge)?,
        )
        .u32(0x0c, kind);
    let mut record = header.0;
    for word in [1, text_length, 1, 0] {
        record.extend_from_slice(&u32::to_le_bytes(word));
    }
    record.extend_from_slice(&utf16);
    Ok(record)
}

/// Append the text records of `fields` that hold text, returning how many.
fn write_text_records(out: &mut Out, fields: &[(u32, Option<&str>)]) -> Result<u32, WriteError> {
    let mut count = 0;
    for &(kind, text) in fields {
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            out.extend(&text_record(kind, text)?);
            count += 1;
        }
    }
    Ok(count)
}

// ---------------------------------------------------------------------
// Albums and artists
// ---------------------------------------------------------------------

/// The albums and artists of the library, numbered from 1 in order of first
/// appearance, as libgpod numbers them; each track's album and artist id;
/// and the first track of each, whose text names it.
struct Groups {
    track_album: Vec<u32>,
    track_artist: Vec<u32>,
    track_composer: Vec<u32>,
    albums: Vec<usize>,
    artists: Vec<usize>,
}

impl Groups {
    fn new(tracks: &[IpodTrack]) -> Self {
        let mut groups = Self {
            track_album: Vec::with_capacity(tracks.len()),
            track_artist: Vec::with_capacity(tracks.len()),
            track_composer: Vec::with_capacity(tracks.len()),
            albums: Vec::new(),
            artists: Vec::new(),
        };
        let mut albums: HashMap<(&str, &str), u32> = HashMap::new();
        let mut artists: HashMap<&str, u32> = HashMap::new();
        let mut composers: HashMap<&str, u32> = HashMap::new();
        for (index, track) in tracks.iter().enumerate() {
            // An album is one title by one album artist (the artist when no
            // album artist is set): two "Greatest Hits" stay apart.
            let album = present(track.album.as_deref()).map_or(0, |album| {
                let by = present(track.album_artist.as_deref())
                    .or(present(track.artist.as_deref()))
                    .unwrap_or_default();
                number(&mut albums, (album, by), &mut groups.albums, index)
            });
            let artist = present(track.artist.as_deref()).map_or(0, |artist| {
                number(&mut artists, artist, &mut groups.artists, index)
            });
            let composer = present(track.composer.as_deref()).map_or(0, |composer| {
                let next = u32_count(composers.len()) + 1;
                *composers.entry(composer).or_insert(next)
            });
            groups.track_album.push(album);
            groups.track_artist.push(artist);
            groups.track_composer.push(composer);
        }
        groups
    }
}

fn number<K: std::hash::Hash + Eq>(
    ids: &mut HashMap<K, u32>,
    key: K,
    firsts: &mut Vec<usize>,
    index: usize,
) -> u32 {
    *ids.entry(key).or_insert_with(|| {
        firsts.push(index);
        u32_count(firsts.len())
    })
}

/// A count already bounded by [`validate`].
fn u32_count(count: usize) -> u32 {
    u32::try_from(count).expect("the writer bounds every count to 32 bits")
}

fn present(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

fn write_albums(out: &mut Out, library: &IpodLibrary, groups: &Groups) -> Result<(), WriteError> {
    let dataset = open_dataset(out, 4);
    out.extend(&list_header(b"mhla", groups.albums.len())?);
    for (id, &first) in (1..).zip(&groups.albums) {
        let track = &library.tracks[first];
        let mut header = Header::new(b"mhia", 0x58);
        header
            .u32(0x10, id)
            .u64(0x14, u64::from(id))
            .u16(0x1c, if track.podcast.is_some() { 3 } else { 2 });
        if track.podcast.is_some() {
            header.u64(0x20, track.dbid);
        }
        let record = out.open_record(&header.0);
        let feed_url = track
            .podcast
            .as_ref()
            .map(|podcast| podcast.feed_url.as_str());
        let count = write_text_records(
            out,
            &[
                (ALBUM_LIST_ALBUM, track.album.as_deref()),
                (
                    ALBUM_LIST_ARTIST,
                    present(track.album_artist.as_deref()).or(track.artist.as_deref()),
                ),
                (
                    ALBUM_LIST_SORT_ARTIST,
                    present(track.sort_album_artist.as_deref()).or(track.sort_artist.as_deref()),
                ),
                (ALBUM_LIST_PODCAST_URL, feed_url),
            ],
        )?;
        out.set_u32(record, 0x0c, count);
        out.close_record(record)?;
    }
    out.close_record(dataset)
}

fn write_artists(out: &mut Out, library: &IpodLibrary, groups: &Groups) -> Result<(), WriteError> {
    let dataset = open_dataset(out, 8);
    out.extend(&list_header(b"mhli", groups.artists.len())?);
    for (id, &first) in (1..).zip(&groups.artists) {
        let mut header = Header::new(b"mhii", 0x50);
        header.u32(0x10, id).u64(0x14, u64::from(id)).u32(0x1c, 2);
        let record = out.open_record(&header.0);
        let count = write_text_records(
            out,
            &[(ARTIST_LIST_ARTIST, library.tracks[first].artist.as_deref())],
        )?;
        out.set_u32(record, 0x0c, count);
        out.close_record(record)?;
    }
    out.close_record(dataset)
}

// ---------------------------------------------------------------------
// Tracks
// ---------------------------------------------------------------------

fn write_tracks(
    out: &mut Out,
    library: &IpodLibrary,
    groups: &Groups,
    image_links: &[u32],
    profile: Profile,
) -> Result<(), WriteError> {
    let dataset = open_dataset(out, 1);
    out.extend(&list_header(b"mhlt", library.tracks.len())?);
    for (index, track) in library.tracks.iter().enumerate() {
        let record = out.open_record(&mhit_header(
            track,
            index,
            groups,
            image_links[index],
            profile,
        ));
        let path = device_path(&track.location);
        let tv_episode_id = match (track.options.season_number, track.options.episode_number) {
            (Some(s), Some(e)) => Some(format!("S{s:02}E{e:02}")),
            (None, Some(e)) => Some(format!("E{e:02}")),
            _ => None,
        };
        let mut count = write_text_records(
            out,
            &[
                (TITLE, track.title.as_deref()),
                (ARTIST, track.artist.as_deref()),
                (ALBUM, track.album.as_deref()),
                (KIND, Some(track.file_type.kind())),
                (COMMENT, track.comment.as_deref()),
                (PATH, Some(&path)),
                (GENRE, track.genre.as_deref()),
                (COMPOSER, track.composer.as_deref()),
                (TVSHOW, track.options.tv_show.as_deref()),
                (TVEPISODE, tv_episode_id.as_deref()),
                (ALBUM_ARTIST, track.album_artist.as_deref()),
                (SORT_ARTIST, track.sort_artist.as_deref()),
                (SORT_TITLE, track.sort_title.as_deref()),
                (SORT_ALBUM, track.sort_album.as_deref()),
                (SORT_ALBUM_ARTIST, track.sort_album_artist.as_deref()),
                (SORT_COMPOSER, track.sort_composer.as_deref()),
            ],
        )?;
        if let Some(podcast) = &track.podcast {
            let guid = if podcast.guid.is_empty() {
                &podcast.media_url
            } else {
                &podcast.guid
            };
            for (kind, text) in [(15, guid.as_str()), (16, podcast.feed_url.as_str())] {
                if text.is_empty() {
                    continue;
                }
                let mut header = Header::new(b"mhod", 24);
                header.u32(8, u32_len(24 + text.len())?).u32(12, kind);
                out.extend(&header.0);
                out.extend(text.as_bytes());
                count += 1;
            }
        }
        out.set_u32(record, 0x0c, count);
        out.close_record(record)?;
    }
    out.close_record(dataset)
}

/// The track's id in this catalogue: its position, numbered from 52.
fn track_id(index: usize) -> u32 {
    u32_count(index) + FIRST_TRACK_ID
}

/// A device path as the catalogue spells it: colon-separated from the root
/// (`:iPod_Control:Music:F07:S2K.mp3`).
fn device_path(location: &str) -> String {
    let mut path = String::with_capacity(location.len() + 1);
    for component in location
        .split('/')
        .filter(|component| !component.is_empty())
    {
        path.push(':');
        path.push_str(component);
    }
    path
}

fn mac_time(unix: Option<i64>) -> u32 {
    unix.and_then(|seconds| seconds.checked_add(MAC_EPOCH_OFFSET))
        .and_then(|seconds| u32::try_from(seconds).ok())
        .unwrap_or(0)
}

/// `mediatype` de la iTunesDB (libgpod `ITDB_MEDIATYPE_*`).
const MEDIA_MOVIE: u32 = 0x02;
const MEDIA_PODCAST: u32 = 0x04;
const MEDIA_AUDIOBOOK: u32 = 0x08;
const MEDIA_MUSIC_VIDEO: u32 = 0x20;
const MEDIA_TV_SHOW: u32 = 0x40;

fn mhit_media_type(track: &IpodTrack, profile: Profile) -> u32 {
    // Sustain300e: misma clasificación que las listas inteligentes; los modelos
    // antiguos sin video conservan su representación de audio como cero.
    let kind = track.options.itunes_media_kind(
        track.podcast.is_some(),
        track.file_type == FileType::Mpeg4Video,
    );
    if kind == 1 {
        u32::from(profile.plays_video)
    } else {
        kind
    }
}

fn mhit_header(
    track: &IpodTrack,
    index: usize,
    groups: &Groups,
    image_link: u32,
    profile: Profile,
) -> Vec<u8> {
    let (type1, type2, unk126, unk144): (u8, u8, u16, u16) = match track.file_type {
        // The two type bytes are as iTunes writes them for a constant
        // bitrate MP3 (0, 1) and for MPEG-4 audio (0, 0); it sets the
        // first to 1 for a variable bitrate MP3. The firmware plays
        // without them: libgpod leaves both 0 on every track it adds,
        // variable bitrate or not. The two words after them are libgpod's
        // defaults per format.
        FileType::Mp3 => (0, 1, 0xffff, 0x000c),
        FileType::Mpeg4 | FileType::Mpeg4Video => (0, 0, 0xffff, 0x0033),
        FileType::Wav | FileType::Aiff => (0, 0, 0, 0),
    };
    let added = mac_time(track.date_added);
    let mut header = Header::new(b"mhit", 0x248);
    header
        .u32(0x10, track_id(index))
        // Visible.
        .u32(0x14, 1)
        .bytes(0x18, &marker_le(track.file_type))
        .u8(0x1c, type1)
        .u8(0x1d, type2)
        .u8(0x1e, u8::from(track.compilation))
        .u8(0x1f, track.rating_stars.min(5) * RATING_PER_STAR)
        .u32(
            0x1c + 4,
            track
                .podcast
                .as_ref()
                .map_or(0, |p| mac_time(track.date_added.or(p.published_at))),
        )
        .u32(0x24, track.size_bytes)
        .u32(0x28, track.duration_ms)
        .u32(0x2c, track.track_number.unwrap_or(0))
        .u32(0x30, track.track_total.unwrap_or(0))
        .u32(0x34, track.year.unwrap_or(0))
        .u32(0x38, track.bitrate_kbps.unwrap_or(0))
        .u32(0x3c, u32::from(track.sample_rate_hz) << 16)
        .u32(
            0x40,
            (i32::from(track.options.volume_percent.clamp(-100, 100)) * 255 / 100) as u32,
        )
        .u32(0x44, track.options.start_ms.unwrap_or(0))
        .u32(0x48, track.options.stop_ms.unwrap_or(0))
        .u16(0x102, u16::from(track.options.gapless_album))
        .u32(0x4c, track.sound_check)
        .u32(0x50, track.play_count)
        .u32(0x54, track.play_count)
        .u32(0x58, mac_time(track.last_played))
        .u32(0x5c, track.disc_number.unwrap_or(0))
        .u32(0x60, track.disc_total.unwrap_or(0))
        .u32(0x68, added)
        .u32(
            0x6c,
            track
                .podcast
                .as_ref()
                .map_or(track.options.bookmark_ms, |podcast| podcast.bookmark_ms),
        )
        .u64(0x70, track.dbid)
        .u16(0x7e, unk126)
        .bytes(0x88, &f32::from(track.sample_rate_hz).to_le_bytes())
        .u32(
            0x8c,
            track
                .podcast
                .as_ref()
                .map_or(0, |p| mac_time(p.published_at.or(track.date_added))),
        )
        .u16(0x90, unk144)
        .u32(0x98, track.skip_count)
        .u32(0x9c, track.skip_count)
        .u32(0xa0, mac_time(track.last_skipped))
        .u64(0xa8, track.dbid)
        // Sustain300e: lyrics_flag de libgpod.
        .u8(
            0xb0,
            u8::from(
                track
                    .lyrics
                    .as_ref()
                    .is_some_and(|text| !text.trim().is_empty()),
            ),
        )
        // Not to be marked as an unplayed podcast.
        .u8(
            0xa5,
            u8::from(track.podcast.is_some() || track.options.skip_shuffle()),
        )
        .u8(
            0xa6,
            u8::from(track.podcast.is_some() || track.options.remember_position()),
        )
        // Sustain300e: marcador de podcast en Reproduciendo (MHIT +0xa7).
        .u8(0xa7, u8::from(track.podcast.is_some()))
        .u8(
            0xb2,
            if track
                .podcast
                .as_ref()
                .is_some_and(|podcast| !podcast.listened)
                || (track.options.media_type == sustain_domain::MediaType::TvShow
                    && track.play_count == 0)
            {
                2
            } else {
                1
            },
        )
        // Sustain300e: marca de video (`movie_flag` en libgpod).
        .u8(
            0xb4,
            u8::from(
                track.options.media_type.is_video() || track.file_type == FileType::Mpeg4Video,
            ),
        )
        // Tipo de medio (libgpod `mediatype`): 1 audio, 2 película/casero, 4 podcast, 0x20 video musical, 0x40 serie.
        .u32(0xd0, mhit_media_type(track, profile))
        // Sustain300e: temporada y episodio de serie (`season_nr`, `episode_nr`).
        .u32(0xd4, track.options.season_number.unwrap_or(0))
        .u32(0xd8, track.options.episode_number.unwrap_or(0))
        // Sustain300e: marca de contenido explícito (`explicit_flag` de libgpod, MHIT +0x11c: 0 = ninguno, 1 = explícito, 2 = limpio).
        .u16(0x11c, u16::from(track.options.explicit_flag))
        .u32(0x120, groups.track_album[index])
        .u32(0x12c, track.size_bytes)
        .u64(0x134, 0x8080_8080_8080)
        .u32(0x168, 1)
        .u32(0x1e0, groups.track_artist[index])
        // Sustain300e: id Genius (fila de `Extras.itdb`); 0 = sin Genius.
        .u64(0x1e4, track.genius_id)
        .u32(0x1f4, groups.track_composer[index]);
    if let Some(cover) = track.cover.filter(|_| image_link != 0) {
        // One cover, the size of the image it came from, "has artwork",
        // and the image the firmware looks it up by.
        header
            .u16(0x7c, 1)
            .u32(0x80, cover.source_bytes())
            .u8(0xa4, 1)
            .u32(0x160, image_link);
    }
    header.0
}

/// The file-type marker as the record stores it: a big-endian
/// four-character code written as a little-endian word.
fn marker_le(file_type: FileType) -> [u8; 4] {
    let mut marker = file_type.marker();
    marker.reverse();
    marker
}

// ---------------------------------------------------------------------
// Playlists
// ---------------------------------------------------------------------

fn write_playlists(out: &mut Out, library: &IpodLibrary, kind: u32) -> Result<(), WriteError> {
    let dataset = open_dataset(out, kind);
    out.extend(&list_header(
        b"mhlp",
        library.playlists.len() + library.genius_mixes.len() + 1,
    )?);
    let master = IpodPlaylist {
        id: library.master_playlist_id,
        name: library.name.clone(),
        track_indices: (0..library.tracks.len()).collect(),
        smart: None,
    };
    write_playlist(
        out,
        &master,
        library.library_id,
        Some(&library.tracks),
        None,
        false,
    )?;
    let first_podcast_row_id = FIRST_TRACK_ID
        .checked_add(u32_count(library.tracks.len()))
        .ok_or(WriteError::TooLarge)?;
    let mut next_podcast_row_id = first_podcast_row_id;
    for playlist in &library.playlists {
        let podcast = is_podcast_playlist(playlist, &library.tracks);
        if podcast {
            let layout =
                PodcastPlaylistLayout::build(playlist, &library.tracks, &mut next_podcast_row_id)?;
            write_podcast_playlist(
                out,
                playlist,
                library.library_id,
                &library.tracks,
                &layout,
                kind == 3,
            )?;
        } else {
            write_playlist(out, playlist, library.library_id, None, None, false)?;
        }
    }
    for mix in &library.genius_mixes {
        write_genius_mix(out, mix)?;
    }
    out.close_record(dataset)
}

/// Sustain300e: una lista inteligente nunca se clasifica como lista especial de Podcasts.
fn is_podcast_playlist(playlist: &IpodPlaylist, tracks: &[IpodTrack]) -> bool {
    playlist.smart.is_none()
        && !playlist.track_indices.is_empty()
        && playlist.track_indices.iter().all(|index| {
            tracks
                .get(*index)
                .is_some_and(|track| track.podcast.is_some())
        })
}

/// Sustain300e: una Mezcla Genius como la escribe iTunes en la iTunesCDB del nano 6G:
/// `mhyp` normal con el u16 `+0x52 = 32`, MHOD 1 (nombre) + MHOD 2 (tres artistas con ",,,") y sus `mhip`.
fn write_genius_mix(out: &mut Out, mix: &crate::model::IpodGeniusMix) -> Result<(), WriteError> {
    let mut header = Header::new(b"mhyp", 0x6c);
    header
        .u32(0x0c, 3)
        .u32(0x10, u32_len(mix.track_indices.len())?)
        .u64(0x1c, mix.id)
        .u16(0x28, 1)
        .u32(0x2c, 1)
        .u16(0x52, GENIUS_MIX_KIND);
    let record = out.open_record(&header.0);
    out.extend(&text_record(TITLE, &mix.name)?);
    out.extend(&text_record(PATH, &mix.description)?);
    out.extend(&column_preferences());
    for (position, &index) in mix.track_indices.iter().enumerate() {
        let mut entry = Header::new(b"mhip", 0x4c);
        entry.u32(0x0c, 1).u32(0x18, track_id(index));
        let item = out.open_record(&entry.0);
        let mut place = Header::new(b"mhod", 0x18);
        place.u32(0x08, 44).u32(0x0c, PLAYLIST_ENTRY);
        let mut place = place.0;
        place.extend_from_slice(&u32_len(position)?.to_le_bytes());
        place.extend_from_slice(&[0u8; 16]);
        out.extend(&place);
        out.close_record(item)?;
    }
    out.close_record(record)
}

/// `distinguished_kind` de las Mezclas Genius (iTunesDB `mhyp +0x52` y `Library.itdb`).
pub const GENIUS_MIX_KIND: u16 = 32;
/// Sustain300e: `distinguished_kind` de la lista que usa el juego Phase (iTunes; iOpenPod `phase_game_flag`).
pub const PHASE_PLAYLIST_KIND: u16 = 25;
/// Nombre exacto (mayúsculas incluidas) que busca Phase 3168002 cuando no tiene la lista guardada.
pub const PHASE_PLAYLIST_NAME: &str = "Phase";

/// Write one playlist; `master_tracks` is the track list when it is the
/// master playlist, which also carries the browse indexes. The creation
/// time (`0x18`) stays 0, "no time" as libgpod spells it, so that the same
/// library always yields the same bytes.
fn write_playlist(
    out: &mut Out,
    playlist: &IpodPlaylist,
    _library_id: u64,
    master_tracks: Option<&[IpodTrack]>,
    _podcast_tracks: Option<&[IpodTrack]>,
    _grouped: bool,
) -> Result<(), WriteError> {
    let indexed = master_tracks.filter(|tracks| !tracks.is_empty());
    let mut header = Header::new(b"mhyp", 0x6c);
    header
        .u32(
            0x0c,
            if indexed.is_some() {
                12
            } else if playlist.smart.is_some() {
                4
            } else {
                2
            },
        )
        .u32(0x10, u32_len(playlist.track_indices.len())?)
        .u8(0x14, u8::from(master_tracks.is_some()))
        .u64(0x1c, playlist.id)
        // One text record: the name.
        .u16(0x28, 1)
        // Sorted manually: in the order the entries are listed.
        .u32(0x2c, 1);
    // Sustain300e: la lista del juego Phase lleva la marca que pone iTunes (`+0x52 = 25`, docs/IPOD-GAMES.md §6).
    // El Classic la ignora y Phase la encuentra por el nombre exacto "Phase"; el nano 5G sí la lee.
    if master_tracks.is_none() && playlist.name == PHASE_PLAYLIST_NAME {
        header.u16(0x52, PHASE_PLAYLIST_KIND);
    }
    let record = out.open_record(&header.0);
    out.extend(&text_record(TITLE, &playlist.name)?);
    out.extend(&column_preferences());
    if let Some(smart) = &playlist.smart {
        out.extend(&smart_preferences(smart));
        out.extend(&smart_rules(smart)?);
    }
    if let Some(tracks) = indexed {
        let indexes = BrowseIndexes::new(tracks);
        for menu in Menu::ALL {
            let (positions, runs) = indexes.index(menu);
            out.extend(&browse_index(menu, &positions)?);
            out.extend(&jump_table(menu, &runs)?);
        }
    }
    for (position, &index) in playlist.track_indices.iter().enumerate() {
        let mut entry = Header::new(b"mhip", 0x4c);
        entry.u32(0x0c, 1).u32(0x18, track_id(index));
        let item = out.open_record(&entry.0);
        let mut place = Header::new(b"mhod", 0x18);
        place.u32(0x08, 44).u32(0x0c, PLAYLIST_ENTRY);
        let mut place = place.0;
        place.extend_from_slice(&u32_len(position)?.to_le_bytes());
        place.extend_from_slice(&[0u8; 16]);
        out.extend(&place);
        out.close_record(item)?;
    }
    out.close_record(record)
}

/// Sustain300e: diseño determinista de la lista especial de Podcasts para que los datasets 3 (agrupado)
/// y 2 (plano) compartan los mismos `row_id`, posiciones de episodio, orden por fecha y sellos.
struct PodcastGroup<'a> {
    name: &'a str,
    group_id: u32,
    group_pid: u64,
    episodes: Vec<(usize, u32)>,
}

struct PodcastPlaylistLayout<'a> {
    groups: Vec<PodcastGroup<'a>>,
    episode_count: usize,
    timestamp_mac: u32,
}

impl<'a> PodcastPlaylistLayout<'a> {
    fn build(
        playlist: &IpodPlaylist,
        tracks: &'a [IpodTrack],
        next_id: &mut u32,
    ) -> Result<Self, WriteError> {
        let mut by_show = std::collections::BTreeMap::<&'a str, Vec<(usize, usize)>>::new();
        let mut max_mac = 0u32;
        for (order, &index) in playlist.track_indices.iter().enumerate() {
            let Some(track) = tracks.get(index) else {
                continue;
            };
            let show = track
                .album
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("Podcast");
            by_show.entry(show).or_default().push((order, index));
            let published = track
                .podcast
                .as_ref()
                .and_then(|p| p.published_at)
                .or(track.date_added);
            max_mac = max_mac.max(mac_time(published));
        }
        let mut groups = Vec::with_capacity(by_show.len());
        let mut episode_count = 0usize;
        for (group_index, (name, mut members)) in by_show.into_iter().enumerate() {
            // Sustain300e: dentro de cada programa, del episodio más reciente al más antiguo (ADR-0152).
            members.sort_by(|&(ord_a, idx_a), &(ord_b, idx_b)| {
                let ts = |idx: usize| {
                    tracks[idx]
                        .podcast
                        .as_ref()
                        .and_then(|p| p.published_at)
                        .or(tracks[idx].date_added)
                        .unwrap_or(i64::MIN)
                };
                ts(idx_b).cmp(&ts(idx_a)).then_with(|| ord_a.cmp(&ord_b))
            });
            let group_id = *next_id;
            *next_id = next_id.checked_add(1).ok_or(WriteError::TooLarge)?;
            let mut episodes = Vec::with_capacity(members.len());
            for (_, index) in members {
                let row_id = *next_id;
                *next_id = next_id.checked_add(1).ok_or(WriteError::TooLarge)?;
                episodes.push((index, row_id));
                episode_count += 1;
            }
            groups.push(PodcastGroup {
                name,
                group_id,
                group_pid: podcast_group_pid(playlist.id, group_index, name),
                episodes,
            });
        }
        Ok(Self {
            groups,
            episode_count,
            timestamp_mac: if max_mac != 0 {
                max_mac
            } else {
                FALLBACK_PODCAST_MAC_TIME
            },
        })
    }
}

fn podcast_group_pid(playlist_id: u64, group_index: usize, name: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in playlist_id
        .to_le_bytes()
        .into_iter()
        .chain((group_index as u64).to_le_bytes())
        .chain(name.bytes())
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash.max(1)
}

fn write_podcast_playlist(
    out: &mut Out,
    playlist: &IpodPlaylist,
    library_id: u64,
    tracks: &[IpodTrack],
    layout: &PodcastPlaylistLayout<'_>,
    grouped: bool,
) -> Result<(), WriteError> {
    let mhip_count = if grouped {
        layout.groups.len() + layout.episode_count
    } else {
        layout.episode_count
    };
    let mut header = Header::new(b"mhyp", 0x6c);
    header
        .u32(0x0c, 3)
        .u32(0x10, u32_len(mhip_count)?)
        .u32(0x18, layout.timestamp_mac)
        .u64(0x1c, playlist.id)
        .u16(0x28, 1)
        .u16(0x2a, 1)
        .u32(0x2c, PODCAST_SORT_RELEASE_DATE)
        .u64(0x3c, library_id)
        .u64(0x44, playlist.id)
        .u16(0x52, PODCAST_PLAYLIST_KIND)
        .u32(0x58, layout.timestamp_mac);
    let record = out.open_record(&header.0);
    out.extend(&text_record(TITLE, &playlist.name)?);
    out.extend(&column_preferences());
    out.extend(&podcast_settings());

    if grouped {
        for group in &layout.groups {
            let mut header = Header::new(b"mhip", 0x4c);
            header
                .u32(0x0c, 1)
                .u8(0x10, 0)
                .u8(0x11, 1)
                .u16(0x12, 0x8001)
                .u32(0x14, group.group_id)
                .u32(0x18, 0)
                .u32(0x20, 0)
                .u64(0x24, group.group_pid);
            let item = out.open_record(&header.0);
            out.extend(&text_record(TITLE, group.name)?);
            out.close_record(item)?;

            for &(index, row_id) in &group.episodes {
                write_podcast_episode_mhip(out, index, &tracks[index], row_id, group.group_id)?;
            }
        }
    } else {
        for group in &layout.groups {
            for &(index, row_id) in &group.episodes {
                write_podcast_episode_mhip(out, index, &tracks[index], row_id, 0)?;
            }
        }
    }
    out.close_record(record)
}

fn write_podcast_episode_mhip(
    out: &mut Out,
    index: usize,
    track: &IpodTrack,
    row_id: u32,
    group_id_ref: u32,
) -> Result<(), WriteError> {
    let mut header = Header::new(b"mhip", 0x4c);
    header
        .u32(0x0c, 1)
        .u32(0x14, row_id)
        .u32(0x18, track_id(index))
        .u32(0x20, group_id_ref)
        .u64(0x2c, track.dbid);
    let item = out.open_record(&header.0);
    let mut place = Header::new(b"mhod", 0x18);
    place.u32(0x08, 44).u32(0x0c, PLAYLIST_ENTRY);
    let mut place = place.0;
    place.extend_from_slice(&row_id.to_le_bytes());
    place.extend_from_slice(&[0u8; 16]);
    out.extend(&place);
    out.close_record(item)
}

/// Sustain300e: MHOD 102 de ajustes de la lista especial de Podcasts (332 bytes de cuerpo,
/// idéntico a las capturas de Finder/iTunes documentadas en iOpenPod `settings_mhod.py`).
fn podcast_settings() -> Vec<u8> {
    let mut header = Header::new(b"mhod", 0x18);
    header.u32(0x08, 0x18 + 332).u32(0x0c, PLAYLIST_SETTINGS);
    let mut body = vec![0u8; 332];
    for (offset, value) in [(0usize, 1u32), (8, 1), (76, 4), (140, 120)] {
        body[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    let mut record = header.0;
    record.extend_from_slice(&body);
    record
}

/// MHOD 50 (`Itdb_SPLPref`), byte a byte como lo escribe libgpod. Sin límite
/// lleva los valores por omisión de libgpod (2 horas, al azar).
fn smart_preferences(smart: &SmartRules) -> Vec<u8> {
    let mut header = Header::new(b"mhod", 0x18);
    header.u32(0x08, 0x60).u32(0x0c, 50);
    let mut record = header.0;
    let (check_limits, limit_type, sort, value) = match smart.limit {
        Some(limit) => (1u8, 3u8, limit.sort, limit.songs),
        None => (0, 4, 0x02, 2),
    };
    record.extend_from_slice(&[
        u8::from(smart.live),
        u8::from(!smart.rules.is_empty()),
        check_limits,
        limit_type,
        (sort & 0xff) as u8,
        0,
        0,
        0,
    ]);
    record.extend_from_slice(&value.to_le_bytes());
    // Sustain300e: "Solo canciones marcadas" (+0x24) y orden inverso (+0x25).
    record.push(u8::from(smart.checked_only));
    record.push(u8::from(sort & 0x8000_0000 != 0));
    record.resize(0x60, 0);
    record
}

/// MHOD 51 (`Itdb_SPLRules`): la lista `SLst`, en big-endian como la escribe
/// libgpod.
fn smart_rules(smart: &SmartRules) -> Result<Vec<u8>, WriteError> {
    let mut body = Vec::new();
    body.extend_from_slice(b"SLst");
    body.extend_from_slice(&0u32.to_be_bytes());
    body.extend_from_slice(&u32_len(smart.rules.len())?.to_be_bytes());
    body.extend_from_slice(&u32::from(smart.match_any).to_be_bytes());
    body.resize(136, 0);
    for rule in &smart.rules {
        body.extend_from_slice(&rule.field.to_be_bytes());
        body.extend_from_slice(&rule.action.to_be_bytes());
        body.extend_from_slice(&[0u8; 44]);
        match &rule.value {
            SmartValue::Text(text) => {
                let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
                body.extend_from_slice(&u32_len(utf16.len())?.to_be_bytes());
                body.extend_from_slice(&utf16);
            }
            SmartValue::Number {
                from,
                date,
                units,
                to_date,
            } => {
                body.extend_from_slice(&0x44u32.to_be_bytes());
                body.extend_from_slice(&from.to_be_bytes());
                body.extend_from_slice(&date.to_be_bytes());
                body.extend_from_slice(&units.to_be_bytes());
                body.extend_from_slice(&from.to_be_bytes());
                body.extend_from_slice(&to_date.to_be_bytes());
                body.extend_from_slice(&1u64.to_be_bytes());
                body.extend_from_slice(&[0u8; 20]);
            }
        }
    }
    let mut header = Header::new(b"mhod", 0x18);
    header.u32(0x08, u32_len(0x18 + body.len())?).u32(0x0c, 51);
    let mut record = header.0;
    record.extend_from_slice(&body);
    Ok(record)
}

/// The column-preferences record every playlist carries, as libgpod writes
/// it: without one, iTunes shows the playlist empty.
fn column_preferences() -> Vec<u8> {
    const BODY: [u32; 42] = [
        0, 0, 0, 0, 0x01_0084, 0x05, 0x09, 0x03, 0x12_0001, 0, 0, 0, 0xc8_0002, 0, 0, 0, 0x3c_000d,
        0, 0, 0, 0x7d_0004, 0, 0, 0, 0x7d_0003, 0, 0, 0, 0x64_0008, 0, 0, 0, 0x64_0017, 0x01, 0, 0,
        0x50_0014, 0x01, 0, 0, 0x7d_0015, 0x01,
    ];
    let mut header = Header::new(b"mhod", 0x18);
    header.u32(0x08, 0x288).u32(0x0c, PLAYLIST_ENTRY);
    let mut record = header.0;
    for word in BODY {
        record.extend_from_slice(&word.to_le_bytes());
    }
    record.resize(0x288, 0);
    record
}

fn browse_index(menu: Menu, positions: &[u32]) -> Result<Vec<u8>, WriteError> {
    let count = u32_len(positions.len())?;
    let mut header = Header::new(b"mhod", 0x18);
    header
        .u32(
            0x08,
            count
                .checked_mul(4)
                .and_then(|bytes| bytes.checked_add(72))
                .ok_or(WriteError::TooLarge)?,
        )
        .u32(0x0c, BROWSE_INDEX);
    let mut record = header.0;
    record.extend_from_slice(&menu.code().to_le_bytes());
    record.extend_from_slice(&count.to_le_bytes());
    record.extend_from_slice(&[0u8; 40]);
    for position in positions {
        record.extend_from_slice(&position.to_le_bytes());
    }
    Ok(record)
}

fn jump_table(menu: Menu, runs: &[crate::sort::JumpRun]) -> Result<Vec<u8>, WriteError> {
    let count = u32_len(runs.len())?;
    let mut header = Header::new(b"mhod", 0x18);
    header
        .u32(
            0x08,
            count
                .checked_mul(12)
                .and_then(|bytes| bytes.checked_add(40))
                .ok_or(WriteError::TooLarge)?,
        )
        .u32(0x0c, JUMP_TABLE);
    let mut record = header.0;
    record.extend_from_slice(&menu.code().to_le_bytes());
    record.extend_from_slice(&count.to_le_bytes());
    record.extend_from_slice(&[0u8; 8]);
    for run in runs {
        record.extend_from_slice(&run.letter.to_le_bytes());
        record.extend_from_slice(&[0u8; 2]);
        record.extend_from_slice(&run.start.to_le_bytes());
        record.extend_from_slice(&run.count.to_le_bytes());
    }
    Ok(record)
}

fn write_empty_track_list(out: &mut Out, kind: u32) -> Result<(), WriteError> {
    let dataset = open_dataset(out, kind);
    out.extend(&list_header(b"mhlt", 0)?);
    out.close_record(dataset)
}

fn write_empty_playlist_list(out: &mut Out) -> Result<(), WriteError> {
    let dataset = open_dataset(out, 5);
    out.extend(&list_header(b"mhlp", 0)?);
    out.close_record(dataset)
}

// ---------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------

/// How many tracks the catalogue `bytes` lists, or `None` when they are not
/// a catalogue this reader can follow — which callers must treat as "not
/// empty". The input is untrusted: every offset is bounds-checked.
pub fn track_count(bytes: &[u8]) -> Option<u32> {
    let root = Record::at(bytes, 0, b"mhbd")?;
    let children = read_u32(bytes, 0x14)?;
    let mut offset = root.header_length;
    for _ in 0..children {
        let dataset = Record::at(bytes, offset, b"mhsd")?;
        if dataset.total_length < dataset.header_length
            || offset + dataset.total_length > root.total_length
        {
            return None;
        }
        if read_u32(bytes, offset + 0x0c)? == 1 {
            let list = offset + dataset.header_length;
            if bytes.get(list..list + 4)? != b"mhlt" {
                return None;
            }
            return read_u32(bytes, list + 8);
        }
        offset += dataset.total_length;
    }
    None
}

/// Sustain300e: lo que el firmware anotó en `Play Counts` para una pista desde
/// la última sincronización. Las horas vienen como "hora Mac" **local** del
/// iPod (segundos desde 1904 en su zona horaria), como las guarda el firmware.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DevicePlays {
    /// El id persistente de la pista (`dbid` del `mhit`).
    pub dbid: u64,
    /// Reproducciones nuevas desde la última sincronización.
    pub plays: u32,
    pub last_played_mac_local: u32,
    /// Estrellas actuales (0–5); `None` cuando la entrada no las trae.
    pub rating_stars: Option<u8>,
    /// Saltos nuevos desde la última sincronización.
    pub skips: u32,
    pub last_skipped_mac_local: u32,
}

/// Empareja `Play Counts` con el catálogo al que se refiere: la entrada N es
/// la N-ésima pista del catálogo (como lo lee libgpod). `None` cuando alguno
/// de los dos no se puede seguir o no corresponden (distinto número de
/// pistas). Entrada no confiable: todo se comprueba.
pub fn read_play_counts(itunesdb: &[u8], play_counts: &[u8]) -> Option<Vec<DevicePlays>> {
    let dbids = track_dbids(itunesdb)?;
    // `mhdp` guarda en +8 el largo de cada entrada, no el total: no es un
    // `Record` como los del catálogo.
    if play_counts.get(..4)? != b"mhdp" {
        return None;
    }
    let header_length = usize::try_from(read_u32(play_counts, 4)?).ok()?;
    let entry_length = usize::try_from(read_u32(play_counts, 8)?).ok()?;
    let entries = usize::try_from(read_u32(play_counts, 12)?).ok()?;
    if entry_length < 0x0c || entries != dbids.len() {
        return None;
    }
    let mut out = Vec::with_capacity(entries);
    for (index, dbid) in dbids.into_iter().enumerate() {
        let at = header_length.checked_add(index.checked_mul(entry_length)?)?;
        if at.checked_add(entry_length)? > play_counts.len() {
            return None;
        }
        let word = |offset: usize| {
            (offset + 4 <= entry_length)
                .then(|| read_u32(play_counts, at + offset))
                .flatten()
        };
        out.push(DevicePlays {
            dbid,
            plays: word(0)?,
            last_played_mac_local: word(4)?,
            rating_stars: word(0x0c).map(|rating| u8::try_from((rating / 20).min(5)).unwrap_or(5)),
            skips: word(0x14).unwrap_or(0),
            last_skipped_mac_local: word(0x18).unwrap_or(0),
        });
    }
    Some(out)
}

/// Los `dbid` de las pistas del catálogo, en su orden.
fn track_dbids(bytes: &[u8]) -> Option<Vec<u64>> {
    let root = Record::at(bytes, 0, b"mhbd")?;
    let children = read_u32(bytes, 0x14)?;
    let mut offset = root.header_length;
    for _ in 0..children {
        let dataset = Record::at(bytes, offset, b"mhsd")?;
        if read_u32(bytes, offset + 0x0c)? == 1 {
            let list = offset + dataset.header_length;
            if bytes.get(list..list + 4)? != b"mhlt" {
                return None;
            }
            let count = read_u32(bytes, list + 8)?;
            let mut at = list + usize::try_from(read_u32(bytes, list + 4)?).ok()?;
            let end = offset + dataset.total_length;
            let mut dbids = Vec::new();
            for _ in 0..count {
                let track = Record::at(bytes, at, b"mhit")?;
                if track.header_length < 0x78 || at + track.total_length > end {
                    return None;
                }
                let word = bytes.get(at + 0x70..at + 0x78)?;
                dbids.push(u64::from_le_bytes(word.try_into().ok()?));
                at += track.total_length;
            }
            return Some(dbids);
        }
        offset += dataset.total_length;
    }
    None
}

struct Record {
    header_length: usize,
    total_length: usize,
}

impl Record {
    fn at(bytes: &[u8], offset: usize, tag: &[u8; 4]) -> Option<Self> {
        if bytes.get(offset..offset.checked_add(4)?)? != tag {
            return None;
        }
        let header_length = usize::try_from(read_u32(bytes, offset + 4)?).ok()?;
        let total_length = usize::try_from(read_u32(bytes, offset + 8)?).ok()?;
        if header_length < 12
            || total_length < header_length
            || offset.checked_add(total_length)? > bytes.len()
        {
            return None;
        }
        Some(Self {
            header_length,
            total_length,
        })
    }
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let word = bytes.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_le_bytes(word.try_into().ok()?))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let word = bytes.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes(word.try_into().ok()?))
}

fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    let word = bytes.get(offset..offset.checked_add(8)?)?;
    Some(u64::from_le_bytes(word.try_into().ok()?))
}

/// Sustain300e: categoría de medio de una pista leída del catálogo real del iPod.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceMediaKind {
    Music,
    Podcast,
    Video,
    Audiobook,
}

/// Sustain300e: pista leída directamente del catálogo real del iPod (`iTunesDB` / `iTunesCDB`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeviceTrack {
    /// Identificador interno de la pista dentro del catálogo (`mhit +0x10`).
    pub track_id: u32,
    /// Identificador persistente (`dbid`, `mhit +0x70`).
    pub dbid: u64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub path: String,
    pub duration_ms: u32,
    pub size_bytes: u32,
    pub bitrate_kbps: Option<u32>,
    pub year: Option<i32>,
    pub track_number: Option<u32>,
    pub rating_stars: u8,
    pub plays: u32,
    pub skips: u32,
    pub media_kind: DeviceMediaKind,
}

/// Sustain300e: lista de reproducción o Mezcla Genius leída del catálogo real del iPod.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DevicePlaylist {
    pub id: u64,
    pub name: String,
    pub description: String,
    pub is_genius_mix: bool,
    pub is_podcast_list: bool,
    pub track_ids: Vec<u32>,
}

/// Sustain300e: contenido real leído del catálogo del iPod.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DeviceContents {
    pub tracks: Vec<DeviceTrack>,
    pub playlists: Vec<DevicePlaylist>,
    pub genius_mixes: Vec<DevicePlaylist>,
}

/// Sustain300e: lee las pistas, listas y Mezclas Genius de un `iTunesDB` o `iTunesCDB`.
/// Entrada no confiable: todos los desplazamientos se comprueban contra el tamaño del buffer.
pub fn read_contents(bytes: &[u8]) -> Option<DeviceContents> {
    let root = Record::at(bytes, 0, b"mhbd")?;
    let children = read_u32(bytes, 0x14)?;

    // Si es un `iTunesCDB` (nano 5G/6G/7G), el cuerpo tras el encabezado `mhbd` está comprimido con zlib.
    let decompressed: Vec<u8>;
    let (body, mut offset, body_end) =
        if bytes.get(root.header_length..root.header_length + 4) == Some(b"mhsd") {
            (bytes, root.header_length, root.total_length)
        } else {
            use std::io::Read;
            let compressed = bytes.get(root.header_length..root.total_length)?;
            let mut decoder = flate2::read::ZlibDecoder::new(compressed);
            let mut out = Vec::new();
            decoder.read_to_end(&mut out).ok()?;
            decompressed = out;
            (decompressed.as_slice(), 0, decompressed.len())
        };

    let mut contents = DeviceContents::default();
    let mut parsed_playlists = false;

    for _ in 0..children {
        if offset >= body_end {
            break;
        }
        let dataset = Record::at(body, offset, b"mhsd")?;
        if offset.checked_add(dataset.total_length)? > body_end {
            return None;
        }
        let kind = read_u32(body, offset + 0x0c)?;
        let data_start = offset + dataset.header_length;
        let data_end = offset + dataset.total_length;

        match kind {
            1 => {
                parse_track_list(body, data_start, data_end, &mut contents.tracks)?;
            }
            2 if !parsed_playlists => {
                parse_playlist_list(
                    body,
                    data_start,
                    data_end,
                    &mut contents.playlists,
                    &mut contents.genius_mixes,
                )?;
                parsed_playlists = true;
            }
            _ => {}
        }
        offset += dataset.total_length;
    }

    Some(contents)
}

fn parse_track_list(
    bytes: &[u8],
    list_offset: usize,
    end: usize,
    out: &mut Vec<DeviceTrack>,
) -> Option<()> {
    if bytes.get(list_offset..list_offset.checked_add(4)?)? != b"mhlt" {
        return None;
    }
    let header_len = usize::try_from(read_u32(bytes, list_offset + 4)?).ok()?;
    let count = usize::try_from(read_u32(bytes, list_offset + 8)?).ok()?;
    let mut at = list_offset.checked_add(header_len)?;
    out.reserve(count.min(4096));

    for _ in 0..count {
        let track = Record::at(bytes, at, b"mhit")?;
        let track_end = at.checked_add(track.total_length)?;
        if track_end > end {
            return None;
        }
        let mhod_count = read_u32(bytes, at + 0x0c).unwrap_or(0);
        let track_id = read_u32(bytes, at + 0x10).unwrap_or(0);
        let rating_raw = bytes.get(at + 0x1f).copied().unwrap_or(0);
        let rating_stars = (rating_raw / RATING_PER_STAR).min(5);
        let size_bytes = read_u32(bytes, at + 0x24).unwrap_or(0);
        let duration_ms = read_u32(bytes, at + 0x28).unwrap_or(0);
        let track_number = read_u32(bytes, at + 0x2c).filter(|&n| n != 0);
        let year = read_u32(bytes, at + 0x34)
            .filter(|&y| y != 0)
            .and_then(|y| i32::try_from(y).ok());
        let bitrate_kbps = read_u32(bytes, at + 0x38).filter(|&b| b != 0);
        let plays = read_u32(bytes, at + 0x50).unwrap_or(0);
        let dbid = if track.header_length >= 0x78 {
            read_u64(bytes, at + 0x70).unwrap_or(0)
        } else {
            0
        };
        let skips = if track.header_length >= 0xa0 {
            read_u32(bytes, at + 0x9c).unwrap_or(0)
        } else {
            0
        };
        let movie_flag = if track.header_length >= 0xb5 {
            bytes.get(at + 0xb4).copied().unwrap_or(0)
        } else {
            0
        };
        let media_type = if track.header_length >= 0xd4 {
            read_u32(bytes, at + 0xd0).unwrap_or(0)
        } else {
            0
        };

        let media_kind = if (media_type & MEDIA_PODCAST) != 0 {
            DeviceMediaKind::Podcast
        } else if (media_type & MEDIA_AUDIOBOOK) != 0 {
            DeviceMediaKind::Audiobook
        } else if (media_type & (MEDIA_MOVIE | MEDIA_MUSIC_VIDEO | MEDIA_TV_SHOW)) != 0
            || movie_flag != 0
        {
            DeviceMediaKind::Video
        } else {
            DeviceMediaKind::Music
        };

        let mut title = String::new();
        let mut artist = String::new();
        let mut album = String::new();
        let mut genre = String::new();
        let mut path = String::new();

        let mut child_at = at + track.header_length;
        for _ in 0..mhod_count {
            if child_at >= track_end {
                break;
            }
            let Some(mhod) = Record::at(bytes, child_at, b"mhod") else {
                break;
            };
            let mhod_end = child_at.checked_add(mhod.total_length)?;
            if mhod_end > track_end {
                break;
            }
            if let Some((kind, text)) = parse_mhod_text(bytes, child_at, &mhod) {
                match kind {
                    TITLE => title = text,
                    PATH => path = text,
                    ALBUM => album = text,
                    ARTIST => artist = text,
                    GENRE => genre = text,
                    _ => {}
                }
            }
            child_at = mhod_end;
        }

        out.push(DeviceTrack {
            track_id,
            dbid,
            title,
            artist,
            album,
            genre,
            path,
            duration_ms,
            size_bytes,
            bitrate_kbps,
            year,
            track_number,
            rating_stars,
            plays,
            skips,
            media_kind,
        });

        at = track_end;
    }

    Some(())
}

fn parse_playlist_list(
    bytes: &[u8],
    list_offset: usize,
    end: usize,
    playlists: &mut Vec<DevicePlaylist>,
    genius_mixes: &mut Vec<DevicePlaylist>,
) -> Option<()> {
    if bytes.get(list_offset..list_offset.checked_add(4)?)? != b"mhlp" {
        return None;
    }
    let header_len = usize::try_from(read_u32(bytes, list_offset + 4)?).ok()?;
    let count = usize::try_from(read_u32(bytes, list_offset + 8)?).ok()?;
    let mut at = list_offset.checked_add(header_len)?;

    for _ in 0..count {
        let mhyp = Record::at(bytes, at, b"mhyp")?;
        let mhyp_end = at.checked_add(mhyp.total_length)?;
        if mhyp_end > end {
            return None;
        }
        let mhod_count = read_u32(bytes, at + 0x0c).unwrap_or(0);
        let mhip_count = read_u32(bytes, at + 0x10).unwrap_or(0);
        let is_master = bytes.get(at + 0x14).copied().unwrap_or(0) != 0;
        let id = if mhyp.header_length >= 0x24 {
            read_u64(bytes, at + 0x1c).unwrap_or(0)
        } else {
            0
        };
        let is_podcast_list = if mhyp.header_length >= 0x2c {
            read_u16(bytes, at + 0x2a).unwrap_or(0) != 0
        } else {
            false
        };
        let distinguished_kind = if mhyp.header_length >= 0x54 {
            read_u16(bytes, at + 0x52).unwrap_or(0)
        } else {
            0
        };

        if !is_master {
            let mut name = String::new();
            let mut description = String::new();
            let mut child_at = at + mhyp.header_length;

            for _ in 0..mhod_count {
                if child_at >= mhyp_end {
                    break;
                }
                let Some(mhod) = Record::at(bytes, child_at, b"mhod") else {
                    break;
                };
                let mhod_end = child_at.checked_add(mhod.total_length)?;
                if mhod_end > mhyp_end {
                    break;
                }
                if let Some((kind, text)) = parse_mhod_text(bytes, child_at, &mhod) {
                    match kind {
                        TITLE => name = text,
                        PATH => description = text,
                        _ => {}
                    }
                }
                child_at = mhod_end;
            }

            let mut track_ids =
                Vec::with_capacity(usize::try_from(mhip_count).unwrap_or(0).min(4096));
            for _ in 0..mhip_count {
                if child_at >= mhyp_end {
                    break;
                }
                let Some(mhip) = Record::at(bytes, child_at, b"mhip") else {
                    break;
                };
                let mhip_end = child_at.checked_add(mhip.total_length)?;
                if mhip_end > mhyp_end {
                    break;
                }
                if mhip.header_length >= 0x1c
                    && let Some(tid) = read_u32(bytes, child_at + 0x18)
                {
                    track_ids.push(tid);
                }
                child_at = mhip_end;
            }

            let is_genius_mix = distinguished_kind == GENIUS_MIX_KIND;
            let entry = DevicePlaylist {
                id,
                name,
                description,
                is_genius_mix,
                is_podcast_list,
                track_ids,
            };
            if is_genius_mix {
                genius_mixes.push(entry);
            } else if !is_podcast_list {
                playlists.push(entry);
            }
        }

        at = mhyp_end;
    }

    Some(())
}

fn parse_mhod_text(bytes: &[u8], offset: usize, mhod: &Record) -> Option<(u32, String)> {
    let kind = read_u32(bytes, offset + 0x0c)?;
    // Solo los tipos de texto estándar (1..=14, 18..=25, 27..=31) llevan el encabezado de cadena de 16 bytes.
    if !matches!(kind, TITLE | PATH | ALBUM | ARTIST | GENRE) {
        return None;
    }
    let body = offset + mhod.header_length;
    let body_end = offset + mhod.total_length;
    if body.checked_add(16)? > body_end {
        return None;
    }
    let encoding = read_u32(bytes, body)?;
    let byte_len = usize::try_from(read_u32(bytes, body + 4)?).ok()?;
    let text_start = body + 16;
    let text_end = text_start.checked_add(byte_len)?;
    if text_end > body_end {
        return None;
    }
    let raw = &bytes[text_start..text_end];
    let text = if encoding == 2 {
        String::from_utf8_lossy(raw).into_owned()
    } else {
        let units: Vec<u16> = raw
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    };
    Some((kind, text))
}

#[cfg(test)]
mod tests;
