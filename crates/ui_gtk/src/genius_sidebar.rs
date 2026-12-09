//! Sustain300e: panel lateral derecho "Parecidas a esta" (como la barra lateral Genius de iTunes).
//!
//! Para la canción que suena muestra ~20 canciones parecidas de la biblioteca con el motor Genius v2.1 (el
//! mismo de "Iniciar Genius"), agrupadas en "Más de este artista" y "Parecidas". El cálculo corre en un hilo
//! y solo se repite cuando cambia la canción y el panel está abierto: sin trabajo en reposo. Doble clic
//! reproduce; las filas se pueden arrastrar a una lista o al iPod (misma carga que las tablas de canciones).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;
use sustain_app_runtime::{
    ApplicationCommand, NowPlayingItem, PlaybackCommand, PlaybackQueueRequest, PlaybackQueueSource,
    TrackId,
};
use sustain_genius::Motor;
use sustain_i18n::{gettext, tr_format};

use crate::artwork_loader::{ArtworkLoader, ArtworkSource};
use crate::sidebar::tracks_drag_payload;
use crate::{SharedRuntime, command_controller::SharedCommandController};

/// Cuántas parecidas se piden al motor (después se separan las del mismo artista).
const ASKED: usize = 40;
const SIMILAR_MAX: usize = 20;
const SAME_ARTIST_MAX: usize = 5;
const PANEL_WIDTH: i32 = 300;
const COVER: i32 = 40;

thread_local! {
    static PANEL: RefCell<Option<Rc<Panel>>> = const { RefCell::new(None) };
    /// Sustain300e: canción seleccionada en la tabla visible (se usa si no suena nada).
    static SELECTED: Cell<Option<TrackId>> = const { Cell::new(None) };
    /// Sustain300e: la vista actual admite el panel (solo vistas con canciones).
    static VIEW_ALLOWED: Cell<bool> = const { Cell::new(true) };
}

/// Sustain300e: vistas con canciones donde el panel puede mostrarse.
pub(crate) fn view_allows_panel(name: Option<&str>) -> bool {
    matches!(name, Some("songs" | "albums" | "playlists" | "artists"))
}

/// Sustain300e: oculta/muestra el panel según la vista, sin tocar la preferencia (el botón).
pub(crate) fn set_view_allowed(allowed: bool) {
    VIEW_ALLOWED.with(|slot| slot.set(allowed));
    let panel = PANEL.with(|slot| slot.borrow().clone());
    if let Some(panel) = panel {
        panel.toggle.set_sensitive(allowed);
        panel.root.set_visible(allowed && panel.toggle.is_active());
        if allowed {
            panel.refresh();
        }
    }
}

/// Sustain300e: la que suena manda; si no suena nada, la seleccionada.
fn pick_seed(playing: Option<TrackId>, selected: Option<TrackId>) -> Option<TrackId> {
    playing.or(selected)
}

/// Sustain300e: una tabla de canciones cambió su selección.
pub(crate) fn selection_changed(selected: Option<TrackId>) {
    if selected.is_none() {
        return;
    }
    SELECTED.with(|slot| slot.set(selected));
    playback_changed();
}

struct Panel {
    root: gtk::Box,
    toggle: gtk::ToggleButton,
    status: gtk::Label,
    list: gtk::ListBox,
    runtime: SharedRuntime,
    command_controller: SharedCommandController,
    artwork_loader: ArtworkLoader,
    /// Canción para la que está dibujada (o en cálculo) la lista.
    shown_seed: Cell<Option<TrackId>>,
    generation: Cell<u64>,
    /// Id de canción de cada fila (None en los encabezados), por índice de fila.
    rows: RefCell<Vec<Option<TrackId>>>,
}

/// Valor que se guarda en los ajustes: lo que muestra el botón (o `fallback` si el panel no existe).
pub(crate) fn is_visible(fallback: bool) -> bool {
    PANEL.with(|slot| {
        slot.borrow()
            .as_ref()
            .map_or(fallback, |panel| panel.toggle.is_active())
    })
}

/// La canción actual cambió (o cambió el estado de reproducción); la llama `playback_changed_callback`.
pub(crate) fn playback_changed() {
    let panel = PANEL.with(|slot| slot.borrow().clone());
    if let Some(panel) = panel {
        panel.refresh();
    }
}

/// Envuelve el área de contenido con el panel y conecta el botón de la barra superior.
pub(crate) fn install(
    content_area: &gtk::Paned,
    toggle: &gtk::ToggleButton,
    runtime: &SharedRuntime,
    command_controller: &SharedCommandController,
    artwork_loader: &ArtworkLoader,
    initially_visible: bool,
) -> gtk::Box {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
    root.add_css_class("genius-sidebar");
    root.set_size_request(PANEL_WIDTH, -1);
    // Sustain300e: ancho fijo (~320 px máx. en 1366): el contenido no puede ensanchar el panel.
    root.set_halign(gtk::Align::End);
    root.set_overflow(gtk::Overflow::Hidden);
    root.set_hexpand(false);
    let heading = gtk::Label::new(Some(&gettext("Similar to this song")));
    heading.add_css_class("heading");
    heading.set_xalign(0.0);
    heading.set_ellipsize(gtk::pango::EllipsizeMode::End);
    heading.set_max_width_chars(24);
    heading.set_margin_top(10);
    heading.set_margin_start(12);
    heading.set_margin_end(12);
    let status = gtk::Label::new(None);
    status.add_css_class("dim-label");
    status.set_xalign(0.0);
    status.set_wrap(true);
    status.set_max_width_chars(28);
    status.set_margin_start(12);
    status.set_margin_end(12);
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.set_activate_on_single_click(false);
    let scroller = gtk::ScrolledWindow::builder()
        .child(&list)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::External)
        .build();
    // Deja libre la zona que cubre la barra de estado flotante.
    scroller.add_css_class(crate::STATUS_BAR_INSET);
    root.append(&heading);
    root.append(&status);
    root.append(&scroller);
    root.set_visible(initially_visible);
    toggle.set_active(initially_visible);

    let panel = Rc::new(Panel {
        root: root.clone(),
        toggle: toggle.clone(),
        status,
        list: list.clone(),
        runtime: runtime.clone(),
        command_controller: command_controller.clone(),
        artwork_loader: artwork_loader.clone(),
        shown_seed: Cell::new(None),
        generation: Cell::new(0),
        rows: RefCell::default(),
    });
    PANEL.with(|slot| *slot.borrow_mut() = Some(panel.clone()));

    toggle.connect_toggled({
        let panel = panel.clone();
        move |toggle| {
            panel
                .root
                .set_visible(toggle.is_active() && VIEW_ALLOWED.with(Cell::get));
            panel.refresh();
        }
    });
    list.connect_row_activated({
        let panel = panel.clone();
        move |_, row| panel.play_row(row.index())
    });

    let workspace = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    content_area.set_hexpand(true);
    workspace.append(content_area);
    workspace.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    workspace.append(&root);
    // El separador sigue al panel.
    if let Some(separator) = root.prev_sibling() {
        root.bind_property("visible", &separator, "visible")
            .sync_create()
            .build();
    }
    workspace.set_hexpand(true);
    workspace.set_vexpand(true);
    if initially_visible {
        // La canción puede estar ya cargada; el motor se carga en segundo plano.
        glib::idle_add_local_once(playback_changed);
    }
    workspace
}

fn playing_track(runtime: &SharedRuntime) -> Option<TrackId> {
    runtime
        .borrow()
        .now_playing()
        .item
        .as_ref()
        .and_then(NowPlayingItem::library_track)
        .map(|track| track.id)
}

struct Line {
    id: TrackId,
    title: String,
    artist: String,
    stars: usize,
    source: Option<ArtworkSource>,
}

impl Panel {
    fn clear(&self) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        self.rows.borrow_mut().clear();
    }

    /// Recalcula solo si el panel está abierto y la canción cambió.
    fn refresh(self: &Rc<Self>) {
        if !self.toggle.is_active() {
            return;
        }
        let seed = pick_seed(playing_track(&self.runtime), SELECTED.with(Cell::get));
        if seed == self.shown_seed.get() {
            return;
        }
        self.shown_seed.set(seed);
        self.generation.set(self.generation.get() + 1);
        let generation = self.generation.get();
        self.clear();
        let Some(seed) = seed else {
            self.status
                .set_text(&gettext("Play a song to see similar songs."));
            return;
        };
        self.status.set_text(&gettext("Loading Genius data…"));
        let panel = self.clone();
        crate::genius_dialog::with_motor(move |result| {
            if panel.generation.get() != generation {
                return;
            }
            match result {
                Ok(motor) if motor.contiene(seed.get()) => panel.compute(motor, seed, generation),
                Ok(_) => panel.show(seed, &[], true),
                Err(error) => panel.status.set_text(&tr_format!(
                    gettext("Genius is not available: {error}"),
                    error = error
                )),
            }
        });
    }

    fn compute(self: &Rc<Self>, motor: Arc<Motor>, seed: TrackId, generation: u64) {
        self.status.set_text(&gettext("Finding similar songs…"));
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(motor.lista(seed.get(), ASKED));
        });
        let panel = self.clone();
        glib::timeout_add_local(Duration::from_millis(80), move || {
            if panel.generation.get() != generation {
                return glib::ControlFlow::Break;
            }
            match receiver.try_recv() {
                Ok(ids) => {
                    panel.show(seed, &ids, false);
                    glib::ControlFlow::Break
                }
                Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
            }
        });
    }

    fn describe(&self, id: TrackId) -> Option<Line> {
        let runtime = self.runtime.borrow();
        let track = runtime.library_track(id)?;
        if track.location.is_missing() {
            return None;
        }
        Some(Line {
            id,
            title: track.metadata.title.clone().unwrap_or_default(),
            artist: track.metadata.artist.clone().unwrap_or_default(),
            stars: usize::from(track.rating.stars()).min(5),
            source: runtime
                .absolute_track_path(track)
                .map(|abs| ArtworkSource::embedded_track(track.location.path().to_path_buf(), abs)),
        })
    }

    fn show(self: &Rc<Self>, seed: TrackId, ids: &[i64], no_data: bool) {
        self.clear();
        let Some(seed_line) = self.describe(seed) else {
            return;
        };
        let similar: Vec<Line> = ids
            .iter()
            .filter_map(|&id| TrackId::new(id))
            .filter(|&id| id != seed)
            .filter_map(|id| self.describe(id))
            .collect();
        // "Más de este artista": del mismo artista, primero las que el motor halló parecidas y luego el resto.
        let same_artist =
            |line: &Line| !seed_line.artist.is_empty() && line.artist == seed_line.artist;
        let mut more: Vec<Line> = Vec::new();
        let mut others: Vec<Line> = Vec::new();
        for line in similar {
            if same_artist(&line) && more.len() < SAME_ARTIST_MAX {
                more.push(line);
            } else if !same_artist(&line) {
                others.push(line);
            }
        }
        if more.len() < SAME_ARTIST_MAX && !seed_line.artist.is_empty() {
            let extra: Vec<TrackId> = self
                .runtime
                .borrow()
                .library_tracks()
                .iter()
                .filter(|track| {
                    track.id != seed
                        && track.metadata.artist.as_deref() == Some(seed_line.artist.as_str())
                        && !more.iter().any(|line| line.id == track.id)
                })
                .map(|track| track.id)
                .take(SAME_ARTIST_MAX - more.len())
                .collect();
            more.extend(extra.into_iter().filter_map(|id| self.describe(id)));
        }
        others.truncate(SIMILAR_MAX);
        if more.is_empty() && others.is_empty() {
            let text = if no_data {
                gettext("No recommendations for this song")
            } else {
                gettext("No similar songs in your library.")
            };
            self.status.set_text(&text);
            return;
        }
        if no_data {
            self.status
                .set_text(&gettext("No recommendations for this song"));
        } else {
            self.status.set_text(&tr_format!(
                gettext("{title} by {artist}"),
                title = seed_line.title.clone(),
                artist = seed_line.artist.clone()
            ));
        }
        if !more.is_empty() {
            self.add_group(&gettext("More by this artist"), &more);
        }
        if !others.is_empty() {
            self.add_group(&gettext("Similar"), &others);
        }
    }

    fn add_group(&self, title: &str, lines: &[Line]) {
        let header = gtk::Label::new(Some(title));
        header.add_css_class("heading");
        header.set_xalign(0.0);
        header.set_margin_top(10);
        header.set_margin_bottom(4);
        header.set_margin_start(12);
        let row = gtk::ListBoxRow::new();
        row.set_activatable(false);
        row.set_selectable(false);
        row.set_child(Some(&header));
        self.list.append(&row);
        self.rows.borrow_mut().push(None);
        for line in lines {
            self.list.append(&self.build_row(line));
            self.rows.borrow_mut().push(Some(line.id));
        }
    }

    fn build_row(&self, line: &Line) -> gtk::ListBoxRow {
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        content.set_margin_top(4);
        content.set_margin_bottom(4);
        content.set_margin_start(12);
        content.set_margin_end(12);
        let cover = gtk::Image::from_icon_name("audio-x-generic-symbolic");
        cover.set_pixel_size(COVER);
        cover.set_size_request(COVER, COVER);
        cover.set_valign(gtk::Align::Center);
        if let Some(source) = line.source.clone() {
            let weak = cover.downgrade();
            self.artwork_loader.request(
                source,
                Box::new(move |decoded| {
                    if let (Some(image), Some(texture)) = (
                        weak.upgrade(),
                        decoded
                            .tile_texture
                            .as_ref()
                            .or(decoded.detail_texture.as_ref()),
                    ) {
                        image.set_paintable(Some(texture));
                    }
                }),
            );
        }
        let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
        text.set_hexpand(true);
        text.set_valign(gtk::Align::Center);
        let title = gtk::Label::new(Some(&line.title));
        title.set_xalign(0.0);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let artist = gtk::Label::new(Some(&line.artist));
        artist.set_xalign(0.0);
        artist.set_ellipsize(gtk::pango::EllipsizeMode::End);
        artist.add_css_class("dim-label");
        let stars = gtk::Label::new(Some(&format!(
            "{}{}",
            "★".repeat(line.stars),
            "☆".repeat(5 - line.stars)
        )));
        stars.set_xalign(0.0);
        stars.add_css_class("dim-label");
        text.append(&title);
        text.append(&artist);
        text.append(&stars);
        content.append(&cover);
        content.append(&text);
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&content));
        let drag = gtk::DragSource::new();
        drag.set_actions(gtk::gdk::DragAction::COPY);
        let id = line.id;
        drag.connect_prepare(move |_, _, _| {
            Some(gtk::gdk::ContentProvider::for_value(
                &tracks_drag_payload(&[id]).to_value(),
            ))
        });
        row.add_controller(drag);
        row
    }

    /// Doble clic (o Intro): reproduce la fila con las demás del panel como cola.
    fn play_row(&self, index: i32) {
        let rows = self.rows.borrow();
        let Some(Some(track_id)) = usize::try_from(index)
            .ok()
            .and_then(|i| rows.get(i))
            .copied()
        else {
            return;
        };
        let ordered_track_ids: Vec<TrackId> = rows.iter().flatten().copied().collect();
        crate::albums::ensure_shuffle_disabled(&self.command_controller);
        self.command_controller
            .dispatch_succeeded(ApplicationCommand::Playback(PlaybackCommand::PlayTrack {
                track_id,
                queue: PlaybackQueueRequest {
                    source: PlaybackQueueSource::Library,
                    ordered_track_ids,
                },
            }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_is_playing_else_selected() {
        let a = TrackId::new(1);
        let b = TrackId::new(2);
        assert_eq!(pick_seed(a, b), a);
        assert_eq!(pick_seed(None, b), b);
        assert_eq!(pick_seed(None, None), None);
    }
}
