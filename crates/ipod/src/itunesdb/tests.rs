// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! The writer's output is walked record by record: every length nests,
//! every count matches what follows, and every cross-reference resolves.

use std::collections::HashSet;

use super::{WriteError, device_path, text_record, track_count, write};
use crate::hash58::FirewireGuid;
use crate::model::{FileType, IpodLibrary, IpodPlaylist, IpodTrack};
use crate::profile::{Checksum, Family, Profile};

fn track(dbid: u64, title: &str, artist: &str, album: &str) -> IpodTrack {
    IpodTrack {
        lyrics: None,
        options: Default::default(),
        podcast: None,
        dbid,
        location: format!("iPod_Control/Music/F{:02}/S{dbid}.mp3", dbid % 50),
        file_type: FileType::Mp3,
        title: Some(title.to_owned()),
        artist: Some(artist.to_owned()),
        album: Some(album.to_owned()),
        album_artist: None,
        genre: Some("Electronic".to_owned()),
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
        track_total: Some(10),
        disc_number: None,
        disc_total: None,
        year: Some(1997),
        duration_ms: 240_000,
        size_bytes: 9_600_000,
        bitrate_kbps: Some(320),
        sample_rate_hz: 44_100,
        date_added: Some(1_700_000_000),
        play_count: 0,
        skip_count: 0,
        last_played: None,
        last_skipped: None,
        sound_check: 0,
        cover: None,
        genius_id: 0,
    }
}

fn library() -> IpodLibrary {
    IpodLibrary {
        genius_mixes: Vec::new(),
        name: "Julien's iPod".to_owned(),
        library_id: 0x5355_5354_4149_4e00,
        master_playlist_id: 1,
        genius: None,
        tracks: vec![
            track(10, "Teardrop", "Massive Attack", "Mezzanine"),
            track(11, "Angel", "Massive Attack", "Mezzanine"),
            track(12, "Joga", "Björk", "Homogenic"),
            track(13, "Sexy Boy", "Air", "Moon Safari"),
        ],
        playlists: vec![
            IpodPlaylist {
                id: 2,
                name: "Night drive".to_owned(),
                // A track twice: playlists keep duplicates.
                track_indices: vec![2, 0, 2],
                smart: None,
            },
            IpodPlaylist {
                id: 3,
                name: "Empty".to_owned(),
                track_indices: Vec::new(),
                smart: None,
            },
        ],
    }
}

fn unsigned() -> Profile {
    Family::Mini2.profile()
}

fn signed() -> Profile {
    Family::Classic2.profile()
}

fn guid() -> FirewireGuid {
    FirewireGuid::parse("000A27001C0FFEE5").expect("valid GUID")
}

#[test]
fn lyrics_flag_matches_the_exported_lyrics() {
    for lyrics in [None, Some(""), Some("Primera\nSegunda")] {
        let mut library = library();
        library.tracks[0].lyrics = lyrics.map(str::to_owned);
        let bytes = write(&library, unsigned(), None).expect("dato de prueba");
        let mhit = bytes
            .windows(4)
            .position(|bytes| bytes == b"mhit")
            .expect("dato de prueba");
        assert_eq!(
            bytes[mhit + 0xb0],
            u8::from(lyrics.is_some_and(|text| !text.is_empty()))
        );
    }
}

#[test]
fn podcast_fields_and_firmware_playlist_flag() {
    let mut library = library();
    library.tracks[0].podcast = Some(crate::PodcastInfo {
        media_url: "https://example.org/episode.mp3".into(),
        feed_url: "https://example.org/rss".into(),
        guid: "episode".into(),
        bookmark_ms: 123_000,
        listened: false,
        published_at: None,
    });
    library.playlists = vec![IpodPlaylist {
        id: 8,
        name: "Podcasts".into(),
        track_indices: vec![0],
        smart: None,
    }];
    let bytes = write(&library, signed(), Some(guid())).expect("catálogo");
    let mhit = bytes
        .windows(4)
        .position(|value| value == b"mhit")
        .expect("pista");
    assert_eq!(u32_at(&bytes, mhit + 0xd0), 4);
    assert_eq!(u32_at(&bytes, mhit + 0x6c), 123_000);
    assert_eq!(&bytes[mhit + 0xa5..mhit + 0xa7], &[1, 1]);
    assert_eq!(bytes[mhit + 0xb2], 2);
    let lists: Vec<_> = bytes
        .windows(4)
        .enumerate()
        .filter_map(|(index, value)| (value == b"mhyp").then_some(index))
        .collect();
    assert!(lists.iter().any(|index| bytes[index + 0x2a] == 1));
    assert!(
        bytes
            .windows(23)
            .any(|value| value == b"https://example.org/rss")
    );
}

// Sustain300e: el video conserva todas las marcas del podcast de audio.
#[test]
fn video_podcast_media_kind_and_flags() {
    let mut library = library();
    library.tracks[0].file_type = FileType::Mpeg4Video;
    library.tracks[0].podcast = Some(crate::PodcastInfo {
        media_url: "https://example.org/episode.mp4".into(),
        feed_url: "https://example.org/rss".into(),
        guid: "video".into(),
        bookmark_ms: 123_000,
        listened: false,
        published_at: None,
    });
    let bytes = write(&library, signed(), Some(guid())).expect("catálogo");
    let mhit = bytes
        .windows(4)
        .position(|value| value == b"mhit")
        .expect("pista");
    assert_eq!(u32_at(&bytes, mhit + 0xd0), 6);
    assert_eq!(u32_at(&bytes, mhit + 0x6c), 123_000);
    assert_eq!(&bytes[mhit + 0xa5..mhit + 0xa8], &[1, 1, 1]);
    assert_eq!(bytes[mhit + 0xb2], 2);
    assert_eq!(bytes[mhit + 0xb4], 1);
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("four bytes"))
}

/// A record found while walking the tree.
struct Found {
    offset: usize,
    header_length: usize,
    total_length: usize,
}

/// The record at `offset`, which must carry `tag` and fit in `end`.
fn record(bytes: &[u8], offset: usize, tag: &[u8; 4], end: usize) -> Found {
    assert_eq!(&bytes[offset..offset + 4], tag, "tag at {offset:#x}");
    let header_length = u32_at(bytes, offset + 4) as usize;
    let total_length = u32_at(bytes, offset + 8) as usize;
    assert!(total_length >= header_length, "{tag:?} at {offset:#x}");
    assert!(
        offset + total_length <= end,
        "{tag:?} at {offset:#x} overruns"
    );
    Found {
        offset,
        header_length,
        total_length,
    }
}

/// The children of a container record, which must exactly fill it.
fn text_records(bytes: &[u8], parent: &Found, first: usize, count: u32) -> Vec<(u32, Vec<u8>)> {
    let end = parent.offset + parent.total_length;
    let mut offset = first;
    let mut children = Vec::new();
    for _ in 0..count {
        let child = record(bytes, offset, b"mhod", end);
        children.push((
            u32_at(bytes, offset + 12),
            bytes[offset..offset + child.total_length].to_vec(),
        ));
        offset += child.total_length;
    }
    children
}

struct Walked {
    dataset_kinds: Vec<u32>,
    track_ids: Vec<u32>,
    /// The playlists of each playlist dataset.
    playlists: Vec<Vec<WalkedPlaylist>>,
    album_count: u32,
    artist_count: u32,
}

struct WalkedPlaylist {
    master: bool,
    entries: Vec<u32>,
    indexes: Vec<WalkedIndex>,
}

/// A browse index and its jump table: the sort code, the positions, and
/// the runs as (letter, start, count).
struct WalkedIndex {
    sort: u32,
    positions: Vec<u32>,
    runs: Vec<(u16, u32, u32)>,
}

fn walk(bytes: &[u8]) -> Walked {
    let root = record(bytes, 0, b"mhbd", bytes.len());
    assert_eq!(root.header_length, 0xf4);
    assert_eq!(root.total_length, bytes.len());
    let mut walked = Walked {
        dataset_kinds: Vec::new(),
        track_ids: Vec::new(),
        playlists: Vec::new(),
        album_count: 0,
        artist_count: 0,
    };
    let mut offset = root.header_length;
    for _ in 0..u32_at(bytes, 0x14) {
        let dataset = record(bytes, offset, b"mhsd", bytes.len());
        assert_eq!(dataset.header_length, 0x60);
        let kind = u32_at(bytes, offset + 12);
        walked.dataset_kinds.push(kind);
        let end = offset + dataset.total_length;
        let list = offset + dataset.header_length;
        let count = u32_at(bytes, list + 8);
        let mut child = list + 0x5c;
        match kind {
            1 | 6 | 10 => {
                assert_eq!(&bytes[list..list + 4], b"mhlt");
                for _ in 0..count {
                    let track = record(bytes, child, b"mhit", end);
                    assert_eq!(track.header_length, 0x248);
                    walked.track_ids.push(u32_at(bytes, child + 0x10));
                    let texts = text_records(
                        bytes,
                        &track,
                        child + track.header_length,
                        u32_at(bytes, child + 12),
                    );
                    let used: usize = texts.iter().map(|(_, record)| record.len()).sum();
                    assert_eq!(track.header_length + used, track.total_length);
                    child += track.total_length;
                }
            }
            2 | 3 | 5 => {
                assert_eq!(&bytes[list..list + 4], b"mhlp");
                let mut playlists = Vec::new();
                for _ in 0..count {
                    let playlist = record(bytes, child, b"mhyp", end);
                    assert_eq!(playlist.header_length, 0x6c);
                    assert_eq!(u32_at(bytes, child + 0x2c), 1, "sorted manually");
                    let records = text_records(
                        bytes,
                        &playlist,
                        child + playlist.header_length,
                        u32_at(bytes, child + 12),
                    );
                    let mut indexes = Vec::new();
                    for pair in records.chunks(2).skip(1) {
                        let (index, positions) = (&pair[0].1, u32_at(&pair[0].1, 28));
                        assert_eq!(pair[0].0, 52);
                        assert_eq!(pair[1].0, 53);
                        let sort = u32_at(index, 24);
                        let positions: Vec<u32> = (0..positions as usize)
                            .map(|entry| u32_at(index, 72 + 4 * entry))
                            .collect();
                        let jump = &pair[1].1;
                        assert_eq!(u32_at(jump, 24), sort);
                        let runs = (0..u32_at(jump, 28) as usize)
                            .map(|run| {
                                let at = 40 + 12 * run;
                                (
                                    u16::from_le_bytes([jump[at], jump[at + 1]]),
                                    u32_at(jump, at + 4),
                                    u32_at(jump, at + 8),
                                )
                            })
                            .collect();
                        indexes.push(WalkedIndex {
                            sort,
                            positions,
                            runs,
                        });
                    }
                    let mut entry = child
                        + playlist.header_length
                        + records
                            .iter()
                            .map(|(_, record)| record.len())
                            .sum::<usize>();
                    let mut entries = Vec::new();
                    for position in 0..u32_at(bytes, child + 0x10) {
                        let item = record(bytes, entry, b"mhip", end);
                        entries.push(u32_at(bytes, entry + 0x18));
                        let place = text_records(bytes, &item, entry + item.header_length, 1);
                        assert_eq!(place[0].0, 100);
                        assert_eq!(u32_at(&place[0].1, 24), position);
                        entry += item.total_length;
                    }
                    assert_eq!(entry, child + playlist.total_length);
                    playlists.push(WalkedPlaylist {
                        master: bytes[child + 0x14] == 1,
                        entries,
                        indexes,
                    });
                    child += playlist.total_length;
                }
                walked.playlists.push(playlists);
            }
            4 => {
                assert_eq!(&bytes[list..list + 4], b"mhla");
                walked.album_count = count;
                for _ in 0..count {
                    let album = record(bytes, child, b"mhia", end);
                    child += album.total_length;
                }
            }
            8 => {
                assert_eq!(&bytes[list..list + 4], b"mhli");
                walked.artist_count = count;
                for _ in 0..count {
                    let artist = record(bytes, child, b"mhii", end);
                    child += artist.total_length;
                }
            }
            other => unreachable!("the writer emits no dataset {other}"),
        }
        assert_eq!(child, end, "dataset {kind} is exactly filled");
        offset = end;
    }
    assert_eq!(offset, bytes.len());
    walked
}

#[test]
fn the_catalogue_is_a_well_formed_tree_in_libgpods_dataset_order() {
    let library = library();
    let bytes = write(&library, unsigned(), None).expect("writes");
    let walked = walk(&bytes);
    assert_eq!(walked.dataset_kinds, vec![1, 3, 2, 4, 8, 6, 10, 5]);
    assert_eq!(walked.track_ids, vec![52, 53, 54, 55]);
    // Three albums (Mezzanine counted once), three artists.
    assert_eq!(walked.album_count, 3);
    assert_eq!(walked.artist_count, 3);
}

#[test]
fn both_playlist_datasets_list_the_master_first_then_the_playlists_in_order() {
    let bytes = write(&library(), unsigned(), None).expect("writes");
    let walked = walk(&bytes);
    // Datasets 3 and 2 carry the playlists; dataset 5 none.
    assert_eq!(walked.playlists.len(), 3);
    assert!(walked.playlists[2].is_empty());
    for playlists in &walked.playlists[..2] {
        assert_eq!(playlists.len(), 3);
        assert!(playlists[0].master);
        assert_eq!(playlists[0].entries, vec![52, 53, 54, 55]);
        assert!(!playlists[1].master);
        assert_eq!(playlists[1].entries, vec![54, 52, 54]);
        assert!(playlists[2].entries.is_empty());
        assert!(playlists[1].indexes.is_empty());
    }
}

#[test]
fn the_master_playlist_indexes_every_browse_menu_with_covering_jump_runs() {
    let bytes = write(&library(), unsigned(), None).expect("writes");
    let master = &walk(&bytes).playlists[1][0];
    let sorts: Vec<u32> = master.indexes.iter().map(|index| index.sort).collect();
    assert_eq!(sorts, vec![0x03, 0x05, 0x04, 0x07, 0x12]);
    for WalkedIndex {
        sort,
        positions,
        runs,
    } in &master.indexes
    {
        let distinct: HashSet<u32> = positions.iter().copied().collect();
        assert_eq!(
            distinct,
            (0..4).collect(),
            "menu {sort:#x} is a permutation"
        );
        let mut next = 0;
        for &(_, start, count) in runs {
            assert_eq!(start, next, "menu {sort:#x} runs are contiguous");
            assert!(count > 0);
            next += count;
        }
        assert_eq!(next, 4, "menu {sort:#x} runs cover the index");
    }
    // By artist: Air, Björk, then Massive Attack's album by track order
    // (both are track 1, so by title: Angel before Teardrop).
    let by_artist = &master.indexes[1];
    assert_eq!(by_artist.positions, vec![3, 2, 1, 0]);
    let letters: Vec<u16> = by_artist
        .runs
        .iter()
        .map(|&(letter, _, _)| letter)
        .collect();
    assert_eq!(
        letters,
        vec![u16::from(b'A'), u16::from(b'B'), u16::from(b'M')]
    );
}

#[test]
fn an_empty_library_has_a_master_playlist_without_indexes() {
    let mut library = library();
    library.tracks.clear();
    library.playlists.clear();
    let bytes = write(&library, signed(), Some(guid())).expect("writes");
    let walked = walk(&bytes);
    assert!(walked.track_ids.is_empty());
    let master = &walked.playlists[1][0];
    assert!(master.master && master.entries.is_empty() && master.indexes.is_empty());
    assert_eq!(track_count(&bytes), Some(0));
}

#[test]
fn track_fields_land_at_their_offsets() {
    let bytes = write(&library(), signed(), Some(guid())).expect("writes");
    // The first track record follows the root, the dataset and the list.
    let mhit = 0xf4 + 0x60 + 0x5c;
    assert_eq!(&bytes[mhit..mhit + 4], b"mhit");
    assert_eq!(u32_at(&bytes, mhit + 0x14), 1, "visible");
    assert_eq!(
        &bytes[mhit + 0x18..mhit + 0x1c],
        b" 3PM",
        "MP3 marker, little-endian"
    );
    assert_eq!(bytes[mhit + 0x1f], 80, "four stars");
    assert_eq!(u32_at(&bytes, mhit + 0x28), 240_000, "length in ms");
    assert_eq!(u32_at(&bytes, mhit + 0x3c), 44_100 << 16, "sample rate");
    assert_eq!(
        u32_at(&bytes, mhit + 0x68),
        1_700_000_000 + 2_082_844_800,
        "added, as Mac time"
    );
    assert_eq!(
        &bytes[mhit + 0x70..mhit + 0x78],
        &10u64.to_le_bytes(),
        "dbid"
    );
    assert_eq!(
        &bytes[mhit + 0xa8..mhit + 0xb0],
        &10u64.to_le_bytes(),
        "dbid2"
    );
    assert_eq!(
        u32_at(&bytes, mhit + 0xd0),
        1,
        "audio, on a video-capable iPod"
    );
    assert_eq!(u32_at(&bytes, mhit + 0x120), 1, "first album");
    assert_eq!(u32_at(&bytes, mhit + 0x1e0), 1, "first artist");

    let older = write(&library(), unsigned(), None).expect("writes");
    assert_eq!(u32_at(&older, mhit + 0xd0), 0, "no media type before video");
}

#[test]
fn play_history_lands_where_libgpod_reads_it() {
    let mut library = library();
    let track = &mut library.tracks[0];
    track.play_count = 37;
    track.skip_count = 4;
    track.last_played = Some(1_780_000_000);
    track.last_skipped = Some(1_770_000_000);
    let bytes = write(&library, signed(), Some(guid())).expect("writes");
    let mhit = 0xf4 + 0x60 + 0x5c;
    assert_eq!(&bytes[mhit..mhit + 4], b"mhit");
    assert_eq!(u32_at(&bytes, mhit + 0x50), 37, "play count");
    assert_eq!(u32_at(&bytes, mhit + 0x54), 37, "play count 2");
    assert_eq!(
        u32_at(&bytes, mhit + 0x58),
        1_780_000_000 + 2_082_844_800,
        "last played"
    );
    assert_eq!(u32_at(&bytes, mhit + 0x9c), 4, "skip count");
    assert_eq!(
        u32_at(&bytes, mhit + 0xa0),
        1_770_000_000 + 2_082_844_800,
        "last skipped"
    );
}

#[test]
fn text_is_utf16_without_a_terminator() {
    let record = text_record(1, "Jóga").expect("encodes");
    assert_eq!(u32_at(&record, 4), 24);
    assert_eq!(u32_at(&record, 8), 48);
    assert_eq!(u32_at(&record, 12), 1);
    assert_eq!(u32_at(&record, 24), 1, "UTF-16");
    assert_eq!(u32_at(&record, 28), 8, "byte length");
    assert_eq!(&record[40..], &[b'J', 0, 0xf3, 0, b'g', 0, b'a', 0]);
}

#[test]
fn locations_become_colon_separated_device_paths() {
    assert_eq!(
        device_path("iPod_Control/Music/F07/S2K.mp3"),
        ":iPod_Control:Music:F07:S2K.mp3"
    );
}

#[test]
fn a_signed_catalogue_differs_from_the_unsigned_one_only_in_its_signature() {
    let library = library();
    let unsigned_classic = Profile {
        checksum: Checksum::None,
        ..signed()
    };
    let plain = write(&library, unsigned_classic, None).expect("writes");
    let signed_bytes = write(&library, signed(), Some(guid())).expect("writes");
    assert_eq!(
        u16::from_le_bytes([signed_bytes[0x30], signed_bytes[0x31]]),
        1
    );
    assert_ne!(signed_bytes[0x58..0x6c], [0u8; 20]);
    let mut unsigned_again = signed_bytes.clone();
    unsigned_again[0x30..0x32].fill(0);
    unsigned_again[0x58..0x6c].fill(0);
    assert_eq!(unsigned_again, plain);
}

#[test]
fn a_hash58_device_without_a_guid_is_refused() {
    assert_eq!(
        write(&library(), signed(), None),
        Err(WriteError::MissingFirewireGuid)
    );
    assert_eq!(signed().checksum, Checksum::Hash58);
}

#[test]
fn ids_must_be_nonzero_and_unique() {
    let mut library = library();
    library.tracks[1].dbid = 10;
    assert_eq!(
        write(&library, unsigned(), None),
        Err(WriteError::InvalidTrackId { dbid: 10 })
    );
    let mut library = self::library();
    library.tracks[0].dbid = 0;
    assert_eq!(
        write(&library, unsigned(), None),
        Err(WriteError::InvalidTrackId { dbid: 0 })
    );
    let mut library = self::library();
    library.playlists[0].id = library.master_playlist_id;
    assert_eq!(
        write(&library, unsigned(), None),
        Err(WriteError::InvalidPlaylistId { id: 1 })
    );
}

#[test]
fn a_playlist_cannot_name_a_missing_track() {
    let mut library = library();
    library.playlists[0].track_indices.push(4);
    assert_eq!(
        write(&library, unsigned(), None),
        Err(WriteError::UnknownTrack {
            playlist: "Night drive".to_owned(),
            index: 4
        })
    );
}

#[test]
fn track_count_reads_sustains_and_libgpods_catalogues() {
    let bytes = write(&library(), signed(), Some(guid())).expect("writes");
    assert_eq!(track_count(&bytes), Some(4));
    let libgpod = include_bytes!("../../tests/fixtures/libgpod-empty-classic.itunesdb");
    assert_eq!(track_count(libgpod), Some(0));
}

#[test]
fn track_count_does_not_follow_a_damaged_catalogue() {
    let bytes = write(&library(), unsigned(), None).expect("writes");
    assert_eq!(track_count(&[]), None);
    assert_eq!(track_count(&bytes[..bytes.len() - 1]), None, "truncated");
    let mut wrong_tag = bytes.clone();
    wrong_tag[0xf4] = b'x';
    assert_eq!(track_count(&wrong_tag), None, "no dataset");
    let mut overlong = bytes.clone();
    overlong[0xf4 + 8..0xf4 + 12].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(track_count(&overlong), None, "dataset overruns the file");
    let mut many = bytes;
    many[0x14..0x18].copy_from_slice(&u32::MAX.to_le_bytes());
    // Still finds the track list: it is the first dataset.
    assert_eq!(track_count(&many), Some(4));
}

/// Sustain300e: las listas inteligentes salen byte a byte como las escribe
/// libgpod 0.8.3 (`libgpod_spl.hex`, generado con `itdb_write` sobre un iPod
/// falso). libgpod agrega a toda lista nueva la regla "artista contiene ''",
/// por eso cada lista la lleva primero.
#[test]
fn smart_playlists_match_libgpod_byte_for_byte() {
    use crate::{SPL_DATE_IDENTIFIER, SmartLimit, SmartRule, SmartRules, SmartValue};
    let defecto = || SmartRule {
        field: 0x04,
        action: 0x0100_0002,
        value: SmartValue::Text(String::new()),
    };
    let numero = |field, action, from, date, units| SmartRule {
        field,
        action,
        value: SmartValue::Number {
            from,
            date,
            units,
            to_date: date,
        },
    };
    let listas = [
        SmartRules {
            live: true,
            checked_only: false,
            match_any: true,
            rules: vec![defecto(), numero(0x19, 0x10, 60, 0, 1)],
            limit: None,
        },
        SmartRules {
            live: true,
            checked_only: false,
            match_any: false,
            rules: vec![
                defecto(),
                numero(0x17, 0x200, SPL_DATE_IDENTIFIER, -30, 86_400),
                SmartRule {
                    field: 0x02,
                    action: 0x0100_0002,
                    value: SmartValue::Text("Amor".to_owned()),
                },
            ],
            limit: Some(SmartLimit {
                sort: 0x14,
                songs: 25,
            }),
        },
        SmartRules {
            live: true,
            checked_only: false,
            match_any: false,
            rules: vec![
                defecto(),
                numero(0x17, 0x0200_0200, SPL_DATE_IDENTIFIER, -364, 86_400),
                SmartRule {
                    field: 0x08,
                    action: 0x0100_0001,
                    value: SmartValue::Text(String::new()),
                },
            ],
            limit: Some(SmartLimit {
                sort: 0x8000_0014,
                songs: 100,
            }),
        },
    ];
    let esperado: Vec<Vec<u8>> = include_str!("libgpod_spl.hex")
        .lines()
        .map(|line| {
            (0..line.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&line[i..i + 2], 16).expect("hex"))
                .collect()
        })
        .collect();
    assert_eq!(esperado.len(), listas.len());
    for (lista, esperado) in listas.iter().zip(esperado) {
        let mut nuestro = super::smart_preferences(lista);
        nuestro.extend(super::smart_rules(lista).expect("reglas"));
        assert_eq!(nuestro, esperado);
    }
}

/// Sustain300e: `Play Counts` sintético con el formato del iPod Classic
/// (encabezado de 96 bytes, entradas de 28) contra un catálogo de Sustain.
#[test]
fn play_counts_pair_with_the_catalogue_tracks_in_order() {
    let lib = library();
    let catalogue = write(&lib, signed(), Some(guid())).expect("writes");
    let mut counts = b"mhdp".to_vec();
    counts.extend_from_slice(&96u32.to_le_bytes());
    counts.extend_from_slice(&28u32.to_le_bytes());
    counts.extend_from_slice(
        &u32::try_from(lib.tracks.len())
            .expect("prueba")
            .to_le_bytes(),
    );
    counts.resize(96, 0);
    for index in 0..lib.tracks.len() {
        let n = u32::try_from(index).expect("prueba");
        for word in [n, 3_800_000_000 + n, 0, 80, 256, n * 2, 3_700_000_000] {
            counts.extend_from_slice(&word.to_le_bytes());
        }
    }
    let plays = crate::read_play_counts(&catalogue, &counts).expect("se lee");
    assert_eq!(plays.len(), lib.tracks.len());
    for (index, (entry, track)) in plays.iter().zip(&lib.tracks).enumerate() {
        let n = u32::try_from(index).expect("prueba");
        assert_eq!(entry.dbid, track.dbid);
        assert_eq!(entry.plays, n);
        assert_eq!(entry.last_played_mac_local, 3_800_000_000 + n);
        assert_eq!(entry.rating_stars, Some(4));
        assert_eq!(entry.skips, n * 2);
        assert_eq!(entry.last_skipped_mac_local, 3_700_000_000);
    }
    // Otro número de entradas: no corresponde a este catálogo.
    let mut otro = counts.clone();
    otro[12..16].copy_from_slice(&99u32.to_le_bytes());
    assert!(crate::read_play_counts(&catalogue, &otro).is_none());
    assert!(crate::read_play_counts(&catalogue, b"basura").is_none());
}

#[test]
fn genius_lleva_ids_por_pista_tamanos_y_dataset_9() {
    let mut library = library();
    library.tracks[0].genius_id = 0x1122_3344_5566_7788;
    library.tracks[2].genius_id = 42_245;
    let cuid = *b"0123456789abcdef0123456789abcdef";
    library.genius = Some(crate::model::GeniusHeader {
        target: 25,
        minimum: 10,
        cuid,
    });
    let bytes = write(&library, unsigned(), None).expect("write");
    // Cabecera: 9 datasets y 25/10.
    assert_eq!(u32_at(&bytes, 0x14), 9);
    assert_eq!(u16::from_le_bytes([bytes[0xa4], bytes[0xa5]]), 25);
    assert_eq!(u16::from_le_bytes([bytes[0xa6], bytes[0xa7]]), 10);
    // El último dataset es el 9 y guarda el cuid tal cual.
    let header_len = u32_at(&bytes, 4) as usize;
    let mut offset = header_len;
    let mut last = (0u32, 0usize, 0usize);
    while offset < bytes.len() && &bytes[offset..offset + 4] == b"mhsd" {
        let h = u32_at(&bytes, offset + 4) as usize;
        let total = u32_at(&bytes, offset + 8) as usize;
        last = (u32_at(&bytes, offset + 12), offset + h, offset + total);
        offset += total;
    }
    assert_eq!(last.0, 9);
    assert_eq!(&bytes[last.1..last.2], &cuid);
    // Cada mhit lleva su id Genius en +0x1E4.
    let ids: Vec<u64> = bytes
        .windows(4)
        .enumerate()
        .filter(|(_, w)| *w == b"mhit")
        .map(|(at, _)| u64::from_le_bytes(bytes[at + 0x1e4..at + 0x1ec].try_into().expect("8")))
        .collect();
    assert_eq!(ids, vec![0x1122_3344_5566_7788, 0, 42_245, 0]);
}

#[test]
fn sin_genius_quedan_ocho_datasets() {
    let bytes = write(&library(), unsigned(), None).expect("write");
    assert_eq!(u32_at(&bytes, 0x14), 8);
    assert_eq!(&bytes[0xa4..0xa8], &[0, 0, 0, 0]);
}

// Sustain300e: formato de libgpod, incluidos signo y unidades.
#[test]
fn song_options_classic_fields() {
    let mut library = library();
    library.tracks[0].options = sustain_domain::SongOptions {
        start_ms: Some(1234),
        stop_ms: Some(9000),
        remember_position: true,
        skip_shuffle: true,
        gapless_album: true,
        volume_percent: -100,
        bookmark_ms: 4567,
        ..Default::default()
    };
    let bytes = write(&library, signed(), Some(guid())).expect("base sintética");
    let offset = bytes.windows(4).position(|s| s == b"mhit").expect("pista");
    assert_eq!(u32_at(&bytes, offset + 0x40) as i32, -255);
    assert_eq!(u32_at(&bytes, offset + 0x44), 1234);
    assert_eq!(u32_at(&bytes, offset + 0x48), 9000);
    assert_eq!(u32_at(&bytes, offset + 0x6c), 4567);
    assert_eq!(&bytes[offset + 0xa5..offset + 0xa7], &[1, 1]);
    assert_eq!(&bytes[offset + 0x102..offset + 0x104], &[1, 0]);
}

// Sustain300e: serialización de media_type y campos de serie en mhit (iTunesDB para Classic).
#[test]
fn video_media_types_and_tv_show_fields_in_mhit() {
    use sustain_domain::MediaType;

    let cases = [
        (MediaType::MusicVideo, 0x20u32, 1u8),
        (MediaType::Movie, 0x02u32, 1u8),
        (MediaType::HomeVideo, 0x02u32, 1u8),
        (MediaType::TvShow, 0x40u32, 1u8),
    ];
    for (media_type, expected_code, expected_movie_flag) in cases {
        let mut library = library();
        library.tracks[0].file_type = FileType::Mpeg4Video;
        library.tracks[0].options.media_type = media_type;
        if media_type == MediaType::TvShow {
            library.tracks[0].options.tv_show = Some("Mi Serie".into());
            library.tracks[0].options.season_number = Some(2);
            library.tracks[0].options.episode_number = Some(5);
            library.tracks[0].play_count = 0;
        }
        let bytes = write(&library, signed(), Some(guid())).expect("base sintética");
        let offset = bytes.windows(4).position(|s| s == b"mhit").expect("pista");
        assert_eq!(
            u32_at(&bytes, offset + 0xd0),
            expected_code,
            "{media_type:?}"
        );
        assert_eq!(bytes[offset + 0xb4], expected_movie_flag, "{media_type:?}");
        if media_type == MediaType::TvShow {
            assert_eq!(u32_at(&bytes, offset + 0xd4), 2);
            assert_eq!(u32_at(&bytes, offset + 0xd8), 5);
            assert_eq!(bytes[offset + 0xb2], 2);
            // Verificar que los MHODs de texto TVSHOW (18) y TVEPISODE (19) están presentes.
            let mhit_len = u32_at(&bytes, offset + 8) as usize;
            let mhit_slice = &bytes[offset..offset + mhit_len];
            let mut pos = u32_at(&bytes, offset + 4) as usize;
            let mut found_show = false;
            let mut found_episode = false;
            while pos + 16 <= mhit_slice.len() && &mhit_slice[pos..pos + 4] == b"mhod" {
                let len = u32_at(mhit_slice, pos + 8) as usize;
                let kind = u32_at(mhit_slice, pos + 12);
                if kind == 18 {
                    found_show = true;
                } else if kind == 19 {
                    found_episode = true;
                }
                pos += len;
            }
            assert!(found_show, "falta MHOD 18 (TVSHOW)");
            assert!(found_episode, "falta MHOD 19 (TVEPISODE)");
        }
    }
}

// Sustain300e: tipo audiolibro, marcador y exclusión aunque las casillas estén desactivadas.
#[test]
fn audiobook_classic_media_and_bookmark() {
    let mut library = library();
    library.tracks[0].options = sustain_domain::SongOptions {
        audiobook: true,
        bookmark_ms: 12345,
        ..Default::default()
    };
    let bytes = write(&library, signed(), Some(guid())).expect("base sintética");
    let offset = bytes.windows(4).position(|s| s == b"mhit").expect("pista");
    assert_eq!(u32_at(&bytes, offset + 0xd0), 8);
    assert_eq!(u32_at(&bytes, offset + 0x6c), 12345);
    assert_eq!(&bytes[offset + 0xa5..offset + 0xa7], &[1, 1]);
}

/// Sustain300e: la lista "Phase" (nombre exacto) lleva `+0x52 = 25`, como en iTunes; las demás, 0 — y en el
/// dataset de listas (3) las Mezclas Genius siguen con 32.
#[test]
fn la_lista_phase_lleva_su_marca_y_las_demas_no() {
    let mut library = library();
    library.playlists = vec![
        IpodPlaylist {
            id: 8,
            name: "Phase".into(),
            track_indices: vec![0],
            smart: None,
        },
        IpodPlaylist {
            id: 9,
            name: "phase".into(),
            track_indices: vec![0],
            smart: None,
        },
    ];
    let bytes = write(&library, signed(), Some(guid())).expect("catálogo");
    let marcas: Vec<u16> = bytes
        .windows(4)
        .enumerate()
        .filter(|(_, v)| *v == b"mhyp")
        .map(|(i, _)| u16::from_le_bytes([bytes[i + 0x52], bytes[i + 0x53]]))
        .collect();
    // Dos datasets de listas (2 y 3), cada uno con maestra + "Phase" + "phase".
    assert_eq!(
        marcas
            .iter()
            .filter(|m| **m == crate::itunesdb::PHASE_PLAYLIST_KIND)
            .count(),
        2,
        "{marcas:?}"
    );
    assert!(marcas.iter().all(|m| *m == 0 || *m == 25), "{marcas:?}");
}

/// Sustain300e: `read_contents` recupera pistas (música, podcast, video), listas y Mezclas Genius.
#[test]
fn read_contents_lee_pistas_listas_y_mezclas_genius() {
    let mut library = library();
    let mut podcast = library.tracks[0].clone();
    podcast.dbid = 9901;
    podcast.title = Some("Episodio 1".into());
    podcast.podcast = Some(crate::model::PodcastInfo {
        media_url: "https://example.com/ep1.mp3".into(),
        feed_url: "https://example.com/feed.xml".into(),
        guid: "ep1-guid".into(),
        listened: false,
        bookmark_ms: 0,
        published_at: None,
    });
    let mut video = library.tracks[0].clone();
    video.dbid = 9902;
    video.title = Some("Película Demo".into());
    video.file_type = FileType::Mpeg4Video;
    video.options.media_type = sustain_domain::MediaType::Movie;
    library.tracks.push(podcast);
    library.tracks.push(video);

    library.playlists = vec![IpodPlaylist {
        id: 42,
        name: "Favoritas".into(),
        track_indices: vec![0, 1],
        smart: None,
    }];
    library.genius_mixes = vec![crate::model::IpodGeniusMix {
        id: 77,
        name: "Mezcla Rock".into(),
        description: "A,,,B,,,C".into(),
        track_indices: vec![0],
    }];

    let bytes = write(&library, signed(), Some(guid())).expect("catálogo");
    let contents = super::read_contents(&bytes).expect("read_contents");
    assert_eq!(contents.tracks.len(), library.tracks.len());
    assert_eq!(contents.tracks[0].media_kind, super::DeviceMediaKind::Music);
    assert_eq!(
        contents.tracks[library.tracks.len() - 2].media_kind,
        super::DeviceMediaKind::Podcast
    );
    assert_eq!(
        contents.tracks[library.tracks.len() - 1].media_kind,
        super::DeviceMediaKind::Video
    );
    assert_eq!(contents.playlists.len(), 1);
    assert_eq!(contents.playlists[0].name, "Favoritas");
    assert_eq!(contents.playlists[0].track_ids.len(), 2);
    assert_eq!(contents.genius_mixes.len(), 1);
    assert_eq!(contents.genius_mixes[0].name, "Mezcla Rock");
    assert!(contents.genius_mixes[0].is_genius_mix);
    assert_eq!(contents.genius_mixes[0].track_ids.len(), 1);
}

/// Sustain300e: verifica los campos corregidos para listas inteligentes en el Classic:
/// `mhit +0x98` (`skip_count`), `MHOD 50 +0x24` (`checked_only`), `to_date` independiente en `SLst`
/// y que una lista inteligente nunca lleve `podcastflag = 1` aunque sus pistas sean podcasts.
#[test]
fn smart_playlist_classic_fields_skip_count_checked_only_and_to_date() {
    use crate::{SPL_DATE_IDENTIFIER, SmartRule, SmartRules, SmartValue};

    let mut library = library();
    library.tracks[0].skip_count = 9;
    library.tracks[0].podcast = Some(crate::PodcastInfo {
        media_url: "https://example.org/ep.mp3".into(),
        feed_url: "https://example.org/rss".into(),
        guid: "ep-1".into(),
        bookmark_ms: 0,
        listened: false,
        published_at: None,
    });
    let smart = SmartRules {
        live: true,
        checked_only: true,
        match_any: false,
        rules: vec![SmartRule {
            field: 0x10,
            action: 0x0200,
            value: SmartValue::Number {
                from: SPL_DATE_IDENTIFIER,
                date: -14,
                units: 86_400,
                to_date: 0,
            },
        }],
        limit: None,
    };
    library.playlists = vec![IpodPlaylist {
        id: 55,
        name: "Recién llegadas".into(),
        track_indices: vec![0],
        smart: Some(smart),
    }];

    let bytes = write(&library, signed(), Some(guid())).expect("catálogo");
    let mhit = bytes.windows(4).position(|w| w == b"mhit").expect("mhit");
    assert_eq!(u32_at(&bytes, mhit + 0x98), 9, "total skips en +0x98");
    assert_eq!(u32_at(&bytes, mhit + 0x9c), 9, "secondary skips en +0x9c");

    // Ninguna lista inteligente debe llevar podcastflag = 1.
    let name_utf16: Vec<u8> = "Recién llegadas"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let title_at = bytes
        .windows(name_utf16.len())
        .position(|w| w == name_utf16.as_slice())
        .expect("título");
    let mhyp = bytes[..title_at]
        .windows(4)
        .rposition(|w| w == b"mhyp")
        .expect("mhyp");
    assert_eq!(
        u16::from_le_bytes([bytes[mhyp + 0x2a], bytes[mhyp + 0x2b]]),
        0
    );
    assert_eq!(u32_at(&bytes, mhyp + 0x0c), 4);

    let slst = bytes.windows(4).position(|w| w == b"SLst").expect("SLst");
    let pref = slst - 24 - 0x60;
    assert_eq!(&bytes[pref..pref + 4], b"mhod");
    assert_eq!(u32_at(&bytes, pref + 12), 50);
    assert_eq!(bytes[pref + 0x24], 1, "match_checked_only en MHOD 50 +0x24");

    // Regla en SLst + 136: header de 56 bytes, luego from(8), fromdate(8), fromunits(8), to(8), todate(8).
    let num_start = slst + 136 + 56;
    let from_date = i64::from_be_bytes(bytes[num_start + 8..num_start + 16].try_into().expect("8"));
    let to_date = i64::from_be_bytes(bytes[num_start + 32..num_start + 40].try_into().expect("8"));
    assert_eq!(from_date, -14);
    assert_eq!(to_date, 0);
}

/// Sustain300e: estructura completa de Podcasts para Classic 7G (fw 2.0.4):
/// `mhit` (+0x8c fecha, +0xa7 indicador, MHOD 15 GUID), `mhia` (+0x1c = 3 y MHOD 203 URL),
/// `mhyp` (+0x2a = 1, +0x2c = 24, +0x52 = 0x010b, MHOD 102 de 332 bytes),
/// dataset 3 agrupado por programa en orden descendente de fecha y dataset 2 plano con los mismos `row_id`.
#[test]
fn podcast_classic_layout_groups_settings_and_flat_counterpart() {
    let mut library = library();
    library.tracks.clear();
    let mut ep_old = track(1001, "Viejo", "Programa A", "Programa A");
    ep_old.date_added = Some(1_700_000_000);
    ep_old.podcast = Some(crate::PodcastInfo {
        media_url: "https://example.org/a1.mp3".into(),
        feed_url: "https://example.org/a/rss".into(),
        guid: "guid-a1".into(),
        bookmark_ms: 0,
        listened: true,
        published_at: Some(1_700_000_000),
    });
    let mut ep_new = track(1002, "Nuevo", "Programa A", "Programa A");
    ep_new.date_added = Some(1_700_100_000);
    ep_new.podcast = Some(crate::PodcastInfo {
        media_url: "https://example.org/a2.mp3".into(),
        feed_url: "https://example.org/a/rss".into(),
        guid: "guid-a2".into(),
        bookmark_ms: 15_000,
        listened: false,
        published_at: Some(1_700_100_000),
    });
    let mut ep_b = track(1003, "B1", "Programa B", "Programa B");
    ep_b.date_added = Some(1_700_050_000);
    ep_b.podcast = Some(crate::PodcastInfo {
        media_url: "https://example.org/b1.mp3".into(),
        feed_url: "https://example.org/b/rss".into(),
        guid: "guid-b1".into(),
        bookmark_ms: 0,
        listened: false,
        published_at: Some(1_700_050_000),
    });
    library.tracks = vec![ep_old, ep_new, ep_b];
    library.playlists = vec![IpodPlaylist {
        id: 88,
        name: "Podcasts".into(),
        track_indices: vec![0, 1, 2],
        smart: None,
    }];

    let bytes = write(&library, signed(), Some(guid())).expect("catálogo");

    // 1) mhit: +0xa7 == 1, +0x8c == Mac release date, MHOD 15 == GUID.
    let mhit0 = bytes.windows(4).position(|w| w == b"mhit").expect("mhit");
    assert_eq!(bytes[mhit0 + 0xa7], 1);
    assert_eq!(u32_at(&bytes, mhit0 + 0x8c), 1_700_000_000 + 2_082_844_800);
    assert!(bytes.windows(7).any(|w| w == b"guid-a1"));

    // 2) Dataset 4 (mhia): content_type_flag = 3 y MHOD 203 con feed_url.
    let mhia = bytes.windows(4).position(|w| w == b"mhia").expect("mhia");
    assert_eq!(
        u16::from_le_bytes([bytes[mhia + 0x1c], bytes[mhia + 0x1d]]),
        3
    );
    assert_eq!(
        u64::from_le_bytes(bytes[mhia + 0x20..mhia + 0x28].try_into().expect("8")),
        1001
    );
    let mhia_rec = record(&bytes, mhia, b"mhia", bytes.len());
    let mhia_mhods = text_records(
        &bytes,
        &mhia_rec,
        mhia + mhia_rec.header_length,
        u32_at(&bytes, mhia + 0x0c),
    );
    assert!(mhia_mhods.iter().any(|(kind, _)| *kind == 203));

    // 3) Datasets 3 y 2 de listas: inspeccionar mhyp de Podcasts en ambos.
    let mut ds3_podcast = None;
    let mut ds2_podcast = None;
    let mut offset = u32_at(&bytes, 4) as usize;
    for _ in 0..u32_at(&bytes, 0x14) {
        let ds = record(&bytes, offset, b"mhsd", bytes.len());
        let kind = u32_at(&bytes, offset + 12);
        if kind == 2 || kind == 3 {
            let mhlp = offset + ds.header_length;
            let count = u32_at(&bytes, mhlp + 8);
            let mut at = mhlp + 0x5c;
            for _ in 0..count {
                let mhyp = record(&bytes, at, b"mhyp", offset + ds.total_length);
                if u16::from_le_bytes([bytes[at + 0x2a], bytes[at + 0x2b]]) == 1 {
                    if kind == 3 {
                        ds3_podcast = Some(at);
                    } else {
                        ds2_podcast = Some(at);
                    }
                }
                at += mhyp.total_length;
            }
        }
        offset += ds.total_length;
    }

    let p3 = ds3_podcast.expect("podcast en dataset 3");
    let p2 = ds2_podcast.expect("podcast en dataset 2");
    for at in [p3, p2] {
        assert_eq!(u32_at(&bytes, at + 0x0c), 3, "TITLE + MHOD 100 + MHOD 102");
        assert_eq!(u32_at(&bytes, at + 0x2c), 24, "sort_order = 24");
        assert_eq!(
            u16::from_le_bytes([bytes[at + 0x52], bytes[at + 0x53]]),
            0x010b
        );
        assert_ne!(u32_at(&bytes, at + 0x18), 0);
        assert_eq!(u32_at(&bytes, at + 0x58), u32_at(&bytes, at + 0x18));
        let rec = record(&bytes, at, b"mhyp", bytes.len());
        let mhods = text_records(&bytes, &rec, at + rec.header_length, 3);
        assert_eq!(mhods[2].0, 102);
        assert_eq!(mhods[2].1.len(), 24 + 332);
    }

    // Dataset 3: 2 grupos + 3 episodios = 5 mhip; cada row_id >= 55 (> max_track_id 54).
    assert_eq!(u32_at(&bytes, p3 + 0x10), 5);
    assert_eq!(u32_at(&bytes, p2 + 0x10), 3);

    let parse_mhips = |mhyp_at: usize| -> Vec<(u8, u16, u32, u32, u32, u32)> {
        let rec = record(&bytes, mhyp_at, b"mhyp", bytes.len());
        let mhods = text_records(
            &bytes,
            &rec,
            mhyp_at + rec.header_length,
            u32_at(&bytes, mhyp_at + 0x0c),
        );
        let mut cur =
            mhyp_at + rec.header_length + mhods.iter().map(|(_, b)| b.len()).sum::<usize>();
        let mut out = Vec::new();
        for _ in 0..u32_at(&bytes, mhyp_at + 0x10) {
            let item = record(&bytes, cur, b"mhip", mhyp_at + rec.total_length);
            let child_kind = u32_at(&bytes, cur + item.header_length + 12);
            let pos = if child_kind == 100 {
                u32_at(&bytes, cur + item.header_length + 24)
            } else {
                0
            };
            out.push((
                bytes[cur + 0x11],
                u16::from_le_bytes([bytes[cur + 0x12], bytes[cur + 0x13]]),
                u32_at(&bytes, cur + 0x14),
                u32_at(&bytes, cur + 0x18),
                u32_at(&bytes, cur + 0x20),
                pos,
            ));
            cur += item.total_length;
        }
        out
    };

    let m3 = parse_mhips(p3);
    let m2 = parse_mhips(p2);
    assert_eq!(m3[0].0, 1, "grupo A marker");
    assert_eq!(m3[0].1, 0x8001, "grupo A unk_0x12");
    assert_eq!(m3[0].3, 0, "grupo A track_id = 0");
    // Dentro de Programa A, primero va ep_new (track_id 53) y luego ep_old (track_id 52).
    assert_eq!(m3[1].3, 53);
    assert_eq!(m3[1].4, m3[0].2, "group_id_ref apunta al grupo A");
    assert_eq!(m3[1].5, m3[1].2, "MHOD 100 position == row_id");
    assert_eq!(m3[2].3, 52);
    assert_eq!(m3[2].4, m3[0].2);
    // Dataset 2 plano conserva exactamente los mismos row_id y posiciones, con group_id_ref = 0.
    let ds3_episodes: Vec<(u32, u32, u32)> = m3
        .iter()
        .filter(|e| e.0 == 0)
        .map(|e| (e.2, e.3, e.5))
        .collect();
    let ds2_episodes: Vec<(u32, u32, u32)> = m2.iter().map(|e| (e.2, e.3, e.5)).collect();
    assert_eq!(ds2_episodes, ds3_episodes);
    assert!(m2.iter().all(|e| e.0 == 0 && e.4 == 0));
}

#[test]
fn mhit_writes_explicit_flag_at_offset_0x11c() {
    let mut t_none = track(1, "Normal", "Artist", "Album");
    t_none.options.explicit_flag = 0;
    let mut t_explicit = track(2, "Explicit", "Artist", "Album");
    t_explicit.options.explicit_flag = 1;
    let mut t_clean = track(3, "Clean", "Artist", "Album");
    t_clean.options.explicit_flag = 2;

    let library = IpodLibrary {
        name: "Test".into(),
        library_id: 1,
        master_playlist_id: 2,
        tracks: vec![t_none, t_explicit, t_clean],
        playlists: vec![],
        genius: None,
        genius_mixes: vec![],
    };
    let bytes = write(&library, signed(), Some(guid())).expect("catálogo");
    let mhits: Vec<usize> = bytes
        .windows(4)
        .enumerate()
        .filter(|(_, w)| *w == b"mhit")
        .map(|(i, _)| i)
        .collect();
    assert_eq!(mhits.len(), 3);
    assert_eq!(
        u16::from_le_bytes([bytes[mhits[0] + 0x11c], bytes[mhits[0] + 0x11d]]),
        0
    );
    assert_eq!(
        u16::from_le_bytes([bytes[mhits[1] + 0x11c], bytes[mhits[1] + 0x11d]]),
        1
    );
    assert_eq!(
        u16::from_le_bytes([bytes[mhits[2] + 0x11c], bytes[mhits[2] + 0x11d]]),
        2
    );
}
