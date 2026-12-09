// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: catálogo unificado y ficha de programa antes de suscribirse.
use super::*;
use sustain_metadata_remote::podcasts::PodcastSearchResult;
use views::{empty_label, fixed_label};
impl PodcastPage {
    pub(super) fn open_catalog(self: &Rc<Self>) {
        self.catalog_open.set(true);
        self.content.set_visible_child_name("catalog");
        clear(&self.catalog);
        let group = gtk::Box::new(gtk::Orientation::Vertical, 18);
        group.set_valign(gtk::Align::Center);
        group.set_vexpand(true);
        group.set_margin_start(32);
        group.set_margin_end(32);
        let icon = gtk::Image::from_icon_name("audio-x-generic-symbolic");
        icon.set_pixel_size(64);
        icon.add_css_class("podcast-secondary");
        group.append(&icon);
        let label = gtk::Label::new(Some(&if self.items.borrow().is_empty() {
            gettext("You don't have any podcasts yet")
        } else {
            gettext("Find podcasts")
        }));
        label.add_css_class("podcast-title");
        group.append(&label);
        group.append(&self.catalog_search());
        self.catalog.append(&group);
    }
    fn catalog_search(self: &Rc<Self>) -> gtk::Box {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.add_css_class("podcast-catalog-search");
        if !self.items.borrow().is_empty() {
            let back = icon_button("go-previous-symbolic", &gettext("Back to podcasts"));
            back.connect_clicked({
                let weak = Rc::downgrade(self);
                move |_| {
                    if let Some(page) = weak.upgrade() {
                        page.catalog_open.set(false);
                        page.show_current();
                    }
                }
            });
            row.append(&back);
        }
        let entry = gtk::Entry::new();
        entry.set_hexpand(true);
        entry.set_width_chars(15);
        entry.set_max_width_chars(45);
        entry.set_placeholder_text(Some(&gettext(
            "Search or paste a link (RSS, Apple Podcasts, YouTube)",
        )));
        row.append(&entry);
        let search = gtk::Button::with_label(&gettext("Search"));
        search.connect_clicked({
            let weak = Rc::downgrade(self);
            let entry = entry.clone();
            move |_| {
                let text = entry.text().trim().to_owned();
                if text.is_empty() {
                    return;
                }
                if let Some(page) = weak.upgrade() {
                    page.worker
                        .send(if text.contains("://") || text.starts_with('@') {
                            PodcastCommand::Preview(text)
                        } else {
                            PodcastCommand::Search(text)
                        });
                }
            }
        });
        entry.connect_activate({
            let search = search.clone();
            move |_| {
                search.emit_clicked();
            }
        });
        row.append(&search);
        row
    }
    pub(super) fn search_results(self: &Rc<Self>, results: Vec<PodcastSearchResult>) {
        self.catalog_open.set(true);
        self.content.set_visible_child_name("catalog");
        clear(&self.catalog);
        self.catalog.append(&self.catalog_search());
        let grid = gtk::FlowBox::new();
        grid.set_selection_mode(gtk::SelectionMode::None);
        grid.set_homogeneous(true);
        grid.set_min_children_per_line(1);
        grid.set_max_children_per_line(4);
        grid.set_column_spacing(16);
        grid.set_row_spacing(16);
        grid.set_margin_start(20);
        grid.set_margin_end(20);
        grid.set_margin_top(16);
        grid.set_margin_bottom(16);
        grid.set_valign(gtk::Align::Start);
        if results.is_empty() {
            self.catalog
                .append(&empty_label(&gettext("No podcasts found.")));
        }
        for result in results {
            let card = gtk::Box::new(gtk::Orientation::Vertical, 8);
            card.add_css_class("podcast-search-card");
            card.set_size_request(190, -1);
            let art = cover(result.artwork_path.as_deref(), 120);
            art.set_halign(gtk::Align::Center);
            card.append(&art);
            let title = bounded_label(&result.title);
            title.add_css_class("heading");
            card.append(&title);
            let author = bounded_label(&result.author);
            author.add_css_class("podcast-secondary");
            card.append(&author);
            let origin = bounded_label(&if result.youtube {
                gettext("YouTube")
            } else {
                gettext("Apple Podcasts")
            });
            origin.add_css_class("podcast-secondary");
            card.append(&origin);
            let details = gtk::Button::with_label(&gettext("Details"));
            let subscribe = gtk::Button::with_label(&gettext("Subscribe"));
            details.connect_clicked({
                let worker = self.worker.clone();
                let url = result.feed_url.clone();
                move |_| {
                    worker.send(PodcastCommand::Preview(url.clone()));
                }
            });
            subscribe.connect_clicked({
                let weak = Rc::downgrade(self);
                let url = result.feed_url;
                move |_| {
                    if let Some(page) = weak.upgrade() {
                        page.catalog_open.set(false);
                        page.worker.send(PodcastCommand::Subscribe(url.clone()));
                    }
                }
            });
            let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            buttons.append(&details);
            buttons.append(&subscribe);
            card.append(&buttons);
            grid.insert(&card, -1);
        }
        self.catalog.append(
            &gtk::ScrolledWindow::builder()
                .child(&grid)
                .vexpand(true)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .build(),
        );
    }
    pub(super) fn preview(self: &Rc<Self>, item: Rc<PodcastSubscription>) {
        self.catalog_open.set(true);
        self.content.set_visible_child_name("catalog");
        clear(&self.catalog);
        self.catalog.append(&self.catalog_search());
        self.catalog.append(&self.program_header(&item, true));
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        header.add_css_class("podcast-table-heading");
        let name = bounded_label(&gettext("Name"));
        header.append(&name);
        header.append(&fixed_label(&gettext("Time"), 66));
        header.append(&fixed_label(&gettext("Published"), 104));
        header.append(&fixed_label(&gettext("Description"), 220));
        header.append(&fixed_label("", 72));
        self.catalog.append(&header);
        let model = gtk::StringList::new(&[]);
        for episode in &item.feed.episodes {
            model.append(&episode.guid);
        }
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_bind({
            let weak = Rc::downgrade(self);
            let item = item.clone();
            move |_, object| {
                let (Some(page), Some(list_item)) =
                    (weak.upgrade(), object.downcast_ref::<gtk::ListItem>())
                else {
                    return;
                };
                let Some(episode) = item.feed.episodes.get(list_item.position() as usize) else {
                    return;
                };
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
                row.add_css_class("podcast-preview-row");
                row.append(&bounded_label(&episode.title));
                row.append(&fixed_label(&format_duration(episode.duration_seconds), 66));
                row.append(&fixed_label(
                    &format_date(
                        &episode.published,
                        chrono::Local::now().date_naive(),
                        &chrono::Local,
                    ),
                    104,
                ));
                let description = fixed_label(&episode.description, 220);
                description.add_css_class("podcast-secondary");
                row.append(&description);
                let get = gtk::Button::with_label(&gettext("Get"));
                get.set_size_request(72, -1);
                get.connect_clicked({
                    let weak = Rc::downgrade(&page);
                    let url = item.feed_url.clone();
                    let guid = episode.guid.clone();
                    move |_| {
                        if let Some(page) = weak.upgrade() {
                            page.catalog_open.set(false);
                            page.worker.send(PodcastCommand::SubscribeEpisode {
                                url: url.clone(),
                                guid: guid.clone(),
                            });
                        }
                    }
                });
                row.append(&get);
                list_item.set_child(Some(&row));
            }
        });
        let list = gtk::ListView::new(Some(gtk::NoSelection::new(Some(model))), Some(factory));
        list.add_css_class("podcast-table");
        self.catalog.append(
            &gtk::ScrolledWindow::builder()
                .child(&list)
                .vexpand(true)
                .hscrollbar_policy(gtk::PolicyType::Automatic)
                .build(),
        );
    }
}
