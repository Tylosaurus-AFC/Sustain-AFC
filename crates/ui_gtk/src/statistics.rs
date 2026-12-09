// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! The Statistics screen (issue #20): a single scrollable page of
//! whole-library diagnostic charts — genre and bitrate distributions,
//! the most-played and most-liked genres, and release-decade / year-added
//! histograms.
//!
//! Every figure comes from the runtime's in-memory track list, which is
//! the authoritative SQLite copy; nothing re-reads file tags at view
//! time. The aggregation itself lives in
//! [`sustain_app_runtime::compute_library_statistics`] so its selection
//! rules are unit-tested without a UI; this module only turns the result
//! into widgets.
//!
//! Layout: a row of headline figures (tracks, listening time, size,
//! plays) opens the page. Each chart then sits in its own card. The two
//! part-of-a-whole charts (genre, bitrate) are donuts drawn by
//! [`crate::chart`] with a hue per slice and a legend; the two top-5
//! genre rankings (most played, most liked) are ranked horizontal bars,
//! a hue per genre.
//! The donuts and the rankings each flow into their own responsive two-up
//! grid that reflows to one column when the window is narrow, so each pair
//! of cards is only as tall as its own charts; the two distributions over time
//! (release decade, year added) run full width below as histograms whose
//! columns stack by genre in the genre donut's tones. Every chart is drawn with
//! Cairo against the live theme accent, so the page tracks the system
//! accent in both light and dark themes.
//!
//! The page is rebuilt lazily — on the first switch to it and on a
//! library change while it is on screen — never during cold start, so
//! the startup budget covers only the cheap default Music page.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use gtk::glib;
use gtk::prelude::*;

use sustain_app_runtime::{
    DecadeCount, DevicePlayComparison, GenreBreakdown, GenreDistribution, GenrePlayCount,
    GenreRating, LibraryStatistics, ListeningStreak, LocalCalendarDate, QualityDistribution,
    QualityRange, RankedDecadeStat, RankedStat, RankedTrackStat, RediscoveredTrack,
    RichListeningStatistics, YearCount, YearInMusic, compute_library_statistics,
    compute_rich_statistics,
};
use sustain_i18n::{gettext, ngettext, pgettext, plural_count, tr_format};

use crate::STATUS_BAR_INSET;
use crate::SharedRuntime;
use crate::chart::{self, ChartBar, ChartColumn, ChartTone, ColumnSegment, DonutSlice};
use crate::statistics_charts::{DeviceComparisonBar, MonthlyMinutesChart};
use crate::status_bar::{duration_text, file_size_text, grouped};
use crate::track_summary::TrackSummary;

/// Gap between cards, in pixels, both within the donut grid and above the
/// full-width histograms.
const CARD_SPACING: i32 = 14;

#[derive(Clone)]
pub(crate) struct StatisticsView {
    scroller: gtk::ScrolledWindow,
    /// The vertical stack of cards; cleared and rebuilt by
    /// [`Self::refresh`].
    content: gtk::Box,
    runtime: SharedRuntime,
    /// Sustain300e: año elegido en "Tu año en música" (`None` = año actual).
    selected_year: Rc<Cell<Option<i32>>>,
    /// Sustain300e: generación para descartar cálculos en segundo plano obsoletos.
    generation: Rc<Cell<u64>>,
}

impl StatisticsView {
    pub(crate) fn new(runtime: SharedRuntime) -> Self {
        let content = gtk::Box::new(gtk::Orientation::Vertical, CARD_SPACING);
        content.add_css_class("statistics-page");
        content.set_hexpand(true);

        let scroller = gtk::ScrolledWindow::new();
        scroller.add_css_class(STATUS_BAR_INSET);
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_hexpand(true);
        scroller.set_vexpand(true);
        scroller.set_child(Some(&content));

        Self {
            scroller,
            content,
            runtime,
            selected_year: Rc::new(Cell::new(None)),
            generation: Rc::new(Cell::new(0)),
        }
    }

    pub(crate) fn widget(&self) -> gtk::ScrolledWindow {
        self.scroller.clone()
    }

    /// Rebuild the page from the current library.
    ///
    /// Sustain300e: el cálculo de estadísticas (incluyendo la lectura de
    /// `play_events` en SQLite) corre en un hilo aparte solo al abrir o
    /// refrescar la vista, sin trabajo en reposo.
    pub(crate) fn refresh(&self) {
        let next_gen = self.generation.get().wrapping_add(1);
        self.generation.set(next_gen);

        let (tracks, store) = {
            let runtime = self.runtime.borrow();
            (
                runtime.library_tracks().to_vec(),
                runtime.library_store_arc(),
            )
        };

        if tracks.is_empty() {
            self.clear_content();
            let empty = gtk::Label::new(Some(&gettext(
                "No statistics yet — add music to your library to see its breakdown here.",
            )));
            empty.add_css_class("statistics-empty-page");
            empty.set_xalign(0.0);
            empty.set_wrap(true);
            self.content.append(&empty);
            return;
        }

        let requested_year = self.selected_year.get();
        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_secs()).ok())
            .unwrap_or(0);

        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let events = store
                .as_ref()
                .and_then(|s| s.play_events().ok())
                .unwrap_or_default();
            let stats = compute_library_statistics(&tracks, local_year);
            let summary = TrackSummary::of_tracks(&tracks);
            let rich = compute_rich_statistics(
                &tracks,
                &events,
                now_unix,
                requested_year,
                local_calendar_date,
            );
            let _ = tx.send((stats, summary, rich));
        });

        let view = self.clone();
        glib::timeout_add_local(std::time::Duration::from_millis(16), move || {
            if view.generation.get() != next_gen {
                return glib::ControlFlow::Break;
            }
            match rx.try_recv() {
                Ok((stats, summary, rich)) => {
                    view.render(stats, summary, rich);
                    glib::ControlFlow::Break
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
            }
        });
    }

    fn clear_content(&self) {
        while let Some(child) = self.content.first_child() {
            self.content.remove(&child);
        }
        // Sustain300e: mismo título de vista que Listas y Duplicados, también sin datos.
        let title = gtk::Label::new(Some(&gettext("Statistics")));
        title.add_css_class("playlists-header-title");
        title.set_xalign(0.0);
        self.content.append(&title);
    }

    fn render(
        &self,
        stats: LibraryStatistics,
        summary: TrackSummary,
        rich: RichListeningStatistics,
    ) {
        self.clear_content();

        self.content
            .append(&headline_figures(&summary, stats.total_plays));

        // Sustain300e: secciones enriquecidas (tu año en música, racha, iPod vs laptop, redescubiertas).
        self.content
            .append(&self.year_in_music_section(&rich.year_in_music, &rich.available_years));

        self.content.append(&card_grid(&[
            streak_section(&rich.listening_streak),
            device_comparison_section(&rich.device_comparison),
        ]));

        self.content
            .append(&rediscovered_section(&rich.rediscovered_tracks));

        // The donuts and the rankings each get their own grid: a homogeneous
        // grid sizes every tile to its tallest, so sharing one would stretch
        // the short ranking cards to the donuts' height.
        self.content.append(&card_grid(&[
            genre_distribution_section(&stats.genre_distribution),
            quality_distribution_section(&stats.quality_distribution),
        ]));
        self.content.append(&card_grid(&[
            most_played_section(&stats.most_played_genres),
            most_liked_section(&stats.most_liked_genres),
        ]));

        self.content.append(&release_years_section(
            &stats.release_decades,
            &stats.genre_distribution,
        ));
        self.content.append(&added_years_section(
            &stats.added_years,
            &stats.genre_distribution,
        ));
    }

    /// Sustain300e: tarjeta "Tu año en música" con selector de año, gráfica de
    /// minutos por mes (`gtk::Snapshot`) y top artistas/canciones/géneros/décadas.
    fn year_in_music_section(
        &self,
        year_stats: &YearInMusic,
        available_years: &[i32],
    ) -> gtk::Widget {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 12);
        card.add_css_class("statistics-card");
        card.set_hexpand(true);

        let header = gtk::Box::new(gtk::Orientation::Vertical, 8);
        header.set_hexpand(true);

        let title = gtk::Label::new(Some(&tr_format!(
            gettext("Your Year in Music — {year}"),
            year = year_stats.year
        )));
        title.add_css_class("statistics-card-title");
        title.set_xalign(0.0);
        title.set_hexpand(true);
        header.append(&title);

        if available_years.len() > 1 {
            // Sustain300e: los años se redistribuyen sin ensanchar la página.
            let years_box = gtk::FlowBox::new();
            years_box.set_selection_mode(gtk::SelectionMode::None);
            years_box.set_column_spacing(6);
            years_box.set_row_spacing(6);
            years_box.set_max_children_per_line(6);
            for &yr in available_years.iter().take(6) {
                let btn = gtk::Button::with_label(&yr.to_string());
                btn.add_css_class("statistics-year-pill");
                if yr == year_stats.year {
                    btn.add_css_class("suggested-action");
                }
                let view = self.clone();
                btn.connect_clicked(move |_| {
                    view.selected_year.set(Some(yr));
                    view.refresh();
                });
                years_box.insert(&btn, -1);
            }
            header.append(&years_box);
        }
        card.append(&header);

        let summary_text = tr_format!(
            gettext("{plays} plays · {minutes} minutes listened"),
            plays = grouped(year_stats.total_plays),
            minutes = grouped(year_stats.total_minutes)
        );
        let subtitle = gtk::Label::new(Some(&summary_text));
        subtitle.add_css_class("statistics-card-subtitle");
        subtitle.set_xalign(0.0);
        card.append(&subtitle);

        let chart_heading = gtk::Label::new(Some(&gettext("Minutes Listened by Month")));
        chart_heading.add_css_class("statistics-subsection-title");
        chart_heading.set_xalign(0.0);
        card.append(&chart_heading);

        let month_labels = [
            gettext("Jan"),
            gettext("Feb"),
            gettext("Mar"),
            gettext("Apr"),
            gettext("May"),
            gettext("Jun"),
            gettext("Jul"),
            gettext("Aug"),
            gettext("Sep"),
            gettext("Oct"),
            gettext("Nov"),
            gettext("Dec"),
        ];
        let chart = MonthlyMinutesChart::new(year_stats.monthly_minutes, month_labels);
        card.append(&chart);

        if year_stats.total_plays == 0 {
            let empty = gtk::Label::new(Some(&gettext("No plays recorded for this year yet.")));
            empty.add_css_class("statistics-card-empty");
            empty.set_xalign(0.0);
            card.append(&empty);
        } else {
            card.append(&card_grid(&[
                ranked_list_box(&gettext("Top Artists"), &year_stats.top_artists),
                ranked_tracks_box(&gettext("Top Songs"), &year_stats.top_tracks),
            ]));
            card.append(&card_grid(&[
                ranked_list_box(&gettext("Top Genres"), &year_stats.top_genres),
                ranked_decades_box(&gettext("Top Decades"), &year_stats.top_decades),
            ]));
        }

        card.upcast()
    }

    /// Rebuild only when the page is currently on screen. Used by the
    /// library-changed path: an off-screen page is refreshed by its
    /// activator the next time it is shown, so there is no point
    /// rebuilding it now.
    pub(crate) fn refresh_if_visible(&self) {
        if self.scroller.is_mapped() {
            self.refresh();
        }
    }
}

/// A row of compact cards, two up, reflowing to one column when the
/// window is narrow; the homogeneous sizing keeps the tiles aligned.
fn card_grid(cards: &[gtk::Widget]) -> gtk::FlowBox {
    let grid = gtk::FlowBox::new();
    grid.set_orientation(gtk::Orientation::Horizontal);
    grid.set_min_children_per_line(1);
    grid.set_max_children_per_line(2);
    grid.set_column_spacing(CARD_SPACING.unsigned_abs());
    grid.set_row_spacing(CARD_SPACING.unsigned_abs());
    grid.set_homogeneous(true);
    grid.set_selection_mode(gtk::SelectionMode::None);
    grid.set_hexpand(true);
    for card in cards {
        grid.insert(card, -1);
    }
    grid
}

/// The local calendar year of a `SystemTime`, or `None` for instants the
/// calendar cannot place (before the Unix epoch). Backs the year-added
/// bucketing; the release-year axis needs no calendar (it is already a
/// plain year).
///
/// It runs once per library track, and GLib's local-time conversion looks
/// the time zone up on every call, so the year comes from UTC arithmetic
/// wherever the two cannot differ. A UTC offset stays within a day, so only
/// an instant on a UTC 31 December or 1 January can fall in another local
/// year; only those take the local-time conversion.
fn local_year(time: SystemTime) -> Option<i32> {
    let seconds = time.duration_since(UNIX_EPOCH).ok()?;
    let seconds = i64::try_from(seconds.as_secs()).ok()?;
    let (year, month, day) = utc_date(seconds.div_euclid(SECONDS_PER_DAY))?;
    if matches!((month, day), (12, 31) | (1, 1)) {
        return Some(glib::DateTime::from_unix_local(seconds).ok()?.year());
    }
    Some(year)
}

/// Sustain300e: convierte un timestamp Unix a `(año, mes, día civil)` en hora local.
fn local_calendar_date(seconds: i64) -> Option<LocalCalendarDate> {
    if let Ok(dt) = glib::DateTime::from_unix_local(seconds) {
        let year = dt.year();
        let month = u8::try_from(dt.month()).ok()?;
        let day = u32::try_from(dt.day_of_month()).ok()?;
        let day_index = days_from_civil(i64::from(year), i64::from(month), i64::from(day));
        return Some(LocalCalendarDate {
            year,
            month,
            day_index,
        });
    }
    let day_index = seconds.div_euclid(SECONDS_PER_DAY);
    let (year, month, _) = utc_date(day_index)?;
    Some(LocalCalendarDate {
        year,
        month: u8::try_from(month).ok()?,
        day_index,
    })
}

/// Algoritmo civil_from_days inverso (Howard Hinnant): días desde 1970-01-01.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Sustain300e: sublista de ranking (artistas o géneros) dentro de "Tu año en música".
fn ranked_list_box(title: &str, items: &[RankedStat]) -> gtk::Widget {
    let box_ = gtk::Box::new(gtk::Orientation::Vertical, 6);
    box_.add_css_class("statistics-subcard");
    box_.set_hexpand(true);

    let heading = gtk::Label::new(Some(title));
    heading.add_css_class("statistics-subsection-title");
    heading.set_xalign(0.0);
    box_.append(&heading);

    if items.is_empty() {
        let empty = gtk::Label::new(Some(&gettext("No data yet")));
        empty.add_css_class("statistics-card-empty");
        empty.set_xalign(0.0);
        box_.append(&empty);
        return box_.upcast();
    }

    for (idx, item) in items.iter().enumerate() {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.add_css_class("statistics-data-row");
        let rank = gtk::Label::new(Some(&format!("{}.", idx + 1)));
        rank.add_css_class("statistics-rank-num");
        let name = gtk::Label::new(Some(&item.label));
        name.set_xalign(0.0);
        name.set_hexpand(true);
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let value = gtk::Label::new(Some(&tr_format!(
            gettext("{plays} plays"),
            plays = grouped(item.plays)
        )));
        value.add_css_class("statistics-rank-value");
        row.append(&rank);
        row.append(&name);
        row.append(&value);
        box_.append(&row);
    }

    box_.upcast()
}

/// Sustain300e: sublista de top canciones dentro de "Tu año en música".
fn ranked_tracks_box(title: &str, items: &[RankedTrackStat]) -> gtk::Widget {
    let box_ = gtk::Box::new(gtk::Orientation::Vertical, 6);
    box_.add_css_class("statistics-subcard");
    box_.set_hexpand(true);

    let heading = gtk::Label::new(Some(title));
    heading.add_css_class("statistics-subsection-title");
    heading.set_xalign(0.0);
    box_.append(&heading);

    if items.is_empty() {
        let empty = gtk::Label::new(Some(&gettext("No data yet")));
        empty.add_css_class("statistics-card-empty");
        empty.set_xalign(0.0);
        box_.append(&empty);
        return box_.upcast();
    }

    for (idx, item) in items.iter().enumerate() {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.add_css_class("statistics-data-row");
        let rank = gtk::Label::new(Some(&format!("{}.", idx + 1)));
        rank.add_css_class("statistics-rank-num");
        let label_text = format!("{} — {}", item.title, item.artist);
        let name = gtk::Label::new(Some(&label_text));
        name.set_xalign(0.0);
        name.set_hexpand(true);
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let value = gtk::Label::new(Some(&tr_format!(
            gettext("{plays} plays"),
            plays = grouped(item.plays)
        )));
        value.add_css_class("statistics-rank-value");
        row.append(&rank);
        row.append(&name);
        row.append(&value);
        box_.append(&row);
    }

    box_.upcast()
}

/// Sustain300e: sublista de top décadas dentro de "Tu año en música".
fn ranked_decades_box(title: &str, items: &[RankedDecadeStat]) -> gtk::Widget {
    let box_ = gtk::Box::new(gtk::Orientation::Vertical, 6);
    box_.add_css_class("statistics-subcard");
    box_.set_hexpand(true);

    let heading = gtk::Label::new(Some(title));
    heading.add_css_class("statistics-subsection-title");
    heading.set_xalign(0.0);
    box_.append(&heading);

    if items.is_empty() {
        let empty = gtk::Label::new(Some(&gettext("No data yet")));
        empty.add_css_class("statistics-card-empty");
        empty.set_xalign(0.0);
        box_.append(&empty);
        return box_.upcast();
    }

    for (idx, item) in items.iter().enumerate() {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.add_css_class("statistics-data-row");
        let rank = gtk::Label::new(Some(&format!("{}.", idx + 1)));
        rank.add_css_class("statistics-rank-num");
        let decade_label = format!("{}s", item.decade);
        let name = gtk::Label::new(Some(&decade_label));
        name.set_xalign(0.0);
        name.set_hexpand(true);
        let value = gtk::Label::new(Some(&tr_format!(
            gettext("{plays} plays"),
            plays = grouped(item.plays)
        )));
        value.add_css_class("statistics-rank-value");
        row.append(&rank);
        row.append(&name);
        row.append(&value);
        box_.append(&row);
    }

    box_.upcast()
}

/// Sustain300e: tarjeta de racha de días escuchando música.
fn streak_section(streak: &ListeningStreak) -> gtk::Widget {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
    card.add_css_class("statistics-card");
    card.set_hexpand(true);

    let title = gtk::Label::new(Some(&gettext("Listening Streak")));
    title.add_css_class("statistics-card-title");
    title.set_xalign(0.0);
    card.append(&title);

    let big = gtk::Label::new(Some(&tr_format!(
        gettext("{days} days"),
        days = streak.current_days
    )));
    big.add_css_class("statistics-big-number");
    big.set_xalign(0.0);
    card.append(&big);

    let caption = gtk::Label::new(Some(&gettext("Current streak")));
    caption.add_css_class("statistics-card-subtitle");
    caption.set_xalign(0.0);
    card.append(&caption);

    let details = gtk::Label::new(Some(&tr_format!(
        gettext("Longest streak: {longest} days · Active days: {active}"),
        longest = streak.longest_days,
        active = streak.active_days_total
    )));
    details.add_css_class("statistics-rank-value");
    details.set_xalign(0.0);
    details.set_wrap(true);
    card.append(&details);

    card.upcast()
}

/// Sustain300e: tarjeta de comparación de reproducciones iPod vs Laptop.
fn device_comparison_section(comparison: &DevicePlayComparison) -> gtk::Widget {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
    card.add_css_class("statistics-card");
    card.set_hexpand(true);

    let title = gtk::Label::new(Some(&gettext("iPod vs Laptop")));
    title.add_css_class("statistics-card-title");
    title.set_xalign(0.0);
    card.append(&title);

    let bar = DeviceComparisonBar::new(comparison.laptop_plays, comparison.ipod_plays);
    card.append(&bar);

    let total = comparison
        .laptop_plays
        .saturating_add(comparison.ipod_plays);
    let laptop_pct = if total > 0 {
        (comparison.laptop_plays as f64 / total as f64 * 100.0).round() as u64
    } else {
        0
    };
    let ipod_pct = if total > 0 {
        100u64.saturating_sub(laptop_pct)
    } else {
        0
    };

    let laptop_line = gtk::Label::new(Some(&tr_format!(
        gettext("Laptop: {plays} plays ({pct}%) · {minutes} min"),
        plays = grouped(comparison.laptop_plays),
        pct = laptop_pct,
        minutes = grouped(comparison.laptop_minutes)
    )));
    laptop_line.set_xalign(0.0);
    laptop_line.set_wrap(true);
    card.append(&laptop_line);

    let ipod_line = gtk::Label::new(Some(&tr_format!(
        gettext("iPod: {plays} plays ({pct}%) · {minutes} min"),
        plays = grouped(comparison.ipod_plays),
        pct = ipod_pct,
        minutes = grouped(comparison.ipod_minutes)
    )));
    ipod_line.set_xalign(0.0);
    ipod_line.set_wrap(true);
    card.append(&ipod_line);

    if !comparison.recorded_events {
        let note = gtk::Label::new(Some(&gettext(
            "Plays from your iPod and laptop will split here as you listen and sync.",
        )));
        note.add_css_class("statistics-card-empty");
        note.set_xalign(0.0);
        note.set_wrap(true);
        card.append(&note);
    }

    card.upcast()
}

/// Sustain300e: tarjeta de canciones redescubiertas tras >= 90 días sin sonar.
fn rediscovered_section(tracks: &[RediscoveredTrack]) -> gtk::Widget {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 8);
    card.add_css_class("statistics-card");
    card.set_hexpand(true);

    let title = gtk::Label::new(Some(&gettext("Rediscovered Songs")));
    title.add_css_class("statistics-card-title");
    title.set_xalign(0.0);
    card.append(&title);

    if tracks.is_empty() {
        let empty = gtk::Label::new(Some(&gettext(
            "Songs you come back to after 90 or more days will appear here.",
        )));
        empty.add_css_class("statistics-card-empty");
        empty.set_xalign(0.0);
        empty.set_wrap(true);
        card.append(&empty);
        return card.upcast();
    }

    for track in tracks {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.add_css_class("statistics-data-row");
        let label_text = format!("{} — {}", track.title, track.artist);
        let name = gtk::Label::new(Some(&label_text));
        name.set_xalign(0.0);
        name.set_hexpand(true);
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let badge = gtk::Label::new(Some(&tr_format!(
            gettext("after {days} days"),
            days = track.dormant_days
        )));
        badge.add_css_class("statistics-rank-value");
        row.append(&name);
        row.append(&badge);
        card.append(&row);
    }

    card.upcast()
}

const SECONDS_PER_DAY: i64 = 86_400;

/// The proleptic Gregorian `(year, month, day)` of the day `days` days
/// after 1970-01-01, or `None` past the range of an `i32` year (Howard
/// Hinnant's `civil_from_days`).
fn utc_date(days: i64) -> Option<(i32, u32, u32)> {
    let shifted = days.checked_add(719_468)?;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    Some((
        i32::try_from(year).ok()?,
        u32::try_from(month).ok()?,
        u32::try_from(day).ok()?,
    ))
}

/// `"<count> (<pct>%)"` — a count alongside its share of `total`. Used by
/// integer-count distribution donut legends.
fn count_share_text(count: usize, total: usize) -> String {
    quantity_share_text(count as f64, total as f64)
}

/// `"<quantity> (<pct>%)"` for weighted quantities, the quantity rounded.
fn quantity_share_text(quantity: f64, total: f64) -> String {
    let percent = if total == 0.0 {
        0.0
    } else {
        quantity / total * 100.0
    };
    format!("{} ({percent:.0}%)", quantity_text(quantity))
}

/// A weighted quantity for display. A track tagged with several genres
/// counts a share toward each, so the sums are fractional. Large sums
/// show whole with their thousands grouped (`2274.25` → `"2,274"`), where
/// the fraction is noise; small ones keep a tenth (`0.33` → `"0.3"`), so
/// a real contribution never reads as zero.
fn quantity_text(quantity: f64) -> String {
    let quantity = quantity.max(0.0);
    let tenths = (quantity * 10.0).round() as u64;
    if tenths == 0 && quantity > 0.0 {
        "< 0.1".to_owned()
    } else if quantity >= 10.0 || tenths.is_multiple_of(10) {
        grouped(quantity.round() as u64)
    } else {
        format!("{}.{}", tenths / 10, tenths % 10)
    }
}

/// A genre name for display, mapping the "no genre tag" case to a
/// readable label.
fn genre_label(genre: &Option<String>) -> String {
    genre.clone().unwrap_or_else(|| gettext("Unknown"))
}

/// The centred readout shown inside a donut's hole: the denominator the
/// slices are shares of, over a unit word.
fn donut_center(total: &str, unit: &str) -> String {
    format!("{total}\n{unit}")
}

/// The tone of the charted genre at `rank` in `distribution`. The genre
/// donut and the histograms stacked by genre both colour through it, so a
/// genre reads the same on every chart; the folded tail is
/// [`ChartTone::Muted`].
fn genre_tone(rank: usize, distribution: &GenreDistribution) -> ChartTone {
    ChartTone::category(rank, distribution.entries.len())
}

/// The label of the genre distribution's folded tail of `genre_count`
/// genres.
fn other_genres_label(genre_count: usize) -> String {
    tr_format!(
        ngettext(
            "Other ({count} genre)",
            "Other ({count} genres)",
            plural_count(genre_count)
        ),
        count = genre_count
    )
}

fn genre_distribution_section(distribution: &GenreDistribution) -> gtk::Widget {
    let total = distribution.total_tracks;
    let mut slices: Vec<DonutSlice> = distribution
        .entries
        .iter()
        .enumerate()
        .map(|(rank, entry)| DonutSlice {
            label: genre_label(&entry.genre),
            fraction: fraction_f64(entry.track_weight, total as f64),
            value: quantity_share_text(entry.track_weight, total as f64),
            tone: genre_tone(rank, distribution),
        })
        .collect();
    if let Some(other) = distribution.other {
        slices.push(DonutSlice {
            label: other_genres_label(other.genre_count),
            fraction: fraction_f64(other.track_weight, total as f64),
            value: quantity_share_text(other.track_weight, total as f64),
            tone: ChartTone::Muted,
        });
    }
    let content = (!slices.is_empty()).then(|| {
        chart::donut(
            slices,
            Some(donut_center(
                &grouped(total as u64),
                &ngettext("track", "tracks", plural_count(total)),
            )),
        )
    });
    section(
        &pgettext("statistics section", "Genre"),
        Some(&gettext(
            "Share of tracks per genre across the whole library.",
        )),
        content,
        &gettext("No genres tagged yet."),
    )
}

fn quality_distribution_section(distribution: &QualityDistribution) -> gtk::Widget {
    let total = distribution.total_with_bitrate;
    let slices: Vec<DonutSlice> = if total == 0 {
        Vec::new()
    } else {
        // The best range takes the accent's own hue.
        let buckets = distribution.buckets.len();
        distribution
            .buckets
            .iter()
            .enumerate()
            .map(|(index, bucket)| DonutSlice {
                label: quality_label(bucket.range).to_owned(),
                fraction: fraction(bucket.track_count, total),
                value: count_share_text(bucket.track_count, total),
                tone: ChartTone::category(buckets - 1 - index, buckets),
            })
            .collect()
    };
    let content = (!slices.is_empty()).then(|| {
        chart::donut(
            slices,
            Some(donut_center(
                &grouped(total as u64),
                &ngettext("track", "tracks", plural_count(total)),
            )),
        )
    });
    section(
        &gettext("Quality"),
        Some(&gettext("Share of tracks per bitrate range.")),
        content,
        &gettext("No tracks carry a bitrate yet."),
    )
}

fn quality_label(range: QualityRange) -> &'static str {
    match range {
        QualityRange::UpTo128 => "≤ 128 kbps",
        QualityRange::Between129And255 => "129–255 kbps",
        QualityRange::Between256And320 => "256–320 kbps",
        QualityRange::Above320 => "> 320 kbps",
    }
}

fn most_played_section(genres: &[GenrePlayCount]) -> gtk::Widget {
    let most = genres
        .iter()
        .map(|genre| genre.total_play_count)
        .fold(0.0, f64::max);
    let bars: Vec<ChartBar> = genres
        .iter()
        .map(|genre| ChartBar {
            label: genre_label(&genre.genre),
            fraction: fraction_f64(genre.total_play_count, most),
            value: quantity_text(genre.total_play_count),
        })
        .collect();
    let content = (most > 0.0).then(|| chart::ranked_bars(bars));
    section(
        &gettext("Most played genres"),
        Some(&gettext("Top 5 by total play count.")),
        content,
        &gettext("No plays recorded yet."),
    )
}

fn most_liked_section(genres: &[GenreRating]) -> gtk::Widget {
    let most = genres
        .iter()
        .map(|genre| genre.total_stars)
        .fold(0.0, f64::max);
    let bars: Vec<ChartBar> = genres
        .iter()
        .map(|genre| ChartBar {
            label: genre_label(&genre.genre),
            fraction: fraction_f64(genre.total_stars, most),
            value: format!("{}★", quantity_text(genre.total_stars)),
        })
        .collect();
    let content = (!bars.is_empty()).then(|| chart::ranked_bars(bars));
    section(
        &gettext("Most liked genres"),
        Some(&gettext(
            "Top 5 by total rating points across rated tracks.",
        )),
        content,
        &gettext("No ratings recorded yet."),
    )
}

fn release_years_section(decades: &[DecadeCount], distribution: &GenreDistribution) -> gtk::Widget {
    let buckets = decades.iter().map(|decade| {
        let label = decade
            .decade
            .map(|year| {
                // Translators: a decade, as in "1990s".
                tr_format!(gettext("{year}s"), year = year)
            })
            .unwrap_or_else(|| gettext("Unknown"));
        (label, decade.track_count, &decade.genres)
    });
    let columns = genre_columns(buckets, distribution);
    let content = (!columns.is_empty()).then(|| chart::stacked_columns(columns));
    section(
        &gettext("Release years"),
        Some(&gettext(
            "Number of tracks per release decade, split by genre.",
        )),
        content,
        &gettext("No release years tagged yet."),
    )
}

fn added_years_section(years: &[YearCount], distribution: &GenreDistribution) -> gtk::Widget {
    let buckets = years.iter().map(|year| {
        let label = year
            .year
            .map(|year| year.to_string())
            .unwrap_or_else(|| gettext("Unknown"));
        (label, year.track_count, &year.genres)
    });
    let columns = genre_columns(buckets, distribution);
    let content = (!columns.is_empty()).then(|| chart::stacked_columns(columns));
    section(
        &gettext("Year added"),
        Some(&gettext(
            "Number of tracks added to the library each year, split by genre.",
        )),
        content,
        &gettext("Nothing added yet."),
    )
}

/// Histogram columns for labelled `(label, track count, genre split)`
/// buckets, each stacked by genre in the genre donut's tones, the largest
/// genre at the foot and the folded tail on top. The tallest bucket
/// spans the full column height.
fn genre_columns<'a>(
    buckets: impl Iterator<Item = (String, usize, &'a GenreBreakdown)> + Clone,
    distribution: &GenreDistribution,
) -> Vec<ChartColumn> {
    let max = buckets
        .clone()
        .map(|(_, track_count, _)| track_count)
        .max()
        .unwrap_or(0) as f64;
    buckets
        .map(|(label, track_count, genres)| {
            let mut segments: Vec<ColumnSegment> = genres
                .charted
                .iter()
                .enumerate()
                .map(|(rank, &weight)| ColumnSegment {
                    fraction: fraction_f64(weight, max),
                    tone: genre_tone(rank, distribution),
                })
                .collect();
            segments.push(ColumnSegment {
                fraction: fraction_f64(genres.other, max),
                tone: ChartTone::Muted,
            });
            ChartColumn {
                label,
                value: grouped(track_count as u64),
                tooltip: genre_split_text(genres, track_count, distribution),
                segments,
            }
        })
        .collect()
}

/// One line per genre present in a bucket of `track_count` tracks,
/// largest first: the genre and its weighted count and share.
fn genre_split_text(
    genres: &GenreBreakdown,
    track_count: usize,
    distribution: &GenreDistribution,
) -> String {
    let mut lines: Vec<(f64, String)> = genres
        .charted
        .iter()
        .zip(&distribution.entries)
        .map(|(&weight, entry)| (weight, genre_label(&entry.genre)))
        .collect();
    if let Some(other) = distribution.other {
        lines.push((genres.other, other_genres_label(other.genre_count)));
    }
    // A stable sort keeps the distribution's own order among equal weights.
    lines.sort_by(|left, right| right.0.total_cmp(&left.0));
    lines
        .into_iter()
        .filter(|(weight, _)| *weight > 0.0)
        .map(|(weight, genre)| {
            tr_format!(
                // Translators: one line of a histogram column's tooltip, a
                // genre and its track count and share, as in
                // "House: 120 (40%)".
                pgettext("statistics genre split", "{genre}: {share}"),
                genre = genre,
                share = quantity_share_text(weight, track_count as f64)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `numerator / denominator` as a `0.0..=1.0` bar fraction, guarding the
/// empty-denominator case.
fn fraction(numerator: usize, denominator: usize) -> f64 {
    if denominator == 0 {
        0.0
    } else {
        numerator as f64 / denominator as f64
    }
}

fn fraction_f64(numerator: f64, denominator: f64) -> f64 {
    if denominator == 0.0 {
        0.0
    } else {
        numerator / denominator
    }
}

/// The row of big figures opening the page: how many tracks, how long
/// they play, how much room they take, how often they were played. The
/// tiles flow onto fewer per line as the window narrows.
fn headline_figures(summary: &TrackSummary, total_plays: u64) -> gtk::Widget {
    const FIGURES: u32 = 4;
    let row = gtk::FlowBox::new();
    row.set_homogeneous(true);
    row.set_hexpand(true);
    row.set_max_children_per_line(FIGURES);
    row.set_column_spacing(CARD_SPACING as u32);
    row.set_row_spacing(CARD_SPACING as u32);
    row.set_selection_mode(gtk::SelectionMode::None);
    // Display only: no tile takes focus or reacts to clicks.
    row.set_can_focus(false);
    let tracks = summary.track_count;
    let plays = usize::try_from(total_plays).unwrap_or(usize::MAX);
    for (figure, caption) in [
        (
            grouped(tracks as u64),
            ngettext("track", "tracks", plural_count(tracks)),
        ),
        (duration_text(summary.duration_seconds), gettext("of music")),
        (file_size_text(summary.size_bytes), gettext("on disk")),
        (
            grouped(total_plays),
            ngettext("play", "plays", plural_count(plays)),
        ),
    ] {
        let tile = gtk::Box::new(gtk::Orientation::Vertical, 2);
        tile.add_css_class("statistics-figure");
        let figure_label = gtk::Label::new(Some(&figure));
        figure_label.add_css_class("statistics-figure-value");
        figure_label.set_xalign(0.0);
        let caption_label = gtk::Label::new(Some(&caption));
        caption_label.add_css_class("statistics-section-caption");
        caption_label.set_xalign(0.0);
        tile.append(&figure_label);
        tile.append(&caption_label);
        row.append(&tile);
    }
    row.upcast()
}

/// Assemble one chart card: a contrasting surface holding a title, an
/// explanatory caption, and either the supplied chart widget or — when
/// there is nothing to show — a muted `empty` line in its place.
fn section(
    title: &str,
    caption: Option<&str>,
    content: Option<gtk::Widget>,
    empty: &str,
) -> gtk::Widget {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 12);
    card.add_css_class("statistics-card");
    card.set_hexpand(true);
    card.set_halign(gtk::Align::Fill);
    card.set_valign(gtk::Align::Fill);

    // Title and caption ride in a tight header block so the description
    // sits right under the title; the card spacing then separates that
    // header from the chart below.
    let header = gtk::Box::new(gtk::Orientation::Vertical, 1);

    let title_label = gtk::Label::new(Some(title));
    title_label.add_css_class("statistics-section-title");
    title_label.set_xalign(0.0);
    header.append(&title_label);

    if let Some(caption) = caption {
        let caption_label = gtk::Label::new(Some(caption));
        caption_label.add_css_class("statistics-section-caption");
        caption_label.set_xalign(0.0);
        caption_label.set_wrap(true);
        header.append(&caption_label);
    }
    card.append(&header);

    match content {
        Some(widget) => {
            widget.set_vexpand(true);
            card.append(&widget);
        }
        None => {
            let empty_label = gtk::Label::new(Some(empty));
            empty_label.add_css_class("statistics-empty");
            empty_label.set_xalign(0.0);
            empty_label.set_vexpand(true);
            empty_label.set_valign(gtk::Align::Center);
            card.append(&empty_label);
        }
    }

    card.upcast()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use sustain_app_runtime::{GenreShare, OtherGenres};

    use super::*;

    #[test]
    fn utc_date_matches_glib_across_the_calendar() {
        // Every day from the epoch to 2200, through leap and century years.
        for days in 0..84_000 {
            let utc = glib::DateTime::from_unix_utc(days * SECONDS_PER_DAY).expect("valid instant");
            assert_eq!(
                utc_date(days),
                Some((
                    utc.year(),
                    u32::try_from(utc.month()).expect("month"),
                    u32::try_from(utc.day_of_month()).expect("day"),
                )),
                "day {days}"
            );
        }
    }

    #[test]
    fn local_year_matches_the_local_calendar_around_new_year() {
        // Every hour of the two days either side of each UTC new year,
        // where the local year can differ, and a few instants in between.
        for year in [1999, 2000, 2016, 2024, 2025, 2026] {
            let new_year = glib::DateTime::from_utc(year, 1, 1, 0, 0, 0.0)
                .expect("valid date")
                .to_unix();
            for hour in -48..=48 {
                let seconds = new_year + hour * 3_600;
                let time = UNIX_EPOCH + Duration::from_secs(seconds.unsigned_abs());
                let local = glib::DateTime::from_unix_local(seconds).expect("valid instant");
                assert_eq!(local_year(time), Some(local.year()), "{seconds}");
            }
            let mid_year =
                UNIX_EPOCH + Duration::from_secs((new_year + 180 * 86_400).unsigned_abs());
            assert_eq!(local_year(mid_year), Some(year));
        }
    }

    #[test]
    fn count_share_text_pairs_count_with_rounded_percent() {
        assert_eq!(count_share_text(0, 0), "0 (0%)");
        assert_eq!(count_share_text(0, 10), "0 (0%)");
        assert_eq!(count_share_text(1, 4), "1 (25%)");
        assert_eq!(count_share_text(1, 3), "1 (33%)");
        assert_eq!(count_share_text(10, 10), "10 (100%)");
    }

    #[test]
    fn quantity_share_text_keeps_small_weights_visible() {
        assert_eq!(quantity_share_text(0.4, 10.0), "0.4 (4%)");
        assert_eq!(quantity_share_text(2274.25, 10265.0), "2,274 (22%)");
        assert_eq!(quantity_share_text(10.0, 10.0), "10 (100%)");
    }

    #[test]
    fn quantities_keep_a_tenth_only_while_small() {
        assert_eq!(quantity_text(7296.08), "7,296");
        assert_eq!(quantity_text(12.4), "12");
        assert_eq!(quantity_text(9.96), "10");
        assert_eq!(quantity_text(3.0), "3");
        assert_eq!(quantity_text(1.0 / 3.0), "0.3");
        assert_eq!(quantity_text(0.02), "< 0.1");
        assert_eq!(quantity_text(0.0), "0");
    }

    #[test]
    fn fraction_guards_the_empty_denominator() {
        assert_eq!(fraction(3, 0), 0.0);
        assert_eq!(fraction(0, 10), 0.0);
        assert!((fraction(1, 4) - 0.25).abs() < f64::EPSILON);
        assert_eq!(fraction_f64(3.0, 0.0), 0.0);
        assert!((fraction_f64(0.5, 2.0) - 0.25).abs() < f64::EPSILON);
    }

    #[test]
    fn genre_label_maps_the_untagged_case() {
        assert_eq!(genre_label(&Some("House".to_owned())), "House");
        assert_eq!(genre_label(&None), "Unknown");
    }

    fn sample_distribution() -> GenreDistribution {
        GenreDistribution {
            entries: vec![
                GenreShare {
                    genre: Some("House".to_owned()),
                    track_weight: 3.0,
                },
                GenreShare {
                    genre: None,
                    track_weight: 1.0,
                },
            ],
            other: Some(OtherGenres {
                genre_count: 2,
                track_weight: 1.0,
            }),
            total_tracks: 5,
        }
    }

    #[test]
    fn genre_columns_stack_in_the_donut_tones_scaled_to_the_tallest() {
        let distribution = sample_distribution();
        let tall = GenreBreakdown {
            charted: vec![2.0, 1.0],
            other: 1.0,
        };
        let short = GenreBreakdown {
            charted: vec![1.0, 0.0],
            other: 0.0,
        };
        let columns = genre_columns(
            [
                ("1990s".to_owned(), 4, &tall),
                ("2000s".to_owned(), 1, &short),
            ]
            .into_iter(),
            &distribution,
        );

        let segments = |column: &ChartColumn| {
            column
                .segments
                .iter()
                .map(|segment| (segment.fraction, segment.tone))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            segments(&columns[0]),
            [
                (0.5, ChartTone::category(0, 2)),
                (0.25, ChartTone::category(1, 2)),
                (0.25, ChartTone::Muted),
            ]
        );
        assert_eq!(
            segments(&columns[1]),
            [
                (0.25, ChartTone::category(0, 2)),
                (0.0, ChartTone::category(1, 2)),
                (0.0, ChartTone::Muted),
            ]
        );
        assert_eq!(columns[0].value, "4");
    }

    #[test]
    fn genre_split_lists_present_genres_largest_first() {
        let distribution = sample_distribution();
        let genres = GenreBreakdown {
            charted: vec![1.0, 0.0],
            other: 2.0,
        };
        assert_eq!(
            genre_split_text(&genres, 3, &distribution),
            "Other (2 genres): 2 (67%)\nHouse: 1 (33%)"
        );
    }

    #[test]
    fn quality_labels_cover_every_range() {
        for range in QualityRange::ALL {
            assert!(!quality_label(range).is_empty());
        }
    }
}

/// Widget smoke test; like every GTK test it needs a display (CI runs it
/// under `xvfb-run`). Builds the page over an empty library, maps it,
/// and spins the loop so the CSS resolves — proving the widget machinery
/// and CSS classes hold together without a panic.
#[cfg(test)]
mod widget_smoke {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk::prelude::*;
    use sustain_app_runtime::ApplicationRuntime;

    use super::StatisticsView;

    #[test]
    fn empty_library_page_builds_and_maps() {
        crate::test_support::with_gtk(|| {
            let runtime = Rc::new(RefCell::new(ApplicationRuntime::new()));
            let view = StatisticsView::new(runtime);
            view.refresh();

            let window = gtk::Window::new();
            window.set_child(Some(&view.widget()));
            window.set_visible(true);
            let ctx = gtk::glib::MainContext::default();
            let mut spins = 0;
            while ctx.iteration(false) && spins < 200 {
                spins += 1;
            }

            // Mapping resolved without a panic; the scroller has realised a
            // child (a viewport wrapping the content box).
            assert!(view.widget().child().is_some());

            window.set_child(None::<&gtk::Widget>);
            window.destroy();
        });
    }
}
