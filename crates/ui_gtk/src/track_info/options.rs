// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

use crate::{SharedRuntime, command_controller::SharedCommandController};
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use sustain_domain::{MediaType, SongOptions, TrackId};
use sustain_i18n::gettext;

// Sustain300e: opciones compartidas entre Obtener información individual y múltiple.
pub(super) fn media_kind_labels() -> [String; 7] {
    [
        gettext("Music"),
        gettext("Audiobook"),
        gettext("Music Video"),
        gettext("Movie"),
        gettext("TV Show"),
        gettext("Home Video"),
        gettext("Voice Memo"),
    ]
}

pub(super) fn media_kind_index(audiobook: bool, media_type: MediaType) -> u32 {
    if audiobook {
        1
    } else {
        match media_type {
            MediaType::Music => 0,
            MediaType::MusicVideo => 2,
            MediaType::Movie => 3,
            MediaType::TvShow => 4,
            MediaType::HomeVideo => 5,
            MediaType::VoiceMemo => 6,
        }
    }
}

pub(super) fn media_kind_from_index(selected: u32) -> (bool, MediaType) {
    match selected {
        1 => (true, MediaType::Music),
        2 => (false, MediaType::MusicVideo),
        3 => (false, MediaType::Movie),
        4 => (false, MediaType::TvShow),
        5 => (false, MediaType::HomeVideo),
        6 => (false, MediaType::VoiceMemo),
        _ => (false, MediaType::Music),
    }
}

// Sustain300e: las opciones se confirman con Aceptar y al navegar, igual que Detalles.
pub(super) struct OptionsPage {
    pub widget: gtk::Box,
    pub video_widget: gtk::Box,
    media_kind: gtk::DropDown,
    tv_box: gtk::Box,
    tv_show: gtk::Entry,
    season: gtk::SpinButton,
    episode: gtk::SpinButton,
    start: gtk::CheckButton,
    start_time: gtk::Entry,
    stop: gtk::CheckButton,
    stop_time: gtk::Entry,
    remember: gtk::CheckButton,
    skip: gtk::CheckButton,
    gapless: gtk::CheckButton,
    volume: gtk::Scale,
    runtime: SharedRuntime,
    commands: SharedCommandController,
    id: Cell<TrackId>,
    baseline: RefCell<SongOptions>,
    loaded: Cell<bool>,
}
impl OptionsPage {
    pub fn new(runtime: &SharedRuntime, commands: &SharedCommandController, id: TrackId) -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 12);
        // Sustain300e: Tipo de medio (Música, Audiolibro, Video musical, Película, Serie, Video casero, Nota de voz).
        let media_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let media_label = gtk::Label::new(Some(&gettext("Media kind")));
        media_label.set_xalign(0.0);
        media_label.set_hexpand(true);
        let labels = media_kind_labels();
        let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let media_kind = gtk::DropDown::from_strings(&label_refs);
        media_row.append(&media_label);
        media_row.append(&media_kind);
        widget.append(&media_row);

        let tv_box = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let show_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let show_label = gtk::Label::new(Some(&gettext("Show")));
        show_label.set_xalign(0.0);
        show_label.set_hexpand(true);
        let tv_show = gtk::Entry::builder()
            .width_chars(24)
            .placeholder_text(gettext("TV show name"))
            .build();
        show_row.append(&show_label);
        show_row.append(&tv_show);
        tv_box.append(&show_row);

        let numbers_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let season_label = gtk::Label::new(Some(&gettext("Season")));
        season_label.set_xalign(0.0);
        let season = gtk::SpinButton::with_range(0.0, 999.0, 1.0);
        season.set_digits(0);
        let episode_label = gtk::Label::new(Some(&gettext("Episode")));
        episode_label.set_xalign(0.0);
        episode_label.set_margin_start(12);
        let episode = gtk::SpinButton::with_range(0.0, 9999.0, 1.0);
        episode.set_digits(0);
        numbers_row.append(&season_label);
        numbers_row.append(&season);
        numbers_row.append(&episode_label);
        numbers_row.append(&episode);
        tv_box.append(&numbers_row);
        tv_box.set_visible(false);
        // Sustain300e: Video conserva los controles existentes de serie.
        let video_widget = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let hint = gtk::Label::new(Some(&gettext(
            "Choose TV Show in Options to edit series information.",
        )));
        hint.set_wrap(true);
        video_widget.append(&hint);
        video_widget.append(&tv_box);

        // Sustain300e: Inicio y Fin comparten una fila horizontal (ccbf20e4).
        let times_row = gtk::Box::new(gtk::Orientation::Horizontal, 16);
        let (start, start_time) = time_row(&times_row, &gettext("Start time"));
        let (stop, stop_time) = time_row(&times_row, &gettext("Stop time"));
        widget.append(&times_row);
        let remember = gtk::CheckButton::with_label(&gettext("Remember playback position"));
        let skip = gtk::CheckButton::with_label(&gettext("Skip when shuffling"));
        let gapless = gtk::CheckButton::with_label(&gettext("Part of a gapless album"));
        for check in [&remember, &skip, &gapless] {
            widget.append(check);
        }
        // Sustain300e: el tipo audiolibro siempre recuerda y queda fuera del aleatorio;
        // el tipo Serie muestra los campos de serie/temporada/episodio.
        {
            let weak_tv = tv_box.downgrade();
            let remember = remember.clone();
            let skip = skip.clone();
            media_kind.connect_selected_notify(move |dd| {
                let selected = dd.selected();
                let audiobook = selected == 1;
                remember.set_sensitive(!audiobook);
                skip.set_sensitive(!audiobook);
                if audiobook {
                    remember.set_active(true);
                    skip.set_active(true);
                }
                if let Some(tv_box) = weak_tv.upgrade() {
                    tv_box.set_visible(selected == 4);
                }
            });
        }
        widget.append(&gtk::Label::new(Some(&gettext("Volume adjustment (%)"))));
        let volume = gtk::Scale::with_range(gtk::Orientation::Horizontal, -100.0, 100.0, 1.0);
        volume.set_digits(0);
        volume.set_draw_value(true);
        volume.add_mark(0.0, gtk::PositionType::Bottom, Some("0"));
        widget.append(&volume);
        let page = Self {
            widget,
            video_widget,
            media_kind,
            tv_box,
            tv_show,
            season,
            episode,
            start,
            start_time,
            stop,
            stop_time,
            remember,
            skip,
            gapless,
            volume,
            runtime: runtime.clone(),
            commands: commands.clone(),
            id: Cell::new(id),
            baseline: RefCell::new(SongOptions::default()),
            loaded: Cell::new(false),
        };
        page.reload(id);
        page
    }
    pub fn reload(&self, id: TrackId) {
        self.id.set(id);
        let loaded = self.runtime.borrow().song_options(id);
        match loaded {
            Ok(o) => {
                let kind_index = media_kind_index(o.audiobook, o.media_type);
                self.media_kind.set_selected(kind_index);
                self.tv_box
                    .set_visible(!o.audiobook && o.media_type == MediaType::TvShow);
                self.tv_show
                    .set_text(o.tv_show.as_deref().unwrap_or_default());
                self.season
                    .set_value(f64::from(o.season_number.unwrap_or(0)));
                self.episode
                    .set_value(f64::from(o.episode_number.unwrap_or(0)));
                self.start.set_active(o.start_ms.is_some());
                self.stop.set_active(o.stop_ms.is_some());
                self.start_time
                    .set_text(&format_time(o.start_ms.unwrap_or(0)));
                self.stop_time
                    .set_text(&format_time(o.stop_ms.unwrap_or(0)));
                self.remember.set_active(o.remember_position());
                self.skip.set_active(o.skip_shuffle());
                self.gapless.set_active(o.gapless_album);
                self.volume.set_value(f64::from(o.volume_percent));
                self.baseline.replace(o);
                self.loaded.set(true);
                self.widget.set_sensitive(true);
            }
            Err(_) => {
                self.loaded.set(false);
                self.widget.set_sensitive(false);
                self.commands
                    .report_command_warning(gettext("Could not load song options."));
            }
        }
    }
    pub fn commit(&self) -> bool {
        if !self.loaded.get() {
            return false;
        }
        let start = if self.start.is_active() {
            parse_time(&self.start_time.text()).map(Some)
        } else {
            Some(None)
        };
        let stop = if self.stop.is_active() {
            parse_time(&self.stop_time.text()).map(Some)
        } else {
            Some(None)
        };
        let (Some(start_ms), Some(stop_ms)) = (start, stop) else {
            self.commands.report_command_warning(gettext("Enter a valid time (mm:ss). Stop time must be after start time and within the song."));
            return false;
        };
        let (audiobook, media_type) = media_kind_from_index(self.media_kind.selected());
        let tv_show = if media_type == MediaType::TvShow {
            let text = self.tv_show.text();
            let trimmed = text.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        } else {
            None
        };
        let season_number = if media_type == MediaType::TvShow {
            let v = self.season.value_as_int();
            (v > 0).then_some(v as u32)
        } else {
            None
        };
        let episode_number = if media_type == MediaType::TvShow {
            let v = self.episode.value_as_int();
            (v > 0).then_some(v as u32)
        } else {
            None
        };
        let baseline = self.baseline.borrow().clone();
        let o = SongOptions {
            audiobook,
            start_ms,
            stop_ms,
            remember_position: self.remember.is_active(),
            skip_shuffle: self.skip.is_active(),
            gapless_album: self.gapless.is_active(),
            volume_percent: self.volume.value().round() as i16,
            media_type,
            tv_show,
            season_number,
            episode_number,
            ..baseline
        };
        if o == *self.baseline.borrow() {
            return true;
        }
        if self
            .runtime
            .borrow_mut()
            .save_song_options(self.id.get(), o.clone())
            .is_err()
        {
            self.commands.report_command_warning(gettext(
                "Could not save song options. Check the start and stop times.",
            ));
            return false;
        }
        self.baseline.replace(o);
        true
    }
}
fn time_row(parent: &gtk::Box, title: &str) -> (gtk::CheckButton, gtk::Entry) {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let check = gtk::CheckButton::with_label(title);
    check.set_hexpand(true);
    let entry = gtk::Entry::builder()
        .width_chars(10)
        .max_width_chars(10)
        .placeholder_text("mm:ss")
        .build();
    let weak = entry.downgrade();
    check.connect_toggled(move |check| {
        if let Some(entry) = weak.upgrade() {
            entry.set_sensitive(check.is_active());
        }
    });
    entry.set_sensitive(false);
    row.append(&check);
    row.append(&entry);
    parent.append(&row);
    (check, entry)
}
fn parse_time(text: &str) -> Option<u32> {
    let (minutes, seconds) = text.trim().split_once(':')?;
    let minutes: u32 = minutes.parse().ok()?;
    let seconds: f64 = seconds.parse().ok()?;
    if !seconds.is_finite() || !(0.0..60.0).contains(&seconds) {
        return None;
    }
    let ms = f64::from(minutes) * 60000.0 + seconds * 1000.0;
    (ms <= f64::from(u32::MAX)).then_some(ms.round() as u32)
}
fn format_time(ms: u32) -> String {
    if ms.is_multiple_of(1000) {
        format!("{}:{:02}", ms / 60000, ms / 1000 % 60)
    } else {
        format!("{}:{:06.3}", ms / 60000, f64::from(ms % 60000) / 1000.0)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn song_options_commit_cancel_invalid_times_and_navigation() {
        crate::test_support::with_gtk(|| {
            let runtime = crate::test_support::runtime_with_tracks(vec![
                crate::test_support::track(1, "One"),
                crate::test_support::track(2, "Two"),
            ]);
            let commands = std::rc::Rc::new(crate::command_controller::UiCommandController::new(
                runtime.clone(),
            ));
            let one = TrackId::new(1).expect("id");
            let two = TrackId::new(2).expect("id");
            let page = OptionsPage::new(&runtime, &commands, one);
            page.start.set_active(true);
            page.start_time.set_text("0:01");
            page.stop.set_active(true);
            page.stop_time.set_text("0:02");
            page.remember.set_active(true);
            page.volume.set_value(-25.0);
            page.media_kind.set_selected(1);
            assert_eq!(
                runtime.borrow().song_options(one).expect("opciones"),
                SongOptions::default()
            );
            assert!(page.commit());
            let saved = runtime.borrow().song_options(one).expect("guardado");
            assert_eq!(saved.start_ms, Some(1000));
            assert_eq!(saved.stop_ms, Some(2000));
            assert_eq!(saved.volume_percent, -25);
            assert!(saved.audiobook);
            page.stop_time.set_text("0:00");
            assert!(!page.commit());
            assert_eq!(
                runtime.borrow().song_options(one).expect("sin cambios"),
                saved
            );
            page.reload(two);
            assert_eq!(page.media_kind.selected(), 0);
            assert!(!page.start.is_active());
            assert!(!page.remember.is_active());
            page.media_kind.set_selected(6);
            assert!(page.commit());
            let memo = runtime.borrow().song_options(two).expect("nota de voz");
            assert_eq!(memo.media_type, MediaType::VoiceMemo);
            assert!(!memo.audiobook);
            page.reload(two);
            assert_eq!(page.media_kind.selected(), 6);
            page.skip.set_active(true);
            drop(page);
            assert!(
                !runtime
                    .borrow()
                    .song_options(two)
                    .expect("cancelado")
                    .skip_shuffle
            );
        });
    }

    #[test]
    fn parses_minutes_seconds_without_overflow_and_preserves_milliseconds() {
        for ms in [0, 1, 61234, 180000, u32::MAX] {
            assert_eq!(parse_time(&format_time(ms)), Some(ms));
        }
        for value in ["", "1", "-1:20", "1:60", "0:NaN", "0:inf", "999999999:00"] {
            assert_eq!(parse_time(value), None);
        }
    }
}
