// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: las tres vistas de podcasts siguen la organización de iTunes 11.
use crate::status_bar::StatusBar;
use crate::{
    PlaybackChangedCallback, SharedRuntime, content_stack::ContentStack, sidebar::PlaylistSidebar,
};
use formatting::{bounded_label, cover, format_date, format_duration};
use gtk::{gio, glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
};
use sustain_app_runtime::{
    NotificationCategory, NotificationId, NotificationSeverity,
    podcasts::{PodcastCommand, PodcastEvent, PodcastWorker, default_download_directory, now},
};
use sustain_domain::PodcastEpisode;
use sustain_i18n::{gettext, tr_format};
use sustain_library_store::podcasts::{PodcastStoreCommand, PodcastSubscription};

mod catalog;
mod formatting;
mod table;
mod views;
pub(crate) use options::download_folder_preferences;
mod options;
#[cfg(test)]
mod tests;

type EpisodeKey = (i64, String);
#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Unplayed,
    Programs,
    List,
}
impl View {
    fn name(self) -> &'static str {
        match self {
            Self::Unplayed => "unplayed",
            Self::Programs => "programs",
            Self::List => "list",
        }
    }
}

struct PodcastPage {
    widget: gtk::Box,
    content: gtk::Stack,
    programs: gtk::ListBox,
    detail: gtk::Box,
    unplayed: gtk::Box,
    table: gtk::Box,
    catalog: gtk::Box,
    status: gtk::Label,
    mode: Cell<View>,
    catalog_open: Cell<bool>,
    selected: Cell<Option<i64>>,
    loaded: Cell<bool>,
    rebuilding: Cell<bool>,
    #[cfg(test)]
    episode_rows_built: Cell<usize>,
    unplayed_only: Cell<bool>,
    episode_scroll: RefCell<Option<((i64, bool), gtk::ScrolledWindow)>>,
    status_bar: RefCell<Option<StatusBar>>,
    episode_restore: Cell<Option<f64>>,
    items: RefCell<Vec<Rc<PodcastSubscription>>>,
    pending: RefCell<HashSet<EpisodeKey>>,
    download_widgets: RefCell<HashMap<EpisodeKey, Vec<glib::WeakRef<gtk::Stack>>>>,
    expanded: RefCell<HashSet<i64>>,
    worker: PodcastWorker,
    runtime: SharedRuntime,
    changed: PlaybackChangedCallback,
    directory: RefCell<PathBuf>,
    notification: Cell<Option<NotificationId>>,
}

pub(crate) fn install(
    stack: &ContentStack,
    sidebar: &PlaylistSidebar,
    runtime: SharedRuntime,
    changed: PlaybackChangedCallback,
    status_bar: &StatusBar,
) {
    let Some(store) = runtime.borrow().podcast_library_store() else {
        return;
    };
    let Some(directory) = runtime
        .borrow()
        .settings()
        .podcast_download_directory
        .clone()
        .or_else(default_download_directory)
    else {
        return;
    };
    let preferences = runtime.borrow().settings().podcast_defaults.clone();
    let Ok((worker, events)) =
        PodcastWorker::start_with_preferences(store, directory.clone(), preferences.clone())
    else {
        return;
    };
    let page = PodcastPage::new(worker, runtime, changed, directory);
    page.status_bar.replace(Some(status_bar.clone()));
    page.widget.connect_map({
        let weak = Rc::downgrade(&page);
        move |_| {
            if let Some(page) = weak.upgrade() {
                page.update_status();
            }
        }
    });
    stack.widget().add_named(&page.widget, Some("podcasts"));
    sidebar.add_podcasts_navigation(Rc::new({
        let stack = stack.clone();
        let page = page.clone();
        move || {
            stack.set_visible_child_name("podcasts");
            page.worker.send(PodcastCommand::List);
        }
    }));
    let weak = Rc::downgrade(&page);
    let mut preferences = preferences;
    // Sustain300e: un ?nico despertar por segundo, tambi?n sin suscripciones.
    glib::timeout_add_seconds_local(1, move || {
        sustain_app_runtime::startup_trace::event("temporizador de podcasts (1 s)");
        let Some(page) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let settings = page.runtime.borrow().settings().clone();
        if let Some(directory) = settings
            .podcast_download_directory
            .or_else(default_download_directory)
            && directory != *page.directory.borrow()
        {
            page.worker
                .send(PodcastCommand::Directory(directory.clone()));
            page.directory.replace(directory);
        }
        if settings.podcast_defaults != preferences {
            preferences = settings.podcast_defaults;
            page.worker
                .send(PodcastCommand::Preferences(preferences.clone()));
        }
        while let Ok(event) = events.try_recv() {
            page.event(event);
        }
        glib::ControlFlow::Continue
    });
}

impl PodcastPage {
    fn new(
        worker: PodcastWorker,
        runtime: SharedRuntime,
        changed: PlaybackChangedCallback,
        directory: PathBuf,
    ) -> Rc<Self> {
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 0);
        widget.add_css_class("podcasts-page");
        let toolbar = gtk::CenterBox::new();
        toolbar.add_css_class("podcast-toolbar");
        let refresh = gtk::Button::with_label(&gettext("Refresh"));
        toolbar.set_start_widget(Some(&refresh));
        let selector = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        selector.add_css_class("linked");
        let mut buttons = Vec::new();
        for (mode, label) in [
            (View::Unplayed, gettext("Unplayed")),
            (View::Programs, gettext("My Podcasts")),
            (View::List, gettext("List")),
        ] {
            let button = gtk::ToggleButton::with_label(&label);
            if let Some((_, first)) = buttons.first() {
                button.set_group(Some(first));
            }
            selector.append(&button);
            buttons.push((mode, button));
        }
        buttons[1].1.set_active(true);
        toolbar.set_center_widget(Some(&selector));
        // Sustain300e: botón Suscribirse visible y táctil en la barra superior, estilo iTunes.
        let subscribe_toolbar = gtk::Button::with_label(&gettext("Subscribe…"));
        subscribe_toolbar.add_css_class("podcast-subscribe-button");
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let directory_button = gtk::Button::with_label(&gettext("Directory"));
        actions.append(&subscribe_toolbar);
        actions.append(&directory_button);
        toolbar.set_end_widget(Some(&actions));
        widget.append(&toolbar);
        let content = gtk::Stack::new();
        content.set_hhomogeneous(false);
        content.set_vhomogeneous(false);
        content.set_vexpand(true);
        widget.append(&content);
        let programs_page = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let left = gtk::Box::new(gtk::Orientation::Vertical, 0);
        left.set_size_request(260, -1);
        left.set_hexpand(false);
        left.add_css_class("podcast-sidebar");
        let heading = bounded_label(&gettext("Podcasts"));
        heading.add_css_class("heading");
        heading.add_css_class("podcast-sidebar-heading");
        let heading_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        heading_row.append(&heading);
        left.append(&heading_row);
        let programs = gtk::ListBox::new();
        programs.add_css_class("podcast-programs");
        let scroll = gtk::ScrolledWindow::builder()
            .child(&programs)
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        left.append(&scroll);
        let bottom = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        bottom.add_css_class("podcast-sidebar-footer");
        let add = icon_button("list-add-symbolic", &gettext("Subscribe…"));
        let refresh_programs = gtk::Button::with_label(&gettext("Refresh"));
        refresh_programs.add_css_class("flat");
        let defaults = gtk::Button::with_label(&gettext("Defaults…"));
        defaults.add_css_class("flat");
        heading_row.append(&add);
        bottom.append(&refresh_programs);
        bottom.append(&defaults);
        left.append(&bottom);
        let detail = gtk::Box::new(gtk::Orientation::Vertical, 0);
        detail.set_hexpand(true);
        programs_page.append(&left);
        programs_page.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        programs_page.append(&detail);
        content.add_named(&programs_page, Some("programs"));
        let unplayed = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.add_named(&unplayed, Some("unplayed"));
        let table = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.add_named(&table, Some("list"));
        let catalog = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.add_named(&catalog, Some("catalog"));
        let status = gtk::Label::new(None);
        status.add_css_class("podcast-status");
        widget.append(&status);
        let page = Rc::new(Self {
            widget,
            content,
            programs,
            detail,
            unplayed,
            table,
            catalog,
            status,
            mode: Cell::new(View::Programs),
            catalog_open: Cell::new(false),
            selected: Cell::new(None),
            loaded: Cell::new(false),
            rebuilding: Cell::new(false),
            #[cfg(test)]
            episode_rows_built: Cell::new(0),
            unplayed_only: Cell::new(true),
            episode_scroll: RefCell::new(None),
            status_bar: RefCell::new(None),
            episode_restore: Cell::new(None),
            items: RefCell::new(Vec::new()),
            pending: RefCell::new(HashSet::new()),
            download_widgets: RefCell::new(HashMap::new()),
            expanded: RefCell::new(HashSet::new()),
            worker,
            runtime,
            changed,
            directory: RefCell::new(directory),
            notification: Cell::new(None),
        });
        for (mode, button) in buttons {
            let weak = Rc::downgrade(&page);
            button.connect_toggled(move |button| {
                if button.is_active()
                    && let Some(page) = weak.upgrade()
                {
                    page.mode.set(mode);
                    page.catalog_open.set(false);
                    page.show_current();
                }
            });
        }
        for button in [refresh, refresh_programs] {
            let worker = page.worker.clone();
            button.connect_clicked(move |_| {
                worker.send(PodcastCommand::Refresh);
            });
        }
        defaults.connect_clicked({
            let weak = Rc::downgrade(&page);
            move |button| {
                if let Some(page) = weak.upgrade() {
                    options::open(&page, button, None);
                }
            }
        });
        for button in [add, subscribe_toolbar, directory_button] {
            let weak = Rc::downgrade(&page);
            button.connect_clicked(move |_| {
                if let Some(page) = weak.upgrade() {
                    page.open_catalog();
                }
            });
        }
        page.programs.connect_row_selected({
            let weak = Rc::downgrade(&page);
            move |_, row| {
                if let Some(page) = weak.upgrade()
                    && !page.rebuilding.get()
                    && let Some(item) =
                        row.and_then(|r| page.items.borrow().get(r.index() as usize).cloned())
                {
                    page.selected.set(Some(item.id));
                    page.render_program(&item);
                    page.update_status();
                }
            }
        });
        page.open_catalog();
        page
    }

    fn event(self: &Rc<Self>, event: PodcastEvent) {
        match event {
            PodcastEvent::Subscriptions(items) => self.update(items),
            PodcastEvent::SearchResults(results) => self.search_results(results),
            PodcastEvent::Preview(item) => self.preview(Rc::new(item)),
            PodcastEvent::DownloadState { id, guid, active } => {
                let key = (id, guid);
                if active {
                    self.pending.borrow_mut().insert(key.clone());
                } else {
                    self.pending.borrow_mut().remove(&key);
                }
                self.update_download(&key, active);
            }
            PodcastEvent::Working => {
                if self.notification.get().is_none() {
                    self.notification.set(Some(
                        self.runtime.borrow_mut().push_persistent_notification(
                            NotificationCategory::Command,
                            NotificationSeverity::Info,
                            gettext("Updating podcasts…"),
                            false,
                        ),
                    ));
                }
            }
            PodcastEvent::Error(error) => {
                self.error(tr_format!(gettext("Podcast error: {error}"), error = error))
            }
            PodcastEvent::Idle => {
                if let Some(id) = self.notification.take() {
                    self.runtime.borrow_mut().dismiss_notification(id);
                }
            }
        }
    }

    fn update(self: &Rc<Self>, items: Vec<PodcastSubscription>) {
        if !self.loaded.replace(true) && !items.is_empty() {
            self.catalog_open.set(false);
        }
        let new_id = if self.items.borrow().is_empty() {
            None
        } else {
            items
                .iter()
                .find(|item| !self.items.borrow().iter().any(|old| old.id == item.id))
                .map(|item| item.id)
        };
        let selected = new_id
            .or_else(|| {
                self.selected
                    .get()
                    .filter(|id| items.iter().any(|item| item.id == *id))
            })
            .or_else(|| items.first().map(|item| item.id));
        self.items.replace(items.into_iter().map(Rc::new).collect());
        self.selected.set(selected);
        self.rebuilding.set(true);
        clear(&self.programs);
        for item in self.items.borrow().iter() {
            self.programs.append(&views::program_row(item));
        }
        let index = self
            .items
            .borrow()
            .iter()
            .position(|item| Some(item.id) == selected);
        if let Some(index) = index {
            self.programs
                .select_row(self.programs.row_at_index(index as i32).as_ref());
        }
        self.rebuilding.set(false);
        if !self.catalog_open.get() {
            self.show_current();
        }
        self.update_status();
    }

    fn show_current(self: &Rc<Self>) {
        if self.items.borrow().is_empty() {
            self.open_catalog();
            return;
        }
        self.download_widgets.borrow_mut().clear();
        match self.mode.get() {
            View::Unplayed => self.render_unplayed(),
            View::Programs => {
                if let Some(item) = self.selected_item() {
                    self.render_program(&item);
                }
            }
            View::List => self.render_table(),
        }
        self.content.set_visible_child_name(self.mode.get().name());
        self.update_status();
    }
    fn selected_item(&self) -> Option<Rc<PodcastSubscription>> {
        self.items
            .borrow()
            .iter()
            .find(|item| Some(item.id) == self.selected.get())
            .cloned()
    }
    fn update_status(&self) {
        let items = self.items.borrow();
        let episodes: Vec<_> = items
            .iter()
            .flat_map(|item| item.feed.episodes.iter())
            .filter(|e| self.mode.get() != View::Unplayed || !e.listened)
            .collect();
        let bytes = episodes
            .iter()
            .fold(0u64, |sum, e| sum.saturating_add(e.downloaded_bytes));
        let text = tr_format!(
            gettext("{count} episodes, {size} GB"),
            count = episodes.len(),
            size = format!("{:.2}", bytes as f64 / 1_000_000_000.0)
        );
        self.status.set_text(&text);
        // Sustain300e: la barra general tapa la etiqueta de esta página.
        if self.widget.is_mapped()
            && let Some(status_bar) = self.status_bar.borrow().as_ref()
        {
            status_bar.set_summary_text(&text);
        }
    }
    fn error(&self, message: String) {
        self.runtime.borrow_mut().push_ephemeral_notification(
            NotificationCategory::Command,
            NotificationSeverity::Error,
            message,
        );
    }
    fn play(&self, item: &PodcastSubscription, episode: &PodcastEpisode) {
        let result = self
            .runtime
            .borrow_mut()
            .play_podcast_episode(item, episode);
        match result {
            Ok(()) => (self.changed)(),
            Err(error) => self.error(sustain_app_runtime::runtime_error_text(&error)),
        }
    }
    fn download(self: &Rc<Self>, item: &PodcastSubscription, episode: &PodcastEpisode) {
        if episode.downloaded_path.is_some() {
            return;
        }
        let key = (item.id, episode.guid.clone());
        if self.pending.borrow_mut().insert(key.clone()) {
            self.update_download(&key, true);
            self.worker.send(PodcastCommand::Download {
                id: item.id,
                guid: episode.guid.clone(),
            });
        }
    }
    fn update_download(&self, key: &EpisodeKey, active: bool) {
        if let Some(widgets) = self.download_widgets.borrow().get(key) {
            for widget in widgets.iter().filter_map(glib::WeakRef::upgrade) {
                widget.set_visible_child_name(if active { "busy" } else { "cloud" });
            }
        }
    }
}

fn clear(container: &impl IsA<gtk::Widget>) {
    while let Some(child) = container.first_child() {
        if let Some(list) = container.dynamic_cast_ref::<gtk::ListBox>() {
            list.remove(&child);
        } else if let Some(container) = container.dynamic_cast_ref::<gtk::Box>() {
            container.remove(&child);
        } else {
            break;
        }
    }
}
fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("flat");
    button.set_tooltip_text(Some(tooltip));
    button
}
