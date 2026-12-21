// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

use crate::{ApplicationCommand, command_controller::SharedCommandController};
use gtk::prelude::*;
use sustain_i18n::gettext;

use super::{HELPER_MAX_WIDTH_CHARS, HELPER_MIN_WIDTH_CHARS, form_row, section_heading};

#[cfg_attr(not(test), allow(dead_code))]
struct PlaybackWidgets {
    root: gtk::Box,
    crossfade: gtk::CheckButton,
    crossfade_seconds: gtk::Scale,
    sound_check: gtk::CheckButton,
}

fn build_widgets(controller: SharedCommandController) -> PlaybackWidgets {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 14);
    page.set_margin_top(20);
    page.set_margin_bottom(20);
    page.set_margin_start(24);
    page.set_margin_end(24);

    // Sustain300e: pestaña Reproducción en orden y dos columnas de iTunes:
    // primero Fundido encadenado de canciones (1–12 s) y luego Ajuste de volumen (Sound Check).
    page.append(&section_heading(&gettext("Audio playback")));

    let initial = controller.runtime().borrow().settings().playback;

    // --- Crossfade songs (rango de iTunes: 1–12 segundos) ---
    let fade_col = gtk::Box::new(gtk::Orientation::Vertical, 6);
    fade_col.set_hexpand(true);

    let fade = gtk::CheckButton::with_label(&gettext("Crossfade songs"));
    fade.set_active(initial.crossfade);
    fade_col.append(&fade);

    let seconds = gtk::Scale::with_range(gtk::Orientation::Horizontal, 1.0, 12.0, 1.0);
    super::setting_scale::leave_scroll_to_the_page(&seconds);
    seconds.set_digits(0);
    seconds.set_draw_value(true);
    seconds.set_hexpand(true);
    seconds.set_value(f64::from(initial.crossfade_seconds.clamp(1, 12)));
    seconds.set_sensitive(initial.crossfade);

    let slider_row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    slider_row.set_margin_start(28);
    slider_row.append(&seconds);
    let unit = gtk::Label::new(Some(&gettext("seconds")));
    unit.add_css_class("preference-helper");
    slider_row.append(&unit);
    fade_col.append(&slider_row);

    page.append(&form_row(&gettext("Crossfade:"), &fade_col));

    let c = controller.clone();
    let slider = seconds.clone();
    fade.connect_toggled(move |button| {
        let mut settings = c.runtime().borrow().settings().clone();
        settings.playback.crossfade = button.is_active();
        if c.dispatch(ApplicationCommand::UpdateSettings(settings))
            .is_err()
        {
            button.set_active(c.runtime().borrow().settings().playback.crossfade);
        }
        slider.set_sensitive(button.is_active());
    });
    let seconds_controller = controller.clone();
    seconds.connect_value_changed(move |slider| {
        let mut settings = seconds_controller.runtime().borrow().settings().clone();
        let value = slider.value().round() as u8;
        if settings.playback.crossfade_seconds == value {
            return;
        }
        settings.playback.crossfade_seconds = value;
        if seconds_controller
            .dispatch(ApplicationCommand::UpdateSettings(settings))
            .is_err()
        {
            slider.set_value(f64::from(
                seconds_controller
                    .runtime()
                    .borrow()
                    .settings()
                    .playback
                    .crossfade_seconds,
            ));
        }
    });

    // --- Sound Check ---
    let sound_col = gtk::Box::new(gtk::Orientation::Vertical, 4);
    sound_col.set_hexpand(true);

    let check = gtk::CheckButton::with_label(&gettext("Sound Check"));
    check.set_active(initial.sound_check);
    sound_col.append(&check);

    let help = gtk::Label::new(Some(&gettext(
        "Adjust playback loudness using audio analysis. Songs without analysis keep their original level.",
    )));
    help.add_css_class("preference-helper");
    help.set_wrap(true);
    help.set_natural_wrap_mode(gtk::NaturalWrapMode::Word);
    help.set_xalign(0.0);
    help.set_margin_start(28);
    help.set_width_chars(HELPER_MIN_WIDTH_CHARS);
    help.set_max_width_chars(HELPER_MAX_WIDTH_CHARS.min(40));
    sound_col.append(&help);

    page.append(&form_row(&gettext("Volume:"), &sound_col));

    let sound_controller = controller;
    check.connect_toggled(move |check| {
        let controller = &sound_controller;
        let mut settings = controller.runtime().borrow().settings().clone();
        if settings.playback.sound_check == check.is_active() {
            return;
        }
        settings.playback.sound_check = check.is_active();
        if controller
            .dispatch(ApplicationCommand::UpdateSettings(settings))
            .is_err()
        {
            let held = controller
                .runtime()
                .borrow()
                .settings()
                .playback
                .sound_check;
            check.set_active(held);
        }
    });

    PlaybackWidgets {
        root: page,
        crossfade: fade,
        crossfade_seconds: seconds,
        sound_check: check,
    }
}

pub(super) fn build(controller: SharedCommandController) -> gtk::Widget {
    build_widgets(controller).root.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_controls_update_settings_and_slider_sensitivity() {
        crate::test_support::with_gtk(|| {
            let runtime = std::rc::Rc::new(std::cell::RefCell::new(
                sustain_app_runtime::ApplicationRuntime::new(),
            ));
            let controller = std::rc::Rc::new(crate::command_controller::UiCommandController::new(
                runtime.clone(),
            ));
            let w = build_widgets(controller);

            w.crossfade.set_active(true);
            assert!(w.crossfade_seconds.is_sensitive());
            assert!(runtime.borrow().settings().playback.crossfade);

            w.crossfade_seconds.set_value(6.0);
            assert_eq!(runtime.borrow().settings().playback.crossfade_seconds, 6);

            w.crossfade.set_active(false);
            assert!(!w.crossfade_seconds.is_sensitive());
            assert!(!runtime.borrow().settings().playback.crossfade);

            let initial_sound = runtime.borrow().settings().playback.sound_check;
            w.sound_check.set_active(!initial_sound);
            assert_eq!(
                runtime.borrow().settings().playback.sound_check,
                !initial_sound
            );
        });
    }
}
