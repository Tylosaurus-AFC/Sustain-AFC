// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: vistas «No reproducido» y «Mis podcasts», con filas comunes.
use super::*;
use sustain_i18n::ngettext;

type PendingEpisodeRows = Rc<RefCell<Vec<(glib::WeakRef<gtk::Box>, usize)>>>;

pub(super) fn program_row(item: &PodcastSubscription) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    row.add_css_class("podcast-program");
    let artwork = cover(item.artwork_path.as_deref(), 52);
    artwork.add_css_class("podcast-cover");
    row.append(&artwork);
    let info = gtk::Box::new(gtk::Orientation::Vertical, 3);
    let title = bounded_label(&item.feed.title);
    title.add_css_class("heading");
    info.append(&title);
    let unread = item.feed.episodes.iter().filter(|e| !e.listened).count();
    let summary_row = gtk::Box::new(gtk::Orientation::Horizontal, 5);
    if unread > 0 {
        let dot = gtk::Label::new(Some("●"));
        dot.add_css_class("podcast-unplayed");
        summary_row.append(&dot);
    }
    let summary = bounded_label(&tr_format!(gettext("{count} unplayed"), count = unread));
    summary.add_css_class("podcast-secondary");
    summary_row.append(&summary);
    info.append(&summary_row);
    if let Some(episode) = item.feed.episodes.first() {
        let date = bounded_label(&relative_date(&episode.published));
        date.add_css_class("podcast-secondary");
        info.append(&date);
    }
    row.append(&info);
    row
}

fn relative_date(value: &str) -> String {
    use chrono::Datelike;
    let today = chrono::Local::now().date_naive();
    let parsed = chrono::DateTime::parse_from_rfc2822(value)
        .or_else(|_| chrono::DateTime::parse_from_rfc3339(value))
        .map(|d| d.with_timezone(&chrono::Local).date_naive())
        .ok();
    if let Some(date) = parsed
        && (2..7).contains(&(today - date).num_days())
    {
        return [
            gettext("Monday"),
            gettext("Tuesday"),
            gettext("Wednesday"),
            gettext("Thursday"),
            gettext("Friday"),
            gettext("Saturday"),
            gettext("Sunday"),
        ][date.weekday().num_days_from_monday() as usize]
            .clone();
    }
    format_date(value, today, &chrono::Local)
}

fn heading(text: &str) -> gtk::Label {
    let label = bounded_label(text);
    label.add_css_class("heading");
    label
}
fn text_button(icon: &str, text: &str) -> gtk::Button {
    let button = gtk::Button::new();
    button.add_css_class("flat");
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 5);
    line.append(&gtk::Image::from_icon_name(icon));
    line.append(&gtk::Label::new(Some(text)));
    button.set_child(Some(&line));
    button
}

impl PodcastPage {
    pub(super) fn render_program(self: &Rc<Self>, item: &Rc<PodcastSubscription>) {
        // Sustain300e: al volver a dibujar el mismo canal (por ejemplo tras una
        // descarga) la lista no regresa hasta arriba.
        let view = (item.id, self.unplayed_only.get());
        // Un segundo redibujo antes de restaurar conserva la posición pendiente.
        let position = self
            .episode_scroll
            .borrow()
            .as_ref()
            .filter(|(shown, _)| *shown == view)
            .and_then(|(_, scroll)| {
                self.episode_restore
                    .get()
                    .or_else(|| Some(scroll.vadjustment().value()))
            })
            .filter(|value| *value > 0.0);
        self.episode_restore.set(position);
        clear(&self.detail);
        let header = self.program_header(item, false);
        self.detail.append(&header);
        let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        tabs.add_css_class("linked");
        tabs.add_css_class("podcast-feed-tabs");
        tabs.set_halign(gtk::Align::Center);
        let unplayed = gtk::ToggleButton::with_label(&gettext("Unplayed"));
        let feed = gtk::ToggleButton::with_label(&gettext("Feed"));
        feed.set_group(Some(&unplayed));
        tabs.append(&unplayed);
        tabs.append(&feed);
        if self.unplayed_only.get() {
            unplayed.set_active(true);
        } else {
            feed.set_active(true);
        }
        self.detail.append(&tabs);
        unplayed.connect_toggled({
            let weak = Rc::downgrade(self);
            let item = item.clone();
            move |button| {
                if let Some(page) = weak.upgrade()
                    && page.unplayed_only.replace(button.is_active()) != button.is_active()
                {
                    page.render_program(&item);
                }
            }
        });
        let episodes: Vec<usize> = ordered_indices(item, self.unplayed_only.get());
        if episodes.is_empty() {
            self.detail
                .append(&empty_label(&gettext("No unplayed episodes.")));
        }
        let indices = Rc::new(episodes);
        let model = gtk::StringList::new(&indices.iter().map(|_| "").collect::<Vec<_>>());
        let factory = gtk::SignalListItemFactory::new();
        let scroll = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        let pending = Rc::new(RefCell::new(Vec::new()));
        let queued = Rc::new(Cell::new(false));
        scroll.vadjustment().connect_value_changed({
            let weak = Rc::downgrade(self);
            let scroll = scroll.downgrade();
            let item = item.clone();
            let pending = pending.clone();
            let queued = queued.clone();
            move |_| {
                if let (Some(page), Some(scroll)) = (weak.upgrade(), scroll.upgrade()) {
                    page.queue_episode_rows(&scroll, &item, &pending, &queued);
                }
            }
        });
        scroll.vadjustment().connect_changed({
            let weak = Rc::downgrade(self);
            let scroll = scroll.downgrade();
            let item = item.clone();
            let pending = pending.clone();
            let queued = queued.clone();
            move |_| {
                if let (Some(page), Some(scroll)) = (weak.upgrade(), scroll.upgrade()) {
                    page.queue_episode_rows(&scroll, &item, &pending, &queued);
                }
            }
        });
        // Sustain300e: solo se construyen los episodios enlazados por GTK.
        factory.connect_bind({
            let weak = Rc::downgrade(self);
            let item = item.clone();
            let indices = indices.clone();
            let scroll = scroll.downgrade();
            let pending = pending.clone();
            let queued = queued.clone();
            move |_, object| {
                let list_item = object.downcast_ref::<gtk::ListItem>().expect("fila");
                // Sustain300e: GTK precarga 205 elementos; solo las filas en pantalla crean controles.
                let shell = gtk::Box::new(gtk::Orientation::Vertical, 0);
                shell.set_size_request(-1, 100);
                pending
                    .borrow_mut()
                    .push((shell.downgrade(), indices[list_item.position() as usize]));
                shell.connect_map({
                    let weak = weak.clone();
                    let scroll = scroll.clone();
                    let item = item.clone();
                    let pending = pending.clone();
                    let queued = queued.clone();
                    move |_| {
                        if let (Some(page), Some(scroll)) = (weak.upgrade(), scroll.upgrade()) {
                            page.queue_episode_rows(&scroll, &item, &pending, &queued);
                        }
                    }
                });
                list_item.set_child(Some(&shell));
            }
        });
        factory.connect_unbind(|_, object| {
            object
                .downcast_ref::<gtk::ListItem>()
                .expect("fila")
                .set_child(None::<&gtk::Widget>);
        });
        let list = gtk::ListView::new(Some(gtk::SingleSelection::new(Some(model))), Some(factory));
        list.add_css_class("podcast-episodes");
        list.connect_activate({
            let weak = Rc::downgrade(self);
            let item = item.clone();
            move |_, position| {
                if let Some(page) = weak.upgrade() {
                    page.play(&item, &item.feed.episodes[indices[position as usize]]);
                }
            }
        });
        scroll.set_child(Some(&list));
        self.detail.append(&scroll);
        self.episode_scroll.replace(Some((view, scroll.clone())));
        if let Some(position) = position {
            // Se repite porque las filas se miden después del primer repaso.
            for (delay, last) in [(50, false), (300, false), (900, true)] {
                let scroll = scroll.downgrade();
                let page = Rc::downgrade(self);
                glib::timeout_add_local_once(std::time::Duration::from_millis(delay), move || {
                    if let Some(scroll) = scroll.upgrade() {
                        scroll.vadjustment().set_value(position);
                        if last && let Some(page) = page.upgrade() {
                            page.episode_restore.set(None);
                        }
                    }
                });
            }
        }
    }

    fn queue_episode_rows(
        self: &Rc<Self>,
        scroll: &gtk::ScrolledWindow,
        item: &Rc<PodcastSubscription>,
        pending: &PendingEpisodeRows,
        queued: &Rc<Cell<bool>>,
    ) {
        if queued.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        let scroll = scroll.downgrade();
        let item = item.clone();
        let pending = pending.clone();
        let queued = queued.clone();
        glib::idle_add_local_once(move || {
            queued.set(false);
            if let (Some(page), Some(scroll)) = (weak.upgrade(), scroll.upgrade()) {
                pending.borrow_mut().retain(|(shell, index)| {
                    let Some(shell) = shell.upgrade() else {
                        return false;
                    };
                    if scroll.height() > 0
                        && shell.height() > 0
                        && shell.is_mapped()
                        && shell.compute_bounds(&scroll).is_some_and(|rect| {
                            rect.y() + rect.height() > -100.0
                                && rect.y() < scroll.height() as f32 + 100.0
                        })
                    {
                        shell.append(&page.episode_row(&item, *index));
                        false
                    } else {
                        true
                    }
                });
            }
        });
    }

    fn episode_row(
        self: &Rc<Self>,
        item: &Rc<PodcastSubscription>,
        index: usize,
    ) -> gtk::ListBoxRow {
        #[cfg(test)]
        self.episode_rows_built
            .set(self.episode_rows_built.get() + 1);
        let episode = &item.feed.episodes[index];
        let row = gtk::ListBoxRow::new();
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        line.add_css_class("podcast-episode");
        // Sustain300e: punto azul de episodio no escuchado (o medio círculo si está en progreso), como en iTunes.
        let dot = gtk::Label::new(Some(if episode.listened {
            " "
        } else if episode.position_seconds > 0 {
            "◐"
        } else {
            "●"
        }));
        dot.add_css_class("podcast-unplayed");
        dot.set_width_chars(2);
        line.append(&dot);
        // Sustain300e: carátula del episodio (`itunes:image`) o, si no tiene, la del programa.
        let thumb = cover(episode_cover(item, episode), 44);
        thumb.add_css_class("podcast-episode-cover");
        line.append(&thumb);
        line.append(&episode_text(&episode.title, &episode.description));
        let date = fixed_label(&relative_date(&episode.published), 104);
        date.add_css_class("podcast-secondary");
        line.append(&date);
        line.append(&fixed_label(&format_duration(episode.duration_seconds), 66));
        line.append(&self.download_control(item, episode));
        row.set_child(Some(&line));
        self.attach_menu(&row, item, index);
        row
    }

    pub(super) fn program_header(
        self: &Rc<Self>,
        item: &Rc<PodcastSubscription>,
        preview: bool,
    ) -> gtk::Box {
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 20);
        header.add_css_class("podcast-header");
        let art = gtk::Box::new(gtk::Orientation::Vertical, 8);
        art.set_valign(gtk::Align::Start);
        let artwork = cover(item.artwork_path.as_deref(), 150);
        artwork.add_css_class("podcast-cover");
        art.append(&artwork);
        if preview {
            let subscribe = gtk::Button::with_label(&gettext("Subscribe"));
            subscribe.add_css_class("suggested-action");
            subscribe.add_css_class("podcast-subscribe-button");
            subscribe.connect_clicked({
                let weak = Rc::downgrade(self);
                let url = item.feed_url.clone();
                move |_| {
                    if let Some(page) = weak.upgrade() {
                        page.catalog_open.set(false);
                        page.worker.send(PodcastCommand::Subscribe(url.clone()));
                    }
                }
            });
            art.append(&subscribe);
        }
        header.append(&art);
        let info = gtk::Box::new(gtk::Orientation::Vertical, 6);
        info.set_hexpand(true);
        let title = bounded_label(&item.feed.title);
        title.add_css_class("podcast-title");
        info.append(&title);
        let author = bounded_label(&item.feed.author);
        author.add_css_class("podcast-secondary");
        info.append(&author);
        if let Some(time) = item
            .last_checked
            .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
        {
            let local = time.with_timezone(&chrono::Local);
            let updated = bounded_label(&tr_format!(
                gettext("Updated: {date} at {time}"),
                date = relative_date(&local.to_rfc3339()),
                time = local.format("%H:%M")
            ));
            updated.add_css_class("podcast-secondary");
            info.append(&updated);
        }
        if !item.feed.description.is_empty() {
            info.append(&expandable_description(&item.feed.description, 3));
        }
        if !preview {
            let actions = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            let settings = text_button("emblem-system-symbolic", &gettext("Settings…"));
            settings.connect_clicked({
                let weak = Rc::downgrade(self);
                let item = item.clone();
                move |button| {
                    if let Some(page) = weak.upgrade() {
                        options::open(&page, button, Some(&item));
                    }
                }
            });
            let refresh = text_button("view-refresh-symbolic", &gettext("Refresh"));
            let worker = self.worker.clone();
            let id = item.id;
            refresh.connect_clicked(move |_| {
                worker.send(PodcastCommand::RefreshProgram(id));
            });
            actions.append(&settings);
            actions.append(&refresh);
            let menu = gtk::MenuButton::builder()
                .icon_name("view-more-symbolic")
                .tooltip_text(gettext("More"))
                .build();
            menu.add_css_class("flat");
            let popover = gtk::Popover::new();
            let unsubscribe = gtk::Button::with_label(&gettext("Unsubscribe"));
            unsubscribe.add_css_class("flat");
            popover.set_child(Some(&unsubscribe));
            menu.set_popover(Some(&popover));
            unsubscribe.connect_clicked({
                let weak = Rc::downgrade(self);
                let popover = popover.downgrade();
                move |_| {
                    if let Some(p) = popover.upgrade() {
                        p.popdown();
                    }
                    if let Some(page) = weak.upgrade() {
                        page.worker
                            .send(PodcastCommand::Store(PodcastStoreCommand::Unsubscribe(id)));
                    }
                }
            });
            actions.append(&menu);
            info.append(&actions);
        }
        header.append(&info);
        header
    }

    pub(super) fn render_unplayed(self: &Rc<Self>) {
        clear(&self.unplayed);
        let list = gtk::ListBox::new();
        list.set_activate_on_single_click(false);
        list.add_css_class("podcast-episodes");
        let mut episodes = Vec::new();
        for item in self.items.borrow().iter() {
            if let Some(index) = item
                .feed
                .episodes
                .iter()
                .position(|episode| !episode.listened)
            {
                let episode = &item.feed.episodes[index];
                let row = gtk::ListBoxRow::new();
                let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                line.add_css_class("podcast-unplayed-row");
                let dot = gtk::Label::new(Some(if episode.position_seconds > 0 {
                    "◐"
                } else {
                    "●"
                }));
                dot.add_css_class("podcast-unplayed");
                line.append(&dot);
                line.append(&cover(episode_cover(item, episode), 60));
                let program = gtk::Box::new(gtk::Orientation::Vertical, 3);
                program.set_size_request(210, -1);
                let name = heading(&item.feed.title);
                name.set_hexpand(false);
                program.append(&name);
                let date = bounded_label(&relative_date(&episode.published));
                date.add_css_class("podcast-secondary");
                program.append(&date);
                let duration = bounded_label(&spoken_duration(episode.duration_seconds));
                duration.add_css_class("podcast-secondary");
                program.append(&duration);
                line.append(&program);
                line.append(&episode_text(&episode.title, &episode.description));
                line.append(&self.download_control(item, episode));
                row.set_child(Some(&line));
                self.attach_menu(&row, item, index);
                list.append(&row);
                episodes.push((item.clone(), index));
            }
        }
        list.set_placeholder(Some(&empty_label(&gettext("No unplayed episodes."))));
        list.connect_row_activated({
            let weak = Rc::downgrade(self);
            move |_, row| {
                if let Some(page) = weak.upgrade()
                    && let Some((item, index)) = episodes.get(row.index() as usize)
                {
                    page.play(item, &item.feed.episodes[*index]);
                }
            }
        });
        self.unplayed.append(
            &gtk::ScrolledWindow::builder()
                .child(&list)
                .vexpand(true)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .build(),
        );
    }

    pub(super) fn download_control(
        self: &Rc<Self>,
        item: &Rc<PodcastSubscription>,
        episode: &PodcastEpisode,
    ) -> gtk::Stack {
        let control = gtk::Stack::new();
        control.set_size_request(72, 32);
        control.set_valign(gtk::Align::Center);
        // Sustain300e: botón «Obtener» (Get) estilo iTunes 12, más claro y cómodo en táctil.
        let cloud = gtk::Button::with_label(&gettext("Get"));
        cloud.add_css_class("podcast-get-button");
        cloud.set_tooltip_text(Some(&gettext("Download")));
        control.add_named(&cloud, Some("cloud"));
        let spinner = gtk::Spinner::new();
        spinner.start();
        spinner.set_tooltip_text(Some(&gettext("Downloading…")));
        control.add_named(&spinner, Some("busy"));
        control.add_named(
            &gtk::Box::new(gtk::Orientation::Horizontal, 0),
            Some("done"),
        );
        let key = (item.id, episode.guid.clone());
        control.set_visible_child_name(if self.pending.borrow().contains(&key) {
            "busy"
        } else if episode.downloaded_path.is_some() {
            "done"
        } else {
            "cloud"
        });
        self.download_widgets.borrow_mut().retain(|_, widgets| {
            widgets.retain(|widget| widget.upgrade().is_some());
            !widgets.is_empty()
        });
        self.download_widgets
            .borrow_mut()
            .entry(key)
            .or_default()
            .push(control.downgrade());
        cloud.connect_clicked({
            let weak = Rc::downgrade(self);
            let item = item.clone();
            let episode = episode.clone();
            move |_| {
                if let Some(page) = weak.upgrade() {
                    page.download(&item, &episode);
                }
            }
        });
        control
    }

    pub(super) fn attach_menu(
        self: &Rc<Self>,
        row: &impl IsA<gtk::Widget>,
        item: &Rc<PodcastSubscription>,
        index: usize,
    ) {
        let popover = gtk::Popover::new();
        popover.set_parent(row);
        // Sustain300e: los botones del menu se crean solo al abrirlo, no por episodio.
        popover.connect_show({
            let weak = Rc::downgrade(self);
            let item = item.clone();
            move |popover| {
                if let Some(page) = weak.upgrade() {
                    page.populate_episode_menu(popover, &item, index);
                }
            }
        });
        let click = gtk::GestureClick::new();
        click.set_button(3);
        click.connect_pressed({
            let popover = popover.clone();
            move |_, _, x, y| {
                popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                popover.popup();
            }
        });
        row.add_controller(click);
        let touch = gtk::GestureLongPress::new();
        touch.set_touch_only(true);
        touch.connect_pressed({
            let popover = popover.clone();
            move |_, x, y| {
                popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                popover.popup();
            }
        });
        row.add_controller(touch);
        let key = gtk::EventControllerKey::new();
        key.connect_key_pressed({
            let popover = popover.clone();
            move |_, key, _, state| {
                if key == gtk::gdk::Key::Menu
                    || key == gtk::gdk::Key::F10
                        && state.contains(gtk::gdk::ModifierType::SHIFT_MASK)
                {
                    popover.popup();
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
        });
        row.add_controller(key);
        row.connect_destroy(move |_| {
            popover.unparent();
        });
    }
    fn populate_episode_menu(
        self: &Rc<Self>,
        popover: &gtk::Popover,
        item: &Rc<PodcastSubscription>,
        index: usize,
    ) {
        let episode = &item.feed.episodes[index];
        let actions = gtk::Box::new(gtk::Orientation::Vertical, 2);
        popover.set_child(Some(&actions));
        for (action, label) in [
            (0, sustain_i18n::pgettext("playback control", "Play")),
            (1, gettext("Download")),
            (
                2,
                if episode.listened {
                    gettext("Mark unplayed")
                } else {
                    gettext("Mark played")
                },
            ),
            (3, gettext("Delete download")),
            (4, gettext("Copy link")),
            (5, gettext("Show in folder")),
        ] {
            let button = gtk::Button::with_label(&label);
            button.add_css_class("flat");
            button.set_sensitive(match action {
                0 | 3 | 5 => episode.downloaded_path.is_some(),
                1 => {
                    episode.downloaded_path.is_none()
                        && !self
                            .pending
                            .borrow()
                            .contains(&(item.id, episode.guid.clone()))
                }
                _ => true,
            });
            button.connect_clicked({
                let weak = Rc::downgrade(self);
                let item = item.clone();
                let popover = popover.downgrade();
                move |button| {
                    if let Some(p) = popover.upgrade() {
                        p.popdown();
                    }
                    if let Some(page) = weak.upgrade() {
                        let episode = &item.feed.episodes[index];
                        match action {
                            0 => page.play(&item, episode),
                            1 => page.download(&item, episode),
                            2 => {
                                page.worker.send(PodcastCommand::Store(
                                    PodcastStoreCommand::Listened {
                                        id: item.id,
                                        guid: episode.guid.clone(),
                                        listened: !episode.listened,
                                        now: now(),
                                    },
                                ));
                            }
                            3 => {
                                page.worker.send(PodcastCommand::DeleteDownload {
                                    id: item.id,
                                    guid: episode.guid.clone(),
                                });
                            }
                            4 => button.clipboard().set_text(&episode.media_url),
                            _ => {
                                if let Some(path) = &episode.downloaded_path {
                                    let launcher =
                                        gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
                                    let parent = button.root().and_downcast::<gtk::Window>();
                                    let weak = Rc::downgrade(&page);
                                    launcher.open_containing_folder(
                                        parent.as_ref(),
                                        None::<&gio::Cancellable>,
                                        move |result| {
                                            if let Err(error) = result
                                                && !error.matches(gtk::DialogError::Dismissed)
                                                && let Some(page) = weak.upgrade()
                                            {
                                                page.error(error.to_string());
                                            }
                                        },
                                    );
                                }
                            }
                        }
                    }
                }
            });
            actions.append(&button);
        }
    }
}

/// Sustain300e: carátula propia del episodio si existe en disco; si no, la del programa.
pub(super) fn episode_cover<'a>(
    item: &'a PodcastSubscription,
    episode: &'a PodcastEpisode,
) -> Option<&'a std::path::Path> {
    episode
        .artwork_path
        .as_deref()
        .filter(|path| path.is_file())
        .or(item.artwork_path.as_deref())
}

pub(super) fn ordered_indices(item: &PodcastSubscription, unplayed: bool) -> Vec<usize> {
    let mut indices: Vec<_> = item
        .feed
        .episodes
        .iter()
        .enumerate()
        .filter_map(|(i, e)| (!unplayed || !e.listened).then_some(i))
        .collect();
    if item.oldest_first {
        indices.reverse();
    }
    indices
}
pub(super) fn fixed_label(text: &str, width: i32) -> gtk::Label {
    let label = bounded_label(text);
    label.set_hexpand(false);
    label.set_size_request(width, -1);
    label.set_width_chars(1);
    label.set_max_width_chars(1);
    label.set_xalign(0.0);
    label
}
pub(super) fn empty_label(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_margin_top(40);
    label.set_margin_bottom(40);
    label.add_css_class("podcast-secondary");
    label
}
pub(super) fn episode_text(title: &str, description: &str) -> gtk::Box {
    let text = gtk::Box::new(gtk::Orientation::Vertical, 3);
    text.set_hexpand(true);
    text.append(&heading(title));
    if !description.is_empty() {
        text.append(&expandable_description(description, 2));
    }
    text
}
pub(super) fn expandable_description(value: &str, lines: i32) -> gtk::Box {
    let group = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    group.set_hexpand(true);
    let cleaned = sustain_domain::clean_podcast_description(value);
    let label = bounded_label(&cleaned);
    // Ya está el botón «Más»; el globo tapaba el menú del episodio.
    label.set_tooltip_text(None);
    label.add_css_class("podcast-secondary");
    label.set_wrap(true);
    label.set_width_chars(1);
    label.set_lines(lines);
    let scroll = gtk::ScrolledWindow::builder()
        .child(&label)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(140)
        .build();
    scroll.set_hexpand(true);
    group.append(&scroll);
    let more = gtk::ToggleButton::with_label(&gettext("More ▾"));
    more.add_css_class("flat");
    more.add_css_class("podcast-more");
    more.set_halign(gtk::Align::End);
    more.set_valign(gtk::Align::End);
    more.set_visible(value.chars().count() > 100);
    group.append(&more);
    more.connect_toggled(move |button| {
        label.set_lines(if button.is_active() { -1 } else { lines });
        label.set_ellipsize(if button.is_active() {
            gtk::pango::EllipsizeMode::None
        } else {
            gtk::pango::EllipsizeMode::End
        });
        scroll.set_vscrollbar_policy(if button.is_active() {
            gtk::PolicyType::Automatic
        } else {
            gtk::PolicyType::Never
        });
        button.set_label(&if button.is_active() {
            gettext("Less ▴")
        } else {
            gettext("More ▾")
        });
    });
    group
}
fn spoken_duration(seconds: u64) -> String {
    let minutes = seconds / 60;
    let minute_text = |count: u64| {
        tr_format!(
            ngettext(
                "{count} minute",
                "{count} minutes",
                count.min(u64::from(u32::MAX)) as u32
            ),
            count = count
        )
    };
    if minutes < 60 {
        return minute_text(minutes);
    }
    let hours = minutes / 60;
    let hour_text = tr_format!(
        ngettext(
            "{count} hour",
            "{count} hours",
            hours.min(u64::from(u32::MAX)) as u32
        ),
        count = hours
    );
    if minutes.is_multiple_of(60) {
        hour_text
    } else {
        format!("{} {}", hour_text, minute_text(minutes % 60))
    }
}
