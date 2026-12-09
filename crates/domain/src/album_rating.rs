// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

// Sustain300e: identidad persistente independiente del idioma y de las etiquetas de orden.
use crate::{Rating, Track, TrackMetadata};
use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct AlbumRatingKey {
    pub artist: String,
    pub album: String,
}

impl AlbumRatingKey {
    pub fn new(artist: &str, album: &str) -> Self {
        let normalize = |s: &str| s.trim().nfd().flat_map(char::to_lowercase).collect();
        Self {
            artist: normalize(artist),
            album: normalize(album),
        }
    }

    pub fn from_metadata(metadata: &TrackMetadata) -> Self {
        let artist = metadata
            .album_artist
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                if metadata.compilation.unwrap_or(false) {
                    "\0compilation"
                } else {
                    metadata.artist.as_deref().unwrap_or("")
                }
            });
        Self::new(artist, metadata.album.as_deref().unwrap_or(""))
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AlbumRating {
    /// Medias estrellas (0–10); la automática excluye canciones sin valorar.
    pub half_stars: u8,
    pub explicit: bool,
}

impl AlbumRating {
    pub fn calculated(ratings: impl IntoIterator<Item = Rating>) -> Self {
        let (sum, count) = ratings
            .into_iter()
            .filter(|r| r.stars() > 0)
            .fold((0u64, 0u64), |(sum, count), r| {
                (sum + u64::from(r.stars()), count + 1)
            });
        Self {
            half_stars: if count == 0 {
                0
            } else {
                ((sum * 4 + count) / (count * 2)) as u8
            },
            explicit: false,
        }
    }

    pub fn from_explicit(rating: Rating) -> Self {
        Self {
            half_stars: rating.stars() * 2,
            explicit: true,
        }
    }

    pub fn ipod_value(self) -> u8 {
        self.half_stars.min(10) * 10
    }

    pub fn stars_text(self) -> String {
        let full = if self.explicit { "★" } else { "☆" };
        format!(
            "{}{}",
            full.repeat(usize::from(self.half_stars / 2)),
            if self.half_stars % 2 == 1 { "⯪" } else { "" }
        )
    }
}

pub fn album_ratings<S: std::hash::BuildHasher>(
    tracks: &[Track],
    explicit: &HashMap<AlbumRatingKey, Rating, S>,
) -> HashMap<AlbumRatingKey, AlbumRating> {
    let mut groups: HashMap<AlbumRatingKey, Vec<Rating>> = HashMap::new();
    for track in tracks {
        groups
            .entry(AlbumRatingKey::from_metadata(&track.metadata))
            .or_default()
            .push(track.rating);
    }
    groups
        .into_iter()
        .map(|(key, ratings)| {
            let value = explicit.get(&key).copied().map_or_else(
                || AlbumRating::calculated(ratings),
                AlbumRating::from_explicit,
            );
            (key, value)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn average_excludes_unrated_and_rounds_to_half_stars() {
        let r = |values: &[u8]| {
            AlbumRating::calculated(
                values
                    .iter()
                    .map(|v| Rating::new(*v).expect("dato de prueba")),
            )
            .half_stars
        };
        assert_eq!(r(&[]), 0);
        assert_eq!(r(&[0, 0]), 0);
        assert_eq!(r(&[0, 3, 4]), 7);
        assert_eq!(r(&[3, 3, 4, 4]), 7);
        assert_eq!(r(&[3, 3, 3, 4]), 7);
        assert_eq!(r(&[3, 3, 3, 3, 4]), 6);
        assert_eq!(r(&[5]), 10);
    }
    #[test]
    fn identity_is_canonical_and_prefers_album_artist() {
        assert_eq!(
            AlbumRatingKey::new(" ÉCO ", "A"),
            AlbumRatingKey::new("e\u{301}co", "a")
        );
        assert_ne!(
            AlbumRatingKey::new("eco", "a"),
            AlbumRatingKey::new("éco", "a")
        );
        let m = TrackMetadata {
            album_artist: Some("Band".into()),
            artist: Some("Guest".into()),
            album: Some(" Record ".into()),
            ..Default::default()
        };
        assert_eq!(
            AlbumRatingKey::from_metadata(&m),
            AlbumRatingKey::new("band", "record")
        );
    }
}
