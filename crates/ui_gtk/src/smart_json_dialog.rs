// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Importar y exportar listas inteligentes en el JSON en español
//! (`sustain_domain::smart_json`).

use gtk::gio;
use gtk::prelude::*;
use sustain_app_runtime::smart_json::{smart_playlist_to_json, smart_playlists_from_json};
use sustain_app_runtime::{
    ApplicationCommand, NotificationCategory, NotificationSeverity, SmartPlaylistId,
};
use sustain_i18n::{gettext, tr_format};

use crate::{
    SharedRuntime, command_controller::SharedCommandController, sidebar::PlaylistSidebar,
    sidebar::SidebarEditSmartPlaylistCallback,
};

fn json_filters() -> gio::ListStore {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(&gettext("JSON files")));
    filter.add_suffix("json");
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    filters
}

fn notify(runtime: &SharedRuntime, severity: NotificationSeverity, text: String) {
    runtime
        .borrow_mut()
        .push_ephemeral_notification(NotificationCategory::Command, severity, text);
}

/// "Importar lista inteligente (JSON)…".
pub(crate) fn import_dialog(
    parent: &gtk::Window,
    runtime: &SharedRuntime,
    command_controller: &SharedCommandController,
    sidebar: &PlaylistSidebar,
) {
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Import Smart Playlist"))
        .modal(true)
        .filters(&json_filters())
        .build();
    let runtime = runtime.clone();
    let command_controller = command_controller.clone();
    let sidebar = sidebar.clone();
    dialog.open(Some(parent), None::<&gio::Cancellable>, move |result| {
        let Some(path) = result.ok().and_then(|file| file.path()) else {
            return;
        };
        let parsed = std::fs::read_to_string(&path)
            .map_err(|error| error.to_string())
            .and_then(|text| smart_playlists_from_json(&text));
        match parsed {
            Ok(lists) => {
                let fallback = path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_else(|| gettext("Imported"));
                let mut created = 0;
                for (n, list) in lists.into_iter().enumerate() {
                    let name = list.name.unwrap_or_else(|| {
                        if n == 0 {
                            fallback.clone()
                        } else {
                            format!("{fallback} {}", n + 1)
                        }
                    });
                    if command_controller.dispatch_succeeded(
                        ApplicationCommand::CreateSmartPlaylist {
                            name,
                            parent_folder_id: None,
                            rules: list.rules,
                        },
                    ) {
                        created += 1;
                    }
                }
                sidebar.refresh();
                notify(
                    &runtime,
                    NotificationSeverity::Info,
                    tr_format!(
                        gettext("Imported smart playlists: {count}."),
                        count = created
                    ),
                );
            }
            Err(error) => notify(
                &runtime,
                NotificationSeverity::Error,
                tr_format!(
                    gettext("The JSON could not be imported: {error}"),
                    error = error
                ),
            ),
        }
    });
}

/// Sustain300e: acción de ventana `win.import-smart-playlist` para el menú ≡.
pub(crate) fn install_window_action(
    window: &gtk::ApplicationWindow,
    runtime: &SharedRuntime,
    command_controller: &SharedCommandController,
    sidebar: &PlaylistSidebar,
) {
    let action = gio::SimpleAction::new("import-smart-playlist", None);
    let parent = window.downgrade();
    let runtime = runtime.clone();
    let command_controller = command_controller.clone();
    let sidebar = sidebar.clone();
    action.connect_activate(move |_, _| {
        if let Some(window) = parent.upgrade() {
            import_dialog(window.upcast_ref(), &runtime, &command_controller, &sidebar);
        }
    });
    window.add_action(&action);
}

/// El callback de "Exportar reglas…" de cada lista inteligente.
pub(crate) fn export_callback(
    parent: &gtk::Window,
    runtime: &SharedRuntime,
) -> SidebarEditSmartPlaylistCallback {
    let parent = parent.downgrade();
    let runtime = runtime.clone();
    std::rc::Rc::new(move |smart_playlist_id: SmartPlaylistId| {
        let Some(parent) = parent.upgrade() else {
            return;
        };
        let Some((name, text)) = runtime
            .borrow()
            .smart_playlists()
            .iter()
            .find(|playlist| playlist.id == smart_playlist_id)
            .map(|playlist| {
                (
                    playlist.name.clone(),
                    smart_playlist_to_json(&playlist.name, &playlist.rules),
                )
            })
        else {
            return;
        };
        let dialog = gtk::FileDialog::builder()
            .title(gettext("Export Smart Playlist"))
            .modal(true)
            .initial_name(format!("{name}.json"))
            .filters(&json_filters())
            .build();
        let runtime = runtime.clone();
        dialog.save(Some(&parent), None::<&gio::Cancellable>, move |result| {
            let Some(path) = result.ok().and_then(|file| file.path()) else {
                return;
            };
            match std::fs::write(&path, text.clone() + "\n") {
                Ok(()) => notify(
                    &runtime,
                    NotificationSeverity::Info,
                    tr_format!(
                        gettext("Smart playlist exported to {path}."),
                        path = path.display().to_string()
                    ),
                ),
                Err(error) => notify(&runtime, NotificationSeverity::Error, error.to_string()),
            }
        });
    })
}
