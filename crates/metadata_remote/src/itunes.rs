// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! iTunes Search API album covers.
//!
//! Apple's public search API answers album searches without a key. Each
//! result names its cover as a 100×100 thumbnail whose URL ends in the
//! size it renders at (`…/100x100bb.jpg`); Apple's image server renders
//! the same artwork at any size asked for there, and the client asks for
//! 1200×1200. A thumbnail URL without that ending is not used: a
//! 100-pixel cover embedded in the user's files would never be replaced.

use std::sync::Arc;

use serde::Deserialize;
use sustain_artwork::MAX_ENCODED_ARTWORK_BYTES;

use crate::album_cover::{AlbumCoverQuery, validate_artwork};
use crate::client::HttpClient;
use crate::error::RemoteResult;
use crate::http::url_encode;
use crate::service::{GenreCandidate, TrackMatch, TrackMatchRelease, TrackMatchSource, TrackQuery};

const SEARCH_URL: &str = "https://itunes.apple.com/search";

/// Search results considered; the album sits near the top when the
/// store sells it at all.
const SEARCH_LIMIT: u32 = 10;

/// The thumbnail ending each result's cover URL has.
const THUMBNAIL_SIZE: &str = "/100x100bb.jpg";

/// The cover size the client asks Apple's image server for.
const COVER_SIZE: &str = "/1200x1200bb.jpg";

#[derive(Clone)]
pub struct ItunesClient {
    http: Arc<HttpClient>,
}

impl ItunesClient {
    pub fn new(http: Arc<HttpClient>) -> Self {
        Self { http }
    }

    /// The front cover of the album `query` names. `Ok(None)` means the
    /// store has no such album, or no usable cover for it.
    pub fn fetch_album_cover(&self, query: &AlbumCoverQuery) -> RemoteResult<Option<Vec<u8>>> {
        let url = format!(
            "{SEARCH_URL}?term={}&entity=album&media=music&limit={SEARCH_LIMIT}",
            url_encode(&format!("{} {}", query.artist, query.album))
        );
        let response: SearchResponse = self.http.get_json(&url)?;
        let Some(cover_url) = cover_url(query, response) else {
            return Ok(None);
        };
        self.http
            .get_bytes(&cover_url, MAX_ENCODED_ARTWORK_BYTES)
            .and_then(validate_artwork)
    }
}

impl ItunesClient {
    /// Sustain300e: la canción en la iTunes Store (México): mismo artista (alguno), mismo título (sin lo que va
    /// entre paréntesis) y ±3 s. Prefiere la edición del mismo álbum; si no, el álbum original más antiguo.
    pub fn identify_track(&self, query: &TrackQuery) -> RemoteResult<Option<TrackMatch>> {
        let (Some(artist), Some(title)) = (query.artist.as_deref(), query.title.as_deref()) else {
            return Ok(None);
        };
        let main_artist = artist.split([',', '&']).next().unwrap_or(artist).trim();
        let bare_title = title.split(['(', '[']).next().unwrap_or(title).trim();
        let url = format!(
            "{SEARCH_URL}?term={}&entity=song&country=MX&lang=es_mx&limit=25",
            url_encode(&format!("{main_artist} {bare_title}"))
        );
        let response: SongSearch = self.http.get_json(&url)?;
        Ok(pick_song(query, response.results).map(song_to_match))
    }
}

#[derive(Deserialize)]
struct SongSearch {
    results: Vec<StoreSong>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoreSong {
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    track_id: Option<u64>,
    #[serde(default)]
    collection_id: Option<u64>,
    #[serde(default)]
    artist_name: Option<String>,
    #[serde(default)]
    collection_name: Option<String>,
    #[serde(default)]
    collection_artist_name: Option<String>,
    #[serde(default)]
    track_name: Option<String>,
    #[serde(default)]
    track_time_millis: Option<u64>,
    #[serde(default)]
    release_date: Option<String>,
    #[serde(default)]
    primary_genre_name: Option<String>,
    #[serde(default)]
    track_number: Option<u32>,
    #[serde(default)]
    track_count: Option<u32>,
    #[serde(default)]
    disc_number: Option<u32>,
}

fn norm(text: &str) -> String {
    let base = text.split(['(', '[']).next().unwrap_or(text);
    let base = base.split(" - ").next().unwrap_or(base);
    base.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            other => other,
        })
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

fn artist_set(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split([',', '&', '/'])
        .filter_map(|part| part.split(" feat").next())
        .flat_map(|part| part.split(" y "))
        .map(norm)
        .filter(|a| !a.is_empty())
        .map(|a| if a == "pxndx" { "panda".to_owned() } else { a })
        .collect()
}

const COMPILATION: [&str; 12] = [
    "greatest",
    "hits",
    "best of",
    "grandes",
    "éxitos",
    "exitos",
    "collection",
    "colección",
    "lo mejor",
    "the very best",
    "anthology",
    "edición especial",
];

fn pick_song(query: &TrackQuery, results: Vec<StoreSong>) -> Option<StoreSong> {
    let mine: Vec<String> = artist_set(query.artist.as_deref().unwrap_or(""))
        .into_iter()
        .chain(artist_set(query.album_artist.as_deref().unwrap_or("")))
        .collect();
    let title = norm(query.title.as_deref().unwrap_or(""));
    let good: Vec<StoreSong> = results
        .into_iter()
        .filter(|song| song.kind.as_deref() == Some("song"))
        .filter(|song| {
            artist_set(song.artist_name.as_deref().unwrap_or(""))
                .iter()
                .any(|a| mine.contains(a))
        })
        .filter(|song| norm(song.track_name.as_deref().unwrap_or("")) == title)
        .filter(|song| match (query.duration_ms, song.track_time_millis) {
            (Some(mine), Some(theirs)) => mine.abs_diff(theirs) <= 3_000,
            _ => true,
        })
        .collect();
    let oldest = |songs: Vec<StoreSong>| {
        songs
            .into_iter()
            .min_by(|a, b| a.release_date.cmp(&b.release_date))
    };
    if let Some(album) = query.album.as_deref().map(norm).filter(|a| !a.is_empty()) {
        let same: Vec<StoreSong> = good
            .iter()
            .filter(|s| norm(s.collection_name.as_deref().unwrap_or("")) == album)
            .cloned()
            .collect();
        if !same.is_empty() {
            return oldest(same);
        }
    }
    let originals: Vec<StoreSong> = good
        .iter()
        .filter(|s| {
            let name = s.collection_name.as_deref().unwrap_or("").to_lowercase();
            !COMPILATION.iter().any(|c| name.contains(c))
                && !s
                    .collection_artist_name
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains("various")
        })
        .cloned()
        .collect();
    if originals.is_empty() {
        oldest(good)
    } else {
        oldest(originals)
    }
}

/// Sustain300e: géneros de la Store (México, en español) normalizados para la biblioteca.
fn library_genre(store: &str) -> &str {
    match store.to_lowercase().as_str() {
        "música mexicana" | "regional mexicano" => "Regional mexicano",
        "urbano latino" => "Urbano latino",
        "pop en español" | "pop latino" => "Pop latino",
        "alternativa y rock en español" | "rock en español" => "Rock en español",
        "alternativa" | "rock indie" => "Alternativo",
        "música latina" | "latina" => "Latina",
        "hip-hop/rap" | "rap latino" => "Hip hop y rap",
        "dance" | "electrónica" => "Electrónica y dance",
        "r&b/soul" => "R&B y soul",
        "salsa y tropical" => "Tropical",
        "reggae" | "ska" => "Reggae y ska",
        "rock" | "hard rock" | "punk" => "Rock",
        "pop" | "pop indie" | "pop/rock" => "Pop",
        "cantautores" | "folk" | "folk rock" | "country" => "Folk y cantautores",
        "bandas sonoras" => "Bandas sonoras",
        "baladas y boleros" => "Baladas y boleros",
        "blues" => "Jazz",
        _ => store,
    }
}

fn song_to_match(song: StoreSong) -> TrackMatch {
    let year = song
        .release_date
        .as_deref()
        .and_then(|d| d.get(..4))
        .and_then(|y| y.parse().ok());
    TrackMatch {
        recording_mbid: format!("itunes:{}", song.track_id.unwrap_or(0)),
        title: song.track_name.clone(),
        artist: song.artist_name.clone(),
        first_release_year: year,
        genres: song
            .primary_genre_name
            .as_deref()
            .map(|g| {
                vec![GenreCandidate {
                    name: library_genre(g).to_owned(),
                    vote_count: 1,
                }]
            })
            .unwrap_or_default(),
        releases: vec![TrackMatchRelease {
            release_mbid: format!("itunes:{}", song.collection_id.unwrap_or(0)),
            release_group_mbid: None,
            title: song.collection_name.clone(),
            year,
            track_number: song.track_number,
            track_total: song.track_count,
            disc_number: song.disc_number,
        }],
        source: TrackMatchSource::ItunesStore,
    }
}

/// The full-size cover of the first result that is the album.
fn cover_url(query: &AlbumCoverQuery, response: SearchResponse) -> Option<String> {
    let album = response
        .results
        .into_iter()
        .find(|album| query.is_answered_by(&album.artist_name, &album.collection_name))?;
    let thumbnail = album.artwork_url_100?;
    let base = thumbnail.strip_suffix(THUMBNAIL_SIZE)?;
    Some(format!("{base}{COVER_SIZE}"))
}

/// A search reply always carries its result list, empty or not. One
/// without it is an invalid response, not an album missing from the store.
#[derive(Deserialize)]
struct SearchResponse {
    results: Vec<StoreAlbum>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoreAlbum {
    artist_name: String,
    collection_name: String,
    artwork_url_100: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::{SearchResponse, cover_url};
    use crate::album_cover::AlbumCoverQuery;

    fn query(artist: &str, album: &str) -> AlbumCoverQuery {
        AlbumCoverQuery {
            artist: artist.to_owned(),
            album: album.to_owned(),
        }
    }

    fn response(json: &str) -> SearchResponse {
        serde_json::from_str(json).expect("itunes search response")
    }

    const DAFT_PUNK: &str = r#"{
        "resultCount": 2,
        "results": [
            {
                "wrapperType": "collection",
                "artistName": "Daft Punk",
                "collectionName": "Random Access Memories",
                "artworkUrl100": "https://is1-ssl.mzstatic.com/image/thumb/ram.jpg/100x100bb.jpg"
            },
            {
                "wrapperType": "collection",
                "artistName": "Daft Punk",
                "collectionName": "Discovery",
                "artworkUrl60": "https://is1-ssl.mzstatic.com/image/thumb/disc.jpg/60x60bb.jpg",
                "artworkUrl100": "https://is1-ssl.mzstatic.com/image/thumb/disc.jpg/100x100bb.jpg"
            }
        ]
    }"#;

    #[test]
    fn a_reply_without_its_result_list_is_not_an_empty_search() {
        assert!(serde_json::from_str::<SearchResponse>(r#"{"errorMessage": "busy"}"#).is_err());
        assert!(
            serde_json::from_str::<SearchResponse>(r#"{"resultCount": 0, "results": []}"#).is_ok()
        );
    }

    #[test]
    fn the_full_size_cover_comes_from_the_result_that_is_the_album() {
        assert_eq!(
            cover_url(&query("Daft Punk", "Discovery"), response(DAFT_PUNK)).as_deref(),
            Some("https://is1-ssl.mzstatic.com/image/thumb/disc.jpg/1200x1200bb.jpg")
        );
    }

    #[test]
    fn no_result_that_is_the_album_means_no_cover() {
        assert_eq!(
            cover_url(&query("Daft Punk", "Homework"), response(DAFT_PUNK)),
            None
        );
    }

    #[test]
    fn a_thumbnail_that_cannot_be_enlarged_is_not_used() {
        let json = r#"{"results": [{
            "artistName": "Daft Punk",
            "collectionName": "Discovery",
            "artworkUrl100": "https://is1-ssl.mzstatic.com/image/thumb/disc.jpg/source.png"
        }]}"#;

        assert_eq!(
            cover_url(&query("Daft Punk", "Discovery"), response(json)),
            None
        );
    }
}

#[cfg(test)]
mod song_tests {
    use super::{SongSearch, library_genre, pick_song, song_to_match};
    use crate::service::{TrackMatchSource, TrackQuery};

    const SEARCH: &str = r#"{"results": [
        {"kind": "song", "trackId": 1, "collectionId": 10, "artistName": "Banda Sintética", "trackName": "Horizonte Imaginario (En Vivo)",
         "collectionName": "Concierto de Prueba", "trackTimeMillis": 260000, "releaseDate": "2011-01-01T00:00:00Z",
         "primaryGenreName": "Alternativa y rock en español"},
        {"kind": "song", "trackId": 2, "collectionId": 20, "artistName": "Banda Sintética", "trackName": "Horizonte Imaginario",
         "collectionName": "Grandes Éxitos", "trackTimeMillis": 241000, "releaseDate": "2009-01-01T00:00:00Z",
         "primaryGenreName": "Alternativa y rock en español"},
        {"kind": "song", "trackId": 3, "collectionId": 30, "artistName": "Banda Sintética", "trackName": "Horizonte Imaginario",
         "collectionName": "Álbum Original", "trackTimeMillis": 240000, "releaseDate": "2006-01-01T00:00:00Z",
         "primaryGenreName": "Alternativa y rock en español", "trackNumber": 4, "trackCount": 12}
    ]}"#;

    #[test]
    fn elige_el_album_original_con_la_misma_duracion_y_traduce_el_genero() {
        let query = TrackQuery {
            artist: Some("Banda Sintética".to_owned()),
            title: Some("Horizonte Imaginario".to_owned()),
            duration_ms: Some(241_500),
            ..TrackQuery::default()
        };
        let results = serde_json::from_str::<SongSearch>(SEARCH)
            .expect("json")
            .results;
        let song = pick_song(&query, results).expect("una canción");
        let m = song_to_match(song);
        assert_eq!(m.source, TrackMatchSource::ItunesStore);
        assert_eq!(m.releases[0].title.as_deref(), Some("Álbum Original"));
        assert_eq!(m.first_release_year, Some(2006));
        assert_eq!(m.genres[0].name, "Rock en español");
        assert_eq!(library_genre("Música mexicana"), "Regional mexicano");
    }
}
