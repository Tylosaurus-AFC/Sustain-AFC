// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Flat inputs for the catalogue writer.
//!
//! The caller translates its library into these plain values; the writer
//! never sees a library model, a path on the host, or a transport.

use crate::artwork::CoverId;

/// The audio container of a track, as the catalogue files it. The
/// catalogue tells formats apart by file extension; the iPod finds the
/// codec in the file itself when it plays it, so AAC and Apple Lossless —
/// both MPEG-4 audio — share one type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileType {
    Mp3,
    Mpeg4,
    /// Sustain300e: video musical MPEG-4 (H.264 ≤ 640×480 + AAC).
    Mpeg4Video,
    Wav,
    Aiff,
}

impl FileType {
    /// The type of a file with this extension (no dot, any case), or `None`
    /// when classic iPods cannot play the format.
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension.to_ascii_lowercase().as_str() {
            "mp3" => Some(Self::Mp3),
            "m4a" | "m4b" => Some(Self::Mpeg4),
            "m4v" | "mp4" => Some(Self::Mpeg4Video),
            "wav" => Some(Self::Wav),
            "aif" | "aiff" => Some(Self::Aiff),
            _ => None,
        }
    }

    /// The four-character marker the track record carries: the extension,
    /// upper-cased and space-padded, as libgpod derives it.
    pub(crate) const fn marker(self) -> [u8; 4] {
        match self {
            Self::Mp3 => *b"MP3 ",
            Self::Mpeg4 => *b"M4A ",
            Self::Mpeg4Video => *b"M4V ",
            Self::Wav => *b"WAV ",
            Self::Aiff => *b"AIFF",
        }
    }

    /// The human-readable kind, shown by iTunes-style tools.
    pub(crate) const fn kind(self) -> &'static str {
        match self {
            Self::Mp3 => "MPEG audio file",
            Self::Mpeg4 => "MPEG-4 audio file",
            Self::Mpeg4Video => "MPEG-4 video file",
            Self::Wav => "WAV audio file",
            Self::Aiff => "AIFF audio file",
        }
    }
}

/// One track of the catalogue. Text fields that are `None` or blank are
/// left out of the record, as libgpod does.
#[derive(Clone, Debug)]
pub struct IpodTrack {
    /// Sustain300e: letra incluida en el archivo y en Extras.itdb del nano.
    pub lyrics: Option<String>,
    pub options: sustain_domain::SongOptions,
    /// Sustain300e: metadatos de podcast, separados de Genius y música.
    pub podcast: Option<PodcastInfo>,
    /// The track's persistent 64-bit id. Nonzero, unique in the library,
    /// and stable across syncs.
    pub dbid: u64,
    /// The audio file, relative to the iPod's root, `/`-separated (e.g.
    /// `iPod_Control/Music/F07/S2K.mp3`).
    pub location: String,
    pub file_type: FileType,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub composer: Option<String>,
    pub comment: Option<String>,
    /// The "sort as" overrides; the browse menus order by these when set.
    pub sort_title: Option<String>,
    pub sort_artist: Option<String>,
    pub sort_album: Option<String>,
    pub sort_album_artist: Option<String>,
    pub sort_composer: Option<String>,
    pub compilation: bool,
    /// 0 (unrated) through 5 stars.
    pub rating_stars: u8,
    /// Sustain300e: valoración efectiva del álbum, escala 0–100; SQLite del nano.
    pub album_rating: u8,
    pub track_number: Option<u32>,
    pub track_total: Option<u32>,
    pub disc_number: Option<u32>,
    pub disc_total: Option<u32>,
    pub year: Option<u32>,
    pub duration_ms: u32,
    pub size_bytes: u32,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate_hz: u16,
    /// When the track entered the library, as seconds since the Unix epoch.
    pub date_added: Option<i64>,
    /// Veces reproducida y saltada (Sustain300e: se conservan al sincronizar).
    pub play_count: u32,
    pub skip_count: u32,
    /// Última reproducción / último salto, en segundos desde la época Unix.
    pub last_played: Option<i64>,
    pub last_skipped: Option<i64>,
    /// Sound Check (`soundcheck` de libgpod); 0 = sin ajuste.
    pub sound_check: u32,
    /// The track's cover, registered in the sync's [`CoverSet`](crate::CoverSet).
    pub cover: Option<CoverId>,
    /// Sustain300e: el id Genius (`mhit +0x1E4`, u64) con el que la pista
    /// se busca en `Extras.itdb`; 0 = sin Genius (ver docs/GENIUS.md).
    pub genius_id: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PodcastInfo {
    pub media_url: String,
    pub feed_url: String,
    pub guid: String,
    pub bookmark_ms: u32,
    pub listened: bool,
    /// Sustain300e: fecha de publicación (segundos desde la época Unix, hora local del iPod).
    pub published_at: Option<i64>,
}

/// Sustain300e: lo que la iTunesDB lleva para que el firmware ofrezca
/// "Iniciar Genius": los tamaños de lista (`mhbd +0xA4/+0xA6`) y el dataset 9
/// con el `genius_cuid` (32 caracteres hexadecimales, como lo escribe iTunes).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GeniusHeader {
    /// Canciones por lista (iTunes: 25).
    pub target: u16,
    /// Mínimo para ofrecer la lista (iTunes: 10).
    pub minimum: u16,
    /// El `genius_cuid` (32 bytes ASCII).
    pub cuid: [u8; 32],
}

/// One playlist: a name, a persistent id, and its tracks as indices into
/// the library's track list, in order. A track may appear more than once.
#[derive(Clone, Debug)]
pub struct IpodPlaylist {
    /// Nonzero, unique among the library's playlists (the master playlist
    /// included), and stable across syncs.
    pub id: u64,
    pub name: String,
    pub track_indices: Vec<usize>,
    /// Sustain300e: reglas de lista inteligente que el firmware evalúa por sí
    /// mismo (MHOD 50/51, como las escribe libgpod). `None`: lista fija.
    pub smart: Option<SmartRules>,
}

/// Una lista inteligente del iPod, en los términos de libgpod (`Itdb_SPLPref`
/// y `Itdb_SPLRules`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SmartRules {
    /// "Actualizar en vivo".
    pub live: bool,
    /// Sustain300e: "Solo canciones marcadas" (`match_checked_only`, byte +0x24 de MHOD 50).
    pub checked_only: bool,
    /// `true`: cumple cualquiera; `false`: cumple todas.
    pub match_any: bool,
    pub rules: Vec<SmartRule>,
    pub limit: Option<SmartLimit>,
}

/// Límite por número de canciones; `sort` es un `ITDB_LIMITSORT_*` (el bit
/// alto, 0x8000_0000, pide el orden inverso).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SmartLimit {
    pub sort: u32,
    pub songs: u32,
}

/// Una regla: `field` es un `ITDB_SPLFIELD_*`, `action` un `ITDB_SPLACTION_*`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SmartRule {
    pub field: u32,
    pub action: u32,
    pub value: SmartValue,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SmartValue {
    Text(String),
    /// `from` y `date` como `fromvalue`/`fromdate`; `units` como `fromunits`;
    /// `to_date` como `todate` (en reglas relativas el firmware usa 0 para "hoy").
    Number {
        from: u64,
        date: i64,
        units: u64,
        to_date: i64,
    },
}

/// `fromvalue` de las reglas "en los últimos …" (`ITDB_SPL_DATE_IDENTIFIER`).
pub const SPL_DATE_IDENTIFIER: u64 = 0x2dae_2dae_2dae_2dae;

/// A whole catalogue.
#[derive(Clone, Debug)]
pub struct IpodLibrary {
    /// The library's name, shown by the iPod as the name of its master
    /// playlist — the device's own name.
    pub name: String,
    /// The library's persistent id.
    pub library_id: u64,
    /// The master playlist's persistent id.
    pub master_playlist_id: u64,
    /// Every track, in the order the master playlist lists them.
    pub tracks: Vec<IpodTrack>,
    pub playlists: Vec<IpodPlaylist>,
    /// Sustain300e: Genius activo en el aparato (con su `Extras.itdb`).
    pub genius: Option<GeniusHeader>,
    /// Sustain300e: Mezclas Genius (docs/GENIUS-MIXES.md). En la iTunesDB son `mhyp` con `+0x52 = 32` y un
    /// MHOD 2 de artistas; en el `Library.itdb` del nano, contenedores `distinguished_kind = 32` (como iTunes).
    pub genius_mixes: Vec<IpodGeniusMix>,
}

/// Una Mezcla Genius: hasta 100 canciones (iTunes escribió hasta 100 en el nano 6G).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IpodGeniusMix {
    /// Persistente y estable entre sincronizaciones (deriva de la clave del mix).
    pub id: u64,
    pub name: String,
    /// Tres artistas separados por ",,," (así lo escribe iTunes; el iPod los muestra bajo el nombre).
    pub description: String,
    pub track_indices: Vec<usize>,
}
