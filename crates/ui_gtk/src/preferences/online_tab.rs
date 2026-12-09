// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

use gtk::prelude::*;
use sustain_app_runtime::UserSettings;
use sustain_i18n::gettext;

use super::super::{ApplicationCommand, command_controller::SharedCommandController};
use super::switch_row::{build_switch_row, connect_setting_switch};
use super::{HELPER_MAX_WIDTH_CHARS, HELPER_MIN_WIDTH_CHARS, section_separator};

pub(super) fn build(command_controller: SharedCommandController) -> gtk::Widget {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 14);
    content.set_margin_top(20);
    content.set_margin_end(24);
    content.set_margin_bottom(24);
    content.set_margin_start(24);

    // Sustain300e: cabecera estilo pestaña Tienda/En línea de iTunes 11.
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    header.add_css_class("sharing-header");
    let icon = gtk::Image::from_icon_name("network-transmit-receive-symbolic");
    icon.set_pixel_size(32);
    icon.add_css_class("sharing-header-icon");
    header.append(&icon);

    let header_text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    header_text.set_valign(gtk::Align::Center);
    let title = gtk::Label::new(Some(&gettext("Automatic Metadata Downloads")));
    title.set_xalign(0.0);
    title.add_css_class("sharing-header-title");
    let subtitle = gtk::Label::new(Some(&gettext(
        "Automatically fill missing artwork, tags and lyrics from online music databases.",
    )));
    subtitle.set_xalign(0.0);
    subtitle.set_wrap(true);
    subtitle.set_width_chars(HELPER_MIN_WIDTH_CHARS);
    subtitle.set_max_width_chars(HELPER_MAX_WIDTH_CHARS);
    subtitle.add_css_class("preference-helper");
    header_text.append(&title);
    header_text.append(&subtitle);
    header.append(&header_text);
    content.append(&header);

    content.append(&section_separator());

    let initial = command_controller.runtime().borrow().settings().online;

    let artwork_row = build_switch_row(
        &gettext("Fetch missing artwork"),
        &gettext(
            "Looks up cover art from MusicBrainz and the Cover Art Archive, then Deezer \
         and the iTunes Search API, for tracks that have none. Never replaces \
         artwork that is already present.",
        ),
        initial.artwork,
    );
    wire_online_switch(
        &artwork_row.switch,
        command_controller.clone(),
        OnlineFlag::Artwork,
    );
    content.append(&artwork_row.container);

    let tags_row = build_switch_row(
        &gettext("Fetch missing tags"),
        &gettext(
            "Matches tracks on MusicBrainz by their tags and fills missing fields. \
         Never overwrites a tag that is already set.",
        ),
        initial.tags,
    );
    wire_online_switch(
        &tags_row.switch,
        command_controller.clone(),
        OnlineFlag::Tags,
    );
    content.append(&tags_row.container);

    let lyrics_row = build_switch_row(
        &gettext("Fetch missing lyrics"),
        &gettext(
            "Looks up synchronised and plain lyrics from LRClib for tracks that have none. \
         Never replaces lyrics that are already present.",
        ),
        initial.lyrics,
    );
    wire_online_switch(&lyrics_row.switch, command_controller, OnlineFlag::Lyrics);
    content.append(&lyrics_row.container);

    content.upcast()
}

#[derive(Clone, Copy)]
enum OnlineFlag {
    Artwork,
    Tags,
    Lyrics,
}

impl OnlineFlag {
    fn of(self, settings: &mut UserSettings) -> &mut bool {
        match self {
            Self::Artwork => &mut settings.online.artwork,
            Self::Tags => &mut settings.online.tags,
            Self::Lyrics => &mut settings.online.lyrics,
        }
    }
}

fn wire_online_switch(
    switch: &gtk::Switch,
    command_controller: SharedCommandController,
    flag: OnlineFlag,
) {
    let command_controller_for_held = command_controller.clone();
    connect_setting_switch(
        switch,
        move |requested_state| {
            let mut settings = command_controller.runtime().borrow().settings().clone();
            *flag.of(&mut settings) = requested_state;
            // A refusal is reported once by `UiCommandController`.
            let _result = command_controller.dispatch(ApplicationCommand::UpdateSettings(settings));
        },
        move || {
            let mut held = command_controller_for_held
                .runtime()
                .borrow()
                .settings()
                .clone();
            *flag.of(&mut held)
        },
    );
}
