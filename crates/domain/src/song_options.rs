// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

// Sustain300e: tipo de medio por pista (Información → Opciones → Tipo de medio).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MediaType {
    #[default]
    Music,
    MusicVideo,
    Movie,
    TvShow,
    HomeVideo,
    /// Sustain300e: nota de voz (no hace scrobble en Last.fm ni entra como música al iPod).
    VoiceMemo,
}

impl MediaType {
    pub const ALL: [Self; 6] = [
        Self::Music,
        Self::MusicVideo,
        Self::Movie,
        Self::TvShow,
        Self::HomeVideo,
        Self::VoiceMemo,
    ];

    pub const fn as_db_str(self) -> &'static str {
        match self {
            Self::Music => "music",
            Self::MusicVideo => "music_video",
            Self::Movie => "movie",
            Self::TvShow => "tv_show",
            Self::HomeVideo => "home_video",
            Self::VoiceMemo => "voice_memo",
        }
    }

    pub fn from_db_str(value: &str) -> Self {
        match value {
            "music_video" => Self::MusicVideo,
            "movie" => Self::Movie,
            "tv_show" => Self::TvShow,
            "home_video" => Self::HomeVideo,
            "voice_memo" => Self::VoiceMemo,
            _ => Self::Music,
        }
    }

    /// Devuelve `true` para cualquier tipo de video.
    pub const fn is_video(self) -> bool {
        matches!(
            self,
            Self::MusicVideo | Self::Movie | Self::TvShow | Self::HomeVideo
        )
    }

    /// Tipo de medio inicial al importar por extensión (`.m4v`/`.mp4` → video).
    pub fn from_extension(extension: &str) -> Self {
        match extension.to_ascii_lowercase().as_str() {
            "m4v" | "mp4" => Self::Movie,
            _ => Self::Music,
        }
    }
}

// Sustain300e: opciones de reproducción y tipo de medio, sin modificar las etiquetas del audio.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SongOptions {
    /// Sustain300e: tipo de medio persistente; independiente del género editable.
    pub audiobook: bool,
    pub start_ms: Option<u32>,
    pub stop_ms: Option<u32>,
    pub remember_position: bool,
    pub skip_shuffle: bool,
    pub gapless_album: bool,
    pub volume_percent: i16,
    pub bookmark_ms: u32,
    pub media_type: MediaType,
    pub tv_show: Option<String>,
    pub season_number: Option<u32>,
    pub episode_number: Option<u32>,
    /// Sustain300e: marca de contenido explícito para el iPod (`0 = ninguno, 1 = explícito, 2 = limpio`).
    pub explicit_flag: u8,
}

impl SongOptions {
    /// Sustain300e: código de tipo iTunes, compartido por listas y sincronización.
    pub fn itunes_media_kind(&self, podcast: bool, video_file: bool) -> u32 {
        if podcast {
            // Sustain300e: Video Podcast combina las banderas película y podcast.
            return if video_file { 6 } else { 4 };
        }
        if self.audiobook {
            return 8;
        }
        match self.media_type {
            MediaType::MusicVideo => 32,
            MediaType::Movie | MediaType::HomeVideo => 2,
            MediaType::TvShow => 64,
            MediaType::VoiceMemo => 8,
            MediaType::Music => {
                if video_file {
                    32
                } else {
                    1
                }
            }
        }
    }
    pub fn remember_position(&self) -> bool {
        self.audiobook || self.remember_position
    }
    pub fn skip_shuffle(&self) -> bool {
        self.audiobook || self.skip_shuffle
    }
    pub fn valid(&self, duration_ms: Option<u32>) -> bool {
        (-100..=100).contains(&self.volume_percent)
            && self
                .stop_ms
                .is_none_or(|stop| stop > self.start_ms.unwrap_or(0))
            && duration_ms.is_none_or(|duration| {
                self.start_ms.is_none_or(|start| start < duration)
                    && self.stop_ms.is_none_or(|stop| stop <= duration)
            })
    }

    pub fn initial_position_ms(&self) -> u32 {
        let start = self.start_ms.unwrap_or(0);
        if self.remember_position()
            && self.bookmark_ms >= start
            && self.stop_ms.is_none_or(|stop| self.bookmark_ms < stop)
        {
            self.bookmark_ms
        } else {
            start
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Sustain300e: la clasificación debe coincidir con el MHIT y las reglas vivas.
    #[test]
    fn tipos_itunes_y_precedencia_del_podcast() {
        for (media_type, expected) in [
            (MediaType::Music, 1),
            (MediaType::MusicVideo, 32),
            (MediaType::Movie, 2),
            (MediaType::HomeVideo, 2),
            (MediaType::TvShow, 64),
            (MediaType::VoiceMemo, 8),
        ] {
            let mut options = SongOptions {
                media_type,
                ..Default::default()
            };
            assert_eq!(options.itunes_media_kind(false, false), expected);
            assert_eq!(options.itunes_media_kind(true, true), 6);
            assert_eq!(options.itunes_media_kind(true, false), 4);
            options.audiobook = true;
            assert_eq!(options.itunes_media_kind(false, true), 8);
            assert_eq!(options.itunes_media_kind(true, true), 6);
        }
        assert_eq!(SongOptions::default().itunes_media_kind(false, true), 32);
    }
    #[test]
    fn validates_bounds_and_resumes_inside_range() {
        let mut options = SongOptions {
            start_ms: Some(1000),
            stop_ms: Some(5000),
            remember_position: true,
            bookmark_ms: 3000,
            ..Default::default()
        };
        assert!(options.valid(Some(6000)));
        assert_eq!(options.initial_position_ms(), 3000);
        options.bookmark_ms = 5000;
        assert_eq!(options.initial_position_ms(), 1000);
        options.stop_ms = Some(1000);
        assert!(!options.valid(None));
        options.stop_ms = Some(7000);
        assert!(!options.valid(Some(6000)));
    }

    // Sustain300e: ida y vuelta de serialización de MediaType y clasificación de video.
    #[test]
    fn media_type_round_trip_and_video_classification() {
        for media_type in MediaType::ALL {
            assert_eq!(MediaType::from_db_str(media_type.as_db_str()), media_type);
        }
        assert_eq!(MediaType::from_db_str("music"), MediaType::Music);
        assert_eq!(MediaType::from_db_str("voice_memo"), MediaType::VoiceMemo);
        assert_eq!(MediaType::from_db_str("desconocido"), MediaType::Music);
        assert!(!MediaType::Music.is_video());
        assert!(!MediaType::VoiceMemo.is_video());
        assert!(MediaType::MusicVideo.is_video());
        assert!(MediaType::Movie.is_video());
        assert!(MediaType::TvShow.is_video());
        assert!(MediaType::HomeVideo.is_video());
    }
}
