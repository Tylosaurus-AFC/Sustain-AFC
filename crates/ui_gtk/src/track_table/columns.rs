// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

use std::cmp::Ordering as CmpOrdering;
use std::time::SystemTime;

use sustain_app_runtime::compare_optional_text;
use sustain_i18n::{gettext, pgettext};

use super::inline_edit::EditableField;
use super::row::TrackTableRow;
use crate::date_format::format_system_time_short;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum TrackTableColumn {
    Checked,
    TrackName,
    Artist,
    Album,
    Genre,
    Lyrics,
    Year,
    Bpm,
    MusicKey,
    Bitrate,
    FileType,
    Duration,
    Rating,
    AlbumRating,
    Plays,
    Skips,
    LastPlayed,
    LastSkipped,
    DateAdded,
    TrackNumber,
    /// Sustain300e: fecha de reproducción en la vista Historial (de 173baa0d).
    DatePlayed,
}

// Sustain300e: estrellas y reproducciones junto al género, como en iTunes.
pub(super) const TRACK_TABLE_COLUMNS: &[TrackTableColumn] = &[
    TrackTableColumn::Checked,
    TrackTableColumn::TrackName,
    TrackTableColumn::Artist,
    TrackTableColumn::Album,
    TrackTableColumn::Genre,
    TrackTableColumn::Rating,
    TrackTableColumn::AlbumRating,
    TrackTableColumn::Plays,
    TrackTableColumn::Duration,
    TrackTableColumn::Year,
    TrackTableColumn::LastPlayed,
    TrackTableColumn::DateAdded,
    TrackTableColumn::Lyrics,
    TrackTableColumn::Bpm,
    TrackTableColumn::MusicKey,
    TrackTableColumn::Bitrate,
    TrackTableColumn::FileType,
    TrackTableColumn::Skips,
    TrackTableColumn::LastSkipped,
    TrackTableColumn::TrackNumber,
];

/// Sustain300e: columnas de la vista Historial: Fecha de reproducción primero (de 173baa0d).
pub(super) fn history_table_columns() -> Vec<TrackTableColumn> {
    std::iter::once(TrackTableColumn::DatePlayed)
        .chain(TRACK_TABLE_COLUMNS.iter().copied())
        .collect()
}

impl TrackTableColumn {
    pub(super) fn title(self) -> String {
        match self {
            Self::Checked => "✓".to_owned(),
            Self::TrackName => gettext("Track Name"),
            Self::Artist => gettext("Artist"),
            Self::Album => gettext("Album"),
            Self::Genre => gettext("Genre"),
            Self::Lyrics => gettext("Lyrics"),
            Self::Year => gettext("Year"),
            Self::Bpm => gettext("BPM"),
            Self::MusicKey => pgettext("musical key", "Key"),
            Self::Bitrate => gettext("Bitrate"),
            Self::FileType => pgettext("file type column", "Type"),
            Self::Duration => gettext("Duration"),
            Self::Rating => gettext("Rating"),
            Self::AlbumRating => gettext("Album Rating"),
            Self::Plays => gettext("Plays"),
            Self::Skips => gettext("Skips"),
            Self::LastPlayed => gettext("Last Played"),
            Self::LastSkipped => gettext("Last Skipped"),
            Self::DateAdded => gettext("Date Added"),
            Self::TrackNumber => gettext("Track #"),
            Self::DatePlayed => gettext("Date Played"),
        }
    }

    pub(super) fn action_name(self) -> &'static str {
        match self {
            Self::Checked => "checked",
            Self::TrackName => "track_name",
            Self::Artist => "artist",
            Self::Album => "album",
            Self::Genre => "genre",
            Self::Lyrics => "lyrics",
            Self::Year => "year",
            Self::Bpm => "bpm",
            Self::MusicKey => "music_key",
            Self::Bitrate => "bitrate",
            Self::FileType => "file_type",
            Self::Duration => "duration",
            Self::Rating => "rating",
            Self::AlbumRating => "album_rating",
            Self::Plays => "plays",
            Self::Skips => "skips",
            Self::LastPlayed => "last_played",
            Self::LastSkipped => "last_skipped",
            Self::DateAdded => "date_added",
            Self::TrackNumber => "track_number",
            Self::DatePlayed => "date_played",
        }
    }

    pub(super) fn default_width(self) -> i32 {
        match self {
            Self::Checked => 52,
            Self::TrackName => 280,
            Self::Artist => 180,
            Self::Album => 180,
            Self::Genre => 72,
            Self::Lyrics => 72,
            Self::Year => 50,
            Self::Bpm => 72,
            Self::MusicKey => 64,
            Self::Bitrate => 90,
            Self::FileType => 72,
            Self::Duration => 72,
            Self::Rating => 92,
            Self::AlbumRating => 140,
            Self::Plays => 60,
            Self::Skips => 76,
            Self::LastPlayed => 150,
            Self::LastSkipped => 120,
            Self::DateAdded => 120,
            Self::TrackNumber => 86,
            Self::DatePlayed => 140,
        }
    }

    // Sustain300e: los encabezados no imponen el ancho del texto traducido.
    pub(super) fn header_title(self) -> String {
        match self {
            Self::Plays => pgettext("short column header", "Plays"),
            Self::Duration => gettext("Time"),
            Self::Rating => gettext("Stars"),
            _ => self.title(),
        }
    }

    pub(super) fn minimum_width(self) -> i32 {
        match self {
            Self::TrackName => 90,
            Self::Artist | Self::Album => 60,
            Self::Genre => 55,
            Self::LastPlayed => 80,
            _ => self.default_width(),
        }
    }

    pub(super) fn expands(self) -> bool {
        matches!(
            self,
            Self::TrackName | Self::Artist | Self::Album | Self::Genre | Self::LastPlayed
        )
    }

    /// Sustain300e: parte del espacio de texto que recibe cada columna elástica (Nombre la mayor).
    pub(super) fn text_weight(self) -> i32 {
        match self {
            Self::TrackName => 40,
            Self::Artist | Self::Album => 25,
            Self::LastPlayed => 15,
            Self::Genre => 12,
            _ => 0,
        }
    }

    pub(super) fn default_visible(self) -> bool {
        // Skips and Last Skipped exist for users who care about the
        // signal but are noisier than most tracks need, so they ship
        // off by default. The user surfaces them through the column
        // selector menu like any other optional column. Music Key is
        // a niche analysis output most listeners don't think in terms
        // of, so it ships off by default too.
        !matches!(
            self,
            Self::AlbumRating
                | Self::Skips
                | Self::LastSkipped
                | Self::MusicKey
                | Self::Lyrics
                // Sustain300e: priorizar las columnas útiles en pantallas de 1366 px.
                // (estrellas y reproducciones a la vista); el resto, en el menú.
                | Self::Bpm
                | Self::Bitrate
                | Self::FileType
                | Self::TrackNumber
                | Self::DateAdded
                | Self::LastPlayed
        )
    }

    /// The metadata field this column edits inline, or `None` for columns
    /// that are derived, statistical, or otherwise read-only (Bitrate,
    /// Type, Duration, Rating — which has its own star widget — Plays,
    /// Skips, Last Played, Last Skipped, Date Added).
    pub(super) fn editable_field(self) -> Option<EditableField> {
        match self {
            Self::TrackName => Some(EditableField::Title),
            Self::Artist => Some(EditableField::Artist),
            Self::Album => Some(EditableField::Album),
            Self::Genre => Some(EditableField::Genre),
            Self::Year => Some(EditableField::Year),
            Self::Bpm => Some(EditableField::Bpm),
            Self::MusicKey => Some(EditableField::Key),
            Self::TrackNumber => Some(EditableField::TrackNumber),
            Self::Checked
            | Self::Bitrate
            | Self::FileType
            | Self::Lyrics
            | Self::Duration
            | Self::Rating
            | Self::AlbumRating
            | Self::Plays
            | Self::Skips
            | Self::LastPlayed
            | Self::LastSkipped
            | Self::DateAdded
            | Self::DatePlayed => None,
        }
    }

    pub(super) fn xalign(self) -> f32 {
        match self {
            Self::TrackName
            | Self::Artist
            | Self::Album
            | Self::Genre
            | Self::Lyrics
            | Self::FileType
            | Self::LastPlayed
            | Self::LastSkipped
            | Self::DateAdded
            | Self::DatePlayed => 0.0,
            Self::Checked | Self::MusicKey => 0.5,
            Self::Year
            | Self::Bpm
            | Self::Bitrate
            | Self::Duration
            | Self::Rating
            | Self::AlbumRating
            | Self::Plays
            | Self::Skips
            | Self::TrackNumber => 1.0,
        }
    }

    pub(super) fn text(self, row: &TrackTableRow) -> String {
        match self {
            Self::Checked => yes_no_text(row.checked),
            Self::TrackName => row.track_name.clone(),
            Self::Artist => row.artist.clone(),
            Self::Album => row.album.clone(),
            Self::Genre => row.genre.clone(),
            Self::Lyrics => yes_no_text(row.has_lyrics),
            Self::Year => optional_number_text(row.year),
            Self::Bpm => optional_number_text(row.bpm),
            Self::MusicKey => row.music_key.clone().unwrap_or_default(),
            Self::Bitrate => row
                .bitrate_kbps
                .map(|bitrate| format!("{bitrate} kbps"))
                .unwrap_or_default(),
            Self::FileType => row.file_type.label().to_owned(),
            Self::Duration => track_duration_text(row.duration_seconds),
            Self::Rating => row.rating.to_string(),
            Self::AlbumRating => row.album_rating.stars_text(),
            Self::Plays => row.plays.to_string(),
            Self::Skips => row.skips.to_string(),
            Self::LastPlayed => optional_date_text(row.last_played),
            Self::LastSkipped => optional_date_text(row.last_skipped),
            Self::DateAdded => optional_date_text(row.date_added),
            Self::TrackNumber => optional_number_text(row.track_number),
            Self::DatePlayed => optional_date_text(row.placement.played_at),
        }
    }

    pub(super) fn compare(self, left: &TrackTableRow, right: &TrackTableRow) -> CmpOrdering {
        match self {
            // Text columns order by keys collated at row-build time, so a
            // whole-table sort does no per-comparison normalization. The
            // columns with parallel "sort as" tags resolve them into their
            // keys (issue #13), so "The Beatles" files under B.
            Self::Checked => left.checked.cmp(&right.checked),
            Self::TrackName => left.track_name_sort_key.cmp(&right.track_name_sort_key),
            Self::Artist => left.artist_sort_key.cmp(&right.artist_sort_key),
            Self::Album => left.album_sort_key.cmp(&right.album_sort_key),
            Self::Genre => left.genre_sort_key.cmp(&right.genre_sort_key),
            Self::Lyrics => left.has_lyrics.cmp(&right.has_lyrics),
            Self::Year => left.year.cmp(&right.year),
            Self::Bpm => left.bpm.cmp(&right.bpm),
            Self::MusicKey => {
                compare_optional_text(left.music_key.as_deref(), right.music_key.as_deref())
            }
            Self::Bitrate => left.bitrate_kbps.cmp(&right.bitrate_kbps),
            Self::FileType => left.file_type.label().cmp(right.file_type.label()),
            Self::Duration => left.duration_seconds.cmp(&right.duration_seconds),
            Self::Rating => left.rating.cmp(&right.rating),
            Self::AlbumRating => left
                .album_rating
                .half_stars
                .cmp(&right.album_rating.half_stars),
            Self::Plays => left.plays.cmp(&right.plays),
            Self::Skips => left.skips.cmp(&right.skips),
            Self::LastPlayed => left.last_played.cmp(&right.last_played),
            Self::LastSkipped => left.last_skipped.cmp(&right.last_skipped),
            Self::DateAdded => left.date_added.cmp(&right.date_added),
            Self::TrackNumber => left.track_number.cmp(&right.track_number),
            Self::DatePlayed => left.placement.played_at.cmp(&right.placement.played_at),
        }
    }
}

// Sustain300e: columnas que se ocultan (en este orden) cuando el panel Parecidas deja poco espacio.
const HIDE_PRIORITY: [TrackTableColumn; 4] = [
    TrackTableColumn::LastPlayed,
    TrackTableColumn::Year,
    TrackTableColumn::Genre,
    TrackTableColumn::Plays,
];

/// Columnas a ocultar para que quepan los mínimos; (tipo, ancho, mínimo, elástica).
pub(super) fn columns_to_hide(
    available: i32,
    columns: &[(TrackTableColumn, i32, i32, bool)],
) -> Vec<TrackTableColumn> {
    let needed = |hidden: &[TrackTableColumn]| -> i32 {
        columns
            .iter()
            .filter(|c| !hidden.contains(&c.0))
            .map(|c| if c.3 { c.2 } else { c.1 })
            .sum()
    };
    let mut hidden = Vec::new();
    for kind in HIDE_PRIORITY {
        if available <= 0 || needed(&hidden) <= available {
            break;
        }
        if columns.iter().any(|c| c.0 == kind) {
            hidden.push(kind);
        }
    }
    hidden
}

// Sustain300e: los anchos guardados no pueden invertir la prioridad de Nombre.
pub(super) fn share_text_widths(available: i32, columns: &[(i32, i32, bool)]) -> Vec<i32> {
    // Primero cada columna elástica recibe su mínimo; el resto se reparte por peso. Así la suma no rebasa
    // el ancho disponible mientras quepan los mínimos (antes el mínimo se sumaba después y la última se cortaba).
    let fixed: i32 = columns.iter().filter(|c| !c.2).map(|c| c.0).sum();
    let minimums: i32 = columns.iter().filter(|c| c.2).map(|c| c.1).sum();
    let weight: i32 = columns.iter().filter(|c| c.2).map(|c| c.0).sum();
    // Sustain300e: si ni los mínimos caben (panel Parecidas abierto), todo se encoge en proporción
    // (con un piso) para no cortar columnas ni mostrar barra horizontal.
    if available > 0 && fixed + minimums > available {
        const FLOOR: i32 = 36;
        let total = fixed + minimums;
        return columns
            .iter()
            .map(|&(width, minimum, flexible)| {
                let base = if flexible { minimum } else { width };
                (base * available / total).max(FLOOR.min(base))
            })
            .collect();
    }
    let mut remaining = (available - fixed - minimums).max(0);
    let mut weight_left = weight;
    columns
        .iter()
        .map(|&(width, minimum, flexible)| {
            if !flexible {
                return width;
            }
            let extra = if weight_left > 0 {
                remaining * width / weight_left
            } else {
                0
            };
            remaining -= extra;
            weight_left -= width;
            minimum + extra
        })
        .collect()
}

fn optional_number_text<T: std::fmt::Display>(value: Option<T>) -> String {
    value.map(|value| value.to_string()).unwrap_or_default()
}

fn yes_no_text(value: bool) -> String {
    if value { gettext("Yes") } else { gettext("No") }
}

fn optional_date_text(value: Option<SystemTime>) -> String {
    value.and_then(format_system_time_short).unwrap_or_default()
}

fn track_duration_text(duration_seconds: u64) -> String {
    let hours = duration_seconds / 3_600;
    let minutes = duration_seconds % 3_600 / 60;
    let seconds = duration_seconds % 60;

    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_low_priority_columns_in_order() {
        use TrackTableColumn as C;
        let cols = [
            (C::TrackName, 100, 100, true),
            (C::Artist, 100, 100, true),
            (C::LastPlayed, 100, 100, false),
            (C::Year, 50, 50, false),
            (C::Genre, 80, 80, false),
            (C::Plays, 60, 60, false),
            (C::Duration, 50, 50, false),
        ];
        assert!(columns_to_hide(1000, &cols).is_empty());
        assert_eq!(columns_to_hide(500, &cols), vec![C::LastPlayed]);
        assert_eq!(
            columns_to_hide(380, &cols),
            vec![C::LastPlayed, C::Year, C::Genre]
        );
        let all = columns_to_hide(10, &cols);
        assert_eq!(all, vec![C::LastPlayed, C::Year, C::Genre, C::Plays]);
        assert!(!all.contains(&C::TrackName) && !all.contains(&C::Duration));
    }

    #[test]
    fn album_rating_is_optional_and_sorts_half_stars() {
        assert!(!TrackTableColumn::AlbumRating.default_visible());
        let mut low = TrackTableRow::test_row(1);
        let mut high = TrackTableRow::test_row(2);
        low.album_rating = sustain_app_runtime::AlbumRating {
            half_stars: 7,
            explicit: false,
        };
        high.album_rating = sustain_app_runtime::AlbumRating {
            half_stars: 8,
            explicit: true,
        };
        assert_eq!(
            TrackTableColumn::AlbumRating.compare(&low, &high),
            std::cmp::Ordering::Less
        );
    }

    #[test]
    fn compact_columns_fit_windows_with_sidebar() {
        let visible: Vec<_> = TRACK_TABLE_COLUMNS
            .iter()
            .copied()
            .filter(|c| c.default_visible() || *c == TrackTableColumn::LastPlayed)
            .collect();
        let requests: Vec<_> = visible
            .iter()
            .map(|c| {
                (
                    if c.expands() {
                        c.text_weight()
                    } else {
                        c.default_width()
                    },
                    c.minimum_width(),
                    c.expands(),
                )
            })
            .collect();
        for window in [1050, 1366, 1920] {
            let budget = window - 240 - 26 - 24;
            let widths = share_text_widths(budget, &requests);
            assert_eq!(widths.iter().sum::<i32>(), budget);
            for (column, width) in visible.iter().zip(&widths) {
                assert!(*width >= column.minimum_width());
                if !column.expands() {
                    assert_eq!(*width, column.default_width());
                }
            }
            // Nombre siempre es la columna más ancha.
            // Nombre siempre es la más ancha de las elásticas.
            assert!(
                requests
                    .iter()
                    .zip(&widths)
                    .filter(|(r, _)| r.2)
                    .all(|(_, w)| widths[1] >= *w)
            );
            assert!(widths[1] > widths[2]);
            assert!(widths[1] > widths[3]);
        }
    }

    #[test]
    fn table_columns_match_the_product_contract() {
        let titles: Vec<String> = TRACK_TABLE_COLUMNS
            .iter()
            .map(|column| column.title())
            .collect();

        assert_eq!(
            titles,
            vec![
                "✓",
                "Track Name",
                "Artist",
                "Album",
                "Genre",
                "Rating",
                "Album Rating",
                "Plays",
                "Duration",
                "Year",
                "Last Played",
                "Date Added",
                "Lyrics",
                "BPM",
                "Key",
                "Bitrate",
                "Type",
                "Skips",
                "Last Skipped",
                "Track #",
            ]
        );
    }

    #[test]
    fn table_columns_have_stable_action_names() {
        let action_names: Vec<&str> = TRACK_TABLE_COLUMNS
            .iter()
            .map(|column| column.action_name())
            .collect();

        assert_eq!(
            action_names,
            vec![
                "checked",
                "track_name",
                "artist",
                "album",
                "genre",
                "rating",
                "album_rating",
                "plays",
                "duration",
                "year",
                "last_played",
                "date_added",
                "lyrics",
                "bpm",
                "music_key",
                "bitrate",
                "file_type",
                "skips",
                "last_skipped",
                "track_number",
            ]
        );
    }

    #[test]
    fn track_duration_text_uses_minutes_until_an_hour() {
        assert_eq!(track_duration_text(244), "4:04");
    }

    #[test]
    fn track_duration_text_uses_hours_when_needed() {
        assert_eq!(track_duration_text(3_904), "1:05:04");
    }

    #[test]
    fn lyrics_column_is_hidden_by_default_and_uses_yes_no_text() {
        assert!(!TrackTableColumn::Lyrics.default_visible());
        assert_eq!(yes_no_text(true), "Yes");
        assert_eq!(yes_no_text(false), "No");
    }
}
