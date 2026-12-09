// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Songs view: rebuilds of the Songs table, deferred while another view
//! is visible.

use super::*;

/// Rebuilds the Songs table from the library and the current search, or
/// defers the rebuild until the Songs view is next shown.
///
/// A search typed over a playlist, or a library change made while another
/// view is visible, would otherwise rebuild the hidden table too: a
/// whole-library rebuild for a table nobody sees, on every keystroke. The
/// table is marked dirty instead and rebuilt once when the Songs view is
/// shown. That rebuild runs inside the stack switch, so the table is
/// current before anything reads it — `reveal_track` right after
/// `select_music`, the Songs-only shortcuts.
///
/// In-place row updates (`update_rows`, missing flags, the playing track)
/// still reach the hidden table: they are cheap, and keep a clean table
/// clean.
#[derive(Clone)]
pub(super) struct SongsViewRefresh {
    content_stack: ContentStack,
    songs_table: TrackTable,
    runtime: SharedRuntime,
    current_search_text: Rc<RefCell<String>>,
    dirty: Rc<Cell<bool>>,
    browser: Option<crate::column_browser::ColumnBrowser>,
}

impl SongsViewRefresh {
    /// Starts clean: startup hydration fills the Songs table whichever
    /// view is visible.
    pub(super) fn install(
        content_stack: &ContentStack,
        songs_table: &TrackTable,
        runtime: &SharedRuntime,
        current_search_text: &Rc<RefCell<String>>,
        browser: Option<crate::column_browser::ColumnBrowser>,
    ) -> Self {
        let refresh = Self {
            content_stack: content_stack.clone(),
            songs_table: songs_table.clone(),
            runtime: runtime.clone(),
            current_search_text: current_search_text.clone(),
            dirty: Rc::new(Cell::new(false)),
            browser,
        };
        let activator = refresh.clone();
        content_stack.connect_visible_child_name_notify(move |_| {
            if activator.is_visible() && activator.dirty.get() {
                activator.rebuild();
            }
        });
        refresh
    }

    pub(super) fn is_visible(&self) -> bool {
        self.content_stack.visible_child_name().as_deref() == Some(SONGS_VIEW)
    }

    /// Rebuild the table now if it is visible, otherwise on its next
    /// showing.
    pub(super) fn refresh(&self) {
        if self.is_visible() {
            self.rebuild();
        } else {
            self.dirty.set(true);
        }
    }

    /// The play queue the Songs list defines: the library, or the search
    /// results, in the order the list shows them — brought up to date
    /// first when it went stale while hidden.
    pub(super) fn queue_request(&self) -> PlaybackQueueRequest {
        if self.dirty.get() {
            self.rebuild();
        }
        PlaybackQueueRequest {
            source: songs_queue_source(&self.current_search_text.borrow()),
            ordered_track_ids: self.songs_table.ordered_track_ids(),
        }
    }

    pub(super) fn browser_library_changed(&self) {
        if self
            .browser
            .as_ref()
            .is_some_and(|browser| browser.visible())
        {
            if self.is_visible() {
                let mut rows = runtime_library_table_rows(
                    &self.runtime.borrow(),
                    &self.current_search_text.borrow(),
                );
                if let Some(browser) = &self.browser {
                    browser.filter(&self.runtime.borrow(), &mut rows);
                }
                self.songs_table.reconcile_rows(rows);
            } else {
                self.dirty.set(true);
            }
        }
    }

    fn rebuild(&self) {
        let profile = sustain_profiler::ProfileScope::start();
        let search_text = self.current_search_text.borrow().clone();
        let mut rows = runtime_library_table_rows(&self.runtime.borrow(), &search_text);
        if let Some(browser) = &self.browser {
            browser.filter(&self.runtime.borrow(), &mut rows);
        }
        let row_count = rows.len();
        self.songs_table.replace_rows(rows);
        self.dirty.set(false);
        sustain_profiler::profile_mark!(profile, "Songs table rebuilt ({} rows)", row_count);
    }
}

#[cfg(test)]
mod tests {
    use sustain_app_runtime::ApplicationRuntime;

    use super::*;
    use crate::track_table::build_track_table;

    #[test]
    fn browser_search_and_queue_share_the_visible_rows() {
        crate::test_support::with_gtk(|| {
            let mut first = crate::test_support::track(1, "First match");
            first.metadata.genre = Some("Rock".into());
            let mut second = crate::test_support::track(2, "Second match");
            second.metadata.genre = Some("Pop".into());
            let mut third = crate::test_support::track(3, "Other");
            third.metadata.genre = Some("Rock".into());
            let runtime = crate::test_support::runtime_with_tracks_and_clock(
                vec![first, second, third],
                std::sync::Arc::new(sustain_app_runtime::LocalClock),
            );
            let table = build_track_table(Vec::new(), None, None, None, None, None);
            let browser = crate::column_browser::ColumnBrowser::new(
                &table,
                &UiSettings {
                    column_browser_visible: true,
                    ..Default::default()
                },
            );
            let stack = ContentStack::with_songs_view(&browser.pane);
            let search = Rc::new(RefCell::new(String::new()));
            let refresh =
                SongsViewRefresh::install(&stack, &table, &runtime, &search, Some(browser.clone()));
            let changed = refresh.clone();
            browser.connect_changed(Rc::new(move || changed.refresh()));
            refresh.refresh();
            assert_eq!(refresh.queue_request().ordered_track_ids.len(), 3);
            let genres = crate::test_support::descendants(browser.pane.upcast_ref())
                .into_iter()
                .find_map(|widget| widget.downcast::<gtk::ListBox>().ok())
                .expect("valor de prueba existente");
            // Todos, Pop, Rock: seleccionar Rock reduce la tabla y su cola.
            genres.select_row(genres.row_at_index(2).as_ref());
            assert_eq!(
                refresh.queue_request().ordered_track_ids,
                vec![
                    TrackId::new(1).expect("valor de prueba existente"),
                    TrackId::new(3).expect("valor de prueba existente")
                ]
            );
            *search.borrow_mut() = "match".into();
            refresh.refresh();
            assert_eq!(
                refresh.queue_request().ordered_track_ids,
                vec![TrackId::new(1).expect("valor de prueba existente")]
            );
            // Buscar algo ajeno al género elegido debe dar cero resultados,
            // sin borrar el filtro del explorador ni mostrar canciones de Pop.
            *search.borrow_mut() = "Second".into();
            refresh.refresh();
            assert!(refresh.queue_request().ordered_track_ids.is_empty());
            *search.borrow_mut() = "match".into();
            refresh.refresh();
            assert_eq!(table.ordered_track_ids().len(), 1);
            // Todos combina ambos géneros, pero mantiene la búsqueda.
            genres.select_row(genres.row_at_index(0).as_ref());
            assert_eq!(refresh.queue_request().ordered_track_ids.len(), 2);
            // Sustain300e: la multiselección une géneros y Todos los restablece.
            genres.select_row(genres.row_at_index(1).as_ref());
            assert_eq!(table.ordered_track_ids().len(), 1);
            genres.select_row(genres.row_at_index(2).as_ref());
            assert_eq!(genres.selected_rows().len(), 2);
            assert_eq!(table.ordered_track_ids().len(), 2);
            genres.unselect_row(&genres.row_at_index(1).expect("fila Pop"));
            assert_eq!(table.ordered_track_ids().len(), 1);
            genres.select_row(genres.row_at_index(0).as_ref());
            assert_eq!(genres.selected_rows().len(), 1);
            assert_eq!(table.ordered_track_ids().len(), 2);
            let all_label = genres
                .row_at_index(0)
                .expect("fila Todos")
                .child()
                .expect("etiqueta")
                .downcast::<gtk::Label>()
                .expect("label");
            assert!(all_label.text().contains('2'));
            assert!(genres.row_at_index(0).expect("fila Todos").height_request() >= 40);
            let mut saved = UiSettings::default();
            browser.save_into(&mut saved);
            assert!(saved.column_browser_visible);
            assert_eq!(saved.column_browser_height, Some(170));
            let app = gtk::Application::builder()
                .application_id("io.github.sustain.TestBrowser")
                .build();
            let window = gtk::ApplicationWindow::default();
            let refresh_on_toggle = refresh.clone();
            browser.install_action(&app, &window, Rc::new(move || refresh_on_toggle.refresh()));
            genres.select_row(genres.row_at_index(2).as_ref());
            assert_eq!(table.ordered_track_ids().len(), 1);
            assert_eq!(app.accels_for_action("win.column-browser"), ["<Control>b"]);
            browser.pane.set_position(220);
            let action = window
                .lookup_action("column-browser")
                .expect("acción instalada");
            action.activate(None);
            assert!(!browser.visible());
            assert_eq!(table.ordered_track_ids().len(), 2);
            action.activate(None);
            assert!(browser.visible());
            assert_eq!(table.ordered_track_ids().len(), 1);
            browser.save_into(&mut saved);
            assert_eq!(saved.column_browser_height, Some(220));
            window.close();
        });
    }

    #[test]
    fn a_hidden_songs_table_rebuilds_once_it_is_shown() {
        crate::test_support::with_gtk(|| {
            let songs_table = build_track_table(Vec::new(), None, None, None, None, None);
            let content_stack = ContentStack::with_songs_view(&songs_table.widget());
            let runtime: SharedRuntime = Rc::new(RefCell::new(ApplicationRuntime::new()));
            let refresh = SongsViewRefresh::install(
                &content_stack,
                &songs_table,
                &runtime,
                &Rc::new(RefCell::new(String::new())),
                None,
            );
            // Rows the empty library does not have, so a rebuild shows.
            songs_table.replace_rows(vec![TrackTableRow::test_row(1)]);

            content_stack.set_visible_child_name(PLAYLISTS_VIEW);
            refresh.refresh();
            assert_eq!(
                songs_table.summary().track_count,
                1,
                "a hidden table waits to be shown"
            );

            content_stack.set_visible_child_name(SONGS_VIEW);
            assert_eq!(
                songs_table.summary().track_count,
                0,
                "showing the table rebuilds it"
            );
        });
    }

    /// Play pressed over a view without a track list queues the Songs
    /// list, so a list gone stale while hidden is rebuilt first.
    #[test]
    fn a_hidden_songs_table_rebuilds_before_it_defines_a_queue() {
        crate::test_support::with_gtk(|| {
            let songs_table = build_track_table(Vec::new(), None, None, None, None, None);
            let content_stack = ContentStack::with_songs_view(&songs_table.widget());
            let runtime: SharedRuntime = Rc::new(RefCell::new(ApplicationRuntime::new()));
            let refresh = SongsViewRefresh::install(
                &content_stack,
                &songs_table,
                &runtime,
                &Rc::new(RefCell::new(String::new())),
                None,
            );
            songs_table.replace_rows(vec![TrackTableRow::test_row(1)]);
            content_stack.set_visible_child_name(PLAYLISTS_VIEW);
            refresh.refresh();

            assert_eq!(
                refresh.queue_request(),
                PlaybackQueueRequest {
                    source: PlaybackQueueSource::Library,
                    ordered_track_ids: Vec::new(),
                }
            );
        });
    }
}
