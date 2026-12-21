// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: vista principal de iTunes DJ (antes Party Shuffle) estilo iTunes 8-10.
//! Muestra canciones recién tocadas (atenuadas), la canción actual destacada y las próximas N
//! autorrellenables, con soporte táctil, arrastrar/soltar, temas claro/oscuro y cero trabajo en reposo.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Duration,
};

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use sustain_app_runtime::{
    ApplicationCommand, ApplicationRuntime, ITUNES_DJ_RECENT_CHOICES, ITUNES_DJ_UPCOMING_CHOICES,
    ItunesDjEntry, ItunesDjEntryOrigin, ItunesDjSettings, ItunesDjSnapshot, ItunesDjSource,
    NotificationCategory, NotificationSeverity, PlaybackCommand, PlaybackState, Rating, TrackId,
};
use sustain_i18n::{gettext, ngettext, plural_count, tr_format};

use crate::{
    ArtworkChangedHolder, ITUNES_DJ_VIEW, PlaybackChangedCallback, STATUS_BAR_INSET, SharedRuntime,
    artwork_loader::ArtworkLoader,
    command_controller::SharedCommandController,
    content_stack::ContentStack,
    rating_stars::RatingStars,
    sidebar::{PlaylistSidebar, parse_tracks_payload},
    status_bar::duration_text,
    track_info::open_track_info_dialog,
    track_summary::TrackSummary,
    util::{display_artist, display_title, non_empty_text},
};

const DJ_ENTRY_DRAG_PREFIX: &str = "sustain-dj-entry:";
const DJ_PAGE_LIST: &str = "list";
const DJ_PAGE_EMPTY: &str = "empty";

type SummaryRefreshHolder = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DjRowKind {
    Recent,
    Current {
        is_playing: bool,
        is_paused: bool,
    },
    Upcoming {
        index_1based: usize,
        is_first: bool,
        is_last: bool,
        is_manual: bool,
    },
}

#[derive(Clone, Debug)]
struct DjRowData {
    entry_id: u64,
    track_id: TrackId,
    kind: DjRowKind,
    title: String,
    artist: String,
    album: String,
    rating: Rating,
    duration_text: String,
}

#[derive(Clone)]
pub(crate) struct ItunesDjView {
    runtime: SharedRuntime,
    command_controller: SharedCommandController,
    playback_changed: PlaybackChangedCallback,
    content_stack: ContentStack,
    parent_window: gtk::Window,
    artwork_changed_holder: ArtworkChangedHolder,
    artwork_loader: ArtworkLoader,
    store: gio::ListStore,
    selection: gtk::SingleSelection,
    content_stack_inner: gtk::Stack,
    subtitle: gtk::Label,
    play_button_icon: gtk::Image,
    source_dropdown: gtk::DropDown,
    upcoming_dropdown: gtk::DropDown,
    recent_dropdown: gtk::DropDown,
    prefer_rated_check: gtk::CheckButton,
    sources: Rc<RefCell<Vec<ItunesDjSource>>>,
    updating_controls: Rc<Cell<bool>>,
    sources_dirty: Rc<Cell<bool>>,
    summary_refresh: SummaryRefreshHolder,
    current_summary: Rc<Cell<TrackSummary>>,
}

pub(crate) struct ItunesDjInstallContext<'a> {
    pub(crate) content_stack: &'a ContentStack,
    pub(crate) sidebar: &'a PlaylistSidebar,
    pub(crate) runtime: &'a SharedRuntime,
    pub(crate) command_controller: &'a SharedCommandController,
    pub(crate) playback_changed: &'a PlaybackChangedCallback,
    pub(crate) parent_window: &'a gtk::Window,
    pub(crate) artwork_changed_holder: &'a ArtworkChangedHolder,
    pub(crate) artwork_loader: &'a ArtworkLoader,
}

pub(crate) fn install(ctx: ItunesDjInstallContext<'_>) -> ItunesDjView {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.add_css_class("itunes-dj-page");
    root.set_hexpand(true);
    root.set_vexpand(true);

    let (header, play_button, play_button_icon, subtitle, refresh_button) = build_header();
    root.append(&header);

    let columns_header = build_columns_header();
    root.append(&columns_header);

    let store = gio::ListStore::new::<glib::BoxedAnyObject>();
    let selection = gtk::SingleSelection::new(Some(store.clone()));
    selection.set_autoselect(false);
    selection.set_can_unselect(true);

    let content_stack_inner = gtk::Stack::new();
    content_stack_inner.set_hexpand(true);
    content_stack_inner.set_vexpand(true);

    let empty_box = build_empty_state();
    content_stack_inner.add_named(&empty_box, Some(DJ_PAGE_EMPTY));

    let list_view = gtk::ListView::new(Some(selection.clone()), None::<gtk::ListItemFactory>);
    list_view.add_css_class("itunes-dj-list");
    list_view.set_single_click_activate(false);

    let scroller = gtk::ScrolledWindow::new();
    scroller.add_css_class(STATUS_BAR_INSET);
    scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroller.set_hexpand(true);
    scroller.set_vexpand(true);
    scroller.set_child(Some(&list_view));
    content_stack_inner.add_named(&scroller, Some(DJ_PAGE_LIST));
    content_stack_inner.set_visible_child_name(DJ_PAGE_EMPTY);
    root.append(&content_stack_inner);

    let (controls_bar, source_dropdown, upcoming_dropdown, prefer_rated_check, recent_dropdown) =
        build_controls_bar();
    root.append(&controls_bar);

    ctx.content_stack
        .widget()
        .add_named(&root, Some(ITUNES_DJ_VIEW));

    let view = ItunesDjView {
        runtime: ctx.runtime.clone(),
        command_controller: ctx.command_controller.clone(),
        playback_changed: ctx.playback_changed.clone(),
        content_stack: ctx.content_stack.clone(),
        parent_window: ctx.parent_window.clone(),
        artwork_changed_holder: ctx.artwork_changed_holder.clone(),
        artwork_loader: ctx.artwork_loader.clone(),
        store,
        selection: selection.clone(),
        content_stack_inner,
        subtitle,
        play_button_icon,
        source_dropdown,
        upcoming_dropdown,
        recent_dropdown,
        prefer_rated_check,
        sources: Rc::new(RefCell::new(Vec::new())),
        updating_controls: Rc::new(Cell::new(false)),
        sources_dirty: Rc::new(Cell::new(true)),
        summary_refresh: Rc::new(RefCell::new(None)),
        current_summary: Rc::new(Cell::new(TrackSummary::default())),
    };

    list_view.set_factory(Some(&build_row_factory(&view)));
    wire_list_interactions(&view, &list_view, &scroller);
    wire_header_buttons(&view, &play_button, &refresh_button);
    wire_controls(&view);

    {
        let view_for_sidebar = view.clone();
        let view_for_drop = view.clone();
        ctx.sidebar.add_itunes_dj_navigation(
            Rc::new(move || {
                view_for_sidebar.open_view();
            }),
            Rc::new(move |track_ids| {
                view_for_drop.add_tracks_from_drop(track_ids);
            }),
        );
    }

    {
        let view = view.clone();
        ctx.sidebar
            .set_playlists_refreshed_callback(Rc::new(move || {
                view.on_playlists_changed();
            }));
    }

    {
        let view = view.clone();
        ctx.content_stack
            .connect_visible_child_name_notify(move |stack| {
                if stack.visible_child_name().as_deref() == Some(ITUNES_DJ_VIEW) {
                    view.refresh_on_show();
                }
            });
    }

    view
}

impl ItunesDjView {
    pub(crate) fn set_summary_refresh(&self, callback: Rc<dyn Fn()>) {
        self.summary_refresh.replace(Some(callback));
    }

    pub(crate) fn summary(&self) -> TrackSummary {
        self.current_summary.get()
    }

    pub(crate) fn refresh_if_visible(&self) {
        if self.is_visible() {
            self.refresh();
        }
    }

    pub(crate) fn on_library_changed(&self) {
        if self.is_visible() {
            self.refresh();
        }
    }

    pub(crate) fn on_playlists_changed(&self) {
        self.sources_dirty.set(true);
        if self.is_visible() {
            self.refresh();
        }
    }

    pub(crate) fn play_from_view(&self) {
        self.activate_entry(None);
    }

    fn is_visible(&self) -> bool {
        self.content_stack.visible_child_name().as_deref() == Some(ITUNES_DJ_VIEW)
    }

    fn open_view(&self) {
        self.content_stack.set_visible_child_name(ITUNES_DJ_VIEW);
    }

    fn refresh_on_show(&self) {
        {
            let mut rt = self.runtime.borrow_mut();
            if rt.library_hydration_state() == sustain_app_runtime::LibraryHydrationState::Ready {
                rt.itunes_dj_ensure_initialized();
            }
        }
        self.refresh();
    }

    fn add_tracks_from_drop(&self, track_ids: Vec<TrackId>) {
        let added = self.runtime.borrow_mut().itunes_dj_add_tracks(track_ids);
        if added > 0 {
            notify_tracks_queued(&self.runtime, added, false);
            (self.playback_changed)();
            self.refresh_if_visible();
        }
    }

    fn refresh(&self) {
        if self.sources_dirty.get() {
            self.rebuild_sources_model();
        }
        let (snapshot, playback_state, rows, summary) = {
            let rt = self.runtime.borrow();
            let snapshot = rt.itunes_dj_snapshot();
            let playback_state = rt.playback_state();
            let (rows, summary) = build_rows(&rt, &snapshot, &playback_state);
            (snapshot, playback_state, rows, summary)
        };

        self.current_summary.set(summary);
        self.sync_header(&snapshot, &playback_state, summary);
        self.sync_controls(&snapshot.settings);

        let is_empty = rows.is_empty();
        let boxed: Vec<glib::BoxedAnyObject> =
            rows.into_iter().map(glib::BoxedAnyObject::new).collect();
        let previous_count = self.store.n_items();
        self.store.splice(0, previous_count, &boxed);
        self.content_stack_inner
            .set_visible_child_name(if is_empty {
                DJ_PAGE_EMPTY
            } else {
                DJ_PAGE_LIST
            });

        if let Some(callback) = self.summary_refresh.borrow().as_ref() {
            callback();
        }
    }

    fn sync_header(
        &self,
        snapshot: &ItunesDjSnapshot,
        playback_state: &PlaybackState,
        summary: TrackSummary,
    ) {
        let is_playing = snapshot.is_active_playback_source
            && matches!(
                playback_state,
                PlaybackState::Playing { .. } | PlaybackState::Loading { .. }
            );
        self.play_button_icon.set_icon_name(Some(if is_playing {
            "media-playback-pause-symbolic"
        } else {
            "media-playback-start-symbolic"
        }));

        let upcoming_len = snapshot.upcoming.len();
        let source_name = source_display_name(&self.runtime.borrow(), snapshot.settings.source);
        let subtitle_text = if upcoming_len == 0 && snapshot.current.is_none() {
            source_name
        } else {
            let upcoming_label = tr_format!(
                ngettext(
                    "{count} upcoming",
                    "{count} upcoming",
                    plural_count(upcoming_len)
                ),
                count = upcoming_len
            );
            let time_label = duration_text(summary.duration_seconds);
            format!("{source_name} · {upcoming_label} · {time_label}")
        };
        self.subtitle.set_text(&subtitle_text);
    }

    fn sync_controls(&self, settings: &ItunesDjSettings) {
        self.updating_controls.set(true);

        let selected_source = self
            .sources
            .borrow()
            .iter()
            .position(|source| *source == settings.source)
            .unwrap_or(0) as u32;
        if self.source_dropdown.selected() != selected_source {
            self.source_dropdown.set_selected(selected_source);
        }

        let upcoming_idx = ITUNES_DJ_UPCOMING_CHOICES
            .iter()
            .position(|&count| count == settings.upcoming_count)
            .unwrap_or(1) as u32;
        if self.upcoming_dropdown.selected() != upcoming_idx {
            self.upcoming_dropdown.set_selected(upcoming_idx);
        }

        let recent_idx = ITUNES_DJ_RECENT_CHOICES
            .iter()
            .position(|&count| count == settings.recent_count)
            .unwrap_or(1) as u32;
        if self.recent_dropdown.selected() != recent_idx {
            self.recent_dropdown.set_selected(recent_idx);
        }

        if self.prefer_rated_check.is_active() != settings.prefer_higher_rated {
            self.prefer_rated_check
                .set_active(settings.prefer_higher_rated);
        }

        self.updating_controls.set(false);
    }

    fn rebuild_sources_model(&self) {
        self.updating_controls.set(true);
        let (labels, sources) = {
            let rt = self.runtime.borrow();
            let mut labels = vec![gettext("Library")];
            let mut sources = vec![ItunesDjSource::Library];
            for playlist in rt.playlists() {
                labels.push(playlist.name.clone());
                sources.push(ItunesDjSource::Playlist(playlist.id));
            }
            for smart in rt.smart_playlists() {
                labels.push(crate::smart_playlist_names::smart_playlist_display_name(
                    &smart.name,
                ));
                sources.push(ItunesDjSource::SmartPlaylist(smart.id));
            }
            (labels, sources)
        };
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let model = gtk::StringList::new(&refs);
        *self.sources.borrow_mut() = sources;
        self.source_dropdown.set_model(Some(&model));
        self.sources_dirty.set(false);
        self.updating_controls.set(false);
    }

    fn toggle_play_pause_header(&self) {
        let (is_active, state) = {
            let rt = self.runtime.borrow();
            let snap = rt.itunes_dj_snapshot();
            (snap.is_active_playback_source, rt.playback_state())
        };
        if is_active {
            match state {
                PlaybackState::Playing { .. } | PlaybackState::Paused { .. } => {
                    if self
                        .command_controller
                        .dispatch_succeeded(ApplicationCommand::Playback(
                            PlaybackCommand::TogglePlayPause,
                        ))
                    {
                        (self.playback_changed)();
                        self.refresh();
                    }
                    return;
                }
                PlaybackState::Stopped | PlaybackState::Loading { .. } => {}
            }
        }
        self.activate_entry(None);
    }

    fn activate_entry(&self, entry_id: Option<u64>) {
        let result = self.runtime.borrow_mut().itunes_dj_play(entry_id);
        if let Err(error) = result {
            self.command_controller.report_command_error(&error);
        }
        (self.playback_changed)();
        self.refresh();
    }

    fn refresh_upcoming(&self) {
        self.runtime.borrow_mut().itunes_dj_refresh();
        (self.playback_changed)();
        self.refresh();
    }

    fn remove_upcoming_entry(&self, entry_id: u64) {
        if self
            .runtime
            .borrow_mut()
            .itunes_dj_remove_upcoming(entry_id)
        {
            (self.playback_changed)();
            self.refresh();
        }
    }

    fn move_upcoming_step(&self, entry_id: u64, delta: isize) {
        if self
            .runtime
            .borrow_mut()
            .itunes_dj_move_upcoming_step(entry_id, delta)
        {
            (self.playback_changed)();
            self.refresh();
        }
    }

    fn move_upcoming_to(&self, entry_id: u64, target_entry_id: u64, place_after: bool) {
        if self
            .runtime
            .borrow_mut()
            .itunes_dj_move_upcoming(entry_id, target_entry_id, place_after)
        {
            (self.playback_changed)();
            self.refresh();
        }
    }

    fn update_settings_from_controls(&self) {
        if self.updating_controls.get() {
            return;
        }
        let source = {
            let idx = self.source_dropdown.selected() as usize;
            self.sources
                .borrow()
                .get(idx)
                .copied()
                .unwrap_or(ItunesDjSource::Library)
        };
        let upcoming_count = ITUNES_DJ_UPCOMING_CHOICES
            .get(self.upcoming_dropdown.selected() as usize)
            .copied()
            .unwrap_or(15);
        let recent_count = ITUNES_DJ_RECENT_CHOICES
            .get(self.recent_dropdown.selected() as usize)
            .copied()
            .unwrap_or(5);
        let prefer_higher_rated = self.prefer_rated_check.is_active();

        let next = ItunesDjSettings {
            source,
            recent_count,
            upcoming_count,
            prefer_higher_rated,
        };
        if let Err(error) = self.runtime.borrow_mut().itunes_dj_update_settings(next) {
            self.command_controller.report_command_error(&error);
        }
        (self.playback_changed)();
        self.refresh();
    }

    fn displayed_track_ids(&self) -> Vec<TrackId> {
        let mut seen = HashSet::new();
        let mut ids = Vec::new();
        for i in 0..self.store.n_items() {
            if let Some(row) = row_data_of(self.store.item(i).as_ref())
                && seen.insert(row.track_id)
            {
                ids.push(row.track_id);
            }
        }
        ids
    }

    fn open_track_info(&self, track_id: TrackId) {
        let displayed = self.displayed_track_ids();
        let Some(start_index) = displayed.iter().position(|id| *id == track_id) else {
            return;
        };
        open_track_info_dialog(
            &self.parent_window,
            &self.runtime,
            &self.command_controller,
            &self.artwork_changed_holder,
            self.playback_changed.clone(),
            &self.artwork_loader,
            displayed,
            start_index,
        );
    }

    fn play_entry_next(&self, row: &DjRowData) {
        let mut rt = self.runtime.borrow_mut();
        match row.kind {
            DjRowKind::Upcoming { is_first: true, .. } => return,
            DjRowKind::Upcoming {
                is_first: false, ..
            } => {
                if let Some(first_id) = rt.itunes_dj_snapshot().upcoming.first().map(|e| e.entry_id)
                {
                    rt.itunes_dj_move_upcoming(row.entry_id, first_id, false);
                }
            }
            DjRowKind::Recent | DjRowKind::Current { .. } => {
                rt.itunes_dj_play_next(vec![row.track_id]);
            }
        }
        drop(rt);
        (self.playback_changed)();
        self.refresh();
    }

    fn add_entry_to_tail(&self, track_id: TrackId) {
        self.runtime
            .borrow_mut()
            .itunes_dj_add_tracks(vec![track_id]);
        (self.playback_changed)();
        self.refresh();
    }
}

pub(crate) fn notify_tracks_queued(runtime: &SharedRuntime, count: usize, next: bool) {
    let text = if next {
        tr_format!(
            ngettext(
                "{count} song queued next in iTunes DJ.",
                "{count} songs queued next in iTunes DJ.",
                plural_count(count)
            ),
            count = count
        )
    } else {
        tr_format!(
            ngettext(
                "{count} song added to iTunes DJ.",
                "{count} songs added to iTunes DJ.",
                plural_count(count)
            ),
            count = count
        )
    };
    runtime.borrow_mut().push_ephemeral_notification(
        NotificationCategory::Playback,
        NotificationSeverity::Info,
        text,
    );
}

fn build_header() -> (gtk::Box, gtk::Button, gtk::Image, gtk::Label, gtk::Button) {
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    header.add_css_class("playlists-header");
    header.add_css_class("itunes-dj-header");
    header.set_height_request(crate::TITLEBAR_HEIGHT);
    header.set_hexpand(true);

    let title_block = gtk::Box::new(gtk::Orientation::Vertical, 2);
    title_block.set_valign(gtk::Align::Center);
    title_block.set_hexpand(true);

    let title_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let title = gtk::Label::new(Some(&gettext("iTunes DJ")));
    title.add_css_class("playlists-header-title");
    title.set_xalign(0.0);
    title_row.append(&title);

    let play_button = gtk::Button::new();
    play_button.add_css_class("playlists-header-icon-button");
    play_button.set_size_request(36, 36);
    play_button.set_tooltip_text(Some(&gettext("Play in iTunes DJ")));
    let play_icon = gtk::Image::from_icon_name("media-playback-start-symbolic");
    play_button.set_child(Some(&play_icon));
    title_row.append(&play_button);

    title_block.append(&title_row);

    let subtitle = gtk::Label::new(None);
    subtitle.add_css_class("playlists-header-subtitle");
    subtitle.set_xalign(0.0);
    subtitle.set_ellipsize(gtk::pango::EllipsizeMode::End);
    title_block.append(&subtitle);
    header.append(&title_block);

    let refresh_button = gtk::Button::new();
    refresh_button.add_css_class("itunes-dj-refresh-button");
    refresh_button.set_valign(gtk::Align::Center);
    refresh_button.set_size_request(-1, 36);
    let refresh_content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let refresh_icon = gtk::Image::from_icon_name("view-refresh-symbolic");
    let refresh_label = gtk::Label::new(Some(&gettext("Refresh")));
    refresh_content.append(&refresh_icon);
    refresh_content.append(&refresh_label);
    refresh_button.set_child(Some(&refresh_content));
    header.append(&refresh_button);

    (header, play_button, play_icon, subtitle, refresh_button)
}

fn build_columns_header() -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.add_css_class("itunes-dj-columns-header");

    let num = col_header_label("#", 36, gtk::Align::Center);
    let name = col_header_label(&gettext("Name"), 0, gtk::Align::Start);
    name.set_hexpand(true);
    let artist = col_header_label(&gettext("Artist"), 170, gtk::Align::Start);
    let album = col_header_label(&gettext("Album"), 170, gtk::Align::Start);
    let rating = col_header_label(&gettext("Rating"), 96, gtk::Align::Start);
    let time = col_header_label(&gettext("Time"), 54, gtk::Align::End);
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    actions.set_size_request(104, -1);

    row.append(&num);
    row.append(&name);
    row.append(&artist);
    row.append(&album);
    row.append(&rating);
    row.append(&time);
    row.append(&actions);
    row
}

fn col_header_label(text: &str, width: i32, align: gtk::Align) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.add_css_class("itunes-dj-column-label");
    if width > 0 {
        label.set_size_request(width, -1);
    }
    label.set_xalign(match align {
        gtk::Align::Center => 0.5,
        gtk::Align::End => 1.0,
        _ => 0.0,
    });
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label
}

fn build_empty_state() -> gtk::Box {
    let box_ = gtk::Box::new(gtk::Orientation::Vertical, 8);
    box_.add_css_class("itunes-dj-empty");
    box_.set_valign(gtk::Align::Center);
    box_.set_halign(gtk::Align::Center);

    let icon = gtk::Image::from_icon_name("media-playlist-shuffle-symbolic");
    icon.set_pixel_size(40);
    icon.add_css_class("itunes-dj-empty-icon");

    let title = gtk::Label::new(Some(&gettext("No eligible songs for iTunes DJ.")));
    title.add_css_class("title-3");
    let detail = gtk::Label::new(Some(&gettext(
        "Choose another source below or check that tracks are enabled and not excluded from shuffle.",
    )));
    detail.add_css_class("dim-label");
    detail.set_wrap(true);
    detail.set_justify(gtk::Justification::Center);

    box_.append(&icon);
    box_.append(&title);
    box_.append(&detail);
    box_
}

fn build_controls_bar() -> (
    gtk::Box,
    gtk::DropDown,
    gtk::DropDown,
    gtk::CheckButton,
    gtk::DropDown,
) {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    bar.add_css_class("itunes-dj-controls-bar");
    bar.set_hexpand(true);

    let source_box = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let source_label = gtk::Label::new(Some(&gettext("Source:")));
    source_label.add_css_class("itunes-dj-control-label");
    let source_dropdown = gtk::DropDown::new(None::<gio::ListModel>, None::<gtk::Expression>);
    source_dropdown.set_size_request(190, 34);
    source_box.append(&source_label);
    source_box.append(&source_dropdown);
    bar.append(&source_box);

    let upcoming_box = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let upcoming_label = gtk::Label::new(Some(&gettext("Upcoming:")));
    upcoming_label.add_css_class("itunes-dj-control-label");
    let upcoming_strings: Vec<String> = ITUNES_DJ_UPCOMING_CHOICES
        .iter()
        .map(|n| tr_format!(gettext("{count} songs"), count = n))
        .collect();
    let upcoming_refs: Vec<&str> = upcoming_strings.iter().map(String::as_str).collect();
    let upcoming_dropdown = gtk::DropDown::from_strings(&upcoming_refs);
    upcoming_dropdown.set_size_request(118, 34);
    upcoming_box.append(&upcoming_label);
    upcoming_box.append(&upcoming_dropdown);
    bar.append(&upcoming_box);

    let prefer_rated_check =
        gtk::CheckButton::with_label(&gettext("Play higher rated songs more often"));
    prefer_rated_check.add_css_class("itunes-dj-prefer-check");
    prefer_rated_check.set_hexpand(true);
    bar.append(&prefer_rated_check);

    let recent_strings: Vec<String> = ITUNES_DJ_RECENT_CHOICES
        .iter()
        .map(|n| tr_format!(gettext("{count} songs"), count = n))
        .collect();
    let recent_refs: Vec<&str> = recent_strings.iter().map(String::as_str).collect();
    let recent_dropdown = gtk::DropDown::from_strings(&recent_refs);
    recent_dropdown.set_size_request(124, 34);

    let settings_popover = gtk::Popover::new();
    let pop_box = gtk::Box::new(gtk::Orientation::Vertical, 10);
    pop_box.set_margin_top(10);
    pop_box.set_margin_bottom(10);
    pop_box.set_margin_start(12);
    pop_box.set_margin_end(12);
    let pop_title = gtk::Label::new(Some(&gettext("iTunes DJ Settings")));
    pop_title.add_css_class("heading");
    pop_title.set_xalign(0.0);
    pop_box.append(&pop_title);

    let recent_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let recent_label = gtk::Label::new(Some(&gettext("Recently played:")));
    recent_row.append(&recent_label);
    recent_row.append(&recent_dropdown);
    pop_box.append(&recent_row);

    let note = gtk::Label::new(Some(&gettext(
        "Automatically skips tracks marked \"Skip when shuffling\".",
    )));
    note.add_css_class("caption");
    note.add_css_class("dim-label");
    note.set_xalign(0.0);
    note.set_wrap(true);
    note.set_max_width_chars(34);
    pop_box.append(&note);
    settings_popover.set_child(Some(&pop_box));

    let settings_btn = gtk::MenuButton::new();
    settings_btn.set_label(&gettext("Settings\u{2026}"));
    settings_btn.set_popover(Some(&settings_popover));
    settings_btn.set_size_request(-1, 34);
    bar.append(&settings_btn);

    (
        bar,
        source_dropdown,
        upcoming_dropdown,
        prefer_rated_check,
        recent_dropdown,
    )
}

fn wire_header_buttons(
    view: &ItunesDjView,
    play_button: &gtk::Button,
    refresh_button: &gtk::Button,
) {
    {
        let view = view.clone();
        play_button.connect_clicked(move |_| view.toggle_play_pause_header());
    }
    {
        let view = view.clone();
        refresh_button.connect_clicked(move |_| view.refresh_upcoming());
    }
}

fn wire_controls(view: &ItunesDjView) {
    {
        let cb_view = view.clone();
        view.source_dropdown
            .connect_selected_notify(move |_| cb_view.update_settings_from_controls());
    }
    {
        let cb_view = view.clone();
        view.upcoming_dropdown
            .connect_selected_notify(move |_| cb_view.update_settings_from_controls());
    }
    {
        let cb_view = view.clone();
        view.recent_dropdown
            .connect_selected_notify(move |_| cb_view.update_settings_from_controls());
    }
    {
        let cb_view = view.clone();
        view.prefer_rated_check
            .connect_toggled(move |_| cb_view.update_settings_from_controls());
    }
}

fn wire_list_interactions(
    view: &ItunesDjView,
    list_view: &gtk::ListView,
    scroller: &gtk::ScrolledWindow,
) {
    {
        let view = view.clone();
        list_view.connect_activate(move |_, position| {
            if let Some(row) = row_data_of(view.store.item(position).as_ref()) {
                view.activate_entry(Some(row.entry_id));
            }
        });
    }

    let keys = gtk::EventControllerKey::new();
    {
        let view = view.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if matches!(key, gdk::Key::Delete | gdk::Key::BackSpace) {
                let pos = view.selection.selected();
                if pos != gtk::INVALID_LIST_POSITION
                    && let Some(row) = row_data_of(view.store.item(pos).as_ref())
                    && matches!(row.kind, DjRowKind::Upcoming { .. })
                {
                    view.remove_upcoming_entry(row.entry_id);
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        });
    }
    list_view.add_controller(keys);

    // Permitir soltar pistas arrastradas desde la biblioteca o listas en el fondo de la lista.
    let drop_target = gtk::DropTarget::new(glib::Type::STRING, gdk::DragAction::COPY);
    {
        let view = view.clone();
        drop_target.connect_drop(move |_, value, _, _| {
            let Ok(text) = value.get::<String>() else {
                return false;
            };
            let Some(track_ids) = parse_tracks_payload(&text) else {
                return false;
            };
            if track_ids.is_empty() {
                return false;
            }
            view.add_tracks_from_drop(track_ids);
            true
        });
    }
    scroller.add_controller(drop_target);
}

#[derive(Clone)]
struct DjRowWidgets {
    root: gtk::Box,
    slot_stack: gtk::Stack,
    slot_label: gtk::Label,
    slot_icon: gtk::Image,
    name_label: gtk::Label,
    artist_label: gtk::Label,
    album_label: gtk::Label,
    rating: RatingStars,
    time_label: gtk::Label,
    actions_box: gtk::Box,
    up_btn: gtk::Button,
    down_btn: gtk::Button,
    remove_btn: gtk::Button,
    bound_row: Rc<RefCell<Option<DjRowData>>>,
}

fn build_row_factory(view: &ItunesDjView) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    let registry: Rc<RefCell<HashMap<String, DjRowWidgets>>> =
        Rc::new(RefCell::new(HashMap::new()));
    let next_widget_id = Rc::new(Cell::new(1u64));

    {
        let view = view.clone();
        let registry = registry.clone();
        let next_widget_id = next_widget_id.clone();
        factory.connect_setup(move |_, obj| {
            let Some(list_item) = obj.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let key = format!("dj-row-{}", next_widget_id.get());
            next_widget_id.set(next_widget_id.get().saturating_add(1));

            let widgets = build_row_widgets(&view, &key);
            widgets.root.connect_destroy({
                let registry = registry.clone();
                let key = key.clone();
                move |_| {
                    registry.borrow_mut().remove(&key);
                }
            });
            list_item.set_child(Some(&widgets.root));
            registry.borrow_mut().insert(key, widgets);
        });
    }
    {
        let registry = registry.clone();
        factory.connect_bind(move |_, obj| {
            let Some(list_item) = obj.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let Some(data) = row_data_of(list_item.item().as_ref()) else {
                return;
            };
            let Some(root) = list_item.child() else {
                return;
            };
            let key = root.widget_name();
            if let Some(widgets) = registry.borrow().get(key.as_str()).cloned() {
                bind_row_widgets(&widgets, &data, list_item.position());
            }
        });
    }
    {
        let registry = registry;
        factory.connect_unbind(move |_, obj| {
            let Some(list_item) = obj.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let Some(root) = list_item.child() else {
                return;
            };
            let key = root.widget_name();
            if let Some(widgets) = registry.borrow().get(key.as_str()) {
                widgets.bound_row.replace(None);
            }
        });
    }
    factory
}

fn build_row_widgets(view: &ItunesDjView, key: &str) -> DjRowWidgets {
    let root = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    root.set_widget_name(key);
    root.add_css_class("itunes-dj-row");
    root.set_hexpand(true);

    let slot_stack = gtk::Stack::new();
    slot_stack.set_size_request(36, -1);
    let slot_label = gtk::Label::new(None);
    slot_label.add_css_class("itunes-dj-slot-label");
    slot_label.set_xalign(0.5);
    let slot_icon = gtk::Image::from_icon_name("audio-volume-high-symbolic");
    slot_icon.set_pixel_size(14);
    slot_stack.add_named(&slot_label, Some("num"));
    slot_stack.add_named(&slot_icon, Some("icon"));

    let name_label = gtk::Label::new(None);
    name_label.set_xalign(0.0);
    name_label.set_hexpand(true);
    name_label.set_ellipsize(gtk::pango::EllipsizeMode::End);

    let artist_label = gtk::Label::new(None);
    artist_label.set_size_request(170, -1);
    artist_label.set_xalign(0.0);
    artist_label.set_ellipsize(gtk::pango::EllipsizeMode::End);

    let album_label = gtk::Label::new(None);
    album_label.set_size_request(170, -1);
    album_label.set_xalign(0.0);
    album_label.set_ellipsize(gtk::pango::EllipsizeMode::End);

    let rating = RatingStars::new();
    rating.set_size_request(96, -1);
    rating.set_valign(gtk::Align::Center);

    let time_label = gtk::Label::new(None);
    time_label.set_size_request(54, -1);
    time_label.set_xalign(1.0);
    time_label.add_css_class("itunes-dj-time");

    let actions_box = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    actions_box.set_size_request(104, -1);
    actions_box.set_halign(gtk::Align::End);
    actions_box.set_valign(gtk::Align::Center);

    let up_btn = row_action_button("go-up-symbolic", &gettext("Move Up"));
    let down_btn = row_action_button("go-down-symbolic", &gettext("Move Down"));
    let remove_btn = row_action_button("window-close-symbolic", &gettext("Remove from iTunes DJ"));
    actions_box.append(&up_btn);
    actions_box.append(&down_btn);
    actions_box.append(&remove_btn);

    root.append(&slot_stack);
    root.append(&name_label);
    root.append(&artist_label);
    root.append(&album_label);
    root.append(&rating);
    root.append(&time_label);
    root.append(&actions_box);

    let bound_row: Rc<RefCell<Option<DjRowData>>> = Rc::new(RefCell::new(None));

    {
        let bound_row = bound_row.clone();
        let cc = view.command_controller.clone();
        rating.connect_rating_chosen(move |_, new_rating| {
            let Some(row) = bound_row.borrow().as_ref().cloned() else {
                return;
            };
            let _ = cc.dispatch(ApplicationCommand::SetRating {
                track_id: row.track_id,
                rating: new_rating,
            });
        });
    }

    {
        let bound_row = bound_row.clone();
        let view = view.clone();
        up_btn.connect_clicked(move |_| {
            if let Some(row) = bound_row.borrow().as_ref().cloned() {
                view.move_upcoming_step(row.entry_id, -1);
            }
        });
    }
    {
        let bound_row = bound_row.clone();
        let view = view.clone();
        down_btn.connect_clicked(move |_| {
            if let Some(row) = bound_row.borrow().as_ref().cloned() {
                view.move_upcoming_step(row.entry_id, 1);
            }
        });
    }
    {
        let bound_row = bound_row.clone();
        let view = view.clone();
        remove_btn.connect_clicked(move |_| {
            if let Some(row) = bound_row.borrow().as_ref().cloned() {
                view.remove_upcoming_entry(row.entry_id);
            }
        });
    }

    attach_row_drag_drop(&root, view, &bound_row);
    attach_row_context_menu(&root, view, &bound_row);

    DjRowWidgets {
        root,
        slot_stack,
        slot_label,
        slot_icon,
        name_label,
        artist_label,
        album_label,
        rating,
        time_label,
        actions_box,
        up_btn,
        down_btn,
        remove_btn,
        bound_row,
    }
}

fn row_action_button(icon_name: &str, tooltip: &str) -> gtk::Button {
    let btn = gtk::Button::from_icon_name(icon_name);
    btn.add_css_class("flat");
    btn.add_css_class("itunes-dj-row-action");
    btn.set_size_request(32, 32);
    btn.set_tooltip_text(Some(tooltip));
    btn
}

fn bind_row_widgets(widgets: &DjRowWidgets, data: &DjRowData, position: u32) {
    widgets.bound_row.replace(Some(data.clone()));

    widgets.root.remove_css_class("itunes-dj-row-recent");
    widgets.root.remove_css_class("itunes-dj-row-current");
    widgets.root.remove_css_class("itunes-dj-row-upcoming");
    widgets.root.remove_css_class("itunes-dj-row-tinted");
    widgets.root.remove_css_class("itunes-dj-row-manual");
    widgets.root.remove_css_class("itunes-dj-drop-above");
    widgets.root.remove_css_class("itunes-dj-drop-below");

    match data.kind {
        DjRowKind::Recent => {
            widgets.root.add_css_class("itunes-dj-row-recent");
            widgets.slot_label.set_text("");
            widgets.slot_stack.set_visible_child_name("num");
            widgets.actions_box.set_opacity(0.0);
            widgets.actions_box.set_sensitive(false);
        }
        DjRowKind::Current {
            is_playing,
            is_paused,
        } => {
            widgets.root.add_css_class("itunes-dj-row-current");
            let icon_name = if is_playing {
                "audio-volume-high-symbolic"
            } else if is_paused {
                "media-playback-pause-symbolic"
            } else {
                "media-playback-start-symbolic"
            };
            widgets.slot_icon.set_icon_name(Some(icon_name));
            widgets.slot_stack.set_visible_child_name("icon");
            widgets.actions_box.set_opacity(0.0);
            widgets.actions_box.set_sensitive(false);
        }
        DjRowKind::Upcoming {
            index_1based,
            is_first,
            is_last,
            is_manual,
        } => {
            widgets.root.add_css_class("itunes-dj-row-upcoming");
            if position % 2 == 1 {
                widgets.root.add_css_class("itunes-dj-row-tinted");
            }
            if is_manual {
                widgets.root.add_css_class("itunes-dj-row-manual");
            }
            widgets.slot_label.set_text(&index_1based.to_string());
            widgets.slot_stack.set_visible_child_name("num");
            widgets.actions_box.set_opacity(1.0);
            widgets.actions_box.set_sensitive(true);
            widgets.up_btn.set_sensitive(!is_first);
            widgets.down_btn.set_sensitive(!is_last);
            widgets.remove_btn.set_sensitive(true);
        }
    }

    widgets.name_label.set_text(&data.title);
    widgets.artist_label.set_text(&data.artist);
    widgets.album_label.set_text(&data.album);
    widgets.rating.set_rating(data.rating);
    widgets.time_label.set_text(&data.duration_text);
}

fn attach_row_drag_drop(
    root: &gtk::Box,
    view: &ItunesDjView,
    bound_row: &Rc<RefCell<Option<DjRowData>>>,
) {
    let drag_source = gtk::DragSource::new();
    drag_source.set_actions(gdk::DragAction::MOVE);
    {
        let bound_row = bound_row.clone();
        drag_source.connect_prepare(move |_, _, _| {
            let guard = bound_row.borrow();
            let row = guard.as_ref()?;
            if !matches!(row.kind, DjRowKind::Upcoming { .. }) {
                return None;
            }
            let payload = format_dj_entry_drag_payload(row.entry_id);
            Some(gdk::ContentProvider::for_value(&payload.to_value()))
        });
    }
    root.add_controller(drag_source);

    let drop_target = gtk::DropTarget::new(
        glib::Type::STRING,
        gdk::DragAction::MOVE | gdk::DragAction::COPY,
    );
    drop_target.set_preload(true);
    {
        let bound_row = bound_row.clone();
        drop_target.connect_motion(move |target, _, y| {
            let Some(widget) = target.widget() else {
                return gdk::DragAction::empty();
            };
            clear_row_drop_classes(&widget);
            let is_upcoming = bound_row
                .borrow()
                .as_ref()
                .is_some_and(|r| matches!(r.kind, DjRowKind::Upcoming { .. }));
            if !is_upcoming {
                return gdk::DragAction::empty();
            }
            let text = target
                .value()
                .and_then(|value| value.get::<String>().ok())
                .unwrap_or_default();
            if parse_dj_entry_drag_payload(&text).is_some() {
                if drop_after(&widget, y) {
                    widget.add_css_class("itunes-dj-drop-below");
                } else {
                    widget.add_css_class("itunes-dj-drop-above");
                }
                gdk::DragAction::MOVE
            } else if parse_tracks_payload(&text).is_some() {
                widget.add_css_class("itunes-dj-drop-above");
                gdk::DragAction::COPY
            } else {
                gdk::DragAction::empty()
            }
        });
    }
    drop_target.connect_leave(|target| {
        if let Some(widget) = target.widget() {
            clear_row_drop_classes(&widget);
        }
    });
    {
        let bound_row = bound_row.clone();
        let view = view.clone();
        drop_target.connect_drop(move |target, value, _, y| {
            let Some(widget) = target.widget() else {
                return false;
            };
            clear_row_drop_classes(&widget);
            let Ok(text) = value.get::<String>() else {
                return false;
            };
            let target_row = bound_row.borrow().as_ref().cloned();
            if let Some(dragged_entry_id) = parse_dj_entry_drag_payload(&text) {
                let Some(target_row) = target_row else {
                    return false;
                };
                if !matches!(target_row.kind, DjRowKind::Upcoming { .. })
                    || dragged_entry_id == target_row.entry_id
                {
                    return false;
                }
                let place_after = drop_after(&widget, y);
                view.move_upcoming_to(dragged_entry_id, target_row.entry_id, place_after);
                return true;
            }
            if let Some(track_ids) = parse_tracks_payload(&text) {
                if track_ids.is_empty() {
                    return false;
                }
                view.add_tracks_from_drop(track_ids);
                return true;
            }
            false
        });
    }
    root.add_controller(drop_target);
}

fn attach_row_context_menu(
    root: &gtk::Box,
    view: &ItunesDjView,
    bound_row: &Rc<RefCell<Option<DjRowData>>>,
) {
    let gesture = gtk::GestureClick::new();
    gesture.set_button(gdk::BUTTON_SECONDARY);
    let view = view.clone();
    let bound_row = bound_row.clone();
    gesture.connect_pressed(move |gesture, _, x, y| {
        let Some(row) = bound_row.borrow().as_ref().cloned() else {
            return;
        };
        let Some(anchor) = gesture.widget() else {
            return;
        };
        gesture.set_state(gtk::EventSequenceState::Claimed);

        let group = gio::SimpleActionGroup::new();
        let menu = gio::Menu::new();

        let play_action = gio::SimpleAction::new("play-entry", None);
        play_action.connect_activate({
            let view = view.clone();
            let entry_id = row.entry_id;
            move |_, _| view.activate_entry(Some(entry_id))
        });
        group.add_action(&play_action);
        menu.append(
            Some(&gettext("Play in iTunes DJ")),
            Some("dj-row.play-entry"),
        );

        let can_play_next = !matches!(row.kind, DjRowKind::Upcoming { is_first: true, .. });
        if can_play_next {
            let next_action = gio::SimpleAction::new("play-next", None);
            next_action.connect_activate({
                let view = view.clone();
                let row = row.clone();
                move |_, _| view.play_entry_next(&row)
            });
            group.add_action(&next_action);
            menu.append(
                Some(&gettext("Play Next in iTunes DJ")),
                Some("dj-row.play-next"),
            );
        }

        if matches!(row.kind, DjRowKind::Recent) {
            let add_action = gio::SimpleAction::new("add-tail", None);
            add_action.connect_activate({
                let view = view.clone();
                let track_id = row.track_id;
                move |_, _| view.add_entry_to_tail(track_id)
            });
            group.add_action(&add_action);
            menu.append(Some(&gettext("Add to iTunes DJ")), Some("dj-row.add-tail"));
        }

        if let DjRowKind::Upcoming {
            is_first, is_last, ..
        } = row.kind
        {
            let reorder_section = gio::Menu::new();
            let up_action = gio::SimpleAction::new("move-up", None);
            up_action.set_enabled(!is_first);
            up_action.connect_activate({
                let view = view.clone();
                let entry_id = row.entry_id;
                move |_, _| view.move_upcoming_step(entry_id, -1)
            });
            group.add_action(&up_action);
            reorder_section.append(Some(&gettext("Move Up")), Some("dj-row.move-up"));

            let down_action = gio::SimpleAction::new("move-down", None);
            down_action.set_enabled(!is_last);
            down_action.connect_activate({
                let view = view.clone();
                let entry_id = row.entry_id;
                move |_, _| view.move_upcoming_step(entry_id, 1)
            });
            group.add_action(&down_action);
            reorder_section.append(Some(&gettext("Move Down")), Some("dj-row.move-down"));

            let remove_action = gio::SimpleAction::new("remove", None);
            remove_action.connect_activate({
                let view = view.clone();
                let entry_id = row.entry_id;
                move |_, _| view.remove_upcoming_entry(entry_id)
            });
            group.add_action(&remove_action);
            reorder_section.append(
                Some(&gettext("Remove from iTunes DJ")),
                Some("dj-row.remove"),
            );
            menu.append_section(None, &reorder_section);
        }

        let info_section = gio::Menu::new();
        let info_action = gio::SimpleAction::new("get-info", None);
        info_action.connect_activate({
            let view = view.clone();
            let track_id = row.track_id;
            move |_, _| view.open_track_info(track_id)
        });
        group.add_action(&info_action);
        info_section.append(Some(&gettext("Get Info")), Some("dj-row.get-info"));
        menu.append_section(None, &info_section);

        anchor.insert_action_group("dj-row", Some(&group));
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        popover.set_has_arrow(false);
        popover.set_parent(&anchor);
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.connect_closed(move |popover| {
            let pop = popover.clone();
            let anchor_weak = anchor.downgrade();
            glib::idle_add_local_once(move || {
                pop.unparent();
                if let Some(anchor) = anchor_weak.upgrade() {
                    anchor.insert_action_group("dj-row", None::<&gio::SimpleActionGroup>);
                }
            });
        });
        popover.popup();
    });
    root.add_controller(gesture);
}

fn clear_row_drop_classes(widget: &gtk::Widget) {
    widget.remove_css_class("itunes-dj-drop-above");
    widget.remove_css_class("itunes-dj-drop-below");
}

fn drop_after(widget: &gtk::Widget, y: f64) -> bool {
    let h = f64::from(widget.height());
    h > 0.0 && y > h / 2.0
}

fn build_rows(
    runtime: &ApplicationRuntime,
    snapshot: &ItunesDjSnapshot,
    playback_state: &PlaybackState,
) -> (Vec<DjRowData>, TrackSummary) {
    let mut rows = Vec::new();
    let mut tracks_for_summary = Vec::new();

    for entry in &snapshot.recent {
        if let Some((row, track)) = resolve_row(runtime, *entry, DjRowKind::Recent) {
            rows.push(row);
            tracks_for_summary.push(track);
        }
    }

    if let Some(current) = snapshot.current {
        let is_playing = snapshot.is_active_playback_source
            && matches!(
                playback_state,
                PlaybackState::Playing { .. } | PlaybackState::Loading { .. }
            );
        let is_paused = snapshot.is_active_playback_source
            && matches!(playback_state, PlaybackState::Paused { .. });
        if let Some((row, track)) = resolve_row(
            runtime,
            current,
            DjRowKind::Current {
                is_playing,
                is_paused,
            },
        ) {
            rows.push(row);
            tracks_for_summary.push(track);
        }
    }

    let upcoming_len = snapshot.upcoming.len();
    for (idx, entry) in snapshot.upcoming.iter().enumerate() {
        let kind = DjRowKind::Upcoming {
            index_1based: idx + 1,
            is_first: idx == 0,
            is_last: idx + 1 == upcoming_len,
            is_manual: entry.origin == ItunesDjEntryOrigin::Manual,
        };
        if let Some((row, track)) = resolve_row(runtime, *entry, kind) {
            rows.push(row);
            tracks_for_summary.push(track);
        }
    }

    let summary = TrackSummary::of_tracks(tracks_for_summary);
    (rows, summary)
}

fn resolve_row(
    runtime: &ApplicationRuntime,
    entry: ItunesDjEntry,
    kind: DjRowKind,
) -> Option<(DjRowData, &sustain_app_runtime::Track)> {
    let track = runtime.library_track(entry.track_id)?;
    let row = DjRowData {
        entry_id: entry.entry_id,
        track_id: entry.track_id,
        kind,
        title: display_title(track),
        artist: display_artist(&track.metadata),
        album: non_empty_text(&track.metadata.album).unwrap_or_default(),
        rating: track.rating,
        duration_text: format_track_duration(track.metadata.duration),
    };
    Some((row, track))
}

fn source_display_name(runtime: &ApplicationRuntime, source: ItunesDjSource) -> String {
    match source {
        ItunesDjSource::Library => gettext("Library"),
        ItunesDjSource::Playlist(id) => runtime
            .playlists()
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| gettext("Library")),
        ItunesDjSource::SmartPlaylist(id) => runtime
            .smart_playlists()
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| gettext("Library")),
    }
}

fn row_data_of(object: Option<&glib::Object>) -> Option<DjRowData> {
    object?
        .downcast_ref::<glib::BoxedAnyObject>()?
        .try_borrow::<DjRowData>()
        .ok()
        .map(|row| row.clone())
}

fn format_dj_entry_drag_payload(entry_id: u64) -> String {
    format!("{DJ_ENTRY_DRAG_PREFIX}{entry_id}")
}

fn parse_dj_entry_drag_payload(text: &str) -> Option<u64> {
    text.strip_prefix(DJ_ENTRY_DRAG_PREFIX)?.parse::<u64>().ok()
}

fn format_track_duration(duration: Option<Duration>) -> String {
    let Some(duration) = duration else {
        return "--:--".to_owned();
    };
    let total_secs = duration.as_secs();
    let hours = total_secs / 3_600;
    let mins = (total_secs % 3_600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins}:{secs:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dj_entry_drag_payload_round_trips() {
        let payload = format_dj_entry_drag_payload(42);
        assert_eq!(payload, "sustain-dj-entry:42");
        assert_eq!(parse_dj_entry_drag_payload(&payload), Some(42));
        assert_eq!(parse_dj_entry_drag_payload("tracks:1,2"), None);
        assert_eq!(parse_dj_entry_drag_payload("sustain-dj-entry:abc"), None);
    }

    #[test]
    fn track_duration_formats_compact_mm_ss_and_h_mm_ss() {
        assert_eq!(format_track_duration(None), "--:--");
        assert_eq!(format_track_duration(Some(Duration::from_secs(65))), "1:05");
        assert_eq!(
            format_track_duration(Some(Duration::from_secs(3_665))),
            "1:01:05"
        );
    }
}
