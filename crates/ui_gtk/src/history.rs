// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: vista Historial de reproducciones (portada de 173baa0d y 6e82340f
//! sobre la tabla `play_events` existente).
//!
//! Lista cada reproducción visible (`cleared = 0`), de la más reciente a la más
//! antigua, en una tabla de canciones encabezada por la columna «Fecha de
//! reproducción». «Limpiar historial» en el menú principal oculta las filas
//! mostradas sin alterar contadores, valoraciones ni pendientes de Last.fm o iPod.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::{Duration, SystemTime},
};

use gtk::gio;
use gtk::prelude::*;
use sustain_app_runtime::{ApplicationCommand, ApplicationRuntime, PlayEvent, TrackId};
use sustain_i18n::gettext;

use crate::{
    SharedRuntime,
    command_controller::SharedCommandController,
    main_window::VisibleSummaryRefreshCallback,
    track_context::TrackRowContextMenu,
    track_summary::TrackSummary,
    track_table::{
        BeginEditCallback, RatingChangedCallback, TrackActivatedCallback, TrackTable,
        TrackTableRow, build_history_track_table,
    },
};

/// Grupo de acciones de ventana para la vista Historial.
pub(crate) const ACTION_GROUP: &str = "history";
const CLEAR_ACTION: &str = "clear";

/// Elemento «Limpiar historial» del menú principal. Se habilita y muestra solo
/// cuando la vista Historial está activa y tiene reproducciones visibles.
pub(crate) fn menu_section() -> gio::Menu {
    let section = gio::Menu::new();
    let item = gio::MenuItem::new(
        Some(&gettext("Clear History")),
        Some(&format!("{ACTION_GROUP}.{CLEAR_ACTION}")),
    );
    item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
    section.append_item(&item);
    section
}

#[derive(Clone)]
pub(crate) struct HistoryView {
    root: gtk::Box,
    table: Rc<RefCell<Option<TrackTable>>>,
    context_menu: TrackRowContextMenu,
    track_activated: TrackActivatedCallback,
    rating_changed: RatingChangedCallback,
    inline_edit: BeginEditCallback,
    runtime: SharedRuntime,
    command_controller: SharedCommandController,
    actions: gio::SimpleActionGroup,
    clear: gio::SimpleAction,
    active: Rc<Cell<bool>>,
    on_summary_refresh: Rc<RefCell<Option<VisibleSummaryRefreshCallback>>>,
}

impl HistoryView {
    pub(crate) fn new(
        runtime: SharedRuntime,
        command_controller: SharedCommandController,
        context_menu: TrackRowContextMenu,
        track_activated: TrackActivatedCallback,
        rating_changed: RatingChangedCallback,
        inline_edit: BeginEditCallback,
    ) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.set_hexpand(true);
        root.set_vexpand(true);

        let actions = gio::SimpleActionGroup::new();
        let clear = gio::SimpleAction::new(CLEAR_ACTION, None);
        clear.set_enabled(false);
        actions.add_action(&clear);

        let view = Self {
            root,
            table: Rc::new(RefCell::new(None)),
            context_menu,
            track_activated,
            rating_changed,
            inline_edit,
            runtime,
            command_controller,
            actions,
            clear,
            active: Rc::new(Cell::new(false)),
            on_summary_refresh: Rc::new(RefCell::new(None)),
        };

        let view_for_clear = view.clone();
        view.clear.connect_activate(move |_, _| {
            view_for_clear.run(ApplicationCommand::ClearListeningHistory);
        });
        view
    }

    pub(crate) fn widget(&self) -> gtk::Box {
        self.root.clone()
    }

    pub(crate) fn actions(&self) -> &gio::SimpleActionGroup {
        &self.actions
    }

    pub(crate) fn set_active(&self, active: bool) {
        let was_active = self.active.replace(active);
        if active && !was_active {
            self.reload();
        } else if !active {
            self.clear.set_enabled(false);
        }
    }

    pub(crate) fn refresh_if_active(&self) {
        if self.active.get() {
            self.reload();
        }
    }

    pub(crate) fn set_on_summary_refresh(&self, callback: VisibleSummaryRefreshCallback) {
        *self.on_summary_refresh.borrow_mut() = Some(callback);
    }

    pub(crate) fn update_rows(&self, updated: &HashMap<TrackId, TrackTableRow>) {
        if updated.is_empty() {
            return;
        }
        if let Some(table) = self.table.borrow().as_ref() {
            table.update_rows(updated);
        }
        if self.active.get() {
            self.notify_summary_refresh();
        }
    }

    pub(crate) fn ordered_track_ids(&self) -> Vec<TrackId> {
        self.table
            .borrow()
            .as_ref()
            .map(TrackTable::ordered_track_ids)
            .unwrap_or_default()
    }

    pub(crate) fn summary(&self) -> TrackSummary {
        self.table
            .borrow()
            .as_ref()
            .map(TrackTable::summary)
            .unwrap_or_default()
    }

    pub(crate) fn reload(&self) {
        let rows = {
            let runtime = self.runtime.borrow();
            match runtime.visible_play_events() {
                Ok(events) => play_rows(&runtime, &events),
                Err(_) => Vec::new(),
            }
        };
        let has_rows = !rows.is_empty();
        let table = self.ensure_table();
        let playing = self
            .runtime
            .borrow()
            .now_playing()
            .item
            .as_ref()
            .and_then(sustain_app_runtime::NowPlayingItem::library_track)
            .map(|track| track.id);
        table.replace_rows(rows);
        table.set_playing_track_id(playing);
        self.clear.set_enabled(self.active.get() && has_rows);
        self.notify_summary_refresh();
    }

    fn ensure_table(&self) -> TrackTable {
        if let Some(table) = self.table.borrow().as_ref() {
            return table.clone();
        }
        let table = build_history_track_table(
            self.track_activated.clone(),
            self.context_menu.clone(),
            self.rating_changed.clone(),
            self.inline_edit.clone(),
        );
        self.root.append(&table.widget());
        *self.table.borrow_mut() = Some(table.clone());
        table
    }

    fn run(&self, command: ApplicationCommand) {
        let _ = self.command_controller.dispatch(command);
        self.reload();
    }

    fn notify_summary_refresh(&self) {
        if let Some(callback) = self.on_summary_refresh.borrow().as_ref() {
            callback();
        }
    }
}

/// Filas de la vista Historial, de la más reciente a la más antigua.
fn play_rows(runtime: &ApplicationRuntime, events: &[PlayEvent]) -> Vec<TrackTableRow> {
    let mut track_rows: HashMap<TrackId, Option<TrackTableRow>> = HashMap::new();
    events
        .iter()
        .filter_map(|event| {
            let track_row = track_rows
                .entry(event.track_id)
                .or_insert_with(|| {
                    runtime.library_track(event.track_id).map(|track| {
                        TrackTableRow::from_track(track, runtime.settings().library.honor_sort_tags)
                    })
                })
                .clone()?;
            let at = unix_to_system_time(event.played_at_unix);
            Some(track_row.with_played_at(at))
        })
        .collect()
}

fn unix_to_system_time(unix_seconds: i64) -> SystemTime {
    if unix_seconds >= 0 {
        SystemTime::UNIX_EPOCH + Duration::from_secs(unix_seconds as u64)
    } else {
        SystemTime::UNIX_EPOCH
            .checked_sub(Duration::from_secs(unix_seconds.unsigned_abs()))
            .unwrap_or(SystemTime::UNIX_EPOCH)
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use gtk::prelude::*;
    use sustain_app_runtime::{ApplicationCommand, PlaySource, TrackId};
    use sustain_library_store::{LibraryStore, SqliteLibraryStore};

    use super::HistoryView;
    use crate::{command_controller::UiCommandController, test_support};

    fn id(id: i64) -> TrackId {
        TrackId::new(id).expect("valid test track id")
    }

    #[test]
    fn the_history_lists_plays_latest_first_and_clear_hides_them_without_deleting_events() {
        test_support::with_gtk(|| {
            let root = std::env::temp_dir()
                .join(format!("sustain-ui-test-history-{}", std::process::id()));
            std::fs::create_dir_all(&root).expect("the library folder is created");
            let store = SqliteLibraryStore::open_in_memory().expect("an in-memory store opens");
            let tracks: Vec<_> = (1..=2)
                .map(|track_id| test_support::track(track_id, &format!("Song {track_id}")))
                .collect();
            for track in &tracks {
                store
                    .save_track(track.clone())
                    .expect("the store saves the track");
            }
            store
                .record_play_event(id(1), 1_700_000_000, PlaySource::Laptop, 1)
                .expect("evento 1");
            store
                .record_play_event(id(2), 1_700_000_060, PlaySource::Ipod, 1)
                .expect("evento 2");
            store
                .record_play_event(id(1), 1_700_000_120, PlaySource::Laptop, 1)
                .expect("evento 3");

            let runtime = test_support::runtime_with_store(store);
            let controller = Rc::new(UiCommandController::new(runtime.clone()));
            let window = gtk::Window::new();
            let view = HistoryView::new(
                runtime,
                controller,
                crate::track_context::TrackRowContextMenu::new(
                    crate::track_context::TrackContextActionSet::new(Vec::new()),
                    window,
                    crate::track_context::TrackContextInvocationState::default(),
                ),
                Rc::new(|_| {}),
                Rc::new(|_, _| true),
                Rc::new(|_, _| None),
            );

            view.set_active(true);
            assert_eq!(view.ordered_track_ids(), [id(1), id(2), id(1)]);
            assert!(view.clear.is_enabled());
            view.set_active(false);
            assert!(!view.clear.is_enabled());
            view.set_active(true);

            view.run(ApplicationCommand::ClearListeningHistory);
            assert!(view.ordered_track_ids().is_empty());
            assert!(!view.clear.is_enabled());
            let _ = std::fs::remove_dir_all(root);
        });
    }
}
