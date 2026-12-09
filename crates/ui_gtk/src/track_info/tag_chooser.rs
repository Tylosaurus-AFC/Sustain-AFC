// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! "Buscar etiquetas en internet…": busca la canción en MusicBrainz y muestra
//! varias opciones (título, artista, álbum, año, pista) para que el usuario
//! elija; nada se aplica sin elegir. La opción elegida se guarda con la
//! edición normal de etiquetas (con "no tocar archivos", solo en la base).

use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;
use sustain_app_runtime::{ApplicationCommand, FieldChange, MetadataChange, Track};
use sustain_i18n::{gettext, tr_format};
use sustain_metadata_remote::{
    HttpClient, HttpClientConfig, MusicBrainzClient, RecordingSearchTerms,
};

use crate::command_controller::SharedCommandController;

const MAX_OPTIONS: usize = 10;

/// Una opción para la canción.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TagOption {
    pub(super) title: Option<String>,
    pub(super) artist: Option<String>,
    pub(super) album: Option<String>,
    pub(super) year: Option<i32>,
    pub(super) track_number: Option<u32>,
    pub(super) track_total: Option<u32>,
    pub(super) disc_number: Option<u32>,
    pub(super) score: u8,
}

impl TagOption {
    fn label(&self) -> String {
        let mut parts = vec![format!(
            "{} \u{2014} {}",
            self.artist.as_deref().unwrap_or("?"),
            self.title.as_deref().unwrap_or("?")
        )];
        if let Some(album) = &self.album {
            parts.push(album.clone());
        }
        if let Some(year) = self.year {
            parts.push(year.to_string());
        }
        if let Some(number) = self.track_number {
            parts.push(match self.track_total {
                Some(total) => {
                    tr_format!(gettext("track {n} of {total}"), n = number, total = total)
                }
                None => tr_format!(gettext("track {n}"), n = number),
            });
        }
        parts.join("  \u{b7}  ")
    }

    fn change(&self) -> MetadataChange {
        let set = |value: &Option<String>| match value {
            Some(text) if !text.is_empty() => FieldChange::Set(text.clone()),
            _ => FieldChange::Unchanged,
        };
        MetadataChange {
            title: set(&self.title),
            artist: set(&self.artist),
            album: set(&self.album),
            year: self.year.map_or(FieldChange::Unchanged, FieldChange::Set),
            track_number: self
                .track_number
                .map_or(FieldChange::Unchanged, FieldChange::Set),
            track_total: self
                .track_total
                .map_or(FieldChange::Unchanged, FieldChange::Set),
            disc_number: self
                .disc_number
                .map_or(FieldChange::Unchanged, FieldChange::Set),
            ..MetadataChange::default()
        }
    }
}

/// Las opciones de MusicBrainz: cada grabación encontrada, una por cada
/// lanzamiento en que aparece (álbum, sencillo, recopilación), sin repetir.
pub(super) fn options_from_matches(
    matches: &[sustain_metadata_remote::RecordingMatch],
) -> Vec<TagOption> {
    let mut options: Vec<TagOption> = Vec::new();
    for hit in matches {
        let base = TagOption {
            title: hit.title.clone(),
            artist: hit.artist.clone(),
            album: None,
            year: hit.first_release_year,
            track_number: None,
            track_total: None,
            disc_number: None,
            score: hit.score,
        };
        if hit.releases.is_empty() {
            options.push(base);
            continue;
        }
        for release in hit.releases.iter().take(4) {
            let option = TagOption {
                album: release.title.clone(),
                year: release.year.or(hit.first_release_year),
                track_number: release.track_number,
                track_total: release.track_total,
                disc_number: release.disc_number,
                ..base.clone()
            };
            if !options.iter().any(|existing| {
                existing.title == option.title
                    && existing.artist == option.artist
                    && existing.album == option.album
                    && existing.year == option.year
            }) {
                options.push(option);
            }
        }
    }
    options.truncate(MAX_OPTIONS);
    options
}

pub(super) fn tag_search_button(
    parent: &gtk::Window,
    command_controller: &SharedCommandController,
    current: Rc<dyn Fn() -> Track>,
) -> gtk::Button {
    let button = gtk::Button::with_label(&gettext("Search Tags Online\u{2026}"));
    button.set_halign(gtk::Align::Start);
    button.set_tooltip_text(Some(&gettext(
        "Look this song up on MusicBrainz and choose among several options.",
    )));
    let parent = parent.downgrade();
    let command_controller = command_controller.clone();
    button.connect_clicked(move |button| {
        let Some(parent) = parent.upgrade() else {
            return;
        };
        let track = current();
        let terms = RecordingSearchTerms {
            artist: track.metadata.artist.clone(),
            title: track.metadata.title.clone(),
            album: track.metadata.album.clone(),
            duration_ms: track
                .metadata
                .duration
                .and_then(|duration| u64::try_from(duration.as_millis()).ok()),
        };
        button.set_sensitive(false);
        button.set_label(&gettext("Searching\u{2026}"));
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let http = Arc::new(HttpClient::new(HttpClientConfig {
                user_agent: format!(
                    "Sustain300e/{} ( https://github.com/Tylosaurus-AFC/Sustain-AFC )",
                    env!("CARGO_PKG_VERSION")
                ),
            }));
            let client = MusicBrainzClient::new(http);
            // MusicBrainz admite una petición por segundo: si pide esperar,
            // se espera lo que dice y se reintenta (hasta 5 veces).
            let mut result = client.search_recordings(&terms);
            for _ in 0..5 {
                match &result {
                    Err(sustain_metadata_remote::RemoteError::RateLimited { cool_down }) => {
                        std::thread::sleep(*cool_down + Duration::from_millis(200));
                        result = client.search_recordings(&terms);
                    }
                    _ => break,
                }
            }
            let result = result
                .map(|matches| options_from_matches(&matches))
                .map_err(|error| error.to_string());
            let _ = tx.send(result);
        });
        let button = button.downgrade();
        let command_controller = command_controller.clone();
        let track_id = track.id;
        glib::timeout_add_local(Duration::from_millis(200), move || match rx.try_recv() {
            Ok(result) => {
                if let Some(button) = button.upgrade() {
                    button.set_sensitive(true);
                    button.set_label(&gettext("Search Tags Online\u{2026}"));
                }
                show_options(&parent, &command_controller, track_id, result);
                glib::ControlFlow::Break
            }
            Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
        });
    });
    button
}

fn show_options(
    parent: &gtk::Window,
    command_controller: &SharedCommandController,
    track_id: sustain_app_runtime::TrackId,
    result: Result<Vec<TagOption>, String>,
) {
    let window = gtk::Window::builder()
        .title(gettext("Choose Tags"))
        .transient_for(parent)
        .modal(true)
        .default_width(620)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 10);
    content.set_margin_top(18);
    content.set_margin_bottom(18);
    content.set_margin_start(18);
    content.set_margin_end(18);
    let options = match result {
        Ok(options) if !options.is_empty() => options,
        Ok(_) => {
            content.append(&gtk::Label::new(Some(&gettext(
                "MusicBrainz found nothing for this song.",
            ))));
            Vec::new()
        }
        Err(error) => {
            content.append(&gtk::Label::new(Some(&tr_format!(
                gettext("Could not search MusicBrainz: {error}"),
                error = error
            ))));
            Vec::new()
        }
    };
    let mut group: Option<gtk::CheckButton> = None;
    let radios: Vec<gtk::CheckButton> = options
        .iter()
        .map(|option| {
            let radio = gtk::CheckButton::with_label(&option.label());
            if let Some(first) = &group {
                radio.set_group(Some(first));
            } else {
                radio.set_active(true);
                group = Some(radio.clone());
            }
            radio.set_margin_top(4);
            radio.set_margin_bottom(4);
            content.append(&radio);
            radio
        })
        .collect();
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    actions.set_halign(gtk::Align::End);
    actions.set_margin_top(8);
    let cancel = gtk::Button::with_label(&gettext("Cancel"));
    actions.append(&cancel);
    let apply = gtk::Button::with_label(&gettext("Use These Tags"));
    apply.add_css_class("suggested-action");
    apply.set_sensitive(!options.is_empty());
    actions.append(&apply);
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
    apply.connect_clicked({
        let window = window.downgrade();
        let command_controller = command_controller.clone();
        move |_| {
            if let Some(index) = radios.iter().position(gtk::CheckButton::is_active) {
                command_controller.dispatch_succeeded(ApplicationCommand::UpdateMetadata {
                    track_id,
                    change: Box::new(options[index].change()),
                });
            }
            if let Some(window) = window.upgrade() {
                window.close();
            }
        }
    });
    window.present();
}

#[cfg(test)]
mod tests {
    use super::options_from_matches;
    use sustain_metadata_remote::{RecordingMatch, RecordingRelease};

    fn release(title: &str, year: i32, n: u32) -> RecordingRelease {
        RecordingRelease {
            release_mbid: format!("r-{title}"),
            release_group_mbid: None,
            title: Some(title.to_owned()),
            year: Some(year),
            track_number: Some(n),
            track_total: Some(12),
            disc_number: Some(1),
        }
    }

    #[test]
    fn una_opcion_por_lanzamiento_sin_repetir() {
        let hit = RecordingMatch {
            recording_mbid: "x".to_owned(),
            title: Some("Horizonte Imaginario".to_owned()),
            artist: Some("Banda Sintética".to_owned()),
            duration_ms: Some(300_000),
            score: 100,
            first_release_year: Some(2006),
            genres: Vec::new(),
            releases: vec![
                release("Álbum Original", 2006, 4),
                release("Álbum Original", 2006, 4),
                release("Concierto de Prueba", 2011, 2),
            ],
            primary_artist_mbid: None,
        };
        let options = options_from_matches(&[hit]);
        assert_eq!(options.len(), 2);
        assert_eq!(options[1].album.as_deref(), Some("Concierto de Prueba"));
        assert_eq!(options[1].year, Some(2011));
    }
}
