// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: tabla jerárquica virtualizada; expandir 772 episodios no crea 772 widgets.
use super::*;
use views::{fixed_label, ordered_indices};
#[derive(Clone)]
enum TableRow {
    Program(Rc<PodcastSubscription>),
    Episode(Rc<PodcastSubscription>, usize),
}
impl PodcastPage {
    pub(super) fn render_table(self: &Rc<Self>) {
        clear(&self.table);
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        header.add_css_class("podcast-table-heading");
        header.append(&fixed_label("✓", 40));
        // Sustain300e: cabecera y filas comparten anchos incluso con botones de descarga.
        let name = bounded_label(&gettext("Name"));
        name.set_size_request(440, -1);
        name.set_hexpand(false);
        header.append(&name);
        header.append(&fixed_label(&gettext("Time"), 70));
        header.append(&fixed_label(&gettext("Release Date"), 108));
        // Sustain300e: nombre y descripción comparten el ancho disponible.
        let description = bounded_label(&gettext("Description"));
        description.set_hexpand(true);
        header.append(&description);
        self.table.append(&header);
        let root = gio::ListStore::new::<glib::BoxedAnyObject>();
        for item in self.items.borrow().iter() {
            root.append(&glib::BoxedAnyObject::new(TableRow::Program(item.clone())));
        }
        let tree = gtk::TreeListModel::new(root, false, false, |object| {
            let object = object.downcast_ref::<glib::BoxedAnyObject>()?;
            let data = object.borrow::<TableRow>();
            if let TableRow::Program(item) = &*data {
                let children = gio::ListStore::new::<glib::BoxedAnyObject>();
                for index in ordered_indices(item, false) {
                    children.append(&glib::BoxedAnyObject::new(TableRow::Episode(
                        item.clone(),
                        index,
                    )));
                }
                Some(children.upcast())
            } else {
                None
            }
        });
        let selection = gtk::SingleSelection::new(Some(tree.clone()));
        selection.set_autoselect(false);
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_bind({
            let weak = Rc::downgrade(self);
            move |_, object| {
                let Some(page) = weak.upgrade() else {
                    return;
                };
                let Some(list_item) = object.downcast_ref::<gtk::ListItem>() else {
                    return;
                };
                let Some(tree_row) = list_item.item().and_downcast::<gtk::TreeListRow>() else {
                    return;
                };
                let Some(object) = tree_row.item().and_downcast::<glib::BoxedAnyObject>() else {
                    return;
                };
                let data = object.borrow::<TableRow>().clone();
                let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                line.add_css_class("podcast-table-row");
                let check = gtk::CheckButton::new();
                check.set_size_request(40, -1);
                let (item, index) = match data {
                    TableRow::Program(item) => (item, None),
                    TableRow::Episode(item, index) => (item, Some(index)),
                };
                check.set_active(index.map_or_else(
                    || item.feed.episodes.iter().all(|e| e.checked),
                    |i| item.feed.episodes[i].checked,
                ));
                check.set_tooltip_text(Some(&gettext("Include when syncing podcasts")));
                check.connect_toggled({
                    let worker = page.worker.clone();
                    let id = item.id;
                    let guid = index.map(|i| item.feed.episodes[i].guid.clone());
                    move |check| {
                        worker.send(PodcastCommand::Store(PodcastStoreCommand::Checked {
                            id,
                            guid: guid.clone(),
                            checked: check.is_active(),
                        }));
                    }
                });
                line.append(&check);
                let expander = gtk::TreeExpander::new();
                expander.set_list_row(Some(&tree_row));
                expander.set_hexpand(false);
                expander.set_size_request(440, -1);
                let name = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                let episode = index.and_then(|i| item.feed.episodes.get(i));
                // Sustain300e: la lista distingue el programa y el estado de cada episodio.
                if let Some(index) = index {
                    let episode = &item.feed.episodes[index];
                    let dot = gtk::Label::new(Some(if episode.listened {
                        " "
                    } else if episode.position_seconds > 0 {
                        "◐"
                    } else {
                        "●"
                    }));
                    dot.add_css_class("podcast-unplayed");
                    dot.set_width_chars(2);
                    name.append(&dot);
                } else {
                    name.append(&cover(item.artwork_path.as_deref(), 40));
                }
                let title = bounded_label(index.map_or(item.feed.title.as_str(), |i| {
                    item.feed.episodes[i].title.as_str()
                }));
                // Sustain300e: limita el ancho natural para que todas las filas respeten la columna.
                title.set_max_width_chars(18);
                name.append(&title);
                if let Some(explicit) = episode.and_then(|e| e.explicit) {
                    let badge = gtk::Label::new(Some(&if explicit {
                        gettext("EXPLICIT")
                    } else {
                        gettext("CLEAN")
                    }));
                    badge.add_css_class("podcast-badge");
                    badge.set_valign(gtk::Align::Center);
                    name.append(&badge);
                }
                if let Some(index) = index {
                    name.append(&page.download_control(&item, &item.feed.episodes[index]));
                    page.attach_menu(&line, &item, index);
                }
                expander.set_child(Some(&name));
                line.append(&expander);
                line.append(&fixed_label(
                    &episode.map_or_else(String::new, |e| format_duration(e.duration_seconds)),
                    70,
                ));
                line.append(&fixed_label(
                    &episode.map_or_else(String::new, |e| {
                        format_date(
                            &e.published,
                            chrono::Local::now().date_naive(),
                            &chrono::Local,
                        )
                    }),
                    108,
                ));
                let description =
                    bounded_label(index.map_or(item.feed.description.as_str(), |i| {
                        item.feed.episodes[i].description.as_str()
                    }));
                description.set_hexpand(true);
                description.set_tooltip_text(Some(&description.text()));
                description.add_css_class("podcast-secondary");
                line.append(&description);
                list_item.set_child(Some(&line));
            }
        });
        factory.connect_unbind(|_, object| {
            if let Some(item) = object.downcast_ref::<gtk::ListItem>() {
                item.set_child(gtk::Widget::NONE);
            }
        });
        let list = gtk::ListView::new(Some(selection.clone()), Some(factory));
        list.set_single_click_activate(false);
        list.add_css_class("podcast-table");
        list.connect_activate({
            let weak = Rc::downgrade(self);
            let tree = tree.clone();
            move |_, position| {
                if let Some(page) = weak.upgrade()
                    && let Some(row) = tree.row(position)
                    && let Some(object) = row.item().and_downcast::<glib::BoxedAnyObject>()
                {
                    match &*object.borrow::<TableRow>() {
                        TableRow::Episode(item, index) => {
                            page.play(item, &item.feed.episodes[*index])
                        }
                        TableRow::Program(item) => {
                            let expanded = !row.is_expanded();
                            row.set_expanded(expanded);
                            if expanded {
                                page.expanded.borrow_mut().insert(item.id);
                            } else {
                                page.expanded.borrow_mut().remove(&item.id);
                            }
                        }
                    }
                }
            }
        });
        // Sustain300e: conserva expansiones, incluidas las hechas con el triángulo.
        let mut position = 0;
        while position < tree.n_items() {
            if let Some(row) = tree.row(position)
                && let Some(object) = row.item().and_downcast::<glib::BoxedAnyObject>()
                && let TableRow::Program(item) = &*object.borrow::<TableRow>()
            {
                if self.expanded.borrow().contains(&item.id) {
                    row.set_expanded(true);
                }
                row.connect_expanded_notify({
                    let weak = Rc::downgrade(self);
                    let id = item.id;
                    move |row| {
                        if let Some(page) = weak.upgrade() {
                            if row.is_expanded() {
                                page.expanded.borrow_mut().insert(id);
                            } else {
                                page.expanded.borrow_mut().remove(&id);
                            }
                        }
                    }
                });
            }
            position += 1;
        }
        self.table.append(
            &gtk::ScrolledWindow::builder()
                .child(&list)
                .vexpand(true)
                .hscrollbar_policy(gtk::PolicyType::Automatic)
                .build(),
        );
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        footer.add_css_class("podcast-table-footer");
        let subscribe = gtk::Button::with_label(&gettext("Subscribe"));
        subscribe.connect_clicked({
            let weak = Rc::downgrade(self);
            move |_| {
                if let Some(page) = weak.upgrade() {
                    page.open_catalog();
                }
            }
        });
        footer.append(&subscribe);
        let settings = gtk::Button::with_label(&gettext("Settings…"));
        settings.connect_clicked({
            let weak = Rc::downgrade(self);
            move |button| {
                if let Some(page) = weak.upgrade() {
                    // Sustain300e: los ajustes pertenecen al programa de la fila seleccionada.
                    let item = selection
                        .selected_item()
                        .and_downcast::<gtk::TreeListRow>()
                        .and_then(|row| row.item())
                        .and_downcast::<glib::BoxedAnyObject>()
                        .map(|object| match &*object.borrow::<TableRow>() {
                            TableRow::Program(item) | TableRow::Episode(item, _) => item.clone(),
                        });
                    if let Some(item) = item {
                        options::open(&page, button, Some(&item));
                    }
                }
            }
        });
        footer.append(&settings);
        let space = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        space.set_hexpand(true);
        footer.append(&space);
        let catalog = gtk::Button::with_label(&gettext("Directory"));
        catalog.add_css_class("flat");
        catalog.connect_clicked({
            let weak = Rc::downgrade(self);
            move |_| {
                if let Some(page) = weak.upgrade() {
                    page.open_catalog();
                }
            }
        });
        footer.append(&catalog);
        let refresh = gtk::Button::with_label(&gettext("Refresh"));
        let worker = self.worker.clone();
        refresh.connect_clicked(move |_| {
            worker.send(PodcastCommand::Refresh);
        });
        footer.append(&refresh);
        self.table.append(&footer);
    }
}
