// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

use std::cell::Cell;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use sustain_app_runtime::{Appearance, ListSize, UiSettings, UserSettings};
use sustain_i18n::{gettext, pgettext};

use super::super::{
    ApplicationCommand, appearance::apply_appearance, command_controller::SharedCommandController,
    list_size::apply_list_sizes,
};
use super::switch_row::{build_helper_label, build_switch_row, connect_setting_switch};
use super::{ViewSettingsChangedCallback, section_heading};

pub(super) fn build(
    command_controller: SharedCommandController,
    view_settings_changed: ViewSettingsChangedCallback,
) -> gtk::Widget {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 14);
    content.set_margin_top(20);
    content.set_margin_end(24);
    content.set_margin_bottom(20);
    content.set_margin_start(24);

    // Sustain300e: encabezado "Vistas" como en General de iTunes 11/12.
    content.append(&section_heading(&gettext("Views")));

    let initial = command_controller.runtime().borrow().settings().ui.clone();

    content.append(&build_choice_row(
        command_controller.clone(),
        &gettext("Appearance"),
        &gettext("Follow System draws Sustain light or dark as the desktop's style asks."),
        vec![
            (Appearance::FollowSystem, gettext("Follow System")),
            (Appearance::Light, gettext("Light")),
            (Appearance::Dark, gettext("Dark")),
        ],
        |ui| ui.appearance,
        |ui, appearance| ui.appearance = appearance,
        |ui| apply_appearance(ui.appearance),
    ));
    content.append(&build_choice_row(
        command_controller.clone(),
        &gettext("Song list size"),
        &gettext("How large Music, the playlists and the other song tables draw their rows."),
        list_size_choices(),
        |ui| ui.song_list_size,
        |ui, size| ui.song_list_size = size,
        apply_held_list_sizes,
    ));
    content.append(&build_choice_row(
        command_controller.clone(),
        &gettext("Sidebar size"),
        &gettext("How large the sidebar draws its rows."),
        list_size_choices(),
        |ui| ui.sidebar_size,
        |ui, size| ui.sidebar_size = size,
        apply_held_list_sizes,
    ));

    let duplicates_row = build_switch_row(
        &gettext("Show Duplicates in the sidebar"),
        &gettext("Lists the Duplicates view in the left column's Library section."),
        initial.sidebar_show_duplicates,
    );
    wire_view_switch(
        &duplicates_row.switch,
        command_controller.clone(),
        view_settings_changed.clone(),
        ViewFlag::SidebarDuplicates,
    );
    content.append(&duplicates_row.container);

    let statistics_row = build_switch_row(
        &gettext("Show Statistics in the sidebar"),
        &gettext("Lists the Statistics view in the left column's Library section."),
        initial.sidebar_show_statistics,
    );
    wire_view_switch(
        &statistics_row.switch,
        command_controller.clone(),
        view_settings_changed.clone(),
        ViewFlag::SidebarStatistics,
    );
    content.append(&statistics_row.container);

    let counts_row = build_switch_row(
        &gettext("Show counts in the sidebar"),
        &gettext(
            "Shows how many songs or albums Music, Albums and each playlist hold, at the right of their rows.",
        ),
        initial.sidebar_show_counts,
    );
    wire_view_switch(
        &counts_row.switch,
        command_controller.clone(),
        view_settings_changed.clone(),
        ViewFlag::SidebarCounts,
    );
    content.append(&counts_row.container);
    let history_row = build_switch_row(
        &gettext("Show History in the sidebar"),
        &gettext("Lists the History view in the left column's Library section."),
        initial.sidebar_show_history,
    );
    wire_view_switch(
        &history_row.switch,
        command_controller.clone(),
        view_settings_changed.clone(),
        ViewFlag::SidebarHistory,
    );
    content.append(&history_row.container);

    let waveform_row = build_switch_row(
        &gettext("Show the waveform in Now Playing"),
        &gettext(
            "Draws the playing track's waveform in place of the progress bar, \
         once audio analysis has measured it.",
        ),
        initial.now_playing_waveform,
    );
    wire_view_switch(
        &waveform_row.switch,
        command_controller,
        view_settings_changed,
        ViewFlag::NowPlayingWaveform,
    );
    content.append(&waveform_row.container);

    content.upcast()
}

/// Opciones de un selector con referencias débiles a sus botones.
type WeakChoices<T> = [(T, glib::WeakRef<gtk::ToggleButton>)];
type Hold<T> = dyn Fn(&mut UiSettings, T);

/// A row of linked toggles for one of a fixed set of choices: the held
/// one is pressed, clicking another saves and applies it, and a refused
/// save presses the held one back down.
fn build_choice_row<T: Copy + Eq + 'static>(
    command_controller: SharedCommandController,
    title: &str,
    helper: &str,
    choices: Vec<(T, String)>,
    held: impl Fn(&UiSettings) -> T + 'static,
    hold: impl Fn(&mut UiSettings, T) + 'static,
    apply: impl Fn(&UiSettings) + 'static,
) -> gtk::Widget {
    let container = gtk::Box::new(gtk::Orientation::Vertical, 4);
    container.add_css_class("preference-switch-row");
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let label = gtk::Label::new(Some(title));
    // Sustain300e: columna de etiquetas estable, controles alineados como iTunes.
    label.set_xalign(1.0);
    label.set_size_request(210, -1);
    label.set_wrap(true);
    label.set_width_chars(22);
    label.set_max_width_chars(22);
    header.set_spacing(20);
    header.set_size_request(-1, 40);
    header.append(&label);

    let initial = held(&command_controller.runtime().borrow().settings().ui);
    let group = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    group.add_css_class("linked");
    group.set_valign(gtk::Align::Center);
    let buttons: Vec<(T, gtk::ToggleButton)> = choices
        .into_iter()
        .map(|(choice, text)| (choice, gtk::ToggleButton::with_label(&text)))
        .collect();
    for (choice, button) in &buttons {
        if let Some((_, first)) = buttons.first().filter(|(_, first)| first != button) {
            button.set_group(Some(first));
        }
        button.set_active(*choice == initial);
        group.append(button);
    }
    header.append(&group);
    container.append(&header);
    container.append(&build_helper_label(helper));

    let held: Rc<dyn Fn(&UiSettings) -> T> = Rc::new(held);
    let hold: Rc<Hold<T>> = Rc::new(hold);
    let apply: Rc<dyn Fn(&UiSettings)> = Rc::new(apply);
    let weak_buttons: Rc<WeakChoices<T>> = buttons
        .iter()
        .map(|(choice, button)| (*choice, button.downgrade()))
        .collect::<Vec<_>>()
        .into();
    // Set while a refused change presses the held choice again, which
    // toggles the buttons without a new request.
    let syncing = Rc::new(Cell::new(false));
    for (choice, button) in buttons {
        let command_controller = command_controller.clone();
        let held = held.clone();
        let hold = hold.clone();
        let apply = apply.clone();
        let weak_buttons = weak_buttons.clone();
        let syncing = syncing.clone();
        button.connect_toggled(move |button| {
            if !button.is_active() || syncing.get() {
                return;
            }
            let mut settings = command_controller.runtime().borrow().settings().clone();
            if held(&settings.ui) == choice {
                return;
            }
            hold(&mut settings.ui, choice);
            // A refusal is reported once by `UiCommandController`.
            let _result = command_controller.dispatch(ApplicationCommand::UpdateSettings(settings));
            let held_ui = command_controller.runtime().borrow().settings().ui.clone();
            apply(&held_ui);
            let now_held = held(&held_ui);
            if now_held != choice {
                let held_button = weak_buttons
                    .iter()
                    .find(|(choice, _)| *choice == now_held)
                    .and_then(|(_, button)| button.upgrade());
                if let Some(held_button) = held_button {
                    syncing.set(true);
                    held_button.set_active(true);
                    syncing.set(false);
                }
            }
        });
    }

    container.upcast()
}

fn list_size_choices() -> Vec<(ListSize, String)> {
    vec![
        (ListSize::Small, pgettext("list size", "Small")),
        (ListSize::Medium, pgettext("list size", "Medium")),
        (ListSize::Large, pgettext("list size", "Large")),
    ]
}

fn apply_held_list_sizes(ui: &UiSettings) {
    apply_list_sizes(ui.song_list_size, ui.sidebar_size);
}

#[derive(Clone, Copy)]
enum ViewFlag {
    SidebarDuplicates,
    SidebarStatistics,
    SidebarCounts,
    SidebarHistory,
    NowPlayingWaveform,
}

impl ViewFlag {
    fn of(self, settings: &mut UserSettings) -> &mut bool {
        match self {
            Self::SidebarDuplicates => &mut settings.ui.sidebar_show_duplicates,
            Self::SidebarStatistics => &mut settings.ui.sidebar_show_statistics,
            Self::SidebarCounts => &mut settings.ui.sidebar_show_counts,
            Self::SidebarHistory => &mut settings.ui.sidebar_show_history,
            Self::NowPlayingWaveform => &mut settings.ui.now_playing_waveform,
        }
    }
}

fn wire_view_switch(
    switch: &gtk::Switch,
    command_controller: SharedCommandController,
    view_settings_changed: ViewSettingsChangedCallback,
    flag: ViewFlag,
) {
    let command_controller_for_apply = command_controller.clone();
    let held = Rc::new(move || {
        let mut held = command_controller.runtime().borrow().settings().clone();
        *flag.of(&mut held)
    });
    let held_for_apply = held.clone();
    connect_setting_switch(
        switch,
        move |requested_state| {
            let mut settings = command_controller_for_apply
                .runtime()
                .borrow()
                .settings()
                .clone();
            *flag.of(&mut settings) = requested_state;
            // A refusal is reported once by `UiCommandController`.
            let _result =
                command_controller_for_apply.dispatch(ApplicationCommand::UpdateSettings(settings));
            if held_for_apply() == requested_state {
                // Apply the change to the live UI (sidebar rows now, the
                // Now Playing waveform) without a relaunch.
                view_settings_changed();
            }
        },
        move || held(),
    );
}
