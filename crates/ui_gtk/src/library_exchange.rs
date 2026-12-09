// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: acciones de intercambio; los archivos se procesan fuera de GTK.

use crate::{SharedRuntime, sidebar::PlaylistSidebar};
use gtk::{gio, glib, prelude::*};
use std::{cell::RefCell, rc::Rc};
use sustain_app_runtime::library_exchange::{self as exchange, ExchangePlaylist};
use sustain_app_runtime::{
    NotificationCategory, NotificationSeverity, PlaylistItem, runtime_error_text,
};
use sustain_i18n::{gettext, tr_format};

type ExportCallback = Rc<dyn Fn(PlaylistItem)>;
thread_local! {
    pub(crate) static EXPORT_PLAYLIST: RefCell<Option<ExportCallback>> = RefCell::new(None);
}

fn notify(runtime: &SharedRuntime, result: Result<String, String>) {
    let (severity, message) = match result {
        Ok(message) => (NotificationSeverity::Info, message),
        Err(error) => (
            NotificationSeverity::Error,
            tr_format!(gettext("Library exchange failed: {error}"), error = error),
        ),
    };
    runtime.borrow_mut().push_ephemeral_notification(
        NotificationCategory::Command,
        severity,
        message,
    );
}

pub(crate) fn install(
    app: &gtk::Application,
    parent: &gtk::ApplicationWindow,
    runtime: &SharedRuntime,
    sidebar: &PlaylistSidebar,
) {
    for (name, exporting) in [("export-library", true), ("import-playlist", false)] {
        let action = gio::SimpleAction::new(name, None);
        let parent = parent.downgrade();
        let runtime = runtime.clone();
        let sidebar = sidebar.clone();
        action.connect_activate(move |_, _| {
            if let Some(parent) = parent.upgrade() {
                if exporting {
                    export_dialog(parent.upcast_ref(), &runtime, None);
                } else {
                    import_dialog(parent.upcast_ref(), &runtime, &sidebar);
                }
            }
        });
        app.add_action(&action);
    }
    let parent = parent.downgrade();
    let runtime = runtime.clone();
    EXPORT_PLAYLIST.with(|slot| {
        slot.replace(Some(Rc::new(move |item| {
            if let Some(parent) = parent.upgrade() {
                export_dialog(parent.upcast_ref(), &runtime, Some(item));
            }
        })))
    });
}

fn export_dialog(parent: &gtk::Window, runtime: &SharedRuntime, item: Option<PlaylistItem>) {
    if item.is_none() {
        export_with_format(parent, runtime, item, true);
        return;
    }
    let dialog = gtk::AlertDialog::builder()
        .modal(true)
        .message(gettext("Export Playlist"))
        .buttons([gettext("Cancel"), "M3U8".into(), "iTunes XML".into()])
        .cancel_button(0)
        .default_button(1)
        .build();
    let weak = parent.downgrade();
    let runtime = runtime.clone();
    dialog.choose(Some(parent), None::<&gio::Cancellable>, move |result| {
        if let (Ok(choice @ (1 | 2)), Some(parent)) = (result, weak.upgrade()) {
            export_with_format(&parent, &runtime, item, choice == 2);
        }
    });
}

fn export_with_format(
    parent: &gtk::Window,
    runtime: &SharedRuntime,
    item: Option<PlaylistItem>,
    xml: bool,
) {
    let (tracks, lists, root, name) = {
        let r = runtime.borrow();
        let Some(root) = r
            .settings()
            .library_path()
            .map(std::path::Path::to_path_buf)
        else {
            drop(r);
            notify(
                runtime,
                Err(gettext("Choose a library folder in Preferences first.")),
            );
            return;
        };
        if let Some(item) = item {
            let Some(ids) = r.playlist_item_track_ids(item) else {
                return;
            };
            let name = match item {
                PlaylistItem::Playlist(id) => r
                    .playlists()
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.name.clone()),
                PlaylistItem::SmartPlaylist(id) => r
                    .smart_playlists()
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.name.clone()),
                PlaylistItem::Folder(_) => None,
            }
            .unwrap_or_else(|| gettext("Playlist"));
            let tracks = ids
                .iter()
                .filter_map(|id| r.library_tracks().iter().find(|t| t.id == *id).cloned())
                .collect::<Vec<_>>();
            (
                tracks,
                vec![ExchangePlaylist {
                    name: name.clone(),
                    tracks: ids,
                }],
                root,
                format!(
                    "{}.{}",
                    name.replace(['/', '\\'], "_"),
                    if xml { "xml" } else { "m3u8" }
                ),
            )
        } else {
            let mut lists = r
                .playlists()
                .iter()
                .map(|p| ExchangePlaylist {
                    name: p.name.clone(),
                    tracks: p.entries.iter().map(|e| e.track_id).collect(),
                })
                .collect::<Vec<_>>();
            for p in r.smart_playlists() {
                if let Some(ids) = r.playlist_item_track_ids(PlaylistItem::SmartPlaylist(p.id)) {
                    lists.push(ExchangePlaylist {
                        name: p.name.clone(),
                        tracks: ids,
                    });
                }
            }
            (
                r.library_tracks().to_vec(),
                lists,
                root,
                "iTunes Music Library.xml".into(),
            )
        }
    };
    let dialog = gtk::FileDialog::builder()
        .title(if item.is_some() {
            gettext("Export Playlist")
        } else {
            gettext("Export Library")
        })
        .initial_name(name)
        .modal(true)
        .build();
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    if !xml {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("M3U8"));
        filter.add_suffix("m3u8");
        filters.append(&filter);
    }
    if xml {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("iTunes XML"));
        filter.add_suffix("xml");
        filters.append(&filter);
    }
    dialog.set_filters(Some(&filters));
    let runtime = runtime.clone();
    dialog.save(Some(parent), None::<&gio::Cancellable>, move |result| {
        let Some(path) = result.ok().and_then(|f| f.path()) else {
            return;
        };
        let tracks = tracks.clone();
        let lists = lists.clone();
        let root = root.clone();
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let bytes = if xml {
                exchange::itunes_xml(&tracks, &lists, &root)
            } else {
                exchange::m3u8(&tracks, &root)
            };
            let result =
                bytes.and_then(|bytes| std::fs::write(&path, bytes).map_err(|e| e.to_string()));
            let _ = tx.send_blocking(result);
        });
        let runtime = runtime.clone();
        glib::spawn_future_local(async move {
            if let Ok(result) = rx.recv().await {
                notify(&runtime, result.map(|()| gettext("Export complete.")));
            }
        });
    });
}

fn import_dialog(parent: &gtk::Window, runtime: &SharedRuntime, sidebar: &PlaylistSidebar) {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some("M3U / M3U8 / iTunes XML"));
    for suffix in ["m3u", "m3u8", "xml"] {
        filter.add_suffix(suffix);
    }
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Import Playlist"))
        .filters(&filters)
        .modal(true)
        .build();
    let runtime = runtime.clone();
    let sidebar = sidebar.clone();
    let parent = parent.downgrade();
    dialog.open(
        parent.upgrade().as_ref(),
        None::<&gio::Cancellable>,
        move |result| {
            let Some(path) = result.ok().and_then(|f| f.path()) else {
                return;
            };
            let (tracks, root) = {
                let r = runtime.borrow();
                let Some(root) = r
                    .settings()
                    .library_path()
                    .map(std::path::Path::to_path_buf)
                else {
                    drop(r);
                    notify(
                        &runtime,
                        Err(gettext("Choose a library folder in Preferences first.")),
                    );
                    return;
                };
                (r.library_tracks().to_vec(), root)
            };
            let (tx, rx) = async_channel::bounded(1);
            std::thread::spawn(move || {
                let _ = tx.send_blocking(exchange::import_playlists(&path, &tracks, &root));
            });
            let runtime = runtime.clone();
            let sidebar = sidebar.clone();
            let parent = parent.clone();
            glib::spawn_future_local(async move {
                let Ok(result) = rx.recv().await else {
                    return;
                };
                let lists = match result {
                    Ok(lists) => lists,
                    Err(error) => {
                        notify(&runtime, Err(error));
                        return;
                    }
                };
                let mut missing = Vec::new();
                let mut created = 0;
                for list in lists {
                    let saved = runtime.borrow_mut().import_exchange_playlist(&list);
                    if let Err(error) = saved {
                        notify(&runtime, Err(runtime_error_text(&error)));
                        sidebar.refresh();
                        return;
                    }
                    created += 1;
                    missing.extend(list.missing);
                }
                sidebar.refresh();
                let summary = tr_format!(
                    gettext("Imported playlists: {count}. Tracks not found: {missing}."),
                    count = created,
                    missing = missing.len()
                );
                notify(&runtime, Ok(summary.clone()));
                if !missing.is_empty()
                    && let Some(parent) = parent.upgrade()
                {
                    let dialog = gtk::Window::builder()
                        .title(gettext("Tracks Not Found"))
                        .transient_for(&parent)
                        .modal(true)
                        .default_width(600)
                        .default_height(380)
                        .build();
                    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
                    let close = gtk::Button::with_label(&gettext("Close"));
                    let weak = dialog.downgrade();
                    close.connect_clicked(move |_| {
                        if let Some(dialog) = weak.upgrade() {
                            dialog.close();
                        }
                    });
                    let view = gtk::TextView::new();
                    view.set_editable(false);
                    view.set_wrap_mode(gtk::WrapMode::WordChar);
                    view.buffer()
                        .set_text(&format!("{summary}\n\n{}", missing.join("\n")));
                    let scroll = gtk::ScrolledWindow::builder()
                        .vexpand(true)
                        .child(&view)
                        .build();
                    content.append(&scroll);
                    content.append(&close);
                    dialog.set_child(Some(&content));
                    dialog.present();
                }
            });
        },
    );
}
