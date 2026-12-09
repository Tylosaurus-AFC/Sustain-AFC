// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

// Sustain300e: letra junto al LCD, con seguimiento de la posición real (también al buscar).
use gtk::glib;
use gtk::prelude::*;
use sustain_app_runtime::{SyncedLyrics, Track};
use sustain_i18n::gettext;

use super::model::playback_position;
use crate::SharedRuntime;

pub(super) fn open(button: &gtk::Button, runtime: SharedRuntime) {
    let popover = gtk::Popover::new();
    popover.set_parent(button);
    popover.set_position(gtk::PositionType::Bottom);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let close = gtk::Button::with_label(&gettext("Close lyrics"));
    close.set_height_request(44);
    let weak = popover.downgrade();
    close.connect_clicked(move |_| {
        if let Some(popover) = weak.upgrade() {
            popover.popdown();
        }
    });
    content.append(&close);
    let view = gtk::TextView::new();
    view.add_css_class("playing-lyrics");
    view.set_editable(false);
    view.set_cursor_visible(false);
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.set_left_margin(20);
    view.set_right_margin(20);
    view.set_top_margin(20);
    view.set_bottom_margin(20);
    view.set_pixels_below_lines(16);
    view.buffer().set_text(&gettext("No lyrics available"));
    let buffer = view.buffer();
    let highlight = buffer
        .create_tag(None, &[("weight", &700_i32)])
        .expect("tag de letra");
    let scroller = gtk::ScrolledWindow::builder()
        .width_request(420)
        .height_request(420)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&view)
        .build();
    scroller.set_size_request(420, 440);
    content.append(&scroller);
    popover.set_child(Some(&content));
    popover.connect_closed(|popover| popover.unparent());
    popover.popup();

    let weak = popover.downgrade();
    let mut previous: Option<Track> = None;
    let mut synced: Option<SyncedLyrics> = None;
    let mut active = None;
    let mut target = None;
    glib::timeout_add_local(std::time::Duration::from_millis(50), move || {
        let Some(popover) = weak.upgrade().filter(|popover| popover.is_visible()) else {
            return glib::ControlFlow::Break;
        };
        let _keep_alive = popover;
        let state = runtime.borrow().now_playing();
        let track = state.item.as_ref().and_then(|item| item.library_track());
        if previous.as_ref() != track {
            previous = track.cloned();
            synced = track
                .and_then(|track| runtime.borrow().load_synced_lyrics(track.id).ok().flatten());
            let text = synced
                .as_ref()
                .filter(|lyrics| !lyrics.is_empty())
                .map(|lyrics| {
                    lyrics
                        .lines
                        .iter()
                        .map(|line| line.text.as_str())
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .or_else(|| track.and_then(|track| track.metadata.lyrics.clone()))
                .unwrap_or_else(|| gettext("No lyrics available"));
            buffer.set_text(&text);
            active = None;
            target = None;
            scroller.vadjustment().set_value(0.0);
        }
        let current = synced.as_ref().and_then(|lyrics| {
            playback_position(&state.state)
                .and_then(|position| active_line(lyrics, position.as_millis()))
        });
        if current != active {
            let (start, end) = buffer.bounds();
            buffer.remove_tag(&highlight, &start, &end);
            active = current;
            if let (Some(index), Some(lyrics)) = (current, synced.as_ref()) {
                // Los saltos dentro de un verso también cuentan como líneas en TextBuffer.
                let line = lyrics.lines[..index]
                    .iter()
                    .map(|line| line.text.chars().filter(|c| *c == '\n').count() + 1)
                    .sum::<usize>();
                if let Some(start) = buffer.iter_at_line(line as i32) {
                    let mut end = start;
                    end.forward_chars(lyrics.lines[index].text.chars().count() as i32);
                    buffer.apply_tag(&highlight, &start, &end);
                    target = Some(start);
                }
            } else {
                target = None;
            }
        }
        if let Some(iter) = target {
            let adjustment = scroller.vadjustment();
            let y = f64::from(view.iter_location(&iter).y()) - adjustment.page_size() * 0.35;
            let y = y.clamp(
                adjustment.lower(),
                (adjustment.upper() - adjustment.page_size()).max(adjustment.lower()),
            );
            let delta = y - adjustment.value();
            adjustment.set_value(if delta.abs() < 1.0 {
                y
            } else {
                adjustment.value() + delta * 0.25
            });
            if delta.abs() < 1.0 {
                target = None;
            }
        }
        glib::ControlFlow::Continue
    });
}

fn active_line(lyrics: &SyncedLyrics, position_ms: u128) -> Option<usize> {
    lyrics
        .lines
        .partition_point(|line| u128::from(line.at_ms) <= position_ms)
        .checked_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyrics_follow_timestamps_and_seeks() {
        let lyrics =
            SyncedLyrics::parse_lrc("[00:01]Primera\n[00:02]Segunda\n[00:02]Otra\n[00:04]")
                .expect("dato de prueba");
        for (time, expected) in [
            (0, None),
            (1000, Some(0)),
            (2000, Some(2)),
            (9000, Some(3)),
            (1500, Some(0)),
        ] {
            assert_eq!(active_line(&lyrics, time), expected);
        }
        assert_eq!(active_line(&SyncedLyrics::default(), 100), None);
    }
}
