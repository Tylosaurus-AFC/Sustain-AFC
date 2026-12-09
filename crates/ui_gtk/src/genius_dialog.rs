//! Sustain300e: Genius desde cualquier canción (menú contextual → "Iniciar Genius").
//!
//! El motor (`sustain-genius`, configuración "v2.1") decide sin Internet con los datos locales que prepara
//! `herramientas-ipod/genius_datos.py` en `<datos>/genius-datos.json`; no consulta Last.fm en tiempo real.
//! La ventana muestra la lista, la reproduce, la actualiza (otra tirada, como en el iPod), cambia la cantidad
//! y la guarda como lista normal, que se sincroniza con el iPod como cualquier otra.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;
use sustain_app_runtime::{
    ApplicationCommand, PlaybackCommand, PlaybackQueueRequest, PlaybackQueueSource, TrackId,
};
use sustain_genius::Motor;
use sustain_i18n::{gettext, tr_format};

use crate::{SharedRuntime, command_controller::SharedCommandController};

const SIZES: [usize; 4] = [25, 50, 75, 100];

static MOTOR: Mutex<Option<Result<Arc<Motor>, String>>> = Mutex::new(None);

/// Sustain300e: descarta el motor cargado para recargarlo tras regenerar `genius-datos.json`.
pub(crate) fn invalidate_cache() {
    let mut guard = MOTOR.lock().unwrap_or_else(|poison| poison.into_inner());
    *guard = None;
}

pub(crate) fn data_path() -> PathBuf {
    if let Some(path) = std::env::var_os("SUSTAIN300E_GENIUS_DATOS") {
        return PathBuf::from(path);
    }
    sustain_domain::identity::auxiliary_data_dir().join("genius-datos.json")
}

/// Carga el motor una sola vez, en otro hilo (el JSON pesa ~25 MB), y llama a `ready` en el hilo de GTK.
pub(crate) fn with_motor(ready: impl FnOnce(Result<Arc<Motor>, String>) + 'static) {
    let cached = {
        let guard = MOTOR.lock().unwrap_or_else(|poison| poison.into_inner());
        guard.clone()
    };
    if let Some(motor) = cached {
        ready(motor);
        return;
    }
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let path = data_path();
        let result = Motor::cargar(&path)
            .map(Arc::new)
            .map_err(|error| format!("{}: {error}", path.display()));
        let _ = sender.send(result);
    });
    let mut ready = Some(ready);
    glib::timeout_add_local(Duration::from_millis(100), move || {
        match receiver.try_recv() {
            Ok(result) => {
                let result = {
                    let mut guard = MOTOR.lock().unwrap_or_else(|poison| poison.into_inner());
                    guard.get_or_insert(result).clone()
                };
                if let Some(ready) = ready.take() {
                    ready(result);
                }
                glib::ControlFlow::Break
            }
            Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
        }
    });
}

struct Row {
    id: TrackId,
    title: String,
    artist: String,
}

// Sustain300e: aceptar exclusivamente el identificador MPRIS de la pista local actual.
fn current_seed(
    current: Option<sustain_app_runtime::PlayableId>,
    requested: &str,
) -> Option<TrackId> {
    match current {
        Some(sustain_app_runtime::PlayableId::Library(id))
            if sustain_desktop::track_object_path(sustain_app_runtime::PlayableId::Library(id))
                .as_str()
                == requested =>
        {
            Some(id)
        }
        _ => None,
    }
}

fn describe(runtime: &SharedRuntime, ids: &[i64]) -> Vec<Row> {
    let runtime = runtime.borrow();
    let tracks = runtime.library_tracks();
    ids.iter()
        .filter_map(|&id| {
            let track = tracks
                .iter()
                .find(|track| track.id.get() == id && !track.location.is_missing())?;
            if runtime.song_options(track.id).is_ok_and(|o| o.audiobook) {
                return None;
            }
            Some(Row {
                id: track.id,
                title: track.metadata.title.clone().unwrap_or_default(),
                artist: track.metadata.artist.clone().unwrap_or_default(),
            })
        })
        .collect()
}

// Sustain300e: disponibilidad equivale a poder reproducir/guardar la lista inicial.
fn can_start(runtime: &SharedRuntime, motor: &Motor, seed: TrackId) -> bool {
    !describe(runtime, &[seed.get()]).is_empty()
        && motor.contiene(seed.get())
        && describe(runtime, &motor.lista_variante(seed.get(), SIZES[0], 0)).len() > 1
}

// Sustain300e: el Notch usa los mismos filtros y la misma ventana que el menú.
pub(crate) fn request_current(
    parent: &gtk::Window,
    runtime: &SharedRuntime,
    controller: &SharedCommandController,
    requested: String,
    start: bool,
    reply: sustain_desktop::GeniusReply,
) {
    let parent = parent.clone();
    let runtime = runtime.clone();
    let controller = controller.clone();
    with_motor(move |result| {
        if reply.is_closed() {
            return;
        }
        // Validar después de cargar: la canción pudo cambiar durante la lectura.
        let seed = runtime
            .borrow()
            .now_playing()
            .item
            .as_ref()
            .map(|item| item.playable());
        let seed = current_seed(seed, &requested);
        let available = seed.zip(result.ok()).is_some_and(|(seed, motor)| {
            if !can_start(&runtime, &motor, seed) || reply.is_closed() {
                return false;
            }
            if start {
                open_genius_dialog(&parent, &runtime, &controller, seed);
            }
            true
        });
        reply.send(available);
    });
}

pub(crate) fn open_genius_dialog(
    parent: &gtk::Window,
    runtime: &SharedRuntime,
    command_controller: &SharedCommandController,
    seed: TrackId,
) {
    let seed_row = describe(runtime, &[seed.get()]).pop();
    if seed_row.is_none() {
        return;
    }
    let seed_title = seed_row
        .as_ref()
        .map(|row| row.title.clone())
        .unwrap_or_default();
    let window = gtk::Window::builder()
        .title(tr_format!(
            gettext("Genius: {title}"),
            title = seed_title.clone()
        ))
        .transient_for(parent)
        .modal(true)
        .default_width(520)
        .default_height(600)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 10);
    content.set_margin_top(18);
    content.set_margin_bottom(18);
    content.set_margin_start(18);
    content.set_margin_end(18);
    let heading = gtk::Label::new(Some(&match &seed_row {
        Some(row) => tr_format!(
            gettext("Songs that go great with \u{201c}{title}\u{201d} by {artist}"),
            title = row.title.clone(),
            artist = row.artist.clone()
        ),
        None => gettext("Genius"),
    }));
    heading.set_wrap(true);
    heading.set_xalign(0.0);
    heading.add_css_class("heading");
    content.append(&heading);
    let status = gtk::Label::new(Some(&gettext("Loading Genius data…")));
    status.set_xalign(0.0);
    status.add_css_class("dim-label");
    status.set_wrap(true);
    content.append(&status);
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.add_css_class("boxed-list");
    let scroller = gtk::ScrolledWindow::builder()
        .child(&list)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    content.append(&scroller);

    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let size_labels: Vec<String> = SIZES
        .iter()
        .map(|n| tr_format!(gettext("{count} songs"), count = n.to_string()))
        .collect();
    let size_refs: Vec<&str> = size_labels.iter().map(String::as_str).collect();
    let size = gtk::DropDown::from_strings(&size_refs);
    size.set_tooltip_text(Some(&gettext("Number of songs")));
    let refresh = gtk::Button::with_label(&gettext("Refresh"));
    let save = gtk::Button::with_label(&gettext("Save Playlist"));
    let play = gtk::Button::with_label(&gettext("Play Genius List"));
    play.add_css_class("suggested-action");
    let close = gtk::Button::with_label(&gettext("Close"));
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    actions.append(&size);
    actions.append(&refresh);
    actions.append(&spacer);
    actions.append(&close);
    actions.append(&save);
    actions.append(&play);
    content.append(&actions);
    window.set_child(Some(&content));
    for button in [&refresh, &save, &play] {
        button.set_sensitive(false);
    }
    size.set_sensitive(false);

    let current: Rc<std::cell::RefCell<Vec<TrackId>>> = Rc::default();
    let variant = Rc::new(Cell::new(0u64));
    let motor: Rc<std::cell::RefCell<Option<Arc<Motor>>>> = Rc::default();

    let regenerate = {
        let runtime = runtime.clone();
        let list = list.clone();
        let status = status.clone();
        let current = current.clone();
        let variant = variant.clone();
        let motor = motor.clone();
        let size = size.clone();
        let buttons = [refresh.clone(), save.clone(), play.clone()];
        Rc::new(move || {
            let Some(motor) = motor.borrow().clone() else {
                return;
            };
            let wanted = SIZES[(size.selected() as usize).min(SIZES.len() - 1)];
            let ids = motor.lista_variante(seed.get(), wanted, variant.get());
            let rows = describe(&runtime, &ids);
            while let Some(child) = list.first_child() {
                list.remove(&child);
            }
            for (position, row) in rows.iter().enumerate() {
                let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
                line.set_margin_top(4);
                line.set_margin_bottom(4);
                line.set_margin_start(8);
                line.set_margin_end(8);
                let number = gtk::Label::new(Some(&(position + 1).to_string()));
                number.set_width_chars(3);
                number.set_xalign(1.0);
                number.add_css_class("dim-label");
                let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
                let title = gtk::Label::new(Some(&row.title));
                title.set_xalign(0.0);
                title.set_ellipsize(gtk::pango::EllipsizeMode::End);
                let artist = gtk::Label::new(Some(&row.artist));
                artist.set_xalign(0.0);
                artist.set_ellipsize(gtk::pango::EllipsizeMode::End);
                artist.add_css_class("dim-label");
                text.append(&title);
                text.append(&artist);
                line.append(&number);
                line.append(&text);
                list.append(&line);
            }
            *current.borrow_mut() = rows.iter().map(|row| row.id).collect();
            let found = rows.len();
            status.set_text(&if found < wanted {
                tr_format!(
                    gettext("{count} songs (there are not enough similar songs in your library for more)."),
                    count = found.to_string()
                )
            } else {
                tr_format!(gettext("{count} songs, without Internet."), count = found.to_string())
            });
            for button in &buttons {
                button.set_sensitive(found > 1);
            }
        })
    };

    with_motor({
        let motor = motor.clone();
        let status = status.clone();
        let regenerate = regenerate.clone();
        let size = size.clone();
        move |result| {
            match result {
            Ok(loaded) if loaded.contiene(seed.get()) => {
                *motor.borrow_mut() = Some(loaded);
                size.set_sensitive(true);
                regenerate();
            }
            Ok(_) => status.set_text(&gettext(
                "This song has no Genius data yet. Update them with herramientas-ipod/genius_datos.py (new songs enter on the next update).",
            )),
            Err(error) => status.set_text(&tr_format!(
                gettext("Genius is not available: {error}"),
                error = error
            )),
        }
        }
    });

    size.connect_selected_notify({
        let regenerate = regenerate.clone();
        move |_| regenerate()
    });
    refresh.connect_clicked({
        let regenerate = regenerate.clone();
        let variant = variant.clone();
        move |_| {
            variant.set(variant.get() + 1);
            regenerate();
        }
    });
    play.connect_clicked({
        let command_controller = command_controller.clone();
        let current = current.clone();
        let window = window.downgrade();
        move |_| {
            let ordered_track_ids = current.borrow().clone();
            let Some(&track_id) = ordered_track_ids.first() else {
                return;
            };
            crate::albums::ensure_shuffle_disabled(&command_controller);
            command_controller.dispatch_succeeded(ApplicationCommand::Playback(
                PlaybackCommand::PlayTrack {
                    track_id,
                    queue: PlaybackQueueRequest {
                        source: PlaybackQueueSource::Library,
                        ordered_track_ids,
                    },
                },
            ));
            if let Some(window) = window.upgrade() {
                window.close();
            }
        }
    });
    save.connect_clicked({
        let runtime = runtime.clone();
        let command_controller = command_controller.clone();
        let current = current.clone();
        let status = status.clone();
        move |_| {
            let tracks = current.borrow().clone();
            let name = unique_name(&runtime, &tr_format!(gettext("Genius: {title}"), title = seed_title.clone()));
            command_controller.dispatch_succeeded(ApplicationCommand::CreatePlaylist {
                name: name.clone(),
                parent_folder_id: None,
            });
            let created = runtime.borrow().playlists().iter().find(|p| p.name == name).map(|p| p.id);
            if let Some(playlist_id) = created {
                command_controller.dispatch_succeeded(ApplicationCommand::AddTracksToPlaylist {
                    playlist_id,
                    track_ids: tracks,
                });
                status.set_text(&tr_format!(
                    gettext("Saved as \u{201c}{name}\u{201d}; it syncs to the iPod like any other playlist."),
                    name = name
                ));
            }
        }
    });
    close.connect_clicked({
        let window = window.downgrade();
        move |_| {
            if let Some(window) = window.upgrade() {
                window.close();
            }
        }
    });
    window.present();
}

fn unique_name(runtime: &SharedRuntime, base: &str) -> String {
    let runtime = runtime.borrow();
    let taken = |name: &str| runtime.playlists().iter().any(|p| p.name == name);
    if !taken(base) {
        return base.to_owned();
    }
    (2..10_000)
        .map(|n| format!("{base} ({n})"))
        .find(|name| !taken(name))
        .unwrap_or_else(|| base.to_owned())
}

/// Sustain300e: ventana "Cambiar nombre" de un dispositivo.
pub(crate) fn rename_device_callback(
    parent: &gtk::Window,
    command_controller: &SharedCommandController,
) -> Rc<dyn Fn(sustain_app_runtime::ConnectedDevice)> {
    let parent = parent.clone();
    let command_controller = command_controller.clone();
    Rc::new(move |device| {
        let window = gtk::Window::builder()
            .title(gettext("Rename Device"))
            .transient_for(&parent)
            .modal(true)
            .default_width(380)
            .resizable(false)
            .build();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 10);
        content.set_margin_top(18);
        content.set_margin_bottom(18);
        content.set_margin_start(18);
        content.set_margin_end(18);
        let note = gtk::Label::new(Some(&gettext(
            "The iPod shows the new name after the next sync.",
        )));
        note.set_wrap(true);
        note.set_xalign(0.0);
        let entry = gtk::Entry::builder()
            .text(device.label.as_str())
            .activates_default(true)
            .build();
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        actions.set_halign(gtk::Align::End);
        let cancel = gtk::Button::with_label(&gettext("Cancel"));
        let accept = gtk::Button::with_label(&gettext("Rename"));
        accept.add_css_class("suggested-action");
        actions.append(&cancel);
        actions.append(&accept);
        content.append(&entry);
        content.append(&note);
        content.append(&actions);
        window.set_child(Some(&content));
        window.set_default_widget(Some(&accept));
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
            let command_controller = command_controller.clone();
            let device_id = device.id.clone();
            move |_| {
                let label = entry.text().trim().to_owned();
                if !label.is_empty() {
                    command_controller.dispatch_succeeded(ApplicationCommand::RenameDevice {
                        device_id: device_id.clone(),
                        label,
                    });
                    crate::sidebar::REFRESH_DEVICES.with(|slot| {
                        if let Some(refresh) = slot.borrow().as_ref() {
                            refresh();
                        }
                    });
                }
                if let Some(window) = window.upgrade() {
                    window.close();
                }
            }
        });
        window.present();
    })
}

#[cfg(test)]
mod genius_dbus_tests {
    use super::*;
    use sustain_app_runtime::PlayableId;

    #[test]
    fn genius_rechaza_trackid_atrasado_ausente_y_streaming() {
        let id = TrackId::new(17).expect("id ficticio");
        let current = PlayableId::Library(id);
        let path = sustain_desktop::track_object_path(current);
        assert_eq!(current_seed(Some(current), path.as_str()), Some(id));
        assert_eq!(current_seed(None, path.as_str()), None);
        assert_eq!(
            current_seed(Some(PlayableId::YoutubeMusic { id: 17 }), path.as_str()),
            None
        );
        assert_eq!(
            current_seed(
                Some(PlayableId::Library(TrackId::new(18).expect("id ficticio"))),
                path.as_str()
            ),
            None
        );
        assert_eq!(
            current_seed(Some(current), "/org/mpris/MediaPlayer2/TrackList/NoTrack"),
            None
        );
    }

    #[test]
    fn genius_filtra_pistas_ausentes_y_no_presentes_en_biblioteca() {
        let runtime = crate::test_support::runtime_with_tracks(vec![crate::test_support::track(
            17,
            "Semilla ficticia",
        )]);
        assert_eq!(describe(&runtime, &[17, 18]).len(), 1);
        assert!(describe(&runtime, &[18]).is_empty());
    }

    #[test]
    fn genius_disponibilidad_exige_datos_y_dos_pistas_utilizables() {
        let pistas: Vec<_> = (17..=20)
            .map(|id| {
                format!(
                    r#"{{"id":{id},"arts":["artista{id}"],"nt":"t{id}","pa":"artista{id}",
            "n_artist":"artista{id}","alb":"album{id}","obra":{id},"vtipo":"estudio",
            "idioma":"es","genre":"rock","year":2000,"z":[0.1,0.2],
            "tagv":[["rock",1.0]],"simart":{{}},"lf_can":{{}}}}"#
                )
            })
            .collect();
        let json = format!(
            r#"{{"config":{{"nombre":"prueba","pesos":{{"acustica":0.22,
            "lf_cancion":0.25,"lf_artista":0.18,"escena":0.25,"genero":0.05,"epoca":0.05}},
            "dinamico":true,"k":32,"tope":2,"compat":0.06,"idioma":"castigo"}},
            "familias":[["rock"]],"pistas":[{}]}}"#,
            pistas.join(",")
        );
        let motor = Motor::desde_json(json.as_bytes()).expect("motor ficticio");
        let seed = TrackId::new(17).expect("id ficticio");
        let mut tracks: Vec<_> = (17..=20)
            .map(|id| crate::test_support::track(id, "Ficticia"))
            .collect();
        let runtime = crate::test_support::runtime_with_tracks(tracks.clone());
        assert!(can_start(&runtime, &motor, seed));
        assert!(!can_start(
            &runtime,
            &motor,
            TrackId::new(99).expect("id ficticio")
        ));
        for track in tracks.iter_mut().skip(1) {
            track.location = sustain_app_runtime::TrackLocation::missing(
                sustain_app_runtime::TrackRelativePath::new(format!("{}.flac", track.id.get()))
                    .expect("ruta ficticia"),
            );
        }
        let runtime = crate::test_support::runtime_with_tracks(tracks);
        assert!(!can_start(&runtime, &motor, seed));
        let runtime = crate::test_support::runtime_with_tracks(vec![
            crate::test_support::track(17, "Ficticia"),
            crate::test_support::track(18, "Audiolibro"),
        ]);
        let audiobook = TrackId::new(18).expect("id ficticio");
        let mut options = runtime
            .borrow()
            .song_options(audiobook)
            .expect("opciones ficticias");
        options.audiobook = true;
        runtime
            .borrow_mut()
            .save_song_options(audiobook, options)
            .expect("opciones ficticias");
        assert!(!can_start(&runtime, &motor, seed));
    }
}
