// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Fase 8: listas de streaming (YouTube Music, Spotify, Apple Music).
//!
//! "Lista de streaming…": el usuario pega el enlace de una lista pública o
//! compartida; `lista-streaming` (la herramienta en Python, que hace la parte
//! de red) la compara con la biblioteca y, si se pide, baja lo que falta a
//! "Canciones nuevas". Sustain crea o actualiza una lista normal con las
//! canciones que ya están, en el orden del servicio, y recuerda el enlace en
//! `<config>/listas-streaming.json` para "Actualizar listas de
//! streaming".

use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;
use sustain_app_runtime::{
    ApplicationCommand, NotificationCategory, NotificationSeverity, TrackId,
};
use sustain_i18n::{gettext, tr_format};

use crate::{SharedRuntime, command_controller::SharedCommandController, sidebar::PlaylistSidebar};

fn tool_path() -> PathBuf {
    std::env::var_os("SUSTAIN300E_STREAMING_HELPER")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(format!(
                "/usr/lib/{}/lista-streaming",
                sustain_domain::identity::XDG_NAME
            ))
        })
}

/// Una lista vinculada a un servicio.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct LinkedPlaylist {
    #[serde(rename = "nombre")]
    pub(crate) name: String,
    pub(crate) url: String,
    #[serde(rename = "descargar", default)]
    pub(crate) download: bool,
}

fn registry_path() -> PathBuf {
    sustain_domain::identity::config_dir()
        .unwrap_or_else(|| sustain_domain::identity::auxiliary_data_dir().join("config"))
        .join("listas-streaming.json")
}

/// Lee el registro (un arreglo JSON de {"nombre", "url", "descargar"}).
pub(crate) fn load_registry() -> Vec<LinkedPlaylist> {
    let Ok(text) = std::fs::read_to_string(registry_path()) else {
        return Vec::new();
    };
    parse_registry(&text)
}

fn parse_registry(text: &str) -> Vec<LinkedPlaylist> {
    serde_json::from_str(text).unwrap_or_default()
}

fn save_registry(entries: &[LinkedPlaylist]) {
    let path = registry_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(entries) {
        let _ = std::fs::write(path, text + "\n");
    }
}

/// Resultado de la herramienta (`--json`).
#[derive(serde::Deserialize)]
struct ToolOutput {
    titulo: String,
    pistas: Vec<i64>,
    total: usize,
    faltan: usize,
    descargadas: usize,
}

struct ToolResult {
    title: String,
    tracks: Vec<TrackId>,
    total: usize,
    missing: usize,
    downloaded: usize,
}

fn run_tool(url: &str, download: bool) -> Result<ToolResult, String> {
    let tool = tool_path();
    if !tool.is_file() {
        return Err(gettext("Streaming playlist helper is not installed."));
    }
    let mut command = Command::new("python3");
    command.arg(&tool).arg(url).arg("--json");
    if download {
        command.args(["--descargar", "--maximo", "100"]);
    }
    let output = command
        .output()
        .map_err(|error| format!("no pude ejecutar {}: {error}", tool.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(stderr.lines().last().unwrap_or("error").to_owned());
    }
    let parsed: ToolOutput = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("respuesta inesperada de {}: {error}", tool.display()))?;
    Ok(ToolResult {
        title: parsed.titulo,
        tracks: parsed.pistas.into_iter().filter_map(TrackId::new).collect(),
        total: parsed.total,
        missing: parsed.faltan,
        downloaded: parsed.descargadas,
    })
}

/// La ventana "Lista de streaming…".
pub(crate) fn open_streaming_dialog(
    parent: &gtk::Window,
    runtime: &SharedRuntime,
    command_controller: &SharedCommandController,
    sidebar: &PlaylistSidebar,
) {
    let window = gtk::Window::builder()
        .title(gettext("Streaming Playlist"))
        .transient_for(parent)
        .modal(true)
        .default_width(560)
        .resizable(false)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 10);
    content.set_margin_top(18);
    content.set_margin_bottom(18);
    content.set_margin_start(18);
    content.set_margin_end(18);
    let explanation = gtk::Label::new(Some(&gettext(
        "Paste the link of a public or shared playlist from YouTube Music, Spotify or Apple Music. Sustain creates (or updates) a playlist with the songs you already have, in the same order, and remembers the link.",
    )));
    explanation.set_wrap(true);
    explanation.set_xalign(0.0);
    content.append(&explanation);
    let url = gtk::Entry::builder()
        .placeholder_text("https://music.youtube.com/playlist?list=…")
        .hexpand(true)
        .build();
    content.append(&url);
    let name = gtk::Entry::builder()
        .placeholder_text(gettext("Playlist name (optional: the service's name)"))
        .build();
    content.append(&name);
    let download = gtk::CheckButton::with_label(&gettext(
        "Download missing songs from YouTube into the incoming folder (provisional quality)",
    ));
    content.append(&download);
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    actions.set_halign(gtk::Align::End);
    let cancel = gtk::Button::with_label(&gettext("Cancel"));
    let accept = gtk::Button::with_label(&gettext("Sync Playlist"));
    accept.add_css_class("suggested-action");
    actions.append(&cancel);
    actions.append(&accept);
    content.append(&actions);
    window.set_child(Some(&content));

    cancel.connect_clicked({
        let window = window.downgrade();
        move |_| {
            if let Some(window) = window.upgrade() {
                window.close();
            }
        }
    });
    accept.connect_clicked({
        let window = window.downgrade();
        let runtime = runtime.clone();
        let command_controller = command_controller.clone();
        let sidebar = sidebar.clone();
        move |_| {
            let Some(window) = window.upgrade() else {
                return;
            };
            let link = url.text().trim().to_owned();
            if link.is_empty() {
                return;
            }
            let entry = LinkedPlaylist {
                name: name.text().trim().to_owned(),
                url: link,
                download: download.is_active(),
            };
            sync_playlists(&runtime, &command_controller, &sidebar, vec![entry]);
            window.close();
        }
    });
    window.present();
}

/// Sincroniza las listas dadas (en un hilo) y luego, en el hilo principal,
/// crea o actualiza cada lista en Sustain y guarda el registro.
pub(crate) fn sync_playlists(
    runtime: &SharedRuntime,
    command_controller: &SharedCommandController,
    sidebar: &PlaylistSidebar,
    entries: Vec<LinkedPlaylist>,
) {
    if entries.is_empty() {
        runtime.borrow_mut().push_ephemeral_notification(
            NotificationCategory::Command,
            NotificationSeverity::Info,
            gettext("There are no linked streaming playlists yet."),
        );
        return;
    }
    runtime.borrow_mut().push_ephemeral_notification(
        NotificationCategory::Command,
        NotificationSeverity::Info,
        gettext("Reading the streaming playlists\u{2026}"),
    );
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for entry in entries {
            let result = run_tool(&entry.url, entry.download);
            let _ = tx.send((entry, result));
        }
    });
    let runtime = runtime.clone();
    let command_controller = command_controller.clone();
    let sidebar = sidebar.clone();
    glib::timeout_add_local(Duration::from_millis(300), move || {
        loop {
            match rx.try_recv() {
                Ok((entry, Ok(result))) => {
                    apply_result(&runtime, &command_controller, &entry, &result);
                    sidebar.refresh();
                }
                Ok((entry, Err(error))) => {
                    runtime.borrow_mut().push_ephemeral_notification(
                        NotificationCategory::Command,
                        NotificationSeverity::Error,
                        tr_format!(
                            gettext("Could not read {url}: {error}"),
                            url = entry.url,
                            error = error
                        ),
                    );
                }
                Err(mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
                Err(mpsc::TryRecvError::Disconnected) => return glib::ControlFlow::Break,
            }
        }
    });
}

fn apply_result(
    runtime: &SharedRuntime,
    command_controller: &SharedCommandController,
    entry: &LinkedPlaylist,
    result: &ToolResult,
) {
    let name = if entry.name.is_empty() {
        result.title.clone()
    } else {
        entry.name.clone()
    };
    let find = |runtime: &SharedRuntime| {
        runtime
            .borrow()
            .playlists()
            .iter()
            .find(|playlist| playlist.name == name)
            .map(|playlist| {
                (
                    playlist.id,
                    playlist
                        .entries
                        .iter()
                        .map(|e| e.track_id)
                        .collect::<Vec<_>>(),
                )
            })
    };
    if find(runtime).is_none() {
        command_controller.dispatch_succeeded(ApplicationCommand::CreatePlaylist {
            name: name.clone(),
            parent_folder_id: None,
        });
    }
    let Some((playlist_id, current)) = find(runtime) else {
        return;
    };
    if current != result.tracks {
        if !current.is_empty() {
            command_controller.dispatch_succeeded(ApplicationCommand::RemoveTracksFromPlaylist {
                playlist_id,
                track_ids: current,
            });
        }
        if !result.tracks.is_empty() {
            command_controller.dispatch_succeeded(ApplicationCommand::AddTracksToPlaylist {
                playlist_id,
                track_ids: result.tracks.clone(),
            });
        }
    }
    let mut registry = load_registry();
    let linked = LinkedPlaylist {
        name: name.clone(),
        url: entry.url.clone(),
        download: entry.download,
    };
    match registry
        .iter_mut()
        .find(|existing| existing.url == entry.url)
    {
        Some(existing) => *existing = linked,
        None => registry.push(linked),
    }
    save_registry(&registry);
    let mut text = tr_format!(
        gettext("\u{201c}{name}\u{201d}: {have} of {total} songs are in your library."),
        name = name,
        have = result.tracks.len(),
        total = result.total
    );
    if result.downloaded > 0 {
        text.push(' ');
        text.push_str(&tr_format!(
            gettext("{count} downloaded to the incoming folder."),
            count = result.downloaded
        ));
    } else if result.missing > 0 {
        text.push(' ');
        text.push_str(&tr_format!(
            gettext("{count} missing."),
            count = result.missing
        ));
    }
    runtime.borrow_mut().push_ephemeral_notification(
        NotificationCategory::Command,
        NotificationSeverity::Info,
        text,
    );
}

#[cfg(test)]
mod tests {
    use super::{LinkedPlaylist, parse_registry};

    #[test]
    fn el_registro_ida_y_vuelta() {
        let entries = vec![
            LinkedPlaylist {
                name: "¡Puro rock!".to_owned(),
                url: "https://music.apple.com/mx/playlist/x".to_owned(),
                download: true,
            },
            LinkedPlaylist {
                name: "Con \"comillas\"".to_owned(),
                url: "https://open.spotify.com/playlist/abc".to_owned(),
                download: false,
            },
        ];
        let text = serde_json::to_string_pretty(&entries).expect("json");
        assert_eq!(parse_registry(&text), entries);
        assert!(parse_registry("basura").is_empty());
    }
}
