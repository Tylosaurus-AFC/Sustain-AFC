// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

use std::{collections::HashSet, rc::Rc};

use gtk::prelude::*;
use gtk::{gdk, gio};
use sustain_i18n::gettext;

const SIDEBAR_CONTEXT_ACTION_GROUP: &str = "sidebar-context";

/// The name a new playlist starts with, before [`unique_default_name`]
/// numbers it apart from existing ones.
pub(crate) fn new_playlist_default_name() -> String {
    gettext("untitled playlist")
}

/// The name a new playlist folder starts with.
pub(crate) fn new_playlist_folder_default_name() -> String {
    gettext("untitled folder")
}

/// The name a new smart playlist starts with.
pub(crate) fn new_smart_playlist_default_name() -> String {
    gettext("untitled smart playlist")
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SidebarContextAction {
    Playlist,
    SmartPlaylist,
    PlaylistFolder,
    /// Sustain300e: lista vinculada a YouTube Music / Spotify / Apple Music.
    StreamingPlaylist,
    /// Sustain300e: volver a sincronizar las listas vinculadas.
    UpdateStreamingPlaylists,
    /// Sustain300e: importar listas inteligentes del JSON en español.
    ImportSmartPlaylistJson,
    /// Sustain300e: revisar ahora la carpeta de entrada de canciones nuevas.
    ReviewDownloads,
}

impl SidebarContextAction {
    fn label(self) -> String {
        match self {
            Self::Playlist => gettext("New Playlist"),
            Self::SmartPlaylist => gettext("New Smart Playlist\u{2026}"),
            Self::PlaylistFolder => gettext("New Playlist Folder"),
            Self::StreamingPlaylist => gettext("Streaming Playlist\u{2026}"),
            Self::UpdateStreamingPlaylists => gettext("Update Streaming Playlists"),
            Self::ImportSmartPlaylistJson => gettext("Import Smart Playlist (JSON)\u{2026}"),
            Self::ReviewDownloads => gettext("Review Downloaded Songs\u{2026}"),
        }
    }

    fn detailed_action(self) -> &'static str {
        match self {
            Self::Playlist => "app.new-playlist",
            Self::SmartPlaylist => "app.new-smart-playlist",
            Self::PlaylistFolder => "sidebar-context.new-playlist-folder",
            Self::StreamingPlaylist => "sidebar-context.streaming-playlist",
            Self::UpdateStreamingPlaylists => "sidebar-context.update-streaming-playlists",
            Self::ImportSmartPlaylistJson => "sidebar-context.import-smart-playlist-json",
            Self::ReviewDownloads => "sidebar-context.review-downloads",
        }
    }
}

const SIDEBAR_CONTEXT_ACTIONS: &[SidebarContextAction] = &[
    SidebarContextAction::Playlist,
    SidebarContextAction::SmartPlaylist,
    SidebarContextAction::PlaylistFolder,
    SidebarContextAction::StreamingPlaylist,
    SidebarContextAction::UpdateStreamingPlaylists,
    SidebarContextAction::ImportSmartPlaylistJson,
    SidebarContextAction::ReviewDownloads,
];

pub(crate) type SidebarActionCallback = Rc<dyn Fn(SidebarContextAction)>;

#[derive(Clone)]
pub(crate) struct SidebarContextMenu {
    on_action: SidebarActionCallback,
}

impl SidebarContextMenu {
    pub(crate) fn new(on_action: SidebarActionCallback) -> Self {
        Self { on_action }
    }

    pub(crate) fn install_on(&self, anchor: &gtk::Widget) {
        // GtkPopoverMenu resolves model-backed actions from its attach widget
        // and that widget's ancestors. Application actions are inherited from
        // the window; this sidebar-specific action lives on the anchor.
        anchor.insert_action_group(
            SIDEBAR_CONTEXT_ACTION_GROUP,
            Some(&sidebar_context_action_group(self.on_action.clone())),
        );
        crate::track_context::connect_context_gestures(anchor, move |gesture, x, y| {
            let Some(anchor) = gesture.widget() else {
                return;
            };
            // Sustain300e: las filas conservan su propio menu; este es para el fondo.
            let mut hit = anchor.pick(x, y, gtk::PickFlags::DEFAULT);
            while let Some(widget) = hit {
                if widget.has_css_class("playlist-sidebar-row") {
                    return;
                }
                if widget == anchor {
                    break;
                }
                hit = widget.parent();
            }
            gesture.set_state(gtk::EventSequenceState::Claimed);
            popup_menu(&anchor, x, y);
        });
    }
}

fn sidebar_context_action_group(on_action: SidebarActionCallback) -> gio::SimpleActionGroup {
    let actions = gio::SimpleActionGroup::new();
    for (name, kind) in [
        ("new-playlist-folder", SidebarContextAction::PlaylistFolder),
        (
            "streaming-playlist",
            SidebarContextAction::StreamingPlaylist,
        ),
        (
            "update-streaming-playlists",
            SidebarContextAction::UpdateStreamingPlaylists,
        ),
        (
            "import-smart-playlist-json",
            SidebarContextAction::ImportSmartPlaylistJson,
        ),
        ("review-downloads", SidebarContextAction::ReviewDownloads),
    ] {
        let action = gio::SimpleAction::new(name, None);
        let on_action = on_action.clone();
        action.connect_activate(move |_action, _parameter| on_action(kind));
        actions.add_action(&action);
    }
    actions
}

fn popup_menu(anchor: &gtk::Widget, x: f64, y: f64) {
    let menu = gio::Menu::new();
    for actions in SIDEBAR_CONTEXT_ACTIONS.chunks(3) {
        let section = gio::Menu::new();
        for action in actions.iter().copied() {
            section.append(Some(&action.label()), Some(action.detailed_action()));
        }
        menu.append_section(None, &section);
    }

    let popover = gtk::PopoverMenu::from_model(None::<&gio::Menu>);
    popover.add_css_class("itunes-context-menu");
    popover.set_has_arrow(false);
    popover.set_parent(anchor);
    // Install the model after attaching so its tracker inherits application
    // actions from the window and this anchor's sidebar-local action group.
    popover.set_menu_model(Some(&menu));

    // The handler uses the popover it is given; owning a clone would keep
    // the popover alive through its own signal handler once unparented.
    popover.connect_closed(move |popover| {
        let popover_for_close = popover.clone();
        // GtkModelButton activates its GAction after popping down. Keep the
        // anchor ancestry alive until that activation has resolved.
        gtk::glib::idle_add_local_once(move || popover_for_close.unparent());
    });

    let rect = gdk::Rectangle::new(x as i32, y as i32, 1, 1);
    popover.set_pointing_to(Some(&rect));
    popover.popup();
}

pub(crate) fn unique_default_name<I, S>(existing_names: I, base: &str) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let existing: HashSet<String> = existing_names
        .into_iter()
        .map(|name| name.as_ref().to_owned())
        .collect();
    let mut candidate = base.to_owned();
    let mut suffix: u32 = 2;
    while existing.contains(&candidate) {
        candidate = format!("{base} {suffix}");
        suffix = suffix
            .checked_add(1)
            .expect("suffix exceeds u32::MAX, which is impossible for any realistic library");
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_default_name_returns_base_when_unused() {
        let existing: [&str; 0] = [];
        assert_eq!(
            unique_default_name(existing, &new_playlist_default_name()),
            "untitled playlist"
        );
    }

    #[test]
    fn unique_default_name_appends_smallest_free_suffix() {
        let existing = ["untitled playlist", "untitled playlist 2"];
        assert_eq!(
            unique_default_name(existing, &new_playlist_default_name()),
            "untitled playlist 3"
        );
    }

    #[test]
    fn unique_default_name_skips_already_taken_higher_suffixes() {
        let existing = ["untitled folder 2", "untitled folder 3"];
        assert_eq!(
            unique_default_name(existing, &new_playlist_folder_default_name()),
            "untitled folder"
        );
    }

    #[test]
    fn action_labels_match_the_product_contract() {
        assert_eq!(SidebarContextAction::Playlist.label(), "New Playlist");
        assert_eq!(
            SidebarContextAction::SmartPlaylist.label(),
            "New Smart Playlist\u{2026}"
        );
        assert_eq!(
            SidebarContextAction::PlaylistFolder.label(),
            "New Playlist Folder"
        );
    }

    #[test]
    fn action_models_use_registered_application_actions_when_shortcuts_exist() {
        assert_eq!(
            SidebarContextAction::Playlist.detailed_action(),
            "app.new-playlist"
        );
        assert_eq!(
            SidebarContextAction::SmartPlaylist.detailed_action(),
            "app.new-smart-playlist"
        );
        assert_eq!(
            SidebarContextAction::PlaylistFolder.detailed_action(),
            "sidebar-context.new-playlist-folder"
        );
    }
}
