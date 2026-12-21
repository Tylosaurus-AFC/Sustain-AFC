// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Sustain300e: estadísticas enriquecidas de escucha a partir de la base local
//! (`play_events` y, como respaldo cuando aún no hay eventos, los contadores
//! de `tracks`).
//!
//! Cálculo puro sin dependencias de UI ni zona horaria: el llamador entrega
//! `date_of_unix` para proyectar marcas Unix al calendario local
//! `(año, mes 1..=12, número de día civil)`.

use std::collections::{BTreeSet, HashMap};
use std::time::UNIX_EPOCH;

use crate::{PlayEvent, PlaySource, Track, TrackId};

/// Número máximo de entradas en cada ranking de "Tu año en música".
const TOP_YEAR_LIMIT: usize = 5;

/// Número máximo de canciones redescubiertas mostradas.
const REDISCOVERED_LIMIT: usize = 6;

/// Días mínimos sin sonar para considerar que una canción fue redescubierta.
const REDISCOVERED_MIN_GAP_DAYS: i64 = 90;

/// Ventana reciente (en días desde hoy) para mostrar canciones redescubiertas.
const REDISCOVERED_RECENT_WINDOW_DAYS: i64 = 90;

/// Primer año válido para agrupar décadas de lanzamiento.
const FIRST_RECORDING_YEAR: i32 = 1860;

/// Resultado completo de las estadísticas enriquecidas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichListeningStatistics {
    pub selected_year: i32,
    pub available_years: Vec<i32>,
    pub year_in_music: YearInMusic,
    pub listening_streak: ListeningStreak,
    pub rediscovered_tracks: Vec<RediscoveredTrack>,
    pub device_comparison: DevicePlayComparison,
    /// `true` cuando `play_events` está vacío y se aproximó con `tracks`.
    pub uses_fallback_counters: bool,
}

/// Resumen "Tu año en música" para un año calendario.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YearInMusic {
    pub year: i32,
    pub total_plays: u64,
    pub total_minutes: u64,
    /// Minutos escuchados por mes (índice 0 = enero .. 11 = diciembre).
    pub monthly_minutes: [u64; 12],
    pub top_artists: Vec<RankedStat>,
    pub top_tracks: Vec<RankedTrackStat>,
    pub top_genres: Vec<RankedStat>,
    pub top_decades: Vec<RankedDecadeStat>,
}

/// Entrada de ranking por texto (artista o género).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RankedStat {
    pub label: String,
    pub plays: u64,
    pub minutes: u64,
}

/// Entrada de ranking por canción.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RankedTrackStat {
    pub track_id: TrackId,
    pub title: String,
    pub artist: String,
    pub plays: u64,
    pub minutes: u64,
}

/// Entrada de ranking por década de lanzamiento (p. ej. `1990` para los 90s).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RankedDecadeStat {
    pub decade: i32,
    pub plays: u64,
    pub minutes: u64,
}

/// Racha de días escuchando música.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListeningStreak {
    pub current_days: u32,
    pub longest_days: u32,
    pub active_days_total: u32,
}

/// Canción escuchada recientemente tras un largo periodo sin sonar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RediscoveredTrack {
    pub track_id: TrackId,
    pub title: String,
    pub artist: String,
    pub dormant_days: u32,
    pub last_played_unix: i64,
}

/// Comparación de reproducciones entre laptop e iPod.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DevicePlayComparison {
    pub laptop_plays: u64,
    pub ipod_plays: u64,
    pub laptop_minutes: u64,
    pub ipod_minutes: u64,
    pub recorded_events: bool,
}

/// Fecha civil descompuesta para un instante Unix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalCalendarDate {
    pub year: i32,
    /// Mes en rango `1..=12`.
    pub month: u8,
    /// Número de día entero creciente en 1 cada día calendario (para rachas).
    pub day_index: i64,
}

/// Calcula las estadísticas enriquecidas a partir de `tracks` y `events`.
pub fn compute_rich_statistics(
    tracks: &[Track],
    events: &[PlayEvent],
    now_unix: i64,
    requested_year: Option<i32>,
    date_of_unix: impl Fn(i64) -> Option<LocalCalendarDate>,
) -> RichListeningStatistics {
    let today = date_of_unix(now_unix).unwrap_or(LocalCalendarDate {
        year: 2026,
        month: 1,
        day_index: now_unix.div_euclid(86_400),
    });
    let track_by_id: HashMap<TrackId, &Track> = tracks.iter().map(|t| (t.id, t)).collect();

    let uses_fallback_counters = events.is_empty();
    let effective_events: Vec<PlayEvent> = if uses_fallback_counters {
        fallback_events_from_tracks(tracks)
    } else {
        events.to_vec()
    };

    let mut years_set: BTreeSet<i32> = BTreeSet::new();
    years_set.insert(today.year);
    for event in &effective_events {
        if let Some(date) = date_of_unix(event.played_at_unix) {
            years_set.insert(date.year);
        }
    }
    let available_years: Vec<i32> = years_set.into_iter().rev().collect();
    let selected_year = requested_year
        .filter(|y| available_years.contains(y))
        .unwrap_or(today.year);

    let year_in_music = compute_year_in_music(
        selected_year,
        &effective_events,
        &track_by_id,
        &date_of_unix,
    );
    let listening_streak = compute_streak(&effective_events, today.day_index, &date_of_unix);
    let rediscovered_tracks =
        compute_rediscovered(tracks, events, &track_by_id, today.day_index, &date_of_unix);
    let device_comparison = if uses_fallback_counters {
        let total_plays: u64 = tracks.iter().map(|t| t.statistics.play_count).sum();
        let total_secs: u64 = tracks
            .iter()
            .map(|t| {
                t.statistics
                    .play_count
                    .saturating_mul(track_duration_secs(t))
            })
            .sum();
        DevicePlayComparison {
            laptop_plays: total_plays,
            ipod_plays: 0,
            laptop_minutes: total_secs / 60,
            ipod_minutes: 0,
            recorded_events: false,
        }
    } else {
        compute_device_comparison(events, &track_by_id)
    };

    RichListeningStatistics {
        selected_year,
        available_years,
        year_in_music,
        listening_streak,
        rediscovered_tracks,
        device_comparison,
        uses_fallback_counters,
    }
}

fn fallback_events_from_tracks(tracks: &[Track]) -> Vec<PlayEvent> {
    tracks
        .iter()
        .filter_map(|track| {
            if track.statistics.play_count == 0 {
                return None;
            }
            let last_played = track.statistics.last_played_at?;
            let unix =
                i64::try_from(last_played.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()?;
            Some(PlayEvent {
                track_id: track.id,
                played_at_unix: unix,
                source: PlaySource::Laptop,
                play_count: track.statistics.play_count,
            })
        })
        .collect()
}

fn track_duration_secs(track: &Track) -> u64 {
    track.metadata.duration.map(|d| d.as_secs()).unwrap_or(0)
}

fn display_title(track: &Track) -> String {
    track
        .metadata
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            track
                .location
                .relative_path
                .as_path()
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Unknown Track")
                .to_owned()
        })
}

fn display_artist(track: &Track) -> String {
    track
        .metadata
        .artist
        .as_deref()
        .or(track.metadata.album_artist.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Unknown Artist")
        .to_owned()
}

fn compute_year_in_music(
    year: i32,
    events: &[PlayEvent],
    track_by_id: &HashMap<TrackId, &Track>,
    date_of_unix: &impl Fn(i64) -> Option<LocalCalendarDate>,
) -> YearInMusic {
    let mut total_plays: u64 = 0;
    let mut total_secs: u64 = 0;
    let mut monthly_secs: [u64; 12] = [0; 12];
    let mut artists: HashMap<String, (u64, u64)> = HashMap::new();
    let mut tracks_map: HashMap<TrackId, (u64, u64)> = HashMap::new();
    let mut genres: HashMap<String, (u64, u64)> = HashMap::new();
    let mut decades: HashMap<i32, (u64, u64)> = HashMap::new();

    for event in events {
        let Some(date) = date_of_unix(event.played_at_unix) else {
            continue;
        };
        if date.year != year {
            continue;
        }
        let Some(&track) = track_by_id.get(&event.track_id) else {
            continue;
        };
        let plays = event.play_count;
        let secs = plays.saturating_mul(track_duration_secs(track));
        total_plays = total_plays.saturating_add(plays);
        total_secs = total_secs.saturating_add(secs);

        if (1..=12).contains(&date.month) {
            let idx = usize::from(date.month - 1);
            monthly_secs[idx] = monthly_secs[idx].saturating_add(secs);
        }

        // Sustain300e: las notas de voz y otros archivos sin artista no compiten
        // entre los artistas más escuchados.
        let artist_name = display_artist(track);
        if artist_name != "Unknown Artist" {
            let artist_entry = artists.entry(artist_name).or_insert((0, 0));
            artist_entry.0 = artist_entry.0.saturating_add(plays);
            artist_entry.1 = artist_entry.1.saturating_add(secs);
        }

        let track_entry = tracks_map.entry(track.id).or_insert((0, 0));
        track_entry.0 = track_entry.0.saturating_add(plays);
        track_entry.1 = track_entry.1.saturating_add(secs);

        if let Some(raw_genre) = track.metadata.genre.as_deref() {
            for part in raw_genre
                .split('/')
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let genre_entry = genres.entry(part.to_owned()).or_insert((0, 0));
                genre_entry.0 = genre_entry.0.saturating_add(plays);
                genre_entry.1 = genre_entry.1.saturating_add(secs);
            }
        }

        if let Some(release_year) = track.metadata.year.filter(|y| *y >= FIRST_RECORDING_YEAR) {
            let decade = release_year - release_year.rem_euclid(10);
            let decade_entry = decades.entry(decade).or_insert((0, 0));
            decade_entry.0 = decade_entry.0.saturating_add(plays);
            decade_entry.1 = decade_entry.1.saturating_add(secs);
        }
    }

    let mut top_artists: Vec<RankedStat> = artists
        .into_iter()
        .map(|(label, (plays, secs))| RankedStat {
            label,
            plays,
            minutes: secs / 60,
        })
        .collect();
    top_artists.sort_by(|a, b| {
        b.plays
            .cmp(&a.plays)
            .then_with(|| b.minutes.cmp(&a.minutes))
            .then_with(|| a.label.cmp(&b.label))
    });
    top_artists.truncate(TOP_YEAR_LIMIT);

    let mut top_tracks: Vec<RankedTrackStat> = tracks_map
        .into_iter()
        .filter_map(|(track_id, (plays, secs))| {
            let track = track_by_id.get(&track_id)?;
            Some(RankedTrackStat {
                track_id,
                title: display_title(track),
                artist: display_artist(track),
                plays,
                minutes: secs / 60,
            })
        })
        .collect();
    top_tracks.sort_by(|a, b| {
        b.plays
            .cmp(&a.plays)
            .then_with(|| b.minutes.cmp(&a.minutes))
            .then_with(|| a.title.cmp(&b.title))
    });
    top_tracks.truncate(TOP_YEAR_LIMIT);

    let mut top_genres: Vec<RankedStat> = genres
        .into_iter()
        .map(|(label, (plays, secs))| RankedStat {
            label,
            plays,
            minutes: secs / 60,
        })
        .collect();
    top_genres.sort_by(|a, b| {
        b.plays
            .cmp(&a.plays)
            .then_with(|| b.minutes.cmp(&a.minutes))
            .then_with(|| a.label.cmp(&b.label))
    });
    top_genres.truncate(TOP_YEAR_LIMIT);

    let mut top_decades: Vec<RankedDecadeStat> = decades
        .into_iter()
        .map(|(decade, (plays, secs))| RankedDecadeStat {
            decade,
            plays,
            minutes: secs / 60,
        })
        .collect();
    top_decades.sort_by(|a, b| {
        b.plays
            .cmp(&a.plays)
            .then_with(|| b.minutes.cmp(&a.minutes))
            .then_with(|| a.decade.cmp(&b.decade))
    });
    top_decades.truncate(TOP_YEAR_LIMIT);

    let monthly_minutes = monthly_secs.map(|s| s / 60);

    YearInMusic {
        year,
        total_plays,
        total_minutes: total_secs / 60,
        monthly_minutes,
        top_artists,
        top_tracks,
        top_genres,
        top_decades,
    }
}

fn compute_streak(
    events: &[PlayEvent],
    today_day_index: i64,
    date_of_unix: &impl Fn(i64) -> Option<LocalCalendarDate>,
) -> ListeningStreak {
    let mut days: BTreeSet<i64> = BTreeSet::new();
    for event in events {
        if let Some(date) = date_of_unix(event.played_at_unix) {
            days.insert(date.day_index);
        }
    }
    if days.is_empty() {
        return ListeningStreak::default();
    }

    let sorted: Vec<i64> = days.iter().copied().collect();
    let mut longest: u32 = 1;
    let mut run: u32 = 1;
    for pair in sorted.windows(2) {
        if pair[1] == pair[0] + 1 {
            run = run.saturating_add(1);
            if run > longest {
                longest = run;
            }
        } else {
            run = 1;
        }
    }

    // La racha actual cuenta hacia atrás desde hoy (o desde ayer si hoy aún no se escucha).
    let mut current: u32 = 0;
    let mut cursor = if days.contains(&today_day_index) {
        today_day_index
    } else if days.contains(&(today_day_index - 1)) {
        today_day_index - 1
    } else {
        i64::MIN
    };
    while cursor != i64::MIN && days.contains(&cursor) {
        current = current.saturating_add(1);
        cursor -= 1;
    }

    ListeningStreak {
        current_days: current,
        longest_days: longest,
        active_days_total: u32::try_from(days.len()).unwrap_or(u32::MAX),
    }
}

fn compute_rediscovered(
    tracks: &[Track],
    events: &[PlayEvent],
    track_by_id: &HashMap<TrackId, &Track>,
    today_day_index: i64,
    date_of_unix: &impl Fn(i64) -> Option<LocalCalendarDate>,
) -> Vec<RediscoveredTrack> {
    let mut found: Vec<RediscoveredTrack> = Vec::new();

    if !events.is_empty() {
        let mut by_track: HashMap<TrackId, Vec<(i64, i64)>> = HashMap::new();
        for event in events {
            if let Some(date) = date_of_unix(event.played_at_unix) {
                by_track
                    .entry(event.track_id)
                    .or_default()
                    .push((date.day_index, event.played_at_unix));
            }
        }

        for (track_id, mut times) in by_track {
            let Some(&track) = track_by_id.get(&track_id) else {
                continue;
            };
            times.sort_unstable();
            times.dedup_by_key(|(day, _)| *day);
            if times.len() < 2 {
                continue;
            }
            let (last_day, last_unix) = times[times.len() - 1];
            let (prev_day, _) = times[times.len() - 2];
            let gap = last_day - prev_day;
            if gap >= REDISCOVERED_MIN_GAP_DAYS
                && today_day_index - last_day <= REDISCOVERED_RECENT_WINDOW_DAYS
            {
                found.push(RediscoveredTrack {
                    track_id,
                    title: display_title(track),
                    artist: display_artist(track),
                    dormant_days: u32::try_from(gap).unwrap_or(u32::MAX),
                    last_played_unix: last_unix,
                });
            }
        }
    } else {
        // Respaldo: canciones añadidas hace >= 90 días y reproducidas recientemente.
        for track in tracks {
            if track.statistics.play_count == 0 {
                continue;
            }
            let (Some(last_played), Some(date_added)) = (
                track.statistics.last_played_at,
                track.statistics.date_added_at,
            ) else {
                continue;
            };
            let (Ok(last_dur), Ok(added_dur)) = (
                last_played.duration_since(UNIX_EPOCH),
                date_added.duration_since(UNIX_EPOCH),
            ) else {
                continue;
            };
            let (Ok(last_unix), Ok(added_unix)) = (
                i64::try_from(last_dur.as_secs()),
                i64::try_from(added_dur.as_secs()),
            ) else {
                continue;
            };
            let (Some(last_date), Some(added_date)) =
                (date_of_unix(last_unix), date_of_unix(added_unix))
            else {
                continue;
            };
            let gap = last_date.day_index - added_date.day_index;
            if gap >= REDISCOVERED_MIN_GAP_DAYS
                && today_day_index - last_date.day_index <= REDISCOVERED_RECENT_WINDOW_DAYS
            {
                found.push(RediscoveredTrack {
                    track_id: track.id,
                    title: display_title(track),
                    artist: display_artist(track),
                    dormant_days: u32::try_from(gap).unwrap_or(u32::MAX),
                    last_played_unix: last_unix,
                });
            }
        }
    }

    found.sort_by(|a, b| {
        b.dormant_days
            .cmp(&a.dormant_days)
            .then_with(|| b.last_played_unix.cmp(&a.last_played_unix))
            .then_with(|| a.title.cmp(&b.title))
    });
    found.truncate(REDISCOVERED_LIMIT);
    found
}

fn compute_device_comparison(
    events: &[PlayEvent],
    track_by_id: &HashMap<TrackId, &Track>,
) -> DevicePlayComparison {
    let mut laptop_plays: u64 = 0;
    let mut ipod_plays: u64 = 0;
    let mut laptop_secs: u64 = 0;
    let mut ipod_secs: u64 = 0;

    for event in events {
        let secs = track_by_id
            .get(&event.track_id)
            .map(|t| event.play_count.saturating_mul(track_duration_secs(t)))
            .unwrap_or(0);
        match event.source {
            PlaySource::Laptop => {
                laptop_plays = laptop_plays.saturating_add(event.play_count);
                laptop_secs = laptop_secs.saturating_add(secs);
            }
            PlaySource::Ipod => {
                ipod_plays = ipod_plays.saturating_add(event.play_count);
                ipod_secs = ipod_secs.saturating_add(secs);
            }
        }
    }

    DevicePlayComparison {
        laptop_plays,
        ipod_plays,
        laptop_minutes: laptop_secs / 60,
        ipod_minutes: ipod_secs / 60,
        recorded_events: !events.is_empty(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::{PlayStatistics, Rating, TrackLocation, TrackMetadata, TrackRelativePath};

    fn make_track(
        id: i64,
        title: &str,
        artist: &str,
        genre: Option<&str>,
        year: Option<i32>,
        duration_secs: u64,
    ) -> Track {
        Track {
            id: TrackId::new(id).expect("valid id"),
            location: TrackLocation::available(
                TrackRelativePath::new(format!("{id}.mp3")).expect("valid path"),
            ),
            metadata: TrackMetadata {
                title: Some(title.to_owned()),
                artist: Some(artist.to_owned()),
                genre: genre.map(str::to_owned),
                year,
                duration: Some(Duration::from_secs(duration_secs)),
                ..TrackMetadata::default()
            },
            rating: Rating::unrated(),
            statistics: PlayStatistics::default(),
            file_size_bytes: None,
            has_embedded_artwork: None,
            checked: true,
            file_modified_at: None,
        }
    }

    /// Calendario determinista UTC (sin zona horaria) para pruebas.
    fn utc_date(unix: i64) -> Option<LocalCalendarDate> {
        let day_index = unix.div_euclid(86_400);
        // Algoritmo de Howard Hinnant (civil_from_days).
        let z = day_index + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = (y + i64::from(m <= 2)) as i32;
        Some(LocalCalendarDate {
            year,
            month: m as u8,
            day_index,
        })
    }

    fn day_unix(days_since_epoch: i64) -> i64 {
        days_since_epoch * 86_400 + 43_200
    }

    #[test]
    fn computes_year_in_music_streak_rediscovered_and_ipod_comparison() {
        let t1 = make_track(1, "Alpha", "Artist A", Some("Rock/Indie"), Some(1994), 240);
        let t2 = make_track(2, "Beta", "Artist B", Some("Jazz"), Some(1975), 300);
        let tracks = [t1.clone(), t2.clone()];

        // 2026-01-10 es día 20463; 2026-06-15 es día 20619 (156 días después).
        let d_jan10 = 20_463;
        let d_jun13 = 20_617;
        let d_jun14 = 20_618;
        let d_jun15 = 20_619;

        let events = [
            PlayEvent {
                track_id: t1.id,
                played_at_unix: day_unix(d_jan10),
                source: PlaySource::Laptop,
                play_count: 2,
            },
            PlayEvent {
                track_id: t2.id,
                played_at_unix: day_unix(d_jun13),
                source: PlaySource::Ipod,
                play_count: 3,
            },
            PlayEvent {
                track_id: t2.id,
                played_at_unix: day_unix(d_jun14),
                source: PlaySource::Laptop,
                play_count: 1,
            },
            PlayEvent {
                track_id: t1.id,
                played_at_unix: day_unix(d_jun15),
                source: PlaySource::Ipod,
                play_count: 1,
            },
        ];

        let stats =
            compute_rich_statistics(&tracks, &events, day_unix(d_jun15), Some(2026), utc_date);

        assert!(!stats.uses_fallback_counters);
        assert_eq!(stats.selected_year, 2026);
        assert_eq!(stats.year_in_music.total_plays, 7);
        // t1: 3 * 4m = 12m; t2: 4 * 5m = 20m -> 32m total.
        assert_eq!(stats.year_in_music.total_minutes, 32);
        assert_eq!(stats.year_in_music.monthly_minutes[0], 8); // Enero: 2 * 4m
        assert_eq!(stats.year_in_music.monthly_minutes[5], 24); // Junio: 4 * 5m + 1 * 4m
        assert_eq!(stats.year_in_music.top_artists[0].label, "Artist B");
        assert_eq!(stats.year_in_music.top_tracks[0].title, "Beta");
        assert_eq!(stats.year_in_music.top_decades[0].decade, 1970);

        // Racha: jun 13, 14, 15 -> 3 días seguidos, 4 días activos en total.
        assert_eq!(stats.listening_streak.current_days, 3);
        assert_eq!(stats.listening_streak.longest_days, 3);
        assert_eq!(stats.listening_streak.active_days_total, 4);

        // Redescubierta: t1 pasó 156 días sin sonar (ene 10 -> jun 15).
        assert_eq!(stats.rediscovered_tracks.len(), 1);
        assert_eq!(stats.rediscovered_tracks[0].track_id, t1.id);
        assert_eq!(stats.rediscovered_tracks[0].dormant_days, 156);

        // Comparación iPod vs laptop: laptop = 3 plays, ipod = 4 plays.
        assert!(stats.device_comparison.recorded_events);
        assert_eq!(stats.device_comparison.laptop_plays, 3);
        assert_eq!(stats.device_comparison.ipod_plays, 4);
    }
}
