// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! "Reemplazar archivo…" en la pestaña Archivo de Obtener información: el
//! usuario elige un archivo (p. ej. el FLAC que compró de un MP3 de
//! 128 kbps), ve la comparación de calidad y confirma. La canción conserva
//! reproducciones, estrellas y listas; el archivo viejo se borra.

use std::path::Path;
use std::rc::Rc;

use gtk::gio;
use gtk::prelude::*;
use sustain_app_runtime::{ApplicationCommand, Track};
use sustain_i18n::{gettext, tr_format};
use sustain_metadata::{LoftyMetadataService, MetadataService};

use crate::{command_controller::SharedCommandController, confirmation::show_confirmation_alert};

const AUDIO_EXTENSIONS: [&str; 9] = [
    "mp3", "m4a", "mp4", "aac", "flac", "wav", "aif", "aiff", "ogg",
];
const LOSSLESS: [&str; 5] = ["flac", "wav", "aif", "aiff", "alac"];

/// El botón; `current` da la canción que muestra el diálogo en ese momento.
pub(super) fn replace_file_button(
    parent: &gtk::Window,
    command_controller: &SharedCommandController,
    current: Rc<dyn Fn() -> Track>,
) -> gtk::Button {
    let button = gtk::Button::with_label(&gettext("Replace File\u{2026}"));
    button.set_halign(gtk::Align::Start);
    button.set_margin_top(12);
    button.set_tooltip_text(Some(&gettext(
        "Replace this track's file with a better one (for example a FLAC you bought). Plays, rating and playlists are kept; the old file is deleted.",
    )));
    // Débil: el botón vive dentro de esa misma ventana.
    let parent = parent.downgrade();
    let command_controller = command_controller.clone();
    button.connect_clicked(move |_| {
        if let Some(parent) = parent.upgrade() {
            choose_file(&parent, &command_controller, current());
        }
    });
    button
}

fn choose_file(parent: &gtk::Window, command_controller: &SharedCommandController, track: Track) {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(&gettext("Audio files")));
    for extension in AUDIO_EXTENSIONS {
        filter.add_suffix(extension);
    }
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Choose the New File"))
        .accept_label(gettext("Choose"))
        .modal(true)
        .filters(&filters)
        .default_filter(&filter)
        .build();
    let parent_for_result = parent.clone();
    let command_controller = command_controller.clone();
    dialog.open(Some(parent), None::<&gio::Cancellable>, move |result| {
        let Ok(file) = result else {
            return;
        };
        let Some(path) = file.path() else {
            return;
        };
        confirm(&parent_for_result, &command_controller, &track, &path);
    });
}

fn confirm(
    parent: &gtk::Window,
    command_controller: &SharedCommandController,
    track: &Track,
    path: &Path,
) {
    let chosen = match LoftyMetadataService.read_persisted_tags(path) {
        Ok(tags) => tags.metadata,
        Err(_) => {
            show_confirmation_alert(
                parent,
                &gettext("The chosen file cannot be read"),
                &gettext(
                    "It does not look like an audio file Sustain can read. Nothing was changed.",
                ),
                &gettext("OK"),
                || {},
            );
            return;
        }
    };
    let current_extension = extension(track.location.relative_path.as_path());
    let chosen_extension = extension(path);
    let mut detail = tr_format!(
        gettext("Current: {current}\nNew: {new}"),
        current = describe(&current_extension, &track.metadata),
        new = describe(&chosen_extension, &chosen)
    );
    let mismatch = match (track.metadata.duration, chosen.duration) {
        (Some(a), Some(b)) => a.abs_diff(b).as_secs() > 5,
        _ => false,
    };
    if mismatch {
        detail.push_str("\n\n");
        detail.push_str(&gettext(
            "The lengths do not match: it may be another version, and it will not be replaced.",
        ));
    } else if is_worse(
        &current_extension,
        &track.metadata,
        &chosen_extension,
        &chosen,
    ) {
        detail.push_str("\n\n");
        detail.push_str(&gettext("Warning: the new file looks like lower quality."));
    }
    detail.push_str("\n\n");
    detail.push_str(&gettext(
        "Plays, rating, dates and playlists are kept. The old file is deleted.",
    ));
    let title = track
        .metadata
        .title
        .clone()
        .unwrap_or_else(|| gettext("Untitled"));
    let command_controller = command_controller.clone();
    let track_id = track.id;
    let path = path.to_path_buf();
    show_confirmation_alert(
        parent,
        &tr_format!(
            gettext("Replace the file of \u{201c}{title}\u{201d}?"),
            title = title
        ),
        &detail,
        &gettext("Replace"),
        move || {
            command_controller.dispatch_succeeded(ApplicationCommand::ReplaceTrackAudioFromFile {
                track_id,
                path,
            });
        },
    );
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

fn describe(extension: &str, metadata: &sustain_app_runtime::TrackMetadata) -> String {
    let mut parts = vec![extension.to_ascii_uppercase()];
    if let Some(kbps) = metadata.bitrate_kbps {
        parts.push(format!("{kbps} kbps"));
    }
    if let Some(hz) = metadata.sample_rate_hz {
        let mut rate = format!("{:.1} kHz", f64::from(hz) / 1000.0);
        if let Some(bits) = metadata.bit_depth {
            rate.push_str(&format!(" / {bits} bits"));
        }
        parts.push(rate);
    }
    if let Some(duration) = metadata.duration {
        let seconds = duration.as_secs();
        parts.push(format!("{}:{:02}", seconds / 60, seconds % 60));
    }
    parts.join(" · ")
}

/// Sin pérdida gana a con pérdida; entre iguales, más kbps.
fn is_worse(
    current_extension: &str,
    current: &sustain_app_runtime::TrackMetadata,
    chosen_extension: &str,
    chosen: &sustain_app_runtime::TrackMetadata,
) -> bool {
    let lossless = |extension: &str, metadata: &sustain_app_runtime::TrackMetadata| {
        LOSSLESS.contains(&extension)
            || metadata.bit_depth.is_some_and(|bits| bits > 16)
            || (extension == "m4a" && metadata.bitrate_kbps.is_some_and(|kbps| kbps > 500))
    };
    let (was, will) = (
        lossless(current_extension, current),
        lossless(chosen_extension, chosen),
    );
    if was != will {
        return was;
    }
    chosen.bitrate_kbps.unwrap_or(0) < current.bitrate_kbps.unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::is_worse;
    use sustain_app_runtime::TrackMetadata;

    fn meta(kbps: u32) -> TrackMetadata {
        TrackMetadata {
            bitrate_kbps: Some(kbps),
            ..TrackMetadata::default()
        }
    }

    #[test]
    fn flac_mejora_a_un_mp3_de_128() {
        assert!(!is_worse("mp3", &meta(128), "flac", &meta(900)));
        assert!(is_worse("flac", &meta(900), "mp3", &meta(320)));
        assert!(is_worse("mp3", &meta(320), "mp3", &meta(128)));
        assert!(!is_worse("mp3", &meta(128), "m4a", &meta(256)));
    }
}
