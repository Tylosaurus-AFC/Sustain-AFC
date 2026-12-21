// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gtk::prelude::*;
use gtk::{gdk, gio, glib};

use sustain_app_runtime::{
    AnalysisCapability, AnalysisRunRequest, ConnectedDevice, DeviceKind, DeviceTarget,
    DiscIdentity, OnlineRunRequest, PlaylistItem, PlaylistTreeNode, SmartPlaylistId, SyncDeviceId,
    TocSnapshot, TrackId, UiSettings,
};
use sustain_i18n::{gettext, pgettext};

use super::{
    SIDEBAR_DEFAULT_WIDTH, SIDEBAR_MAX_WIDTH, SIDEBAR_MIN_WIDTH, SharedRuntime,
    leading_icon::{self, LeadingIcon},
    sidebar_context::SidebarContextMenu,
};
use crate::STATUS_BAR_INSET;

mod counts;
mod drag_drop;
mod model;
mod row_context;

use counts::SidebarCounts;

pub(crate) use drag_drop::{
    DropPosition, parse_drag_payload, parse_tracks_payload, tracks_drag_payload,
};
use drag_drop::{SharedDropIndicator, attach_drag_and_drop};
pub(crate) use model::playlist_item_icon;
use model::{SidebarTree, row_position, select_item, selected_item};
use row_context::{
    SidebarRowActions, attach_rename_entry_signals, attach_row_context_menu, begin_rename,
};

pub(crate) type SidebarSelectionChangedCallback = Rc<dyn Fn(Option<SidebarSelection>)>;
pub(crate) type SidebarMoveCallback = Rc<dyn Fn(PlaylistItem, PlaylistItem, DropPosition)>;
pub(crate) type SidebarRenameCallback = Rc<dyn Fn(PlaylistItem, String)>;
pub(crate) type SidebarDeleteCallback = Rc<dyn Fn(PlaylistItem)>;
pub(crate) type SidebarTracksDropCallback = Rc<dyn Fn(PlaylistItem, Vec<TrackId>)>;
pub(crate) type SidebarEditSmartPlaylistCallback = Rc<dyn Fn(SmartPlaylistId)>;
/// Invoked when the user picks any item inside the "Analyze"
/// submenu on a playlist or smart playlist sidebar row. The
/// `AnalysisRunRequest` carries either a single capability or the
/// `All` bundle, matching exactly which menu entry was clicked.
pub(crate) type SidebarAnalysisRunCallback = Rc<dyn Fn(PlaylistItem, AnalysisRunRequest)>;
/// Invoked when the user picks any item inside the "Retrieve"
/// submenu on a playlist or smart playlist sidebar row.
pub(crate) type SidebarOnlineRunCallback = Rc<dyn Fn(PlaylistItem, OnlineRunRequest)>;
/// Invoked when the user clicks a removable-sync-target row under the
/// Devices section. Carries the connected device so the panel can render
/// and sync it.
pub(crate) type SidebarDeviceSelectedCallback = Rc<dyn Fn(ConnectedDevice)>;
/// Invoked when the user clicks the eject control on a mounted USB device
/// row. Carries the connected device so the caller can resolve the GIO
/// mount and request a desktop eject/unmount.
pub(crate) type SidebarDeviceEjectCallback = Rc<dyn Fn(ConnectedDevice)>;
/// Sustain300e: al soltar canciones o listas sobre un dispositivo en la barra lateral.
pub(crate) type SidebarDeviceDropCallback = Rc<dyn Fn(ConnectedDevice, String)>;
pub(super) type DeviceDropCallbackHolder = Rc<RefCell<Option<SidebarDeviceDropCallback>>>;
/// Invoked when the user clicks an inserted-audio-CD row under the Devices
/// section. Carries the probed disc snapshot so the CD-import page can
/// render it.
pub(crate) type SidebarCdSelectedCallback = Rc<dyn Fn(TocSnapshot)>;
/// Invoked when the user clicks the eject control on an audio-CD row.
/// Carries the disc snapshot so the caller can resolve and eject the drive.
pub(crate) type SidebarCdEjectCallback = Rc<dyn Fn(TocSnapshot)>;
pub(crate) type SidebarDuplicatesSelectedCallback = Rc<dyn Fn()>;

/// A transient entry shown under the Devices section. The two kinds open
/// different pages — a removable sync target opens the device-sync panel; an
/// inserted audio CD opens the CD-import page — so the row model is typed
/// rather than forcing one shape onto both.
#[derive(Clone)]
pub(crate) enum SidebarDeviceEntry {
    /// A mounted, writable sync target (USB stick, SD card, Android phone).
    SyncTarget(ConnectedDevice),
    /// An inserted, readable audio CD.
    AudioCd(TocSnapshot),
}
/// Queries whether a given analysis capability is enabled globally
/// (i.e. covered by the background sweep). The sidebar renders the
/// matching submenu item insensitive whenever this returns `true`.
pub(crate) type SidebarAnalysisEnabledQuery = Rc<dyn Fn(AnalysisCapability) -> bool>;
/// Queries whether the online retrieval process is running right now.
/// The sidebar renders the Retrieve submenu entries insensitive while
/// it returns `true`; when idle they are clickable regardless of the
/// background toggle so a manual retrieval can re-contact tracks that
/// previously found nothing (issue #61).
pub(crate) type SidebarOnlineBusyQuery = Rc<dyn Fn() -> bool>;

/// The sidebar's top-level selection targets.
///
/// The sidebar drives every top-level navigation choice:
/// - `Music` — the Library → Music row, the whole-library track table.
/// - `Albums` — the Library → Albums row, the album-cover grid.
/// - `Statistics` — the Library → Statistics row, the library-wide
///   diagnostic charts.
/// - `Item` — a row under the Playlists section (regular playlist,
///   smart playlist, or folder).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SidebarSelection {
    Music,
    Albums,
    Statistics,
    Item(PlaylistItem),
}

type MoveCallbackHolder = Rc<RefCell<Option<SidebarMoveCallback>>>;
type RenameCallbackHolder = Rc<RefCell<Option<SidebarRenameCallback>>>;
type DeleteCallbackHolder = Rc<RefCell<Option<SidebarDeleteCallback>>>;
type TracksDropCallbackHolder = Rc<RefCell<Option<SidebarTracksDropCallback>>>;
type EditSmartPlaylistCallbackHolder = Rc<RefCell<Option<SidebarEditSmartPlaylistCallback>>>;

thread_local! {
    /// Sustain300e: "Exportar como JSON…" de una lista inteligente. GTK vive en
    /// un solo hilo; así no hay que pasar otro callback por toda la cadena.
    pub(crate) static EXPORT_SMART_PLAYLIST: RefCell<Option<SidebarEditSmartPlaylistCallback>> =
        const { RefCell::new(None) };
    /// Sustain300e: "Cambiar nombre" en el clic derecho de un dispositivo.
    pub(crate) static RENAME_DEVICE: RefCell<Option<SidebarDeviceEjectCallback>> =
        const { RefCell::new(None) };
    /// Sustain300e: vuelve a dibujar los dispositivos (tras cambiar un nombre).
    pub(crate) static REFRESH_DEVICES: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}
type AnalysisRunCallbackHolder = Rc<RefCell<Option<SidebarAnalysisRunCallback>>>;
type OnlineRunCallbackHolder = Rc<RefCell<Option<SidebarOnlineRunCallback>>>;
type AnalysisEnabledQueryHolder = Rc<RefCell<Option<SidebarAnalysisEnabledQuery>>>;
type OnlineBusyQueryHolder = Rc<RefCell<Option<SidebarOnlineBusyQuery>>>;

type PlaylistsToggleBodies = Rc<RefCell<Vec<gtk::Widget>>>;
type PlaylistsRefreshedCallbackHolder = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

/// Which row under the Library section is currently active. Mutually
/// exclusive with a playlist selection in the list view.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum LibraryRowState {
    #[default]
    Music,
    Albums,
    Statistics,
    /// A playlist (or no row at all) is selected — no library row paints
    /// itself active.
    None,
}

#[derive(Clone)]
pub(crate) struct PlaylistSidebar {
    root: gtk::Box,
    /// Sustain300e: contenedor desplazable único para toda la barra lateral
    /// (Biblioteca, Dispositivos, Genius y Listas) en pantallas 1366×768.
    scroller: gtk::ScrolledWindow,
    content: gtk::Box,
    tree: Rc<SidebarTree>,
    selection: gtk::SingleSelection,
    list_view: gtk::ListView,
    music_row: gtk::Box,
    albums_row: gtk::Box,
    duplicates_row: gtk::Box,
    history_row: gtk::Box,
    statistics_row: gtk::Box,
    counts: SidebarCounts,
    library_state: Rc<Cell<LibraryRowState>>,
    runtime: SharedRuntime,
    on_selection_changed: Rc<RefCell<Option<SidebarSelectionChangedCallback>>>,
    on_move: MoveCallbackHolder,
    on_rename: RenameCallbackHolder,
    on_delete: DeleteCallbackHolder,
    on_tracks_drop: TracksDropCallbackHolder,
    on_edit_smart_playlist: EditSmartPlaylistCallbackHolder,
    on_analysis_run: AnalysisRunCallbackHolder,
    on_online_run: OnlineRunCallbackHolder,
    analysis_enabled_query: AnalysisEnabledQueryHolder,
    online_busy_query: OnlineBusyQueryHolder,
    play_library: LibraryActionHolder,
    shuffle_library: LibraryActionHolder,
    pending_rename: Rc<RefCell<Option<PlaylistItem>>>,
    /// Sustain300e: cabecera y cuerpos plegables de la sección Listas (incluye iTunes DJ).
    playlists_header: gtk::Box,
    playlists_toggle_bodies: PlaylistsToggleBodies,
    on_playlists_refreshed: PlaylistsRefreshedCallbackHolder,
    /// Fold state of the Playlists disclosure section.
    playlists_section_collapsed: Rc<Cell<bool>>,
    /// Static header for the dynamically-rebuilt Devices rows. Hidden with
    /// the body while there are no device rows.
    devices_header: gtk::Box,
    /// Container holding the dynamically-rebuilt Devices rows.
    devices_body: gtk::Box,
    on_device_selected: Rc<RefCell<Option<SidebarDeviceSelectedCallback>>>,
    on_device_eject: Rc<RefCell<Option<SidebarDeviceEjectCallback>>>,
    on_device_drop: DeviceDropCallbackHolder,
    on_cd_selected: Rc<RefCell<Option<SidebarCdSelectedCallback>>>,
    on_cd_eject: Rc<RefCell<Option<SidebarCdEjectCallback>>>,
    /// The transfer badge of each Devices row on screen, by what the row
    /// stands for.
    transfer_badges: Rc<RefCell<Vec<(DeviceRowSubject, gtk::Image)>>>,
    on_duplicates_selected: Rc<RefCell<Option<SidebarDuplicatesSelectedCallback>>>,
    on_history_selected: Rc<RefCell<Option<SidebarDuplicatesSelectedCallback>>>,
    /// The currently highlighted *transient* row (a device today, the
    /// future Duplicates scan), for single-selection CSS. Mutually
    /// exclusive with the persistent highlight.
    active_transient: Rc<RefCell<Option<ActiveTransient>>>,
    /// The persistent selection live just before a transient view took
    /// over. While a transient view is active this is what gets persisted
    /// and restored — never the transient view itself, which could fail
    /// or be costly to re-open at launch.
    persistent_selection: Rc<Cell<SidebarSelection>>,
    /// The selection the previous session ended on, waiting for the library
    /// load that brings the playlists it may name. Any navigation before
    /// then supersedes it.
    launch_selection: Rc<Cell<Option<SidebarSelection>>>,
}

impl PlaylistSidebar {
    pub(crate) fn new(runtime: SharedRuntime, playlists_collapsed: bool) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("playlist-sidebar");
        root.set_vexpand(true);
        root.set_size_request(SIDEBAR_MIN_WIDTH, -1);

        // Sustain300e: toda la barra lateral vive dentro de un único ScrolledWindow
        // para que en 1366×768 las listas al fondo sean siempre accesibles con
        // rueda, arrastre táctil o barra de desplazamiento.
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.set_hexpand(true);

        let library_header = build_static_section_header(&gettext("Library"));
        content.append(&library_header);

        let counts = SidebarCounts::new(
            runtime.clone(),
            runtime.borrow().settings().ui.sidebar_show_counts,
        );
        let music_row = {
            let parts =
                build_standalone_sidebar_row_parts(&gettext("Music"), "audio-x-generic-symbolic");
            parts.content.append(counts.music_label());
            parts.row
        };
        let albums_row = {
            let parts =
                build_standalone_sidebar_row_parts(&gettext("Albums"), "media-optical-symbolic");
            parts.content.append(counts.albums_label());
            parts.row
        };
        let duplicates_row =
            build_standalone_sidebar_row(&gettext("Duplicates"), "edit-copy-symbolic");
        let history_row =
            build_standalone_sidebar_row(&gettext("History"), "document-open-recent-symbolic");
        let statistics_row =
            build_standalone_sidebar_row(&gettext("Statistics"), "sustain300e-statistics-symbolic");
        // Duplicates, History and Statistics are optional library rows, toggled in
        // the Views preferences (History hidden by default in Sustain300e).
        {
            let runtime_ref = runtime.borrow();
            let ui = &runtime_ref.settings().ui;
            duplicates_row.set_visible(ui.sidebar_show_duplicates);
            history_row.set_visible(ui.sidebar_show_history);
            statistics_row.set_visible(ui.sidebar_show_statistics);
        }
        content.append(&music_row);
        content.append(&albums_row);
        content.append(&duplicates_row);
        content.append(&history_row);
        content.append(&statistics_row);

        // Devices section: connected USB sticks / SD cards. Sits between
        // Library and Playlists only when relevant hardware is present.
        // Rows are rebuilt dynamically from device discovery, which runs
        // after first-frame to keep startup cheap.
        let devices_header = build_static_section_header(&gettext("Devices"));
        devices_header.set_visible(false);
        content.append(&devices_header);
        let devices_body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        devices_body.add_css_class("playlist-sidebar-devices");
        devices_body.set_visible(false);
        content.append(&devices_body);
        let on_device_selected: Rc<RefCell<Option<SidebarDeviceSelectedCallback>>> =
            Rc::new(RefCell::new(None));
        let on_device_eject: Rc<RefCell<Option<SidebarDeviceEjectCallback>>> =
            Rc::new(RefCell::new(None));
        let on_device_drop: DeviceDropCallbackHolder = Rc::new(RefCell::new(None));
        let on_cd_selected: Rc<RefCell<Option<SidebarCdSelectedCallback>>> =
            Rc::new(RefCell::new(None));
        let on_cd_eject: Rc<RefCell<Option<SidebarCdEjectCallback>>> = Rc::new(RefCell::new(None));
        let on_duplicates_selected: Rc<RefCell<Option<SidebarDuplicatesSelectedCallback>>> =
            Rc::new(RefCell::new(None));
        let on_history_selected: Rc<RefCell<Option<SidebarDuplicatesSelectedCallback>>> =
            Rc::new(RefCell::new(None));
        let active_transient: Rc<RefCell<Option<ActiveTransient>>> = Rc::new(RefCell::new(None));
        let persistent_selection = Rc::new(Cell::new(SidebarSelection::Music));
        let launch_selection = Rc::new(Cell::new(None));

        let (playlists_header, playlists_caret) =
            build_disclosure_section_header(&gettext("Playlists"));
        content.append(&playlists_header);

        let tree = Rc::new(SidebarTree::new(&runtime.borrow()));
        let selection = gtk::SingleSelection::new(Some(tree.model().clone()));
        selection.set_autoselect(false);
        selection.set_can_unselect(true);

        let on_move: MoveCallbackHolder = Rc::new(RefCell::new(None));
        let on_rename: RenameCallbackHolder = Rc::new(RefCell::new(None));
        let on_delete: DeleteCallbackHolder = Rc::new(RefCell::new(None));
        let on_tracks_drop: TracksDropCallbackHolder = Rc::new(RefCell::new(None));
        let on_edit_smart_playlist: EditSmartPlaylistCallbackHolder = Rc::new(RefCell::new(None));
        let on_analysis_run: AnalysisRunCallbackHolder = Rc::new(RefCell::new(None));
        let on_online_run: OnlineRunCallbackHolder = Rc::new(RefCell::new(None));
        let analysis_enabled_query: AnalysisEnabledQueryHolder = Rc::new(RefCell::new(None));
        let online_busy_query: OnlineBusyQueryHolder = Rc::new(RefCell::new(None));
        let play_library: LibraryActionHolder = Rc::new(RefCell::new(None));
        let shuffle_library: LibraryActionHolder = Rc::new(RefCell::new(None));
        let pending_rename: Rc<RefCell<Option<PlaylistItem>>> = Rc::new(RefCell::new(None));
        let list_view = gtk::ListView::new(
            Some(selection.clone()),
            Some(build_row_factory(
                on_move.clone(),
                on_rename.clone(),
                on_delete.clone(),
                on_tracks_drop.clone(),
                on_edit_smart_playlist.clone(),
                on_analysis_run.clone(),
                on_online_run.clone(),
                analysis_enabled_query.clone(),
                online_busy_query.clone(),
                pending_rename.clone(),
                counts.clone(),
            )),
        );
        list_view.add_css_class("playlist-sidebar-list");
        list_view.set_vexpand(false);
        list_view.set_single_click_activate(false);
        content.append(&list_view);

        let viewport = gtk::Viewport::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
        viewport.set_scroll_to_focus(false);
        viewport.set_child(Some(&content));

        let scroller = gtk::ScrolledWindow::new();
        scroller.add_css_class(STATUS_BAR_INSET);
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_vexpand(true);
        scroller.set_hexpand(true);
        scroller.set_kinetic_scrolling(true);
        scroller.set_propagate_natural_height(false);
        scroller.set_min_content_height(0);
        scroller.set_child(Some(&viewport));
        root.append(&scroller);

        // Wire the Playlists disclosure section. Folding hides the list view
        // itself rather than the enclosing scroller: the scroller
        // keeps `vexpand`, so the now-empty area is held by the scroller
        // instead of letting the list float up under the header.
        let playlists_section_collapsed = Rc::new(Cell::new(playlists_collapsed));
        let playlists_toggle_bodies: PlaylistsToggleBodies = Rc::new(RefCell::new(vec![
            list_view.clone().upcast::<gtk::Widget>(),
        ]));
        let on_playlists_refreshed: PlaylistsRefreshedCallbackHolder = Rc::new(RefCell::new(None));
        connect_section_toggle(
            &playlists_header,
            &playlists_caret,
            playlists_section_collapsed.clone(),
            playlists_toggle_bodies.clone(),
        );

        let library_state = Rc::new(Cell::new(LibraryRowState::Music));
        let on_selection_changed: Rc<RefCell<Option<SidebarSelectionChangedCallback>>> =
            Rc::new(RefCell::new(None));

        connect_library_row(
            &music_row,
            LibraryRowState::Music,
            &music_row,
            &albums_row,
            &statistics_row,
            &library_state,
            &selection,
            &launch_selection,
            on_selection_changed.clone(),
        );
        connect_library_row(
            &albums_row,
            LibraryRowState::Albums,
            &music_row,
            &albums_row,
            &statistics_row,
            &library_state,
            &selection,
            &launch_selection,
            on_selection_changed.clone(),
        );
        connect_library_row(
            &statistics_row,
            LibraryRowState::Statistics,
            &music_row,
            &albums_row,
            &statistics_row,
            &library_state,
            &selection,
            &launch_selection,
            on_selection_changed.clone(),
        );
        connect_selection_signal(
            &selection,
            &music_row,
            &albums_row,
            &statistics_row,
            &library_state,
            &launch_selection,
            on_selection_changed.clone(),
        );

        // Music is the default landing entry for a fresh session.
        // The SingleSelection's default behavior could otherwise pick
        // the first row of the playlist tree as "selected", which
        // would render two rows highlighted simultaneously (Music via
        // its CSS class and a playlist via the list selection). Force
        // an empty playlist selection up front; the Library state is
        // the only thing live at this point.
        music_row.add_css_class("selected");
        selection.set_selected(gtk::INVALID_LIST_POSITION);

        let duplicates_sidebar_row = duplicates_row.clone().upcast::<gtk::Widget>();
        let sidebar_active_transient = active_transient.clone();
        let persistent_selection_for_duplicates = persistent_selection.clone();
        let launch_selection_for_duplicates = launch_selection.clone();
        let library_state_for_duplicates = library_state.clone();
        let selection_for_duplicates = selection.clone();
        let music_row_for_duplicates = music_row.clone();
        let albums_row_for_duplicates = albums_row.clone();
        let statistics_row_for_duplicates = statistics_row.clone();
        let on_selection_changed_for_duplicates = on_selection_changed.clone();
        let on_duplicates_selected_for_gesture = on_duplicates_selected.clone();
        connect_row_activation(&duplicates_row, move |_| {
            activate_transient_view_state(
                TransientSubject::Duplicates,
                &duplicates_sidebar_row,
                &sidebar_active_transient,
                &persistent_selection_for_duplicates,
                &launch_selection_for_duplicates,
                &library_state_for_duplicates,
                &selection_for_duplicates,
                &on_selection_changed_for_duplicates,
                &music_row_for_duplicates,
                &albums_row_for_duplicates,
                &statistics_row_for_duplicates,
            );
            if let Some(callback) = on_duplicates_selected_for_gesture.borrow().as_ref() {
                callback();
            }
        });

        for row in [&music_row, &albums_row] {
            let play = play_library.clone();
            let shuffle = shuffle_library.clone();
            attach_library_row_menu(
                row,
                Rc::new(move || {
                    if let Some(callback) = play.borrow().as_ref() {
                        callback();
                    }
                }),
                Rc::new(move || {
                    if let Some(callback) = shuffle.borrow().as_ref() {
                        callback();
                    }
                }),
            );
        }
        let history_sidebar_row = history_row.clone().upcast::<gtk::Widget>();
        let sidebar_active_transient_for_history = active_transient.clone();
        let persistent_selection_for_history = persistent_selection.clone();
        let launch_selection_for_history = launch_selection.clone();
        let library_state_for_history = library_state.clone();
        let selection_for_history = selection.clone();
        let music_row_for_history = music_row.clone();
        let albums_row_for_history = albums_row.clone();
        let statistics_row_for_history = statistics_row.clone();
        let on_selection_changed_for_history = on_selection_changed.clone();
        let on_history_selected_for_gesture = on_history_selected.clone();
        connect_row_activation(&history_row, move |_| {
            activate_transient_view_state(
                TransientSubject::History,
                &history_sidebar_row,
                &sidebar_active_transient_for_history,
                &persistent_selection_for_history,
                &launch_selection_for_history,
                &library_state_for_history,
                &selection_for_history,
                &on_selection_changed_for_history,
                &music_row_for_history,
                &albums_row_for_history,
                &statistics_row_for_history,
            );
            if let Some(callback) = on_history_selected_for_gesture.borrow().as_ref() {
                callback();
            }
        });

        Self {
            root,
            scroller,
            content,
            tree,
            selection,
            list_view,
            music_row,
            albums_row,
            duplicates_row,
            history_row,
            statistics_row,
            counts,
            library_state,
            runtime,
            on_selection_changed,
            on_move,
            on_rename,
            on_delete,
            on_tracks_drop,
            on_edit_smart_playlist,
            on_analysis_run,
            on_online_run,
            analysis_enabled_query,
            online_busy_query,
            play_library,
            shuffle_library,
            pending_rename,
            playlists_header,
            playlists_toggle_bodies,
            on_playlists_refreshed,
            playlists_section_collapsed,
            devices_header,
            devices_body,
            on_device_selected,
            on_device_eject,
            on_device_drop,
            on_cd_selected,
            on_cd_eject,
            transfer_badges: Rc::new(RefCell::new(Vec::new())),
            on_duplicates_selected,
            on_history_selected,
            active_transient,
            persistent_selection,
            launch_selection,
        }
    }

    /// Library is a static section now; report expanded so any old persisted
    /// collapsed state is cleared on the next settings save.
    pub(crate) fn library_section_collapsed(&self) -> bool {
        false
    }

    /// Whether the Playlists disclosure section is currently folded shut.
    pub(crate) fn playlists_section_collapsed(&self) -> bool {
        self.playlists_section_collapsed.get()
    }

    pub(crate) fn widget(&self) -> gtk::Box {
        self.root.clone()
    }

    /// Sustain300e: Biblioteca → YouTube Music (streaming y descarga a carpeta de entrada).
    pub(crate) fn add_youtube_music_navigation(&self, callback: Rc<dyn Fn()>) {
        let row =
            build_standalone_sidebar_row(&gettext("YouTube Music"), "audio-x-generic-symbolic");
        self.content
            .insert_child_after(&row, Some(&self.albums_row));
        let weak_row = row.downgrade();
        let active = Rc::downgrade(&self.active_transient);
        let persistent = self.persistent_selection.clone();
        let launch = self.launch_selection.clone();
        let library = self.library_state.clone();
        let selection = self.selection.clone();
        let changed = self.on_selection_changed.clone();
        let music = self.music_row.clone();
        let albums = self.albums_row.clone();
        let statistics = self.statistics_row.clone();
        connect_row_activation(&row, move |_| {
            if let Some(row) = weak_row.upgrade()
                && let Some(active) = active.upgrade()
            {
                activate_transient_view_state(
                    TransientSubject::YoutubeMusic,
                    row.upcast_ref(),
                    &active,
                    &persistent,
                    &launch,
                    &library,
                    &selection,
                    &changed,
                    &music,
                    &albums,
                    &statistics,
                );
                callback();
            }
        });
    }

    /// Sustain300e: Biblioteca → Wrapped (web local del historial).
    pub(crate) fn add_wrapped_navigation(&self, callback: Rc<dyn Fn()>) {
        let row =
            build_standalone_sidebar_row(&gettext("Wrapped"), "sustain300e-statistics-symbolic");
        self.content
            .insert_child_after(&row, Some(&self.albums_row));
        let weak_row = row.downgrade();
        let active = Rc::downgrade(&self.active_transient);
        let persistent = self.persistent_selection.clone();
        let launch = self.launch_selection.clone();
        let library = self.library_state.clone();
        let selection = self.selection.clone();
        let changed = self.on_selection_changed.clone();
        let music = self.music_row.clone();
        let albums = self.albums_row.clone();
        let statistics = self.statistics_row.clone();
        connect_row_activation(&row, move |_| {
            if let Some(row) = weak_row.upgrade()
                && let Some(active) = active.upgrade()
            {
                activate_transient_view_state(
                    TransientSubject::Wrapped,
                    row.upcast_ref(),
                    &active,
                    &persistent,
                    &launch,
                    &library,
                    &selection,
                    &changed,
                    &music,
                    &albums,
                    &statistics,
                );
                callback();
            }
        });
    }

    /// Sustain300e: navegación transitoria coherente con dispositivos y duplicados.
    pub(crate) fn add_podcasts_navigation(&self, callback: Rc<dyn Fn()>) {
        let row =
            build_standalone_sidebar_row(&gettext("Podcasts"), "audio-input-microphone-symbolic");
        self.content
            .insert_child_after(&row, Some(&self.albums_row));
        let weak_row = row.downgrade();
        let active = Rc::downgrade(&self.active_transient);
        let persistent = self.persistent_selection.clone();
        let launch = self.launch_selection.clone();
        let library = self.library_state.clone();
        let selection = self.selection.clone();
        let changed = self.on_selection_changed.clone();
        let music = self.music_row.clone();
        let albums = self.albums_row.clone();
        let statistics = self.statistics_row.clone();
        connect_row_activation(&row, move |_| {
            if let Some(row) = weak_row.upgrade()
                && let Some(active) = active.upgrade()
            {
                activate_transient_view_state(
                    TransientSubject::Podcasts,
                    row.upcast_ref(),
                    &active,
                    &persistent,
                    &launch,
                    &library,
                    &selection,
                    &changed,
                    &music,
                    &albums,
                    &statistics,
                );
                callback();
            }
        });
    }

    /// Sustain300e: Biblioteca → Películas (solo visible cuando hay películas o videos caseros).
    pub(crate) fn add_movies_navigation(&self, callback: Rc<dyn Fn()>) -> gtk::Box {
        let row = build_standalone_sidebar_row(&gettext("Movies"), "video-x-generic-symbolic");
        self.content
            .insert_child_after(&row, Some(&self.albums_row));
        let weak_row = row.downgrade();
        let active = Rc::downgrade(&self.active_transient);
        let persistent = self.persistent_selection.clone();
        let launch = self.launch_selection.clone();
        let library = self.library_state.clone();
        let selection = self.selection.clone();
        let changed = self.on_selection_changed.clone();
        let music = self.music_row.clone();
        let albums = self.albums_row.clone();
        let statistics = self.statistics_row.clone();
        connect_row_activation(&row, move |_| {
            if let Some(row) = weak_row.upgrade()
                && let Some(active) = active.upgrade()
            {
                activate_transient_view_state(
                    TransientSubject::Movies,
                    row.upcast_ref(),
                    &active,
                    &persistent,
                    &launch,
                    &library,
                    &selection,
                    &changed,
                    &music,
                    &albums,
                    &statistics,
                );
                callback();
            }
        });
        row
    }

    /// Sustain300e: Biblioteca → Series (solo visible cuando hay episodios de series).
    pub(crate) fn add_tv_shows_navigation(&self, callback: Rc<dyn Fn()>) -> gtk::Box {
        let row = build_standalone_sidebar_row(&gettext("TV Shows"), "tv-symbolic");
        self.content
            .insert_child_after(&row, Some(&self.albums_row));
        let weak_row = row.downgrade();
        let active = Rc::downgrade(&self.active_transient);
        let persistent = self.persistent_selection.clone();
        let launch = self.launch_selection.clone();
        let library = self.library_state.clone();
        let selection = self.selection.clone();
        let changed = self.on_selection_changed.clone();
        let music = self.music_row.clone();
        let albums = self.albums_row.clone();
        let statistics = self.statistics_row.clone();
        connect_row_activation(&row, move |_| {
            if let Some(row) = weak_row.upgrade()
                && let Some(active) = active.upgrade()
            {
                activate_transient_view_state(
                    TransientSubject::TvShows,
                    row.upcast_ref(),
                    &active,
                    &persistent,
                    &launch,
                    &library,
                    &selection,
                    &changed,
                    &music,
                    &albums,
                    &statistics,
                );
                callback();
            }
        });
        row
    }

    /// Sustain300e: navegación transitoria coherente con dispositivos y duplicados.
    pub(crate) fn add_audiobooks_navigation(&self, callback: Rc<dyn Fn()>) {
        let row =
            build_standalone_sidebar_row(&gettext("Audiobooks"), "accessories-dictionary-symbolic");
        self.content
            .insert_child_after(&row, Some(&self.albums_row));
        let weak_row = row.downgrade();
        let active = Rc::downgrade(&self.active_transient);
        let persistent = self.persistent_selection.clone();
        let launch = self.launch_selection.clone();
        let library = self.library_state.clone();
        let selection = self.selection.clone();
        let changed = self.on_selection_changed.clone();
        let music = self.music_row.clone();
        let albums = self.albums_row.clone();
        let statistics = self.statistics_row.clone();
        connect_row_activation(&row, move |_| {
            if let Some(row) = weak_row.upgrade()
                && let Some(active) = active.upgrade()
            {
                activate_transient_view_state(
                    TransientSubject::Audiobooks,
                    row.upcast_ref(),
                    &active,
                    &persistent,
                    &launch,
                    &library,
                    &selection,
                    &changed,
                    &music,
                    &albums,
                    &statistics,
                );
                callback();
            }
        });
    }

    /// Sustain300e: abre artistas con la seleccion lateral transitoria habitual.
    pub(crate) fn add_artists_navigation(&self, callback: Rc<dyn Fn()>) {
        let row = build_standalone_sidebar_row(&gettext("Artists"), "system-users-symbolic");
        self.content
            .insert_child_after(&row, Some(&self.albums_row));
        let weak_row = row.downgrade();
        let active = Rc::downgrade(&self.active_transient);
        let persistent = self.persistent_selection.clone();
        let launch = self.launch_selection.clone();
        let library = self.library_state.clone();
        let selection = self.selection.clone();
        let changed = self.on_selection_changed.clone();
        let music = self.music_row.clone();
        let albums = self.albums_row.clone();
        let statistics = self.statistics_row.clone();
        connect_row_activation(&row, move |_| {
            if let Some(row) = weak_row.upgrade()
                && let Some(active) = active.upgrade()
            {
                activate_transient_view_state(
                    TransientSubject::Artists,
                    row.upcast_ref(),
                    &active,
                    &persistent,
                    &launch,
                    &library,
                    &selection,
                    &changed,
                    &music,
                    &albums,
                    &statistics,
                );
                callback();
            }
        });
    }

    /// Sustain300e: sección "Genius" → "Mezclas Genius" (como iTunes): una vista del área principal, con la
    /// selección lateral transitoria habitual (igual que Artistas).
    pub(crate) fn add_genius_mixes_entry(&self, callback: Rc<dyn Fn()>) {
        let header = build_static_section_header(&gettext("Genius"));
        let row = build_standalone_sidebar_row(&gettext("Genius Mixes"), "view-grid-symbolic");
        self.content
            .insert_child_after(&header, Some(&self.statistics_row));
        self.content.insert_child_after(&row, Some(&header));
        let weak_row = row.downgrade();
        let active = Rc::downgrade(&self.active_transient);
        let persistent = self.persistent_selection.clone();
        let launch = self.launch_selection.clone();
        let library = self.library_state.clone();
        let selection = self.selection.clone();
        let changed = self.on_selection_changed.clone();
        let music = self.music_row.clone();
        let albums = self.albums_row.clone();
        let statistics = self.statistics_row.clone();
        connect_row_activation(&row, move |_| {
            if let Some(row) = weak_row.upgrade()
                && let Some(active) = active.upgrade()
            {
                activate_transient_view_state(
                    TransientSubject::GeniusMixes,
                    row.upcast_ref(),
                    &active,
                    &persistent,
                    &launch,
                    &library,
                    &selection,
                    &changed,
                    &music,
                    &albums,
                    &statistics,
                );
                callback();
            }
        });
    }

    /// Sustain300e: iTunes DJ como primera entrada especial bajo la cabecera LISTAS.
    pub(crate) fn add_itunes_dj_navigation(
        &self,
        callback: Rc<dyn Fn()>,
        on_tracks_drop: Rc<dyn Fn(Vec<TrackId>)>,
    ) {
        let row =
            build_standalone_sidebar_row(&gettext("iTunes DJ"), "media-playlist-shuffle-symbolic");
        self.content
            .insert_child_after(&row, Some(&self.playlists_header));
        row.set_visible(!self.playlists_section_collapsed.get());
        self.playlists_toggle_bodies
            .borrow_mut()
            .push(row.clone().upcast::<gtk::Widget>());

        let weak_row = row.downgrade();
        let active = Rc::downgrade(&self.active_transient);
        let persistent = self.persistent_selection.clone();
        let launch = self.launch_selection.clone();
        let library = self.library_state.clone();
        let selection = self.selection.clone();
        let changed = self.on_selection_changed.clone();
        let music = self.music_row.clone();
        let albums = self.albums_row.clone();
        let statistics = self.statistics_row.clone();
        connect_row_activation(&row, move |_| {
            if let Some(row) = weak_row.upgrade()
                && let Some(active) = active.upgrade()
            {
                activate_transient_view_state(
                    TransientSubject::ItunesDj,
                    row.upcast_ref(),
                    &active,
                    &persistent,
                    &launch,
                    &library,
                    &selection,
                    &changed,
                    &music,
                    &albums,
                    &statistics,
                );
                callback();
            }
        });

        let drop_target = gtk::DropTarget::new(glib::Type::STRING, gdk::DragAction::COPY);
        drop_target.set_preload(true);
        drop_target.connect_motion(|target, _x, _y| {
            let Some(widget) = target.widget() else {
                return gdk::DragAction::empty();
            };
            let is_tracks = target
                .value()
                .and_then(|value| value.get::<String>().ok())
                .and_then(|text| parse_tracks_payload(&text))
                .is_some();
            if is_tracks {
                widget.add_css_class("sidebar-drop-into");
                gdk::DragAction::COPY
            } else {
                widget.remove_css_class("sidebar-drop-into");
                gdk::DragAction::empty()
            }
        });
        drop_target.connect_leave(|target| {
            if let Some(widget) = target.widget() {
                widget.remove_css_class("sidebar-drop-into");
            }
        });
        drop_target.connect_drop(move |target, value, _x, _y| {
            if let Some(widget) = target.widget() {
                widget.remove_css_class("sidebar-drop-into");
            }
            let Ok(text) = value.get::<String>() else {
                return false;
            };
            let Some(track_ids) = parse_tracks_payload(&text) else {
                return false;
            };
            if track_ids.is_empty() {
                return false;
            }
            on_tracks_drop(track_ids);
            true
        });
        row.add_controller(drop_target);
    }

    pub(crate) fn set_playlists_refreshed_callback(&self, callback: Rc<dyn Fn()>) {
        self.on_playlists_refreshed.replace(Some(callback));
    }

    /// Show or hide the optional Library rows and the track counts per
    /// the Views preferences. Called live when the toggles change so the
    /// sidebar updates without a relaunch.
    pub(crate) fn apply_view_settings(&self, ui: &UiSettings) {
        self.duplicates_row.set_visible(ui.sidebar_show_duplicates);
        self.statistics_row.set_visible(ui.sidebar_show_statistics);
        self.history_row.set_visible(ui.sidebar_show_history);
        self.counts.set_shown(ui.sidebar_show_counts);
    }

    /// Recount the tracks of the Music row, the albums of the Albums row,
    /// and the tracks of every list, once idle: after the library or a list
    /// changed.
    pub(crate) fn request_count_refresh(&self) {
        self.counts.request_recount();
    }

    pub(crate) fn set_play_library_callback(&self, callback: Rc<dyn Fn()>) {
        self.play_library.replace(Some(callback));
    }

    pub(crate) fn set_shuffle_library_callback(&self, callback: Rc<dyn Fn()>) {
        self.shuffle_library.replace(Some(callback));
    }

    pub(crate) fn set_selection_changed(&self, callback: SidebarSelectionChangedCallback) {
        let initial = callback.clone();
        self.on_selection_changed.replace(Some(callback));
        initial(self.current_selection());
    }

    pub(crate) fn set_move_callback(&self, callback: SidebarMoveCallback) {
        self.on_move.replace(Some(callback));
    }

    pub(crate) fn set_rename_callback(&self, callback: SidebarRenameCallback) {
        self.on_rename.replace(Some(callback));
    }

    pub(crate) fn set_delete_callback(&self, callback: SidebarDeleteCallback) {
        self.on_delete.replace(Some(callback));
    }

    pub(crate) fn set_tracks_drop_callback(&self, callback: SidebarTracksDropCallback) {
        self.on_tracks_drop.replace(Some(callback));
    }

    /// Sustain300e: "Exportar como JSON…".
    pub(crate) fn set_export_smart_playlist_callback(
        &self,
        callback: SidebarEditSmartPlaylistCallback,
    ) {
        EXPORT_SMART_PLAYLIST.with(|slot| slot.replace(Some(callback)));
    }

    pub(crate) fn set_edit_smart_playlist_callback(
        &self,
        callback: SidebarEditSmartPlaylistCallback,
    ) {
        self.on_edit_smart_playlist.replace(Some(callback));
    }

    pub(crate) fn set_analysis_run_callback(&self, callback: SidebarAnalysisRunCallback) {
        self.on_analysis_run.replace(Some(callback));
    }

    pub(crate) fn set_online_run_callback(&self, callback: SidebarOnlineRunCallback) {
        self.on_online_run.replace(Some(callback));
    }

    pub(crate) fn set_analysis_enabled_query(&self, query: SidebarAnalysisEnabledQuery) {
        self.analysis_enabled_query.replace(Some(query));
    }

    pub(crate) fn set_online_busy_query(&self, query: SidebarOnlineBusyQuery) {
        self.online_busy_query.replace(Some(query));
    }

    pub(crate) fn set_device_selected_callback(&self, callback: SidebarDeviceSelectedCallback) {
        self.on_device_selected.replace(Some(callback));
    }

    pub(crate) fn set_device_eject_callback(&self, callback: SidebarDeviceEjectCallback) {
        self.on_device_eject.replace(Some(callback));
    }

    /// Sustain300e: callback al soltar canciones o listas sobre un dispositivo.
    pub(crate) fn set_device_drop_callback(&self, callback: SidebarDeviceDropCallback) {
        self.on_device_drop.replace(Some(callback));
    }

    pub(crate) fn set_cd_selected_callback(&self, callback: SidebarCdSelectedCallback) {
        self.on_cd_selected.replace(Some(callback));
    }

    pub(crate) fn set_cd_eject_callback(&self, callback: SidebarCdEjectCallback) {
        self.on_cd_eject.replace(Some(callback));
    }

    /// Re-activate the persistent selection that preceded a transient view.
    /// Used when a transient view's backing hardware goes away (an audio CD
    /// is ejected, a sync device is unplugged) while that view is on screen:
    /// the page is no longer meaningful, so we fall back to the library row
    /// or playlist the user was on before. Re-selecting fires the normal
    /// selection-changed path, which switches the content area and clears the
    /// (already-stale) transient highlight.
    pub(crate) fn restore_persistent_selection(&self) {
        self.select(self.persistent_selection.get());
    }

    /// Land on `selection`, the one the previous session ended on, once
    /// [`Self::apply_launch_selection`] runs at the end of the library
    /// load — unless the user navigates first. Until then it is what
    /// [`Self::persisted_selection`] reports, so a session closed during
    /// the load keeps it.
    pub(crate) fn defer_launch_selection(&self, selection: SidebarSelection) {
        self.launch_selection.set(Some(selection));
    }

    /// Select the deferred launch selection, if no navigation superseded it.
    pub(crate) fn apply_launch_selection(&self) {
        if let Some(selection) = self.launch_selection.take() {
            self.select(selection);
        }
    }

    fn select(&self, selection: SidebarSelection) {
        match selection {
            SidebarSelection::Music => self.select_music(),
            SidebarSelection::Albums => self.select_albums(),
            SidebarSelection::Statistics => self.select_statistics(),
            // `select_item` falls back to Music if the playlist is gone.
            SidebarSelection::Item(item) => self.select_item(item),
        }
    }

    pub(crate) fn set_duplicates_selected_callback(
        &self,
        callback: SidebarDuplicatesSelectedCallback,
    ) {
        self.on_duplicates_selected.replace(Some(callback));
    }

    pub(crate) fn set_history_selected_callback(
        &self,
        callback: SidebarDuplicatesSelectedCallback,
    ) {
        self.on_history_selected.replace(Some(callback));
    }

    /// Rebuild the Devices section from the current set of transient
    /// entries — removable sync targets and inserted audio CDs. A device
    /// whose view is shown keeps its highlight on its new row; Duplicates,
    /// not a Devices row, keeps its own.
    pub(crate) fn set_devices(&self, entries: &[SidebarDeviceEntry]) {
        while let Some(child) = self.devices_body.first_child() {
            self.devices_body.remove(&child);
        }
        self.transfer_badges.borrow_mut().clear();
        let has_devices = !entries.is_empty();
        self.devices_header.set_visible(has_devices);
        self.devices_body.set_visible(has_devices);

        if entries.is_empty() {
            return;
        }

        for entry in entries {
            let row = match entry {
                SidebarDeviceEntry::SyncTarget(device) => {
                    let icon = match device.kind {
                        DeviceKind::Android => "phone-symbolic",
                        DeviceKind::UsbDrive => "drive-removable-media-symbolic",
                        DeviceKind::Ipod => "multimedia-player-symbolic",
                    };
                    let row_parts = build_standalone_sidebar_row_parts(&device.label, icon);
                    // Sustain300e: miniatura del modelo real, como en iTunes.
                    if let (DeviceKind::Ipod, DeviceTarget::Filesystem { mount_path }) =
                        (device.kind, &device.target)
                        && let Some(image) =
                            crate::ipod_card::ipod_image(&crate::ipod_card::read_facts(mount_path))
                        && let Some(old_icon) = row_parts.content.first_child()
                    {
                        let thumbnail = gtk::Image::from_file(image);
                        thumbnail.set_pixel_size(20);
                        thumbnail.add_css_class("playlist-sidebar-icon");
                        row_parts.content.remove(&old_icon);
                        row_parts.content.prepend(&thumbnail);
                    }
                    let row = row_parts.row;
                    let sync_badge = sidebar_transfer_badge(&gettext("Syncing"));
                    row_parts.content.append(&sync_badge);
                    self.transfer_badges
                        .borrow_mut()
                        .push((DeviceRowSubject::SyncTarget(device.id.clone()), sync_badge));
                    if matches!(device.kind, DeviceKind::UsbDrive | DeviceKind::Ipod)
                        && matches!(&device.target, DeviceTarget::Filesystem { .. })
                    {
                        let eject = sidebar_eject_button({
                            let sidebar = self.clone();
                            let device = device.clone();
                            move || {
                                if let Some(callback) = sidebar.on_device_eject.borrow().as_ref() {
                                    callback(device.clone());
                                }
                            }
                        });
                        row_parts.content.append(&eject);
                    }
                    attach_device_rename_menu(&row, device, self.on_device_eject.clone());
                    drag_drop::attach_device_drop_target(
                        row.upcast_ref(),
                        device.clone(),
                        self.on_device_drop.clone(),
                        Rc::new(RefCell::new(None)),
                    );
                    let subject = DeviceRowSubject::SyncTarget(device.id.clone());
                    self.rebind_active_device_row(&subject, &row);
                    let sidebar = self.clone();
                    let device = device.clone();
                    connect_row_activation(&row, move |sidebar_row| {
                        sidebar.activate_transient_view(
                            TransientSubject::Device(subject.clone()),
                            sidebar_row,
                        );
                        if let Some(callback) = sidebar.on_device_selected.borrow().as_ref() {
                            callback(device.clone());
                        }
                    });
                    row
                }
                SidebarDeviceEntry::AudioCd(snapshot) => {
                    let row_parts = build_standalone_sidebar_row_parts(
                        &gettext("Audio CD"),
                        "media-optical-symbolic",
                    );
                    let row = row_parts.row;
                    let rip_badge = sidebar_transfer_badge(&gettext("Importing"));
                    row_parts.content.append(&rip_badge);
                    self.transfer_badges
                        .borrow_mut()
                        .push((DeviceRowSubject::Disc(snapshot.identity()), rip_badge));
                    let eject = sidebar_eject_button({
                        let sidebar = self.clone();
                        let snapshot = snapshot.clone();
                        move || {
                            if let Some(callback) = sidebar.on_cd_eject.borrow().as_ref() {
                                callback(snapshot.clone());
                            }
                        }
                    });
                    row_parts.content.append(&eject);
                    let subject = DeviceRowSubject::Disc(snapshot.identity());
                    self.rebind_active_device_row(&subject, &row);
                    let sidebar = self.clone();
                    let snapshot = snapshot.clone();
                    connect_row_activation(&row, move |sidebar_row| {
                        sidebar.activate_transient_view(
                            TransientSubject::Device(subject.clone()),
                            sidebar_row,
                        );
                        if let Some(callback) = sidebar.on_cd_selected.borrow().as_ref() {
                            callback(snapshot.clone());
                        }
                    });
                    row
                }
            };
            self.devices_body.append(&row);
        }
        self.refresh_transfer_badges();
    }

    /// Show the transfer badge on the Devices rows the runtime is moving
    /// music through — the Audio CD being ripped (#197), the device being
    /// synced — and on no other: a sync icon turning on green, as iTunes
    /// marks a disc it imports or a device it syncs. Called when a rip or
    /// a sync starts or ends; rebuilt rows take it up themselves.
    pub(crate) fn refresh_transfer_badges(&self) {
        let (ripping, syncing) = {
            let runtime = self.runtime.borrow();
            (
                runtime.ripping_disc().cloned(),
                runtime.syncing_device().cloned(),
            )
        };
        self.show_transfer_badges(ripping.as_ref(), syncing.as_ref());
    }

    fn show_transfer_badges(&self, ripping: Option<&DiscIdentity>, syncing: Option<&SyncDeviceId>) {
        for (subject, badge) in self.transfer_badges.borrow().iter() {
            badge.set_visible(match subject {
                DeviceRowSubject::Disc(disc) => ripping == Some(disc),
                DeviceRowSubject::SyncTarget(device) => syncing == Some(device),
            });
        }
    }

    /// Make `row` the sidebar's sole active highlight on behalf of a
    /// *transient* view — a connected device or the deferred Duplicates
    /// scan. The persistent selection
    /// (Music / Albums / a playlist) that was live is visually
    /// deactivated but remembered, so it — not this transient view — is
    /// what [`Self::persisted_selection`] reports and what is restored on
    /// the next launch. Transient views are never persisted: re-opening
    /// one at startup could fail (the device is gone) or be expensive.
    fn activate_transient_view(&self, subject: TransientSubject, row: &gtk::Widget) {
        activate_transient_view_state(
            subject,
            row,
            &self.active_transient,
            &self.persistent_selection,
            &self.launch_selection,
            &self.library_state,
            &self.selection,
            &self.on_selection_changed,
            &self.music_row,
            &self.albums_row,
            &self.statistics_row,
        );
    }

    /// Drop the transient-view highlight — called when a persistent
    /// sidebar surface (a library row or a playlist) becomes active.
    pub(crate) fn clear_transient_highlight(&self) {
        if let Some(previous) = self.active_transient.borrow_mut().take() {
            previous.row.remove_css_class("selected");
        }
    }

    /// Move the highlight of the shown device's view onto `row`, the row a
    /// Devices rebuild made for `subject`, if `subject` is that device.
    fn rebind_active_device_row(&self, subject: &DeviceRowSubject, row: &gtk::Box) {
        let mut active = self.active_transient.borrow_mut();
        if let Some(active) = active.as_mut()
            && active.subject == TransientSubject::Device(subject.clone())
        {
            row.add_css_class("selected");
            active.row = row.clone().upcast();
        }
    }

    /// The selection to persist and restore on launch. Before the launch
    /// selection is applied this is that selection. While a transient view
    /// is active this is the persistent selection that preceded it (never
    /// the transient view itself); otherwise it is the live selection.
    pub(crate) fn persisted_selection(&self) -> Option<SidebarSelection> {
        if let Some(selection) = self.launch_selection.get() {
            Some(selection)
        } else if self.active_transient.borrow().is_some() {
            Some(self.persistent_selection.get())
        } else {
            self.current_selection()
        }
    }

    /// Arm an inline rename for `item` on the next bind that matches it.
    /// Designed for the "create then immediately name" flow: callers set this
    /// before calling [`Self::refresh`], which brings the new row into view,
    /// so it enters edit mode the moment it is bound.
    pub(crate) fn arm_pending_rename(&self, item: PlaylistItem) {
        *self.pending_rename.borrow_mut() = Some(item);
    }

    pub(crate) fn current_selection(&self) -> Option<SidebarSelection> {
        current_selection(self.library_state.get(), &self.selection)
    }

    pub(crate) fn select_music(&self) {
        self.activate_library_row(LibraryRowState::Music);
    }

    pub(crate) fn select_albums(&self) {
        self.activate_library_row(LibraryRowState::Albums);
    }

    pub(crate) fn select_statistics(&self) {
        self.activate_library_row(LibraryRowState::Statistics);
    }

    pub(crate) fn select_item(&self, item: PlaylistItem) {
        self.launch_selection.set(None);
        self.library_state.set(LibraryRowState::None);
        self.paint_library_rows();
        if !select_item(&self.selection, item) {
            // The playlist no longer exists (e.g. deleted between
            // sessions). Fall back to the default landing surface.
            self.activate_library_row(LibraryRowState::Music);
        }
    }

    fn activate_library_row(&self, target: LibraryRowState) {
        self.launch_selection.set(None);
        self.library_state.set(target);
        self.paint_library_rows();
        self.selection.set_selected(gtk::INVALID_LIST_POSITION);
        if let Some(callback) = self.on_selection_changed.borrow().as_ref() {
            callback(self.current_selection());
        }
    }

    /// Paint the `.selected` CSS class onto exactly the Library row that
    /// matches the current [`LibraryRowState`], clearing it from the
    /// others. Centralised so adding a row (Statistics) does not multiply
    /// the per-call-site class juggling.
    fn paint_library_rows(&self) {
        let state = self.library_state.get();
        set_row_selected(&self.music_row, state == LibraryRowState::Music);
        set_row_selected(&self.albums_row, state == LibraryRowState::Albums);
        set_row_selected(&self.statistics_row, state == LibraryRowState::Statistics);
    }

    pub(crate) fn install_context_menu(&self, menu: SidebarContextMenu) {
        menu.install_on(self.root.upcast_ref::<gtk::Widget>());
    }

    /// Rebuild the tree from the runtime's playlists, folders, and smart
    /// playlists, keeping the selected item selected.
    ///
    /// The selection callback fires only when the selection itself
    /// changes — the selected item was deleted, so the sidebar falls back
    /// to Music. A refresh that keeps the shown item does not announce it
    /// again: that would rebuild its view, losing the scroll position,
    /// selection, and column sort. A caller whose change alters what the
    /// shown item displays (its name, its rules) updates that view itself.
    pub(crate) fn refresh(&self) {
        let transient_active = self.active_transient.borrow().is_some();
        let previous = self.current_selection();
        let rename = *self.pending_rename.borrow();
        // Sustain300e: conservar la posición de desplazamiento de la barra lateral
        // tras recargar el árbol de listas.
        let scroll_position = self.scroller.vadjustment().value();
        // Suppress the selection callback while we update the tree and
        // restore the previous selection. A splice over the selected row
        // and `select_item` each emit `selected_notify` synchronously, and
        // the connected notify handler would otherwise fire the callback
        // up to twice — each call rebuilds the playlists table, which
        // dominates refresh cost on a large library. Suspend, do the
        // surgery, restore, and fire the callback at most once, with the
        // final selection.
        let row_focus_taken = self.take_row_focus();
        let suspended = self.on_selection_changed.borrow_mut().take();
        self.tree.update(&self.runtime.borrow());
        self.counts.request_recount();
        match previous {
            Some(SidebarSelection::Item(item)) => {
                self.library_state.set(LibraryRowState::None);
                self.paint_library_rows();
                if !select_item(&self.selection, item) {
                    self.library_state.set(LibraryRowState::Music);
                    self.paint_library_rows();
                }
            }
            Some(SidebarSelection::Music)
            | Some(SidebarSelection::Albums)
            | Some(SidebarSelection::Statistics)
            | None => {
                // The library-row CSS state was left untouched; only
                // ensure the playlist list view shows no selection.
                self.selection.set_selected(gtk::INVALID_LIST_POSITION);
            }
        }
        *self.on_selection_changed.borrow_mut() = suspended;
        if row_focus_taken {
            // GTK's focus tracker kept the focused row's position through
            // the update, so this lands on the same row, or on the one
            // that took a removed row's place, without scrolling.
            self.list_view.grab_focus();
        }
        if let Some(item) = rename {
            self.reveal_rename(item);
        } else {
            let vadj = self.scroller.vadjustment();
            let max_scroll = (vadj.upper() - vadj.page_size()).max(vadj.lower());
            vadj.set_value(scroll_position.clamp(vadj.lower(), max_scroll));
        }
        if let Some(callback) = self.on_playlists_refreshed.borrow().as_ref() {
            callback();
        }
        let selection = self.current_selection();
        if transient_active || selection == previous {
            // A transient view owns the content area, or the shown item
            // survived the rebuild: keep the current page as it is.
            return;
        }
        if let Some(callback) = self.on_selection_changed.borrow().as_ref() {
            callback(selection);
        }
    }

    /// Scroll the row of a rename armed for this refresh into view. The
    /// update may have bound the row, opening its entry, already; a row
    /// far from the shown ones gets bound by the scroll. An item the tree
    /// does not show disarms the rename, lest a later scroll open one the
    /// user no longer expects.
    fn reveal_rename(&self, item: PlaylistItem) {
        match row_position(self.tree.model(), item) {
            Some(position) => {
                self.list_view
                    .scroll_to(position, gtk::ListScrollFlags::NONE, None);
            }
            None => *self.pending_rename.borrow_mut() = None,
        }
    }

    /// Take keyboard focus off the playlist list, ahead of a tree update
    /// that may replace the focused row: GTK refocuses a list from its
    /// start, scrolling it to the top, when the focused row goes away.
    /// Returns whether the list held focus.
    fn take_row_focus(&self) -> bool {
        let Some(root) = self.list_view.root() else {
            return false;
        };
        if !root
            .focus()
            .is_some_and(|focus| focus.is_ancestor(&self.list_view))
        {
            return false;
        }
        root.set_focus(None::<&gtk::Widget>);
        true
    }
}

/// Make a standalone sidebar row (a Library destination, a Devices row)
/// activate on a primary click, and on Enter once focused, both through
/// `on_activate`. Not Space: that is play/pause everywhere.
///
/// The handler reaches its row through the controller rather than a
/// captured clone: the row owns its controllers, so a clone would keep
/// every row a device refresh removes alive.
fn connect_row_activation(row: &gtk::Box, on_activate: impl Fn(&gtk::Widget) + 'static) {
    let on_activate = Rc::new(on_activate);
    row.set_focusable(true);

    let gesture = gtk::GestureClick::new();
    gesture.set_button(gdk::BUTTON_PRIMARY);
    let on_click = on_activate.clone();
    // Sustain300e: esperar a soltar deja reconocer la pulsacion larga antes de navegar.
    gesture.connect_released(move |gesture, _n_press, _x, _y| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
        if let Some(row) = gesture.widget() {
            on_click(&row);
        }
    });
    row.add_controller(gesture);

    let keys = gtk::ShortcutController::new();
    keys.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("Return|KP_Enter"),
        Some(gtk::CallbackAction::new(move |row, _| {
            on_activate(row);
            glib::Propagation::Stop
        })),
    ));
    row.add_controller(keys);
}

/// Builds a standalone top-level sidebar row (Music, Albums, Devices, …).
///
/// Rendered with the same `.playlist-sidebar-row` styling as a playlist
/// row so the Library, Devices, and Playlists sections present a uniform list of
/// selectable items.
fn build_standalone_sidebar_row(label_text: &str, icon_name: &str) -> gtk::Box {
    build_standalone_sidebar_row_parts(label_text, icon_name).row
}

struct StandaloneSidebarRowParts {
    row: gtk::Box,
    content: gtk::Box,
}

fn build_standalone_sidebar_row_parts(
    label_text: &str,
    icon_name: &str,
) -> StandaloneSidebarRowParts {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    row.add_css_class("playlist-sidebar-row");

    let content = gtk::Box::new(gtk::Orientation::Horizontal, SIDEBAR_ROW_SPACING);
    content.set_hexpand(true);

    let icon = gtk::Image::from_icon_name(icon_name);
    icon.add_css_class("playlist-sidebar-icon");

    let label = gtk::Label::new(Some(label_text));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);

    content.append(&icon);
    content.append(&label);
    row.append(&content);

    StandaloneSidebarRowParts { row, content }
}

type LibraryActionHolder = Rc<RefCell<Option<Rc<dyn Fn()>>>>;
type LibraryRowPopup = Rc<dyn Fn(&gtk::Widget, f64, f64)>;

/// Context menu for the Music and Albums rows in the sidebar: Play and
/// Shuffle (#454, port of 849b150b).
fn attach_library_row_menu(row: &gtk::Box, play: Rc<dyn Fn()>, shuffle: Rc<dyn Fn()>) {
    let popup: LibraryRowPopup = Rc::new(move |row, x, y| {
        const GROUP: &str = "library-row";
        let action_group = gio::SimpleActionGroup::new();
        let menu = gio::Menu::new();
        for (name, label, run) in [
            ("play", pgettext("playback control", "Play"), play.clone()),
            (
                "shuffle",
                pgettext("playback control", "Shuffle"),
                shuffle.clone(),
            ),
        ] {
            let action = gio::SimpleAction::new(name, None);
            action.connect_activate(move |_, _| run());
            action_group.add_action(&action);
            menu.append(Some(&label), Some(&format!("{GROUP}.{name}")));
        }
        row.insert_action_group(GROUP, Some(&action_group));
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        popover.set_has_arrow(false);
        popover.set_parent(row);
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.connect_closed(|popover| {
            let popover = popover.clone();
            glib::idle_add_local_once(move || popover.unparent());
        });
        popover.popup();
    });

    let gesture = gtk::GestureClick::new();
    gesture.set_button(gdk::BUTTON_SECONDARY);
    let popup_on_click = popup.clone();
    gesture.connect_pressed(move |gesture, _n_press, x, y| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
        if let Some(row) = gesture.widget() {
            popup_on_click(&row, x, y);
        }
    });
    row.add_controller(gesture);

    let keys = gtk::ShortcutController::new();
    keys.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("Menu|<Shift>F10"),
        Some(gtk::CallbackAction::new(move |row, _| {
            popup(row, 0.0, f64::from(row.height()));
            glib::Propagation::Stop
        })),
    ));
    row.add_controller(keys);
}

/// Trailing eject control for transient device rows. It is a flat per-row
/// affordance and claims the press before the row's own select gesture, so
/// clicking eject never also opens the device/CD page.
/// Sustain300e: clic derecho en un dispositivo, "Cambiar nombre". El nombre se guarda en Sustain y se
/// escribe en el iPod (nombre de su lista maestra) en la siguiente sincronización.
fn attach_device_rename_menu(
    row: &impl IsA<gtk::Widget>,
    device: &ConnectedDevice,
    on_eject: Rc<RefCell<Option<SidebarDeviceEjectCallback>>>,
) {
    let device = device.clone();
    crate::track_context::connect_context_gestures(row, move |gesture, x, y| {
        let Some(anchor) = gesture.widget() else {
            return;
        };
        gesture.set_state(gtk::EventSequenceState::Claimed);
        let popover = gtk::Popover::new();
        popover.set_parent(&anchor);
        popover.add_css_class("itunes-context-menu");
        popover.set_has_arrow(false);
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        let button = gtk::Button::with_label(&gettext("Rename"));
        button.add_css_class("flat");
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&button);
        if matches!(device.kind, DeviceKind::UsbDrive | DeviceKind::Ipod)
            && matches!(&device.target, DeviceTarget::Filesystem { .. })
        {
            content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            let eject = gtk::Button::with_label(&gettext("Eject"));
            eject.add_css_class("flat");
            let device = device.clone();
            let on_eject = on_eject.clone();
            let weak = popover.downgrade();
            eject.connect_clicked(move |_| {
                if let Some(popover) = weak.upgrade() {
                    popover.popdown();
                }
                if let Some(callback) = on_eject.borrow().as_ref() {
                    callback(device.clone());
                }
            });
            content.append(&eject);
        }
        let device = device.clone();
        let weak = popover.downgrade();
        button.connect_clicked(move |_| {
            if let Some(popover) = weak.upgrade() {
                popover.popdown();
            }
            RENAME_DEVICE.with(|slot| {
                if let Some(callback) = slot.borrow().as_ref() {
                    callback(device.clone());
                }
            });
        });
        popover.set_child(Some(&content));
        popover.connect_closed(|popover| {
            let popover = popover.clone();
            glib::idle_add_local_once(move || popover.unparent());
        });
        popover.popup();
    });
}

fn sidebar_eject_button(on_eject: impl Fn() + 'static) -> gtk::Button {
    let eject = gtk::Button::from_icon_name("media-eject-symbolic");
    eject.add_css_class("flat");
    eject.add_css_class("playlist-sidebar-eject");
    eject.set_tooltip_text(Some(&gettext("Eject")));
    eject.set_valign(gtk::Align::Center);
    // The button's own activation, so Enter ejects as a click does. Its press is claimed before the row's gesture sees it, so a
    // click ejects without also opening the row.
    let on_eject = Rc::new(on_eject);
    eject.connect_clicked({
        let on_eject = on_eject.clone();
        move |_| on_eject()
    });
    // Sustain300e: con el ratón, expulsar al presionar y reclamar el evento en la fase de captura; si no, la fila
    // lo toma (selecciona el dispositivo y redibuja) y el botón nunca recibía su clic completo.
    let press = gtk::GestureClick::new();
    press.set_button(gdk::BUTTON_PRIMARY);
    press.set_propagation_phase(gtk::PropagationPhase::Capture);
    press.connect_pressed(move |gesture, _, _, _| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
        on_eject();
    });
    eject.add_controller(press);
    eject
}

/// The transient view the sidebar highlights: identified by what it
/// shows, not by its row, so a rebuild of the Devices rows keeps it.
#[derive(Clone, Debug, PartialEq)]
enum TransientSubject {
    Artists,
    /// Sustain300e: Genius → Mezclas Genius.
    GeniusMixes,
    Podcasts,
    /// Sustain300e: Biblioteca → YouTube Music.
    YoutubeMusic,
    /// Sustain300e: Biblioteca → Wrapped.
    Wrapped,
    /// Sustain300e: Listas → iTunes DJ.
    ItunesDj,
    Movies,
    TvShows,
    Audiobooks,
    Duplicates,
    History,
    Device(DeviceRowSubject),
}

/// The shown transient view and the row that currently stands for it.
struct ActiveTransient {
    subject: TransientSubject,
    row: gtk::Widget,
}

/// What a Devices row stands for, so a transfer badge lands on its row.
#[derive(Clone, Debug, PartialEq)]
enum DeviceRowSubject {
    Disc(DiscIdentity),
    SyncTarget(SyncDeviceId),
}

/// The badge a Devices row shows while music moves through it — a disc
/// ripped, a device synced; it turns by a CSS animation. `tooltip` names
/// the transfer.
fn sidebar_transfer_badge(tooltip: &str) -> gtk::Image {
    let badge = gtk::Image::from_icon_name("view-refresh-symbolic");
    badge.set_pixel_size(12);
    badge.add_css_class("device-analysis-badge");
    badge.add_css_class("ok");
    badge.add_css_class("playlist-sidebar-transfer-badge");
    badge.set_tooltip_text(Some(tooltip));
    badge.set_valign(gtk::Align::Center);
    badge
}

/// Builds a non-interactive sidebar section header, used for sections that
/// are always expanded when visible.
fn build_static_section_header(text: &str) -> gtk::Box {
    let header = build_section_header_row();
    let label = build_section_header_label(text);
    header.append(&label);
    header
}

/// Builds a clickable disclosure header for a sidebar section. The small
/// label is followed by a caret that reflects (and toggles) whether the
/// section is folded. Returns the header row and its caret image; the caller
/// wires the fold behaviour via [`connect_section_toggle`].
///
/// The whole row is the click/focus target. It is focusable so the
/// Left/Right arrow keys can drive the fold once the header is focused.
fn build_disclosure_section_header(text: &str) -> (gtk::Box, gtk::Image) {
    let header = build_section_header_row();
    header.add_css_class("playlist-sidebar-section-header-toggle");
    header.set_focusable(true);

    let label = build_section_header_label(text);
    header.append(&label);

    let caret = gtk::Image::from_icon_name(SECTION_EXPANDED_ICON);
    caret.add_css_class("playlist-sidebar-section-caret");
    header.append(&caret);

    (header, caret)
}

fn build_section_header_row() -> gtk::Box {
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    header.add_css_class("playlist-sidebar-section-header-row");
    header.set_hexpand(true);
    header
}

fn build_section_header_label(text: &str) -> gtk::Label {
    // Sustain300e: cabeceras en mayúsculas pequeñas como iTunes (BIBLIOTECA, LISTAS…).
    let label = gtk::Label::new(Some(&text.to_uppercase()));
    label.add_css_class("playlist-sidebar-section-header");
    label.set_xalign(0.0);
    label
}

/// Caret icon for an expanded (open) disclosure section — points down.
const SECTION_EXPANDED_ICON: &str = "pan-down-symbolic";
/// Caret icon for a collapsed (folded) disclosure section — points to
/// the inline-end edge (right in LTR).
const SECTION_COLLAPSED_ICON: &str = "pan-end-symbolic";
/// Space between a sidebar row's icon, name and count. A playlist row's
/// icon is drawn by [`LeadingIcon`], which keeps the same space.
const SIDEBAR_ROW_SPACING: i32 = leading_icon::SPACING;

/// Paints a section's current fold state: swaps the caret glyph and
/// shows or hides every body widget belonging to the section.
fn apply_section_visual(caret: &gtk::Image, bodies: &PlaylistsToggleBodies, collapsed: bool) {
    caret.set_icon_name(Some(if collapsed {
        SECTION_COLLAPSED_ICON
    } else {
        SECTION_EXPANDED_ICON
    }));
    for body in bodies.borrow().iter() {
        body.set_visible(!collapsed);
    }
}

/// Wires a disclosure header so that clicking it (or pressing
/// Enter/Space while it is focused) toggles the section, while Left
/// folds and Right unfolds it. `collapsed` is the persisted fold cell;
/// `bodies` are the widgets shown only while the section is open. The
/// initial visual state is applied immediately from `collapsed`.
fn connect_section_toggle(
    header: &gtk::Box,
    caret: &gtk::Image,
    collapsed: Rc<Cell<bool>>,
    bodies: PlaylistsToggleBodies,
) {
    apply_section_visual(caret, &bodies, collapsed.get());

    let set_collapsed: Rc<dyn Fn(bool)> = {
        let caret = caret.clone();
        let collapsed = collapsed.clone();
        let bodies = bodies.clone();
        Rc::new(move |want: bool| {
            if collapsed.get() == want {
                return;
            }
            collapsed.set(want);
            apply_section_visual(&caret, &bodies, want);
        })
    };

    let gesture = gtk::GestureClick::new();
    gesture.set_button(gdk::BUTTON_PRIMARY);
    {
        let header = header.clone();
        let set_collapsed = set_collapsed.clone();
        let collapsed = collapsed.clone();
        gesture.connect_pressed(move |gesture, _n_press, _x, _y| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            // Take focus so the arrow-key controller below acts on this
            // header immediately after a click.
            header.grab_focus();
            set_collapsed(!collapsed.get());
        });
    }
    header.add_controller(gesture);

    let keys = gtk::EventControllerKey::new();
    {
        let set_collapsed = set_collapsed.clone();
        keys.connect_key_pressed(move |_controller, key, _code, _modifiers| match key {
            gdk::Key::Left => {
                set_collapsed(true);
                glib::Propagation::Stop
            }
            gdk::Key::Right => {
                set_collapsed(false);
                glib::Propagation::Stop
            }
            gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space => {
                set_collapsed(!collapsed.get());
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
    }
    header.add_controller(keys);
}

/// Toggle the `.selected` highlight on a single Library row.
fn set_row_selected(row: &gtk::Box, selected: bool) {
    if selected {
        row.add_css_class("selected");
    } else {
        row.remove_css_class("selected");
    }
}

/// Paint the `.selected` highlight onto the row matching `state`, clearing
/// it from the others. The free-function counterpart of
/// [`PlaylistSidebar::paint_library_rows`], used by the per-row click
/// gesture and the selection-change signal, which hold the rows directly
/// rather than `&self`.
fn paint_library_rows(
    state: LibraryRowState,
    music_row: &gtk::Box,
    albums_row: &gtk::Box,
    statistics_row: &gtk::Box,
) {
    set_row_selected(music_row, state == LibraryRowState::Music);
    set_row_selected(albums_row, state == LibraryRowState::Albums);
    set_row_selected(statistics_row, state == LibraryRowState::Statistics);
}

/// Map a Library row's state to the selection it represents. Returns
/// `None` for [`LibraryRowState::None`], which is not a row.
fn library_row_selection(state: LibraryRowState) -> Option<SidebarSelection> {
    match state {
        LibraryRowState::Music => Some(SidebarSelection::Music),
        LibraryRowState::Albums => Some(SidebarSelection::Albums),
        LibraryRowState::Statistics => Some(SidebarSelection::Statistics),
        LibraryRowState::None => None,
    }
}

fn current_selection(
    library_state: LibraryRowState,
    selection: &gtk::SingleSelection,
) -> Option<SidebarSelection> {
    library_row_selection(library_state)
        .or_else(|| selected_item(selection).map(SidebarSelection::Item))
}

#[allow(clippy::too_many_arguments)]
fn activate_transient_view_state(
    subject: TransientSubject,
    row: &gtk::Widget,
    active_transient: &Rc<RefCell<Option<ActiveTransient>>>,
    persistent_selection: &Rc<Cell<SidebarSelection>>,
    launch_selection: &Rc<Cell<Option<SidebarSelection>>>,
    library_state: &Rc<Cell<LibraryRowState>>,
    selection: &gtk::SingleSelection,
    on_selection_changed: &Rc<RefCell<Option<SidebarSelectionChangedCallback>>>,
    music_row: &gtk::Box,
    albums_row: &gtk::Box,
    statistics_row: &gtk::Box,
) {
    launch_selection.set(None);
    // Entering the transient state from a persistent one: snapshot the
    // persistent selection. Switching transient-to-transient keeps the
    // original snapshot.
    if active_transient.borrow().is_none()
        && let Some(selection) = current_selection(library_state.get(), selection)
    {
        persistent_selection.set(selection);
    }
    if let Some(previous) = active_transient.borrow_mut().take() {
        previous.row.remove_css_class("selected");
    }
    // Clear the persistent highlight without firing the selection callback:
    // that would switch the content area back to a library or playlist view.
    let suspended = on_selection_changed.borrow_mut().take();
    library_state.set(LibraryRowState::None);
    paint_library_rows(LibraryRowState::None, music_row, albums_row, statistics_row);
    selection.set_selected(gtk::INVALID_LIST_POSITION);
    *on_selection_changed.borrow_mut() = suspended;

    row.add_css_class("selected");
    active_transient.replace(Some(ActiveTransient {
        subject,
        row: row.clone(),
    }));
}

#[allow(clippy::too_many_arguments)]
fn connect_library_row(
    target_row: &gtk::Box,
    target_state: LibraryRowState,
    music_row: &gtk::Box,
    albums_row: &gtk::Box,
    statistics_row: &gtk::Box,
    library_state: &Rc<Cell<LibraryRowState>>,
    selection: &gtk::SingleSelection,
    launch_selection: &Rc<Cell<Option<SidebarSelection>>>,
    on_selection_changed: Rc<RefCell<Option<SidebarSelectionChangedCallback>>>,
) {
    let music_row = music_row.clone();
    let albums_row = albums_row.clone();
    let statistics_row = statistics_row.clone();
    let library_state = library_state.clone();
    let selection = selection.clone();
    let launch_selection = launch_selection.clone();
    connect_row_activation(target_row, move |_| {
        launch_selection.set(None);
        let already_active = library_state.get() == target_state;
        if !already_active {
            library_state.set(target_state);
            paint_library_rows(target_state, &music_row, &albums_row, &statistics_row);
            selection.set_selected(gtk::INVALID_LIST_POSITION);
        }
        if let Some(callback) = on_selection_changed.borrow().as_ref()
            && let Some(selection) = library_row_selection(target_state)
        {
            callback(Some(selection));
        }
    });
}

fn connect_selection_signal(
    selection: &gtk::SingleSelection,
    music_row: &gtk::Box,
    albums_row: &gtk::Box,
    statistics_row: &gtk::Box,
    library_state: &Rc<Cell<LibraryRowState>>,
    launch_selection: &Rc<Cell<Option<SidebarSelection>>>,
    on_selection_changed: Rc<RefCell<Option<SidebarSelectionChangedCallback>>>,
) {
    let selection_clone = selection.clone();
    let music_row = music_row.clone();
    let albums_row = albums_row.clone();
    let statistics_row = statistics_row.clone();
    let library_state = library_state.clone();
    let launch_selection = launch_selection.clone();
    selection.connect_selected_notify(move |_selection| {
        let item = selected_item(&selection_clone);
        let new_selection = if let Some(item) = item {
            // A playlist row was just picked. Any active Library row
            // loses its highlight.
            launch_selection.set(None);
            if library_state.get() != LibraryRowState::None {
                library_state.set(LibraryRowState::None);
                paint_library_rows(
                    LibraryRowState::None,
                    &music_row,
                    &albums_row,
                    &statistics_row,
                );
            }
            Some(SidebarSelection::Item(item))
        } else {
            library_row_selection(library_state.get())
        };
        if let Some(callback) = on_selection_changed.borrow().as_ref() {
            callback(new_selection);
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn build_row_factory(
    on_move: MoveCallbackHolder,
    on_rename: RenameCallbackHolder,
    on_delete: DeleteCallbackHolder,
    on_tracks_drop: TracksDropCallbackHolder,
    on_edit_smart_playlist: EditSmartPlaylistCallbackHolder,
    on_analysis_run: AnalysisRunCallbackHolder,
    on_online_run: OnlineRunCallbackHolder,
    analysis_enabled_query: AnalysisEnabledQueryHolder,
    online_busy_query: OnlineBusyQueryHolder,
    pending_rename: Rc<RefCell<Option<PlaylistItem>>>,
    counts: SidebarCounts,
) -> gtk::SignalListItemFactory {
    let current_indicator: SharedDropIndicator = Rc::new(RefCell::new(None));
    let factory = gtk::SignalListItemFactory::new();
    let counts_for_setup = counts.clone();
    factory.connect_setup(move |_factory, list_item| {
        let Some(list_item) = list_item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let name_stack = gtk::Stack::new();
        name_stack.set_hexpand(true);
        name_stack.set_transition_type(gtk::StackTransitionType::None);
        // Without this, the Stack reserves the tall rename Entry's natural
        // height even when the compact Label is the visible child, padding
        // every sidebar row to ~32px. Sizing to the visible child keeps the
        // row tight in display mode and lets the entry briefly grow when
        // rename starts.
        name_stack.set_vhomogeneous(false);

        let label = gtk::Label::new(None);
        label.set_xalign(0.0);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_hexpand(true);

        let entry = gtk::Entry::new();
        entry.set_hexpand(true);
        entry.add_css_class("playlist-sidebar-rename-entry");

        name_stack.add_named(&label, Some("label"));
        name_stack.add_named(&entry, Some("entry"));
        name_stack.set_visible_child_name("label");

        // The icon is drawn by the row itself; see `LeadingIcon`. The frame
        // (padding, border-radius, drop indicators) lives on the TreeExpander
        // below so it spans the full row width.
        let content = gtk::Box::new(gtk::Orientation::Horizontal, SIDEBAR_ROW_SPACING);
        content.append(&name_stack);
        content.append(&counts_for_setup.new_label());
        let row = LeadingIcon::new(&content);
        row.add_css_class("playlist-sidebar-icon");

        // Only a folder shows a disclosure triangle, ahead of its icon; a
        // row without one keeps no room for it, so top-level icons line up
        // with the section headings and the Library rows.
        let expander = gtk::TreeExpander::new();
        expander.set_indent_for_icon(false);
        expander.add_css_class("playlist-sidebar-row");
        expander.set_child(Some(&row));
        list_item.set_child(Some(&expander));

        attach_rename_entry_signals(&entry, &name_stack, &label, list_item, on_rename.clone());
        attach_drag_and_drop(
            expander.upcast_ref(),
            list_item,
            on_move.clone(),
            on_tracks_drop.clone(),
            current_indicator.clone(),
        );
        attach_row_context_menu(
            expander.upcast_ref(),
            list_item,
            SidebarRowActions {
                name_stack,
                label,
                entry,
                on_delete: on_delete.clone(),
                on_edit_smart_playlist: on_edit_smart_playlist.clone(),
                on_analysis_run: on_analysis_run.clone(),
                on_online_run: on_online_run.clone(),
                analysis_enabled_query: analysis_enabled_query.clone(),
                online_busy_query: online_busy_query.clone(),
            },
        );
    });

    factory.connect_bind(move |_factory, list_item| {
        let Some(list_item) = list_item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let Some(expander_widget) = list_item.child() else {
            return;
        };
        let Ok(expander) = expander_widget.downcast::<gtk::TreeExpander>() else {
            return;
        };
        let Some(item_object) = list_item.item() else {
            return;
        };
        let Ok(tree_row) = item_object.downcast::<gtk::TreeListRow>() else {
            return;
        };
        expander.set_list_row(Some(&tree_row));

        let Some(inner_object) = tree_row.item() else {
            return;
        };
        let Some(boxed) = inner_object.downcast_ref::<glib::BoxedAnyObject>() else {
            return;
        };
        let Ok(sidebar_item) = boxed.try_borrow::<PlaylistTreeNode>() else {
            return;
        };
        let playlist_item = sidebar_item.item;
        let label_text = match playlist_item {
            PlaylistItem::SmartPlaylist(_) => {
                crate::smart_playlist_names::smart_playlist_display_name(&sidebar_item.name)
            }
            _ => sidebar_item.name.clone(),
        };
        let icon_name = playlist_item_icon(sidebar_item.item);
        drop(sidebar_item);

        let Some(row_widget) = expander.child() else {
            return;
        };
        let Ok(row) = row_widget.downcast::<LeadingIcon>() else {
            return;
        };
        let Some(content) = row.child() else {
            return;
        };
        let Some(name_stack) = content.first_child().and_downcast::<gtk::Stack>() else {
            return;
        };
        let Some(count) = content.last_child().and_downcast::<gtk::Label>() else {
            return;
        };
        counts.bind(playlist_item, &count);
        let Some(label) = name_stack
            .child_by_name("label")
            .and_then(|child| child.downcast::<gtk::Label>().ok())
        else {
            return;
        };
        let Some(entry) = name_stack
            .child_by_name("entry")
            .and_then(|child| child.downcast::<gtk::Entry>().ok())
        else {
            return;
        };

        row.set_icon_name(icon_name);
        label.set_text(&label_text);
        // Sustain300e: el nombre completo al pasar el puntero si no cabe.
        label.set_tooltip_text((label_text.chars().count() > 22).then_some(label_text.as_str()));
        entry.set_text(&label_text);
        name_stack.set_visible_child_name("label");

        // If a caller armed `arm_pending_rename` for this item, immediately
        // enter rename mode now that the row is bound and its widgets exist.
        let should_rename = {
            let mut pending = pending_rename.borrow_mut();
            if pending.as_ref() == Some(&playlist_item) {
                *pending = None;
                true
            } else {
                false
            }
        };
        if should_rename {
            begin_rename(&name_stack, &label, &entry);
            // Sustain300e: la barra lateral se desplaza entera, así que
            // `ListView::scroll_to` no alcanza a mostrar la fila nueva.
            // Se repite porque la lista aún crece tras el primer repaso.
            for delay in [150, 600] {
                let row = name_stack.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(delay), move || {
                    reveal_in_sidebar(row.upcast_ref());
                });
            }
        }
    });

    factory
}

/// Desplaza la barra lateral lo justo para que `row` quede a la vista.
fn reveal_in_sidebar(row: &gtk::Widget) {
    let Some(scroller) = row
        .ancestor(gtk::ScrolledWindow::static_type())
        .and_downcast::<gtk::ScrolledWindow>()
    else {
        return;
    };
    let Some(bounds) = row.compute_bounds(&scroller) else {
        return;
    };
    let adjustment = scroller.vadjustment();
    // Margen para la barra de estado que tapa el borde inferior.
    let below = f64::from(bounds.y() + bounds.height()) + 48.0 - f64::from(scroller.height());
    if below > 0.0 {
        adjustment.set_value(adjustment.value() + below);
    }
}

/// Assembles the horizontal split between the sidebar and the main
/// content column. The Paned is the single layout authority for the
/// sidebar's width: drag-resize stays clamped between
/// [`SIDEBAR_MIN_WIDTH`] and [`SIDEBAR_MAX_WIDTH`], and the
/// collapse-toggle animation operates by tweening the Paned's
/// position rather than by hiding the sidebar widget.
pub(crate) fn build_content_area(sidebar: &gtk::Box, main_content: &gtk::Box) -> gtk::Paned {
    let content_area = gtk::Paned::new(gtk::Orientation::Horizontal);
    content_area.set_hexpand(true);
    content_area.set_vexpand(true);
    content_area.set_wide_handle(false);
    content_area.set_resize_start_child(false);
    content_area.set_shrink_start_child(true);
    content_area.set_resize_end_child(true);
    content_area.set_shrink_end_child(false);
    content_area.set_start_child(Some(sidebar));
    content_area.set_end_child(Some(main_content));
    content_area.set_position(SIDEBAR_DEFAULT_WIDTH);
    content_area.connect_position_notify(clamp_sidebar_width);
    content_area
}

/// Clamps a user drag-resize back into the [`SIDEBAR_MIN_WIDTH`] /
/// [`SIDEBAR_MAX_WIDTH`] band. Position `0` is treated as the
/// collapsed state and is allowed through — the collapse-toggle
/// animation drives the Paned through zero on its way to collapsed,
/// and clamping that to MIN_WIDTH would visibly snap the sidebar back
/// open mid-animation.
fn clamp_sidebar_width(content_area: &gtk::Paned) {
    let current_width = content_area.position();
    if current_width == 0 {
        return;
    }
    let clamped_width = current_width.clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
    if clamped_width != current_width {
        content_area.set_position(clamped_width);
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use gtk::prelude::*;
    use gtk::{gio, glib};
    use sustain_app_runtime::{ApplicationRuntime, PlaylistId, PlaylistItem};

    use super::{
        PlaylistSidebar, SidebarDeviceEntry, SidebarSelection, build_row_factory,
        build_standalone_sidebar_row, connect_row_activation, sidebar_eject_button,
    };
    use sustain_app_runtime::{
        ConnectedDevice, DeviceKind, DeviceTarget, PlaylistTreeNode, RawTocTrack, SyncDeviceId,
        TocSnapshot,
    };

    #[test]
    fn a_standalone_row_activates_on_enter_once_focused() {
        crate::test_support::with_gtk(|| {
            let row = build_standalone_sidebar_row("Statistics", "sustain300e-statistics-symbolic");
            let activated = Rc::new(std::cell::Cell::new(0));
            let counter = activated.clone();
            connect_row_activation(&row, move |_| counter.set(counter.get() + 1));
            assert!(row.is_focusable(), "a keyboard user can reach it");

            let controllers = row.observe_controllers();
            let keys = (0..controllers.n_items())
                .find_map(|index| {
                    controllers
                        .item(index)
                        .and_downcast::<gtk::ShortcutController>()
                })
                .expect("the row handles keys");
            let shortcut = keys
                .item(0)
                .and_downcast::<gtk::Shortcut>()
                .expect("an activation shortcut");
            let trigger = shortcut.trigger().expect("a trigger");
            assert!(
                trigger.to_str().contains("Return"),
                "Enter activates it, not {}",
                trigger.to_str()
            );
            let activated_by_key = shortcut.action().expect("an action").activate(
                gtk::ShortcutActionFlags::empty(),
                &row,
                None,
            );

            assert!(activated_by_key);
            assert_eq!(activated.get(), 1, "as a click does");
        });
    }

    #[test]
    fn the_eject_button_ejects_from_the_keyboard() {
        crate::test_support::with_gtk(|| {
            let ejected = Rc::new(std::cell::Cell::new(0));
            let counter = ejected.clone();
            let eject = sidebar_eject_button(move || counter.set(counter.get() + 1));
            // A button activates only once realized.
            let window = gtk::Window::new();
            window.set_child(Some(&eject));
            window.present();

            // What Enter on the focused button does: the button
            // shows itself pressed for a moment, then clicks.
            eject.activate();
            let context = glib::MainContext::default();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while ejected.get() == 0 && std::time::Instant::now() < deadline {
                context.iteration(false);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }

            assert_eq!(ejected.get(), 1);
            window.destroy();
        });
    }

    /// A row's widgets must go with the row. The rename entry, the drag
    /// source, the drop target, and the context-menu gesture are wired
    /// once per row and none of them may hold the row or its list item,
    /// or every row the sidebar drops stays alive behind it.
    #[test]
    fn widgets_of_rows_that_leave_the_sidebar_are_released() {
        crate::test_support::with_gtk(|| {
            let factory = build_row_factory(
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
                super::SidebarCounts::new(
                    crate::test_support::runtime_with_tracks(Vec::new()),
                    true,
                ),
            );
            let store = gio::ListStore::new::<glib::BoxedAnyObject>();
            for id in 1..=300 {
                store.append(&glib::BoxedAnyObject::new(PlaylistTreeNode {
                    name: format!("Playlist {id}"),
                    item: PlaylistItem::Playlist(PlaylistId::new(id).expect("positive id")),
                }));
            }
            let tree = gtk::TreeListModel::new(store.clone(), false, false, |_| None);
            let list_view =
                gtk::ListView::new(Some(gtk::NoSelection::new(Some(tree))), Some(factory));
            let scrolled = gtk::ScrolledWindow::new();
            scrolled.set_child(Some(&list_view));
            let window = gtk::Window::new();
            window.set_default_size(200, 300);
            window.set_child(Some(&scrolled));
            window.present();
            drain_main_context();

            let list_root: &gtk::Widget = list_view.upcast_ref();
            let mut widgets = Vec::new();
            collect_descendants(list_root, &mut widgets);
            assert!(
                widgets.len() > 300,
                "the sidebar built widgets for its visible rows"
            );

            store.splice(1, store.n_items() - 1, &[] as &[glib::Object]);
            drain_main_context();

            let detached_alive = widgets
                .iter()
                .filter_map(glib::WeakRef::upgrade)
                .filter(|widget| !widget.is_ancestor(list_root))
                .count();
            assert_eq!(
                detached_alive, 0,
                "widgets of the rows that left the sidebar must be released"
            );
            window.destroy();
        });
    }

    /// The previous session's selection lands once the library has loaded,
    /// and is what gets persisted until then.
    #[test]
    fn launch_selection_lands_when_applied() {
        crate::test_support::with_gtk(|| {
            let sidebar = test_sidebar();
            let shown = record_selection_changes(&sidebar);
            sidebar.defer_launch_selection(SidebarSelection::Albums);
            assert_eq!(sidebar.current_selection(), Some(SidebarSelection::Music));
            assert_eq!(
                sidebar.persisted_selection(),
                Some(SidebarSelection::Albums)
            );

            sidebar.apply_launch_selection();

            assert_eq!(sidebar.current_selection(), Some(SidebarSelection::Albums));
            assert_eq!(*shown.borrow(), [Some(SidebarSelection::Albums)]);
        });
    }

    /// A view the user opens while the library loads is not overridden by
    /// the previous session's selection when the load ends.
    #[test]
    fn navigation_during_the_load_supersedes_the_launch_selection() {
        crate::test_support::with_gtk(|| {
            let library_row = test_sidebar();
            library_row.defer_launch_selection(SidebarSelection::Albums);
            library_row.select_statistics();
            library_row.apply_launch_selection();
            assert_eq!(
                library_row.current_selection(),
                Some(SidebarSelection::Statistics)
            );
            assert_eq!(
                library_row.persisted_selection(),
                Some(SidebarSelection::Statistics)
            );

            let transient = test_sidebar();
            transient.defer_launch_selection(SidebarSelection::Albums);
            transient.activate_transient_view(
                super::TransientSubject::Duplicates,
                gtk::Box::new(gtk::Orientation::Vertical, 0).upcast_ref(),
            );
            let shown = record_selection_changes(&transient);
            transient.apply_launch_selection();
            assert!(shown.borrow().is_empty(), "the transient view stays shown");
            assert_eq!(
                transient.persisted_selection(),
                Some(SidebarSelection::Music)
            );
        });
    }

    /// A device plugged in while Duplicates is shown neither forgets the
    /// view to restore at launch nor strands Duplicates' highlight.
    #[test]
    fn a_devices_rebuild_keeps_the_shown_transient_view() {
        crate::test_support::with_gtk(|| {
            let sidebar = test_sidebar();
            sidebar.select_albums();
            sidebar.activate_transient_view(
                super::TransientSubject::Duplicates,
                sidebar.duplicates_row.upcast_ref(),
            );

            sidebar.set_devices(&[SidebarDeviceEntry::AudioCd(disc("/dev/sr0", "disc"))]);

            assert_eq!(
                sidebar.persisted_selection(),
                Some(SidebarSelection::Albums)
            );
            // What leaving the view for a library row or playlist does.
            sidebar.clear_transient_highlight();
            assert!(
                !sidebar.duplicates_row.has_css_class("selected"),
                "leaving Duplicates clears its highlight"
            );
        });
    }

    /// The shown device's highlight follows it onto the row a rebuild
    /// makes for it.
    #[test]
    fn a_devices_rebuild_keeps_the_shown_device_highlighted() {
        crate::test_support::with_gtk(|| {
            let sidebar = test_sidebar();
            let shown = disc("/dev/sr0", "disc");
            let entries = [SidebarDeviceEntry::AudioCd(shown.clone())];
            sidebar.set_devices(&entries);
            let row = sidebar.devices_body.first_child().expect("the disc's row");
            sidebar.activate_transient_view(
                super::TransientSubject::Device(super::DeviceRowSubject::Disc(shown.identity())),
                &row,
            );

            sidebar.set_devices(&entries);

            let rebuilt = sidebar
                .devices_body
                .first_child()
                .expect("the disc's new row");
            assert_ne!(rebuilt, row);
            assert!(rebuilt.has_css_class("selected"));
            sidebar.clear_transient_highlight();
            assert!(!rebuilt.has_css_class("selected"));
        });
    }

    /// Only the row of the disc being ripped shows the rip badge, with
    /// two drives too, and a rebuild of the Devices rows mid-rip keeps it
    /// on that disc.
    #[test]
    fn only_the_disc_being_ripped_shows_the_rip_badge() {
        crate::test_support::with_gtk(|| {
            let sidebar = test_sidebar();
            let first = disc("/dev/sr0", "first");
            let second = disc("/dev/sr1", "second");
            let discs = [
                SidebarDeviceEntry::AudioCd(first.clone()),
                SidebarDeviceEntry::AudioCd(second.clone()),
            ];
            sidebar.set_devices(&discs);
            assert_eq!(transfer_badges_shown(&sidebar), [false, false]);

            sidebar.show_transfer_badges(Some(&second.identity()), None);
            assert_eq!(transfer_badges_shown(&sidebar), [false, true]);

            sidebar.show_transfer_badges(None, None);
            assert_eq!(transfer_badges_shown(&sidebar), [false, false]);

            sidebar.show_transfer_badges(Some(&first.identity()), None);
            sidebar.set_devices(&discs);
            assert_eq!(
                transfer_badges_shown(&sidebar),
                [false, false],
                "a rebuild reads the runtime, which rips no disc"
            );

            sidebar.set_devices(&[]);
            assert!(transfer_badges_shown(&sidebar).is_empty());
        });
    }

    /// Rebuilding the Devices rows releases the rows it replaces.
    #[test]
    fn a_device_refresh_releases_the_rows_it_replaces() {
        crate::test_support::with_gtk(|| {
            let sidebar = test_sidebar();
            let discs = [SidebarDeviceEntry::AudioCd(disc("/dev/sr0", "only"))];
            sidebar.set_devices(&discs);
            let replaced = sidebar
                .devices_body
                .first_child()
                .expect("the disc has a row")
                .downgrade();

            sidebar.set_devices(&discs);
            let ctx = glib::MainContext::default();
            while ctx.iteration(false) {}

            assert!(
                replaced.upgrade().is_none(),
                "a replaced device row must not keep itself alive"
            );
        });
    }

    /// The sync badge marks the device being synced, not the disc beside
    /// it, and a rip marks the disc, not the device.
    #[test]
    fn the_device_being_synced_shows_the_transfer_badge() {
        crate::test_support::with_gtk(|| {
            let sidebar = test_sidebar();
            let stick = ConnectedDevice {
                id: SyncDeviceId::new("usb-stick").expect("valid device id"),
                kind: DeviceKind::UsbDrive,
                target: DeviceTarget::Filesystem {
                    mount_path: std::path::PathBuf::from("/media/stick"),
                },
                volume_id: None,
                label: "Stick".to_owned(),
                is_known: true,
                has_marker: true,
            };
            let cd = disc("/dev/sr0", "only");
            sidebar.set_devices(&[
                SidebarDeviceEntry::SyncTarget(stick.clone()),
                SidebarDeviceEntry::AudioCd(cd.clone()),
            ]);
            assert_eq!(transfer_badges_shown(&sidebar), [false, false]);

            sidebar.show_transfer_badges(None, Some(&stick.id));
            assert_eq!(transfer_badges_shown(&sidebar), [true, false]);

            sidebar.show_transfer_badges(Some(&cd.identity()), None);
            assert_eq!(transfer_badges_shown(&sidebar), [false, true]);
        });
    }

    /// Sustain300e: en una ventana de 1366×768 con muchas listas, toda la barra
    /// lateral debe desplazarse y conservar su posición al refrescar.
    #[test]
    fn sidebar_scrolls_and_preserves_position_at_768px_height() {
        crate::test_support::with_gtk(|| {
            let runtime = crate::test_support::runtime_with_tracks(Vec::new());
            {
                let mut rt = runtime.borrow_mut();
                for i in 1..=40 {
                    rt.handle_command(sustain_app_runtime::ApplicationCommand::CreatePlaylist {
                        name: format!("Lista de prueba {i:02}"),
                        parent_folder_id: None,
                    })
                    .expect("crear lista");
                }
            }
            let sidebar = PlaylistSidebar::new(runtime.clone(), false);
            sidebar.add_artists_navigation(Rc::new(|| {}));
            sidebar.add_podcasts_navigation(Rc::new(|| {}));
            sidebar.add_movies_navigation(Rc::new(|| {}));
            sidebar.add_tv_shows_navigation(Rc::new(|| {}));
            sidebar.add_audiobooks_navigation(Rc::new(|| {}));
            sidebar.add_youtube_music_navigation(Rc::new(|| {}));
            sidebar.add_genius_mixes_entry(Rc::new(|| {}));
            sidebar.add_itunes_dj_navigation(Rc::new(|| {}), Rc::new(|_| {}));

            let main_content = gtk::Box::new(gtk::Orientation::Vertical, 0);
            main_content.set_hexpand(true);
            main_content.set_vexpand(true);
            let content_area = super::build_content_area(&sidebar.widget(), &main_content);

            let top_chrome = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            top_chrome.set_size_request(-1, 84);
            let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
            root.append(&top_chrome);
            root.append(&content_area);

            let window = gtk::Window::new();
            window.set_default_size(1366, 768);
            window.set_child(Some(&root));
            window.present();
            drain_main_context();

            assert!(
                sidebar.scroller.is_kinetic_scrolling(),
                "el arrastre táctil cinético debe estar activo"
            );
            assert_eq!(
                sidebar.scroller.vscrollbar_policy(),
                gtk::PolicyType::Automatic,
                "la barra vertical debe mostrarse automáticamente"
            );

            let vadj = sidebar.scroller.vadjustment();
            let max_scroll = (vadj.upper() - vadj.page_size()).max(0.0);
            assert!(
                max_scroll > 200.0,
                "con 40 listas en 768 px debe haber recorrido desplazable (upper={}, page_size={})",
                vadj.upper(),
                vadj.page_size()
            );
            assert!(
                sidebar.widget().height() <= 768,
                "la barra lateral no debe desbordar la altura de 768 px ({})",
                sidebar.widget().height()
            );

            // Bajar hasta la zona de listas inferiores y comprobar que se mantiene tras refresh().
            let target = (max_scroll * 0.75).round();
            vadj.set_value(target);
            drain_main_context();
            assert!(
                (vadj.value() - target).abs() <= 1.0,
                "debe poder desplazarse hasta {target}, quedó en {}",
                vadj.value()
            );

            sidebar.refresh();
            drain_main_context();
            assert!(
                (vadj.value() - target).abs() <= 1.0,
                "refresh() debe conservar la posición {target}, quedó en {}",
                vadj.value()
            );

            window.destroy();
        });
    }

    fn disc(device: &str, disc_id: &str) -> TocSnapshot {
        TocSnapshot::from_raw(
            std::path::PathBuf::from(device),
            disc_id.to_owned(),
            String::new(),
            &[RawTocTrack {
                number: 1,
                offset: 150,
                sectors: 13_350,
            }],
        )
    }

    fn transfer_badges_shown(sidebar: &PlaylistSidebar) -> Vec<bool> {
        sidebar
            .transfer_badges
            .borrow()
            .iter()
            .map(|(_subject, badge)| badge.is_visible())
            .collect()
    }

    fn test_sidebar() -> PlaylistSidebar {
        PlaylistSidebar::new(Rc::new(RefCell::new(ApplicationRuntime::new())), false)
    }

    /// The selections the sidebar shows from here on, past the current one
    /// the callback is installed with.
    fn record_selection_changes(
        sidebar: &PlaylistSidebar,
    ) -> Rc<RefCell<Vec<Option<SidebarSelection>>>> {
        let shown = Rc::new(RefCell::new(Vec::new()));
        sidebar.set_selection_changed(Rc::new({
            let shown = shown.clone();
            move |selection| shown.borrow_mut().push(selection)
        }));
        shown.borrow_mut().clear();
        shown
    }

    fn drain_main_context() {
        let context = glib::MainContext::default();
        for _ in 0..200 {
            if !context.iteration(false) {
                break;
            }
        }
    }

    /// Every widget under `root`, except a `GtkEntry`'s internals: GTK
    /// 4.24 never frees the text widget of a finalized entry, whatever
    /// holds the entry.
    fn collect_descendants(root: &gtk::Widget, widgets: &mut Vec<glib::WeakRef<gtk::Widget>>) {
        let mut child = root.first_child();
        while let Some(widget) = child {
            widgets.push(widget.downgrade());
            if !widget.is::<gtk::Entry>() {
                collect_descendants(&widget, widgets);
            }
            child = widget.next_sibling();
        }
    }
}
