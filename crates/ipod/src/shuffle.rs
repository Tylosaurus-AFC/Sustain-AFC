// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Sustain300e: la base del iPod shuffle 3G y 4G (`iPod_Control/iTunes/iTunesSD`) y los nombres de VoiceOver.
//!
//! El shuffle no lee la iTunesDB. Su firmware recorre `iTunesSD`: una cabecera `bdhs`, la tabla de pistas `hths`
//! con una entrada `rths` de 0x174 bytes por canción y la de listas `hphs` (la lista maestra primero), todo en
//! little-endian y sin firma. El formato es el que escriben iTunes, libgpod y el proyecto libre
//! "iPod-Shuffle-4g" (nims11), de donde salen los valores de cada campo.
//!
//! VoiceOver: el shuffle dice el nombre de la canción y de la lista con un WAV por cada una en
//! `iPod_Control/Speakable/{Tracks,Playlists}/<id>.wav`, donde `<id>` es el `dbid` de la entrada en hexadecimal
//! (los bytes en orden inverso). El WAV lo genera quien llama (síntesis de voz local).

use crate::model::{FileType, IpodLibrary};

/// La ruta de la base del shuffle.
pub const ITUNES_SD_RELATIVE_PATH: &str = "iPod_Control/iTunes/iTunesSD";
/// Los archivos del firmware del shuffle que se refieren a pistas por posición: se borran al escribir una
/// base nueva (como el `Play Counts` del classic).
pub const SHUFFLE_EVENT_RELATIVE_PATHS: [&str; 2] = [
    "iPod_Control/iTunes/iTunesStats",
    "iPod_Control/iTunes/iTunesPState",
];

const HEADER_LEN: u32 = 64;
const TRACK_LEN: u32 = 0x174;
const FILENAME_LEN: usize = 256;

// Sustain300e: rths expresa amplitud en dB enteros, no en porcentaje.
fn manual_volume_db(percent: i16) -> i32 {
    let percent = percent.clamp(-100, 100);
    if percent == -100 {
        -144
    } else {
        (20.0 * (1.0 + f64::from(percent) / 100.0).log10())
            .round()
            .clamp(-48.0, 18.0) as i32
    }
}

/// El `dbid` de VoiceOver de una pista o lista (8 bytes, como los guarda `iTunesSD`).
pub fn voiceover_dbid(id: u64) -> [u8; 8] {
    id.to_le_bytes()
}

/// El nombre del WAV de VoiceOver de una entrada (`Speakable/Tracks/<esto>.wav`).
pub fn voiceover_file_name(id: u64) -> String {
    voiceover_dbid(id)
        .iter()
        .rev()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Escribe `iTunesSD`. `voiceover`: el firmware dice los nombres (debe haber un WAV por pista y por lista).
/// Las pistas con ruta demasiado larga (más de 255 bytes) no caben y se dejan fuera.
pub fn write_itunes_sd(library: &IpodLibrary, voiceover: bool) -> Vec<u8> {
    let mut artists: Vec<&str> = Vec::new();
    let mut albums: Vec<&str> = Vec::new();
    let mut index_of = vec![None; library.tracks.len()];
    let mut tracks: Vec<Vec<u8>> = Vec::new();
    for (position, track) in library.tracks.iter().enumerate() {
        let path = format!("/{}", track.location.trim_start_matches('/'));
        if path.len() >= FILENAME_LEN || track.file_type == FileType::Mpeg4Video {
            continue;
        }
        let artist = track.artist.as_deref().unwrap_or("");
        let album = track.album.as_deref().unwrap_or("");
        let artist_id = artists
            .iter()
            .position(|a| *a == artist)
            .unwrap_or_else(|| {
                artists.push(artist);
                artists.len() - 1
            });
        let album_id = albums.iter().position(|a| *a == album).unwrap_or_else(|| {
            albums.push(album);
            albums.len() - 1
        });
        let mut r = Vec::with_capacity(TRACK_LEN as usize);
        r.extend_from_slice(b"rths");
        r.extend_from_slice(&TRACK_LEN.to_le_bytes());
        r.extend_from_slice(&track.options.start_ms.unwrap_or(0).to_le_bytes()); // empezar en (ms)
        r.extend_from_slice(
            &track
                .options
                .stop_ms
                .unwrap_or(track.duration_ms)
                .to_le_bytes(),
        ); // terminar en (ms)
        // Sustain300e: Sound Check ya está aplicado a la copia; rths solo lleva el ajuste manual.
        r.extend_from_slice(&manual_volume_db(track.options.volume_percent).to_le_bytes());
        let file_type: u32 = match track.file_type {
            FileType::Mp3 => 1,
            FileType::Mpeg4 | FileType::Mpeg4Video => 2,
            FileType::Wav | FileType::Aiff => 4,
        };
        r.extend_from_slice(&file_type.to_le_bytes());
        let mut name = [0u8; FILENAME_LEN];
        name[..path.len()].copy_from_slice(path.as_bytes());
        r.extend_from_slice(&name);
        r.extend_from_slice(
            &track
                .podcast
                .as_ref()
                .map_or(track.options.bookmark_ms, |podcast| podcast.bookmark_ms)
                .to_le_bytes(),
        );
        r.extend_from_slice(&[
            u8::from(track.podcast.is_none() && !track.options.skip_shuffle()),
            u8::from(track.podcast.is_some() || track.options.remember_position()),
            0,
            0,
        ]);
        r.extend_from_slice(&0x200u32.to_le_bytes()); // pregap
        r.extend_from_slice(&0x200u32.to_le_bytes()); // postgap
        r.extend_from_slice(&0u32.to_le_bytes()); // muestras
        r.extend_from_slice(&0u32.to_le_bytes());
        r.extend_from_slice(&0u32.to_le_bytes()); // gapless
        r.extend_from_slice(&0u32.to_le_bytes());
        r.extend_from_slice(&(album_id as u32).to_le_bytes());
        r.extend_from_slice(
            &(track.track_number.unwrap_or(1).min(u32::from(u16::MAX)) as u16).to_le_bytes(),
        );
        r.extend_from_slice(
            &(track.disc_number.unwrap_or(0).min(u32::from(u16::MAX)) as u16).to_le_bytes(),
        );
        r.extend_from_slice(&0u64.to_le_bytes());
        r.extend_from_slice(&voiceover_dbid(track.dbid));
        r.extend_from_slice(&(artist_id as u32).to_le_bytes());
        r.extend_from_slice(&[0u8; 32]);
        debug_assert_eq!(r.len(), TRACK_LEN as usize);
        index_of[position] = Some(tracks.len() as u32);
        tracks.push(r);
    }

    // Tabla de pistas: cabecera de 20 bytes + un desplazamiento por pista.
    let track_header_len = 20 + 4 * tracks.len() as u32;
    let mut track_table = Vec::new();
    track_table.extend_from_slice(b"hths");
    track_table.extend_from_slice(&track_header_len.to_le_bytes());
    track_table.extend_from_slice(&(tracks.len() as u32).to_le_bytes());
    track_table.extend_from_slice(&0u64.to_le_bytes());
    let mut offset = HEADER_LEN + track_header_len;
    for _ in &tracks {
        track_table.extend_from_slice(&offset.to_le_bytes());
        offset += TRACK_LEN;
    }
    for t in &tracks {
        track_table.extend_from_slice(t);
    }

    // Listas: la maestra (todas, tipo 1; dbid 0 = la voz "Todas las canciones" del propio firmware) y las demás.
    let mut lists: Vec<Vec<u8>> = vec![playlist_record(0, 1, (0..tracks.len() as u32).collect())];
    for playlist in &library.playlists {
        let members: Vec<u32> = playlist
            .track_indices
            .iter()
            .filter_map(|&i| index_of.get(i).copied().flatten())
            .collect();
        if !members.is_empty() {
            lists.push(playlist_record(playlist.id, 2, members));
        }
    }
    let playlists_offset = HEADER_LEN + track_table.len() as u32;
    let list_header_len = 20 + 4 * lists.len() as u32;
    let mut list_table = Vec::new();
    list_table.extend_from_slice(b"hphs");
    list_table.extend_from_slice(&list_header_len.to_le_bytes());
    list_table.extend_from_slice(&(lists.len() as u32).to_le_bytes());
    list_table.extend_from_slice(&[0xff, 0xff]); // listas que no son podcast
    list_table.extend_from_slice(&[0x01, 0x00]); // listas maestras
    list_table.extend_from_slice(&[0xff, 0xff]); // listas que no son audiolibro
    list_table.extend_from_slice(&[0, 0]);
    let mut offset = playlists_offset + list_header_len;
    for list in &lists {
        list_table.extend_from_slice(&offset.to_le_bytes());
        offset += list.len() as u32;
    }
    for list in &lists {
        list_table.extend_from_slice(list);
    }

    let mut out = Vec::with_capacity((HEADER_LEN as usize) + track_table.len() + list_table.len());
    out.extend_from_slice(b"bdhs");
    out.extend_from_slice(&0x0200_0003u32.to_le_bytes());
    out.extend_from_slice(&HEADER_LEN.to_le_bytes());
    out.extend_from_slice(&(tracks.len() as u32).to_le_bytes());
    out.extend_from_slice(&(lists.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u64.to_le_bytes());
    out.push(0); // volumen máximo: sin límite
    out.push(u8::from(voiceover));
    out.extend_from_slice(&0u16.to_le_bytes());
    let non_podcasts = library
        .tracks
        .iter()
        .enumerate()
        .filter(|(index, track)| index_of[*index].is_some() && track.podcast.is_none())
        .count();
    out.extend_from_slice(&(non_podcasts as u32).to_le_bytes());
    out.extend_from_slice(&HEADER_LEN.to_le_bytes());
    out.extend_from_slice(&playlists_offset.to_le_bytes());
    out.extend_from_slice(&[0u8; 20]);
    debug_assert_eq!(out.len(), HEADER_LEN as usize);
    out.extend_from_slice(&track_table);
    out.extend_from_slice(&list_table);
    out
}

fn playlist_record(id: u64, list_type: u32, members: Vec<u32>) -> Vec<u8> {
    let mut r = Vec::with_capacity(44 + 4 * members.len());
    r.extend_from_slice(b"lphs");
    r.extend_from_slice(&(44 + 4 * members.len() as u32).to_le_bytes());
    r.extend_from_slice(&(members.len() as u32).to_le_bytes());
    r.extend_from_slice(&(members.len() as u32).to_le_bytes()); // pistas que no son audio de voz
    r.extend_from_slice(&voiceover_dbid(id));
    r.extend_from_slice(&list_type.to_le_bytes());
    r.extend_from_slice(&[0u8; 16]);
    for m in members {
        r.extend_from_slice(&m.to_le_bytes());
    }
    r
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::model::{IpodPlaylist, IpodTrack};

    fn library() -> IpodLibrary {
        let track = |dbid: u64, path: &str, artist: &str| IpodTrack {
            lyrics: None,
            options: Default::default(),
            podcast: None,
            dbid,
            location: path.to_owned(),
            file_type: FileType::Mpeg4,
            title: Some("T".to_owned()),
            artist: Some(artist.to_owned()),
            album: Some("A".to_owned()),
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
            track_number: Some(1),
            track_total: None,
            disc_number: None,
            disc_total: None,
            year: None,
            duration_ms: 200_000,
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
        };
        IpodLibrary {
            genius_mixes: Vec::new(),
            name: "iPod".to_owned(),
            library_id: 1,
            master_playlist_id: 2,
            genius: None,
            tracks: vec![
                track(
                    0x1122_3344_5566_7788,
                    "iPod_Control/Music/F00/S00001.m4a",
                    "X",
                ),
                track(9, "iPod_Control/Music/F01/S00002.m4a", "Y"),
            ],
            playlists: vec![IpodPlaylist {
                id: 77,
                name: "L".to_owned(),
                track_indices: vec![1],
                smart: None,
            }],
        }
    }

    #[test]
    fn cabecera_pistas_y_listas_con_desplazamientos_correctos() {
        let db = write_itunes_sd(&library(), true);
        let u32_at = |o: usize| u32::from_le_bytes(db[o..o + 4].try_into().unwrap());
        assert_eq!(&db[0..4], b"bdhs");
        assert_eq!(u32_at(12), 2, "pistas");
        assert_eq!(u32_at(16), 2, "listas: maestra + 1");
        assert_eq!(db[0x1d], 1, "VoiceOver activo");
        assert_eq!(&db[64..68], b"hths");
        let first = u32_at(64 + 20) as usize;
        assert_eq!(&db[first..first + 4], b"rths");
        assert_eq!(
            &db[first + 24..first + 24 + 34],
            b"/iPod_Control/Music/F00/S00001.m4a"
        );
        let lists = u32_at(0x28) as usize;
        assert_eq!(&db[lists..lists + 4], b"hphs");
        let second_list = u32_at(lists + 24) as usize;
        assert_eq!(&db[second_list..second_list + 4], b"lphs");
        assert_eq!(u32_at(second_list + 8), 1);
        assert_eq!(
            u32_at(second_list + 44),
            1,
            "la lista apunta a la segunda pista"
        );
        assert_eq!(second_list + 48, db.len());
    }

    #[test]
    fn nombre_de_voiceover_es_el_dbid_en_hexadecimal() {
        assert_eq!(
            voiceover_file_name(0x1122_3344_5566_7788),
            "1122334455667788"
        );
    }

    #[test]
    fn sound_check_no_altera_el_ajuste_manual() {
        let mut library = library();
        for sc in [0, 1000, 3090, 1, u32::MAX] {
            for manual in [-100, -21, 0, 35, 100] {
                library.tracks[0].sound_check = sc;
                library.tracks[0].options.volume_percent = manual;
                let bytes = write_itunes_sd(&library, false);
                let first = u32::from_le_bytes(bytes[84..88].try_into().unwrap()) as usize;
                assert_eq!(
                    i32::from_le_bytes(bytes[first + 16..first + 20].try_into().unwrap()),
                    manual_volume_db(manual)
                );
            }
        }
    }

    #[test]
    fn podcast_remembers_position_and_skips_shuffle() {
        let mut library = library();
        library.tracks[0].podcast = Some(crate::PodcastInfo {
            media_url: "https://example.org/episode.m4a".into(),
            feed_url: "https://example.org/rss".into(),
            guid: "episode".into(),
            bookmark_ms: 42_000,
            listened: false,
            published_at: None,
        });
        let bytes = write_itunes_sd(&library, false);
        let first = u32::from_le_bytes(bytes[84..88].try_into().unwrap()) as usize;
        assert_eq!(
            u32::from_le_bytes(bytes[first + 280..first + 284].try_into().unwrap()),
            42_000
        );
        assert_eq!(&bytes[first + 284..first + 286], &[0, 1]);
    }
    #[test]
    fn song_options_shuffle_fields() {
        let mut library = library();
        library.tracks[0].options = sustain_domain::SongOptions {
            start_ms: Some(1234),
            stop_ms: Some(9000),
            remember_position: true,
            skip_shuffle: true,
            volume_percent: -100,
            bookmark_ms: 4567,
            ..Default::default()
        };
        let bytes = write_itunes_sd(&library, false);
        let first = u32::from_le_bytes(bytes[84..88].try_into().unwrap()) as usize;
        let value = |offset| {
            u32::from_le_bytes(
                bytes[first + offset..first + offset + 4]
                    .try_into()
                    .unwrap(),
            )
        };
        assert_eq!(value(8), 1234);
        assert_eq!(value(12), 9000);
        assert_eq!(value(16) as i32, -144);
        assert_eq!(value(280), 4567);
        assert_eq!(&bytes[first + 284..first + 286], &[0, 1]);
    }

    #[test]
    fn volumen_manual_usa_amplitud_logaritmica_y_silencio() {
        assert_eq!(manual_volume_db(-100), -144);
        assert_eq!(manual_volume_db(-99), -40);
        assert_eq!(manual_volume_db(-50), -6);
        assert_eq!(manual_volume_db(-20), -2);
        assert_eq!(manual_volume_db(0), 0);
        assert_eq!(manual_volume_db(100), 6);
        assert_eq!(manual_volume_db(i16::MAX), 6);
    }
}
