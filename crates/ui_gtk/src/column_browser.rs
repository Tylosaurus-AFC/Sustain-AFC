// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: explorador táctil sobre la tabla de Música.

use crate::{
    column_browser_model::{Selection, Value, browse},
    track_table::{TrackTable, TrackTableRow},
};
use gtk::{gio, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use sustain_app_runtime::{ApplicationRuntime, UiSettings};
use sustain_i18n::{gettext, tr_format};

#[derive(Clone)]
pub(crate) struct ColumnBrowser {
    pub(crate) pane: gtk::Paned,
    columns: gtk::Box,
    lists: [gtk::ListBox; 3],
    values: Rc<RefCell<[Vec<Value>; 3]>>,
    selection: Rc<RefCell<Selection>>,
    updating: Rc<Cell<bool>>,
    height: Rc<Cell<i32>>,
}

impl ColumnBrowser {
    pub(crate) fn new(table: &TrackTable, ui: &UiSettings) -> Self {
        let columns = gtk::Box::new(gtk::Orientation::Horizontal, 1);
        columns.add_css_class("column-browser");
        let lists = std::array::from_fn(|index| {
            let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
            column.set_hexpand(true);
            column.set_size_request(0, -1);
            let title = gtk::Label::new(Some(
                &[gettext("Genres"), gettext("Artists"), gettext("Albums")][index],
            ));
            title.add_css_class("heading");
            title.set_ellipsize(gtk::pango::EllipsizeMode::End);
            column.append(&title);
            let list = gtk::ListBox::new();
            list.set_selection_mode(gtk::SelectionMode::Multiple);
            let scroll = gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .vexpand(true)
                .child(&list)
                .build();
            column.append(&scroll);
            columns.append(&column);
            list
        });
        columns.set_homogeneous(true);
        let pane = gtk::Paned::new(gtk::Orientation::Vertical);
        pane.set_start_child(Some(&columns));
        pane.set_end_child(Some(&table.widget()));
        pane.set_resize_start_child(false);
        pane.set_shrink_start_child(false);
        pane.set_shrink_end_child(false);
        pane.set_wide_handle(true);
        let height = Rc::new(Cell::new(
            ui.column_browser_height
                .unwrap_or(170)
                .clamp(80, i32::MAX as u32) as i32,
        ));
        pane.set_position(height.get());
        columns.set_visible(ui.column_browser_visible);
        let saved_height = height.clone();
        let weak_columns = columns.downgrade();
        pane.connect_position_notify(move |pane| {
            if weak_columns
                .upgrade()
                .is_some_and(|columns| columns.is_visible())
                && pane.position() >= 80
            {
                saved_height.set(pane.position());
            }
        });
        Self {
            pane,
            columns,
            lists,
            values: Default::default(),
            selection: Default::default(),
            updating: Default::default(),
            height,
        }
    }

    pub(crate) fn visible(&self) -> bool {
        self.columns.is_visible()
    }

    pub(crate) fn save_into(&self, ui: &mut UiSettings) {
        ui.column_browser_visible = self.visible();
        ui.column_browser_height = Some(self.height.get() as u32);
    }

    pub(crate) fn connect_changed(&self, callback: Rc<dyn Fn()>) {
        for (column, list) in self.lists.iter().enumerate() {
            let selection = self.selection.clone();
            let values = self.values.clone();
            let updating = self.updating.clone();
            let callback = callback.clone();
            // Sustain300e: Todos es exclusivo; Ctrl/Mayús permiten unir valores.
            list.connect_selected_rows_changed(move |list| {
                if updating.get() {
                    return;
                }
                let rows = list.selected_rows();
                let all = rows.iter().any(|row| row.index() == 0);
                let mut selected: Vec<_> = rows
                    .iter()
                    .filter_map(|row| usize::try_from(row.index()).ok()?.checked_sub(1))
                    .filter_map(|i| values.borrow()[column].get(i).cloned())
                    .collect();
                if all && !selection.borrow()[column].is_empty() {
                    selected.clear();
                }
                selection.borrow_mut()[column] = selected;
                callback();
            });
        }
    }

    pub(crate) fn install_action(
        &self,
        app: &gtk::Application,
        window: &gtk::ApplicationWindow,
        callback: Rc<dyn Fn()>,
    ) {
        let action =
            gio::SimpleAction::new_stateful("column-browser", None, &self.visible().to_variant());
        let browser = self.clone();
        action.connect_activate(move |action, _| {
            let visible = !browser.visible();
            browser.columns.set_visible(visible);
            if visible {
                browser.pane.set_position(browser.height.get());
            }
            action.set_state(&visible.to_variant());
            callback();
        });
        window.add_action(&action);
        app.set_accels_for_action("win.column-browser", &["<Primary>b"]);
    }

    pub(crate) fn filter(&self, runtime: &ApplicationRuntime, rows: &mut Vec<TrackTableRow>) {
        if !self.visible() {
            return;
        }
        // Sustain300e: la búsqueda no invalida una selección existente.
        // Las facetas se derivan de la biblioteca; las filas ya llegan buscadas.
        let candidates: Vec<_> = runtime
            .library_tracks()
            .iter()
            .map(|track| (track.id, &track.metadata))
            .collect();
        let result = browse(&candidates, self.selection.borrow().clone());
        self.updating.set(true);
        for column in 0..3 {
            let list = &self.lists[column];
            if self.values.borrow()[column] != result.values[column] || list.first_child().is_none()
            {
                list.remove_all();
                let count = result.values[column].len();
                let all = match column {
                    0 => tr_format!(gettext("All ({count} Genres)"), count = count),
                    1 => tr_format!(gettext("All ({count} Artists)"), count = count),
                    _ => tr_format!(gettext("All ({count} Albums)"), count = count),
                };
                for text in
                    std::iter::once(all).chain(result.values[column].iter().map(Value::label))
                {
                    let label = gtk::Label::new(Some(&text));
                    label.set_xalign(0.0);
                    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    label.set_tooltip_text(Some(&text));
                    let row = gtk::ListBoxRow::new();
                    row.set_size_request(-1, 40);
                    row.set_child(Some(&label));
                    list.append(&row);
                }
            }
            list.unselect_all();
            if result.selection[column].is_empty() {
                list.select_row(list.row_at_index(0).as_ref());
            } else {
                for (index, value) in result.values[column].iter().enumerate() {
                    if result.selection[column].contains(value) {
                        list.select_row(list.row_at_index(index as i32 + 1).as_ref());
                    }
                }
            }
        }
        *self.values.borrow_mut() = result.values;
        *self.selection.borrow_mut() = result.selection;
        self.updating.set(false);
        rows.retain(|row| {
            row.track_id
                .is_some_and(|id| result.track_ids.contains(&id))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_compilations_counts_and_touch_layout() {
        crate::test_support::with_gtk(|| {
            let mut first = crate::test_support::track(1, "First");
            first.metadata.genre = Some("Rock".into());
            first.metadata.artist = Some("Alpha".into());
            first.metadata.album = Some("Solo".into());
            let mut second = crate::test_support::track(2, "Second");
            second.metadata.genre = Some("Pop".into());
            second.metadata.compilation = Some(true);
            second.metadata.album = Some("Mix".into());
            let runtime = crate::test_support::runtime_with_tracks_and_clock(
                vec![first, second],
                std::sync::Arc::new(sustain_app_runtime::LocalClock),
            );
            let table =
                crate::track_table::build_track_table(Vec::new(), None, None, None, None, None);
            let browser = ColumnBrowser::new(
                &table,
                &UiSettings {
                    column_browser_visible: true,
                    ..Default::default()
                },
            );
            let refresh_browser = browser.clone();
            let refresh_runtime = runtime.clone();
            browser.connect_changed(Rc::new(move || {
                refresh_browser.filter(&refresh_runtime.borrow(), &mut Vec::new());
            }));
            browser.filter(&runtime.borrow(), &mut Vec::new());
            assert_eq!(browser.values.borrow()[1][0], Value::Compilation);
            browser.lists[1].select_row(browser.lists[1].row_at_index(1).as_ref());
            assert_eq!(browser.values.borrow()[2], [Value::Text("Mix".into())]);
            browser.lists[1].select_row(browser.lists[1].row_at_index(2).as_ref());
            assert_eq!(browser.values.borrow()[2].len(), 2);
            let window = gtk::Window::builder()
                .default_width(1100)
                .default_height(550)
                .child(&browser.pane)
                .build();
            window.present();
            crate::test_support::wait_for_layout(&window, || {
                let row = browser.lists[0].row_at_index(0).expect("fila Todos");
                (row.height() >= 40 && browser.pane.height() > 0).then_some((
                    row.height(),
                    browser.pane.width(),
                    browser.pane.height(),
                ))
            });
            assert!(window.width() <= 1366);
            assert!(window.height() <= 768);
            assert!(browser.pane.end_child().expect("tabla").height() > 100);
            window.close();
        });
    }
}
