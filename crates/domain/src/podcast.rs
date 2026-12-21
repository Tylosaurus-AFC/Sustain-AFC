// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: podcasts independientes de la biblioteca musical.

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PodcastEpisode {
    pub checked: bool,
    pub explicit: Option<bool>,
    pub downloaded_bytes: u64,
    pub description: String,
    pub id: i64,
    pub guid: String,
    pub title: String,
    pub media_url: String,
    pub published: String,
    pub duration_seconds: u64,
    pub position_seconds: u64,
    pub listened: bool,
    pub downloaded_path: Option<String>,
    /// Sustain300e: URL de imagen propia del episodio (`itunes:image` del `<item>`).
    pub artwork_url: Option<String>,
    /// Sustain300e: ruta local cacheada en disco para la carátula del episodio.
    pub artwork_path: Option<std::path::PathBuf>,
}

impl PodcastEpisode {
    /// Sustain300e: una duración desconocida nunca implica episodio escuchado.
    pub fn record_position(&mut self, seconds: u64) {
        self.position_seconds = if self.duration_seconds == 0 {
            seconds
        } else {
            seconds.min(self.duration_seconds)
        };
        if self.duration_seconds > 0
            && u128::from(self.position_seconds) * 10 >= u128::from(self.duration_seconds) * 9
        {
            self.listened = true;
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PodcastFeed {
    pub author: String,
    pub description: String,
    pub title: String,
    pub artwork_url: Option<String>,
    pub youtube: bool,
    /// Orden del feed, del más reciente al más antiguo.
    pub episodes: Vec<PodcastEpisode>,
}

/// Sustain300e: solo archivos descargados; el límite es por programa.
pub fn podcast_sync_selection(feed: &PodcastFeed, latest: Option<usize>) -> Vec<&PodcastEpisode> {
    feed.episodes
        .iter()
        .filter(|episode| episode.checked)
        .filter(|episode| latest.is_some() || !episode.listened)
        .take(latest.unwrap_or(usize::MAX))
        .filter(|episode| episode.downloaded_path.is_some())
        .collect()
}

/// Sustain300e: valores por omisión para suscripciones nuevas; cero desactiva la revisión.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PodcastDefaults {
    pub refresh_minutes: u32,
    pub auto_download: i32,
    /// 0: todos, -1: sin reproducir, >0: los últimos N.
    pub keep_limit: i32,
}
impl Default for PodcastDefaults {
    fn default() -> Self {
        Self {
            refresh_minutes: 180,
            auto_download: 3,
            keep_limit: 0,
        }
    }
}
impl PodcastDefaults {
    pub fn normalized(mut self) -> Self {
        if ![0, 60, 180, 1440, 10080].contains(&self.refresh_minutes) {
            self.refresh_minutes = 180;
        }
        if ![-1, 0, 1, 3, 5].contains(&self.auto_download) {
            self.auto_download = 3;
        }
        self.keep_limit = self.keep_limit.clamp(-1, 1000);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn position_marks_ninety_percent_and_survives_rewind() {
        let mut episode = PodcastEpisode {
            checked: true,
            explicit: None,
            downloaded_bytes: 0,
            description: String::new(),
            id: 0,
            guid: "one".into(),
            title: "One".into(),
            media_url: "https://example.org/one.mp3".into(),
            published: String::new(),
            duration_seconds: 100,
            position_seconds: 0,
            listened: false,
            downloaded_path: None,
            artwork_url: None,
            artwork_path: None,
        };
        episode.record_position(89);
        assert!(!episode.listened);
        episode.record_position(90);
        assert!(episode.listened);
        episode.record_position(12);
        assert!(episode.listened);
        episode.duration_seconds = 0;
        episode.listened = false;
        episode.record_position(u64::MAX);
        assert!(!episode.listened);
    }

    #[test]
    fn ipod_selection_limits_each_program_before_filtering_downloads() {
        let episode = |id: i64, listened: bool, downloaded: bool| PodcastEpisode {
            checked: true,
            explicit: None,
            downloaded_bytes: 0,
            description: String::new(),
            id,
            guid: id.to_string(),
            title: String::new(),
            media_url: String::new(),
            published: String::new(),
            duration_seconds: 100,
            position_seconds: 0,
            listened,
            downloaded_path: downloaded.then(|| "/tmp/test.mp3".into()),
            artwork_url: None,
            artwork_path: None,
        };
        let mut feed = PodcastFeed {
            author: String::new(),
            description: String::new(),
            title: "Programa".into(),
            artwork_url: None,
            youtube: false,
            episodes: vec![
                episode(1, true, true),
                episode(2, false, false),
                episode(3, false, true),
            ],
        };
        assert_eq!(
            podcast_sync_selection(&feed, None)
                .iter()
                .map(|episode| episode.id)
                .collect::<Vec<_>>(),
            vec![3]
        );
        assert_eq!(
            podcast_sync_selection(&feed, Some(2))
                .iter()
                .map(|episode| episode.id)
                .collect::<Vec<_>>(),
            vec![1]
        );
        assert!(podcast_sync_selection(&feed, Some(0)).is_empty());
        feed.episodes[2].checked = false;
        assert!(podcast_sync_selection(&feed, None).is_empty());
    }
}

// Sustain300e: elimina únicamente las fórmulas publicitarias del alojamiento.
pub fn clean_podcast_description(value: &str) -> String {
    // Algunos canales dejan entidades HTML escapadas dos veces. `&amp;` va al
    // final para no decodificar de más.
    value
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
        .lines()
        .filter_map(|line| {
            let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
            let lower = line.to_ascii_lowercase();
            let index = [
                "hosted by simplecast",
                "hosted on acast",
                "learn more about your ad choices",
                "see https://pcm.adswizz.com",
                "pcm.adswizz.com",
                "for information about our collection and use of personal data",
                "privacy & opt-out",
                "acast.com/privacy",
                "megaphone.fm/adchoices",
            ]
            .iter()
            .filter_map(|marker| lower.find(marker))
            .min();
            let kept = index.map_or(line.as_str(), |index| &line[..index]).trim();
            (!kept.is_empty()).then(|| kept.to_owned())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod description_tests {
    use super::clean_podcast_description;
    #[test]
    fn leftover_html_entities_are_decoded() {
        assert_eq!(
            clean_podcast_description("Uno,&nbsp;dos &amp; &quot;tres&quot;"),
            "Uno, dos & \"tres\""
        );
    }
    #[test]
    fn hosting_ads_disappear_without_losing_episode_text() {
        for ad in [
            "Hosted by Simplecast, an AdsWizz company. See https://pcm.adswizz.com/policy",
            "Hosted on Acast. See acast.com/privacy",
            "Learn more about your ad choices. Visit megaphone.fm/adchoices",
        ] {
            assert_eq!(
                clean_podcast_description(&format!(
                    "Resumen del episodio.\n{ad}\nInvitado y enlaces."
                )),
                "Resumen del episodio. Invitado y enlaces."
            );
            assert_eq!(
                clean_podcast_description(&format!("Resumen del episodio. {ad}")),
                "Resumen del episodio."
            );
        }
        assert_eq!(
            clean_podcast_description("Hablamos sobre Acast y Simplecast."),
            "Hablamos sobre Acast y Simplecast."
        );
        // Enlace HTML partido en renglones: "See <a>pcm.adswizz.com</a> for information…".
        assert_eq!(
            clean_podcast_description(
                "Resumen.
Hosted by Simplecast, an AdsWizz company. See
pcm.adswizz.com
for information about our collection and use of personal data for advertising."
            ),
            "Resumen."
        );
        assert_eq!(
            clean_podcast_description(
                "for information about our collection and use of personal data for advertising."
            ),
            ""
        );
    }
}
