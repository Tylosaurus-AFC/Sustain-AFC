// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! The device-sync panel shown in the main content column when a device
//! is selected in the DEVICES sidebar section (issues #23 / #24).
//!
//! Layout: a header whose left side identifies the device (name + mount
//! path) and whose right corner holds the configuration options
//! (on-drive format, per-layout settings); below it the ticked playlist
//! and artist lists fill the remaining height in their own contrasting
//! containers; and a fixed bottom bar carries the disk-occupation bar (how
//! much of the device the ticked content would occupy) alongside the `Forget
//! device` / `Sync` actions. All mutations go through the command
//! controller; all progress flows through the runtime's notification
//! lane, so the panel never schedules its own timers or pokes the status
//! bar.

mod checklist;
mod ipod_info_tab;
mod ipod_tabs;
mod on_this_ipod;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};

use sustain_app_runtime::{
    ApplicationCommand, CollationKey, ConnectedDevice, DeviceAnalysisReadiness, DeviceLayout,
    DeviceSyncPlanState, FilesPerFolderCap, PlaylistItem, SyncPlan, sync_blocker_text,
};
use sustain_i18n::{gettext, ngettext, npgettext, pgettext, phrase_list, plural_count, tr_format};

use crate::SharedRuntime;
use crate::command_controller::SharedCommandController;
use crate::sidebar::playlist_item_icon;
use crate::status_bar::grouped;
use checklist::{ChecklistEntry, checklist};

/// Recomputes the status-bar track/duration/size summary for the device
/// view. Supplied by the main window, which knows the status bar.
type SummaryRefresh = Rc<dyn Fn()>;
type DeviceForgottenCallback = Rc<dyn Fn()>;
type DeviceEjectCallback = Rc<dyn Fn(ConnectedDevice)>;

#[derive(Clone)]
pub(crate) struct DeviceSyncPanel {
    root: gtk::Box,
    /// Header + playlist container; fills the height above the bottom bar.
    body: gtk::Box,
    /// Fixed footer: occupation bar + Forget / Sync. Lives outside the
    /// body and is re-filled in place when the selection changes.
    bottom_bar: gtk::Box,
    /// The device currently rendered, so the status-bar summary can be
    /// computed for it while the device view is visible.
    current_device: Rc<RefCell<Option<ConnectedDevice>>>,
    current_device_connected: Rc<Cell<bool>>,
    /// Recomputes the status-bar track/duration/size summary. Fired on
    /// show, selection toggle, and forget so the summary tracks the
    /// device's selected content instead of a stale earlier view.
    on_summary_refresh: Rc<RefCell<Option<SummaryRefresh>>>,
    /// Leaves the device view once the device it shows has been
    /// forgotten, as an unplug does.
    on_device_forgotten: Rc<RefCell<Option<DeviceForgottenCallback>>>,
    /// Sustain300e: solicita expulsar el dispositivo desde la barra de pestañas del iPod.
    on_device_eject: Rc<RefCell<Option<DeviceEjectCallback>>>,
    /// The Pioneer "Analysis" readiness box, when the current view shows a
    /// Pioneer device. Held so a background analysis completion can refill
    /// the BPM/Key/Waveform rows in place without rebuilding the panel.
    /// `None` for other layouts (or no device shown).
    readiness_section: Rc<RefCell<Option<gtk::Box>>>,
    /// Set while an analysis-driven readiness refresh is already queued for
    /// the next idle, so a burst of per-track completions collapses into a
    /// single recompute instead of one O(selection) pass per track.
    readiness_refresh_queued: Rc<Cell<bool>>,
    /// Sustain300e: pestaña activa en la vista de iPod estilo iTunes
    /// ("summary", "music", "podcasts", "movies", "photos", "games").
    active_ipod_tab: Rc<RefCell<String>>,
    runtime: SharedRuntime,
    command_controller: SharedCommandController,
}

impl DeviceSyncPanel {
    pub(crate) fn new(runtime: SharedRuntime, command_controller: SharedCommandController) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("device-sync-panel");
        root.set_hexpand(true);
        root.set_vexpand(true);

        // The playlist container inside the body fills the leftover height
        // and scrolls its own checklist, so the body itself does not
        // scroll. Children carry their own 18px margins to match the
        // bottom bar's padding.
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        body.set_hexpand(true);
        body.set_vexpand(true);
        root.append(&body);

        let bottom_bar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        bottom_bar.add_css_class("device-sync-bottom-bar");
        root.append(&bottom_bar);

        Self {
            root,
            body,
            bottom_bar,
            current_device: Rc::new(RefCell::new(None)),
            current_device_connected: Rc::new(Cell::new(false)),
            on_summary_refresh: Rc::new(RefCell::new(None)),
            on_device_forgotten: Rc::new(RefCell::new(None)),
            on_device_eject: Rc::new(RefCell::new(None)),
            readiness_section: Rc::new(RefCell::new(None)),
            readiness_refresh_queued: Rc::new(Cell::new(false)),
            active_ipod_tab: Rc::new(RefCell::new("summary".to_owned())),
            runtime,
            command_controller,
        }
    }

    pub(crate) fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shared handle to the currently-rendered device, so the status-bar
    /// summary callback can resolve its selected tracks while the device
    /// view is visible.
    pub(crate) fn current_device_cell(&self) -> Rc<RefCell<Option<ConnectedDevice>>> {
        self.current_device.clone()
    }

    /// The device the panel is currently rendering, if any — so the main
    /// window can tell when the device backing a visible sync view has been
    /// unplugged and leave that view.
    pub(crate) fn shown_device(&self) -> Option<ConnectedDevice> {
        self.current_device.borrow().clone()
    }

    /// Install the callback that recomputes the status-bar summary. The
    /// panel fires it whenever the device's selected content changes.
    pub(crate) fn set_summary_refresh(&self, refresh: SummaryRefresh) {
        self.on_summary_refresh.replace(Some(refresh));
    }

    /// Install what the panel runs once the device it shows has been
    /// forgotten: the view has nothing left to show for it.
    pub(crate) fn set_device_forgotten_callback(&self, callback: DeviceForgottenCallback) {
        self.on_device_forgotten.replace(Some(callback));
    }

    /// Sustain300e: callback para el botón ⏏ en la barra de pestañas del iPod.
    pub(crate) fn set_device_eject_callback(&self, callback: DeviceEjectCallback) {
        self.on_device_eject.replace(Some(callback));
    }

    fn fire_summary_refresh(&self) {
        if let Some(refresh) = self.on_summary_refresh.borrow().as_ref() {
            refresh();
        }
    }

    /// Render the panel for `device`, ensuring its saved-config row
    /// exists first so configuration commands have something to update.
    /// Call only once the content stack is already showing the device
    /// page, so the summary refresh resolves to the device's content.
    pub(crate) fn show_device(&self, device: ConnectedDevice) {
        let _ = self.runtime.borrow().ensure_device_config(&device);
        self.runtime.borrow_mut().request_device_sync_plan(&device);
        self.current_device.replace(Some(device.clone()));
        self.current_device_connected.set(true);
        self.rebuild(&device);
        self.fire_summary_refresh();
    }

    pub(crate) fn connected_devices_changed(&self, devices: &[ConnectedDevice]) {
        let Some(current) = self.current_device.borrow().clone() else {
            return;
        };
        let connected = devices.iter().find(|device| device.id == current.id);
        match connected {
            Some(device)
                if !self.current_device_connected.get()
                    || device.target != current.target
                    || device.volume_id != current.volume_id =>
            {
                self.show_device(device.clone());
            }
            Some(_) => {}
            None if self.current_device_connected.replace(false) => {
                self.runtime.borrow_mut().invalidate_device_sync_plan();
                self.refresh_bottom_bar(&current);
            }
            None => {}
        }
    }

    pub(crate) fn refresh_plan(&self) {
        if !self.root.is_mapped() || !self.current_device_connected.get() {
            return;
        }
        if let Some(device) = self.current_device.borrow().clone() {
            self.refresh_bottom_bar(&device);
        }
    }

    /// Plan the shown device afresh if its sync is blocked. What blocks it
    /// is resolved outside Sustain — the disclaimer asks the user to
    /// remove a folder from the drive — so the window regaining focus is
    /// when the user may have done so.
    pub(crate) fn recheck_blocked_plan(&self) {
        let blocked = self.current_device.borrow().as_ref().is_some_and(|device| {
            matches!(
                self.runtime.borrow().device_sync_plan_state(device),
                DeviceSyncPlanState::Ready(snapshot)
                    if snapshot.plan.as_ref().is_some_and(|plan| plan.blocker.is_some())
            )
        });
        if blocked {
            self.replan();
        }
    }

    /// Plan the shown device afresh, if the panel shows a connected one.
    pub(crate) fn replan(&self) {
        if !self.current_device_connected.get() {
            return;
        }
        if let Some(device) = self.current_device.borrow().clone() {
            self.request_plan(&device);
            // Sustain300e: relee la fecha de iTunesDB al terminar.
            self.rebuild(&device);
        }
    }

    /// Sustain300e: refresca el panel y su plan si actualmente muestra `device_id`.
    pub(crate) fn refresh_if_showing(&self, device_id: &sustain_app_runtime::SyncDeviceId) {
        let Some(device) = self.current_device.borrow().clone() else {
            return;
        };
        if device.id != *device_id {
            return;
        }
        if self.current_device_connected.get() {
            self.request_plan(&device);
        }
        self.rebuild(&device);
        self.fire_summary_refresh();
    }

    fn request_plan(&self, device: &ConnectedDevice) {
        self.runtime.borrow_mut().request_device_sync_plan(device);
    }

    fn clear(container: &gtk::Box) {
        while let Some(child) = container.first_child() {
            container.remove(&child);
        }
    }

    fn rebuild(&self, device: &ConnectedDevice) {
        Self::clear(&self.body);
        // The readiness box belongs to the view we are about to discard;
        // `append_pioneer_readiness` re-establishes it for Pioneer layouts.
        self.readiness_section.replace(None);

        let config = self
            .runtime
            .borrow()
            .device_config(&device.id)
            .unwrap_or_else(|| sustain_app_runtime::SyncDevice {
                checked_only: false,
                id: device.id.clone(),
                label: device.label.clone(),
                kind: device.kind,
                layout: DeviceLayout::default_for(device.kind),
                sub_path: sustain_app_runtime::DeviceRelativePath::root(),
                files_per_folder_cap: FilesPerFolderCap::Unlimited,
                volume_id: device.volume_id.clone(),
            });

        let manual_manage = self.runtime.borrow().device_manual_manage(&device.id);

        // Sustain300e: los dispositivos iPod usan la vista con pestañas estilo iTunes
        // (Resumen / Música / Podcasts / Películas / Fotos / Juegos) y barra de capacidad.
        if config.layout == DeviceLayout::Ipod {
            self.build_ipod_view(device, &config, manual_manage);
            self.refresh_bottom_bar(device);
            return;
        }

        // --- Header: device identity, full width ---
        let header = gtk::Box::new(gtk::Orientation::Vertical, 1);
        header.set_margin_top(18);
        header.set_margin_start(18);
        header.set_margin_end(18);
        let title = gtk::Label::new(Some(&config.label));
        title.add_css_class("device-sync-title");
        title.set_xalign(0.0);
        let mount = gtk::Label::new(Some(&match &device.target {
            // Sustain300e: la ubicación, traducida.
            sustain_app_runtime::DeviceTarget::Filesystem { mount_path } => tr_format!(
                gettext("Mounted at {path}"),
                path = mount_path.display().to_string()
            ),
            sustain_app_runtime::DeviceTarget::Mtp(_) => gettext("Connected over MTP"),
        }));
        mount.add_css_class("dim-label");
        mount.set_xalign(0.0);
        header.append(&title);
        header.append(&mount);
        // Sustain300e: cabecera y columnas van en un ScrolledWindow; la barra inferior queda fija.
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.set_hexpand(true);
        content.append(&header);

        // --- Columns: (playlists | artists) OR manual songs | settings ---
        let columns = gtk::Box::new(gtk::Orientation::Horizontal, 18);
        columns.set_margin_top(12);
        columns.set_margin_start(18);
        columns.set_margin_end(18);
        columns.set_margin_bottom(18);
        columns.set_vexpand(true);

        if manual_manage {
            // Sustain300e: en modo manual se muestra el contenido elegido para el dispositivo
            // y se permite quitar canciones (solo del dispositivo, nunca de la biblioteca).
            let manual_column = gtk::Box::new(gtk::Orientation::Vertical, 0);
            manual_column.set_hexpand(true);
            manual_column.set_vexpand(true);
            manual_column.append(&section_label(&gettext("Songs on this device")));
            manual_column.append(&self.build_manual_tracks_container(device));
            columns.append(&manual_column);
        } else {
            let playlists_column = gtk::Box::new(gtk::Orientation::Vertical, 0);
            playlists_column.set_hexpand(true);
            playlists_column.set_vexpand(true);
            playlists_column.append(&section_label(&gettext("Playlists to sync")));
            playlists_column.append(&self.build_playlist_container(device));
            columns.append(&playlists_column);

            let artists_column = gtk::Box::new(gtk::Orientation::Vertical, 0);
            artists_column.set_hexpand(true);
            artists_column.set_vexpand(true);
            artists_column.append(&section_label(&gettext("Artists to sync")));
            artists_column.append(&self.build_artist_container(device));
            columns.append(&artists_column);
        }

        let settings_column = gtk::Box::new(gtk::Orientation::Vertical, 6);
        settings_column.set_valign(gtk::Align::Start);
        settings_column.set_size_request(SETTINGS_COLUMN_WIDTH, -1);
        settings_column.append(&section_label(&gettext("On-drive format")));
        let format_group = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let mut anchor: Option<gtk::CheckButton> = None;
        for &layout in DeviceLayout::offered_for(config.kind) {
            let radio = gtk::CheckButton::with_label(&gettext(layout.label()));
            match &anchor {
                Some(first) => radio.set_group(Some(first)),
                None => anchor = Some(radio.clone()),
            }
            // Set state before wiring the handler so this construction-time
            // activation does not dispatch a redundant command.
            radio.set_active(layout == config.layout);
            {
                let panel = self.clone();
                let device = device.clone();
                radio.connect_toggled(move |radio| {
                    // A group emits two toggles per switch (off + on); act
                    // only on the one that became active.
                    if radio.is_active() {
                        if panel.command_controller.dispatch_succeeded(
                            ApplicationCommand::SetDeviceLayout {
                                device_id: device.id.clone(),
                                layout,
                            },
                        ) {
                            panel.request_plan(&device);
                        }
                        panel.rebuild(&device);
                    }
                });
            }
            format_group.append(&radio);
        }
        settings_column.append(&format_group);
        // Sustain300e: opción guardada por dispositivo, aplicada también a sus listas.
        let checked_only = gtk::CheckButton::with_label(&gettext("Sync only checked songs"));
        checked_only.set_active(config.checked_only);
        checked_only.set_sensitive(!manual_manage);
        let panel = self.clone();
        let device_for_check = device.clone();
        checked_only.connect_toggled(move |button| {
            if panel.command_controller.dispatch_succeeded(
                ApplicationCommand::SetDeviceCheckedOnly {
                    device_id: device_for_check.id.clone(),
                    checked_only: button.is_active(),
                },
            ) {
                panel.request_plan(&device_for_check);
                panel.fire_summary_refresh();
            }
            panel.rebuild(&device_for_check);
        });
        settings_column.append(&checked_only);
        // Sustain300e: administrar música manualmente (como iTunes), guardado por dispositivo.
        let manual_check = gtk::CheckButton::with_label(&gettext("Manually manage music"));
        manual_check.set_active(manual_manage);
        {
            let panel = self.clone();
            let device_for_manual = device.clone();
            manual_check.connect_toggled(move |button| {
                panel
                    .runtime
                    .borrow_mut()
                    .set_device_manual_manage(&device_for_manual.id, button.is_active());
                panel.request_plan(&device_for_manual);
                panel.fire_summary_refresh();
                panel.rebuild(&device_for_manual);
            });
        }
        settings_column.append(&manual_check);
        if config.layout == DeviceLayout::Ipod {
            self.append_convert_option(&settings_column, device);
            if let sustain_app_runtime::DeviceTarget::Filesystem { mount_path } = &device.target
                && crate::ipod_card::is_classic_ipod(mount_path)
            {
                self.append_photos_option(&settings_column, device);
            }
        }
        match config.layout {
            DeviceLayout::FolderPerPlaylist => {
                self.append_folder_cap(&settings_column, device, config.files_per_folder_cap)
            }
            DeviceLayout::Pioneer => self.append_pioneer_readiness(&settings_column, device),
            DeviceLayout::M3u | DeviceLayout::Ipod => {}
        }
        columns.append(&settings_column);
        content.append(&columns);
        let page_scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .hexpand(true)
            .vexpand(true)
            .min_content_height(120)
            .child(&content)
            .build();
        self.body.append(&page_scroller);

        // --- Bottom bar (occupation + actions) ---
        self.refresh_bottom_bar(device);
    }

    /// Sustain300e: vista completa del iPod estilo iTunes 10–11 con barra de
    /// pestañas superior adaptada al modelo (Classic, nano 6G, shuffle 4G)
    /// y contenido adaptable a 1366×768 y táctil.
    fn build_ipod_view(
        &self,
        device: &ConnectedDevice,
        config: &sustain_app_runtime::SyncDevice,
        manual_manage: bool,
    ) {
        let mount_path = match &device.target {
            sustain_app_runtime::DeviceTarget::Filesystem { mount_path } => {
                Some(mount_path.as_path())
            }
            sustain_app_runtime::DeviceTarget::Mtp(_) => None,
        };
        let facts = mount_path.map(crate::ipod_card::read_facts);
        let ipod_kind = facts
            .as_ref()
            .map_or(crate::ipod_card::IpodKind::Other, |f| f.kind);
        let is_classic = ipod_kind == crate::ipod_card::IpodKind::Classic;
        let tabs = ipod_tabs_for_kind(ipod_kind);

        let stack = gtk::Stack::new();
        stack.set_transition_type(gtk::StackTransitionType::Crossfade);
        stack.set_transition_duration(120);
        stack.set_hexpand(true);
        stack.set_vexpand(true);

        for (tab_id, tab_title) in &tabs {
            match *tab_id {
                "summary" => {
                    let page = self.build_ipod_summary_tab(
                        device,
                        config,
                        manual_manage,
                        facts.as_ref(),
                        ipod_kind,
                    );
                    stack.add_titled(&page, Some("summary"), tab_title);
                }
                "info" => {
                    // Sustain300e: contactos, calendarios y notas locales hacia iPod Classic.
                    let page = self.build_ipod_info_tab(device, mount_path);
                    stack.add_titled(&page, Some("info"), tab_title);
                }
                "music" => {
                    let page = self.build_ipod_music_tab(device, manual_manage, facts.as_ref());
                    stack.add_titled(&page, Some("music"), tab_title);
                }
                "podcasts" => {
                    let page = self.build_ipod_podcasts_tab(device);
                    stack.add_titled(&page, Some("podcasts"), tab_title);
                }
                "movies" => {
                    let page = self.build_ipod_movies_tab(device, is_classic);
                    stack.add_titled(&page, Some("movies"), tab_title);
                }
                "photos" => {
                    let page = self.build_ipod_photos_tab(device, ipod_kind);
                    stack.add_titled(&page, Some("photos"), tab_title);
                }
                "games" => {
                    let page = self.build_ipod_games_tab(mount_path);
                    stack.add_titled(&page, Some("games"), tab_title);
                }
                "on_this_ipod" => {
                    // Sustain300e: pestaña «En este iPod» estilo iTunes 11 (contenido real del iPod).
                    let page = on_this_ipod::build_on_this_ipod_tab(
                        self,
                        device,
                        manual_manage,
                        mount_path,
                    );
                    stack.add_titled(&page, Some("on_this_ipod"), tab_title);
                }
                _ => {}
            }
        }

        let saved_tab = self.active_ipod_tab.borrow().clone();
        let initial_tab = if stack.child_by_name(&saved_tab).is_some() {
            stack.set_visible_child_name(&saved_tab);
            saved_tab
        } else {
            stack.set_visible_child_name("summary");
            *self.active_ipod_tab.borrow_mut() = "summary".to_owned();
            "summary".to_owned()
        };

        // Sustain300e: barra de pestañas gris delgada estilo iTunes 11:
        // nombre + ⏏ a la izquierda, pestañas pequeñas en píldora al centro, Listo a la derecha.
        let tabs_bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        tabs_bar.add_css_class("ipod-tabs-bar");
        tabs_bar.set_hexpand(true);

        let left_box = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        left_box.set_valign(gtk::Align::Center);
        let dev_label = gtk::Label::new(Some(&config.label));
        dev_label.add_css_class("ipod-tabs-device-name");
        dev_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        dev_label.set_max_width_chars(20);
        left_box.append(&dev_label);

        let eject_btn = gtk::Button::from_icon_name("media-eject-symbolic");
        eject_btn.add_css_class("flat");
        eject_btn.add_css_class("ipod-eject-button");
        eject_btn.set_tooltip_text(Some(&gettext("Eject")));
        eject_btn.set_valign(gtk::Align::Center);
        {
            let on_eject = self.on_device_eject.clone();
            let device = device.clone();
            eject_btn.connect_clicked(move |_| {
                if let Some(cb) = on_eject.borrow().as_ref() {
                    cb(device.clone());
                }
            });
        }
        left_box.append(&eject_btn);
        tabs_bar.append(&left_box);

        let pills_box = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        pills_box.add_css_class("ipod-tabs-pills");
        pills_box.set_halign(gtk::Align::Center);
        pills_box.set_valign(gtk::Align::Center);

        let mut anchor: Option<gtk::ToggleButton> = None;
        for (tab_id, tab_title) in tabs {
            let btn = gtk::ToggleButton::with_label(&tab_title);
            btn.add_css_class("ipod-tab-pill");
            btn.set_valign(gtk::Align::Center);
            match &anchor {
                Some(first) => btn.set_group(Some(first)),
                None => anchor = Some(btn.clone()),
            }
            if tab_id == initial_tab {
                btn.set_active(true);
            }
            let stack_clone = stack.clone();
            let active_tab = self.active_ipod_tab.clone();
            let tab_name = tab_id.to_owned();
            btn.connect_toggled(move |b| {
                if b.is_active() {
                    stack_clone.set_visible_child_name(&tab_name);
                    *active_tab.borrow_mut() = tab_name.clone();
                }
            });
            pills_box.append(&btn);
        }

        let tabs_scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .hexpand(true)
            .child(&pills_box)
            .build();
        tabs_bar.append(&tabs_scroller);

        let done_btn = gtk::Button::with_label(&gettext("Done"));
        done_btn.add_css_class("suggested-action");
        done_btn.add_css_class("ipod-done-button");
        done_btn.set_valign(gtk::Align::Center);
        {
            let on_done = self.on_device_forgotten.clone();
            done_btn.connect_clicked(move |_| {
                if let Some(cb) = on_done.borrow().as_ref() {
                    cb();
                }
            });
        }
        tabs_bar.append(&done_btn);

        self.body.append(&tabs_bar);
        self.body.append(&stack);
    }

    /// Sustain300e: pestaña Resumen estilo iTunes 11:
    /// 1) Tarjeta del iPod (imagen, nombre, insignia de capacidad + batería, Capacidad,
    ///    Número de serie, Formato; a la derecha Versión de software y botones)
    /// 2) Tarjeta de Respaldos (último respaldo, Respaldar ahora)
    /// 3) Tarjeta de Opciones compacta (con conversión AAC en una sola línea).
    fn build_ipod_summary_tab(
        &self,
        device: &ConnectedDevice,
        config: &sustain_app_runtime::SyncDevice,
        manual_manage: bool,
        facts: Option<&crate::ipod_card::IpodFacts>,
        ipod_kind: crate::ipod_card::IpodKind,
    ) -> gtk::ScrolledWindow {
        let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
        page.add_css_class("ipod-tab-page");
        page.set_margin_top(14);
        page.set_margin_bottom(14);
        page.set_margin_start(22);
        page.set_margin_end(22);
        page.set_hexpand(true);

        // --- Tarjeta superior: iPod ---
        let section_heading = facts
            .map(crate::ipod_card::IpodFacts::section_title)
            .unwrap_or_else(|| gettext("iPod"));
        let ipod_section_title = gtk::Label::new(Some(&section_heading));
        ipod_section_title.add_css_class("ipod-card-heading");
        ipod_section_title.set_xalign(0.0);
        page.append(&ipod_section_title);

        let summary_card = gtk::Box::new(gtk::Orientation::Horizontal, 24);
        summary_card.add_css_class("ipod-summary-card");
        summary_card.set_hexpand(true);

        // Columna izquierda: imagen del iPod + identidad y datos técnicos
        let identity_box = gtk::Box::new(gtk::Orientation::Horizontal, 16);
        identity_box.set_hexpand(true);
        if let Some(facts) = facts {
            let pic = crate::ipod_card::ipod_picture(facts);
            pic.set_valign(gtk::Align::Center);
            identity_box.append(&pic);
        }

        let info_col = gtk::Box::new(gtk::Orientation::Vertical, 4);
        info_col.set_valign(gtk::Align::Center);
        info_col.set_hexpand(true);

        let name_label = gtk::Label::new(Some(&config.label));
        name_label.add_css_class("ipod-device-name");
        name_label.set_xalign(0.0);
        info_col.append(&name_label);

        // Insignia de capacidad + icono de batería (estilo iTunes 11)
        let badges_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        badges_row.set_valign(gtk::Align::Center);
        if let Some(nominal) = facts.as_ref().and_then(|f| f.model.map(|m| m.nominal)) {
            let badge = gtk::Label::new(Some(nominal));
            badge.add_css_class("ipod-capacity-badge");
            badge.set_valign(gtk::Align::Center);
            badges_row.append(&badge);
        }
        let battery_icon = gtk::Image::from_icon_name("battery-full-symbolic");
        battery_icon.set_pixel_size(16);
        battery_icon.add_css_class("ipod-battery-icon");
        battery_icon.set_tooltip_text(Some(&gettext("Connected")));
        badges_row.append(&battery_icon);
        info_col.append(&badges_row);

        let grid = gtk::Grid::new();
        grid.set_row_spacing(3);
        grid.set_column_spacing(10);
        grid.set_margin_top(6);

        let capacity_value = facts
            .as_ref()
            .filter(|f| f.total_bytes > 0)
            .map(|f| {
                tr_format!(
                    gettext("{size} ({free} free)"),
                    size = crate::ipod_card::human_size_gb(f.total_bytes),
                    free = crate::ipod_card::human_size_gb(f.free_bytes)
                )
            })
            .unwrap_or_else(|| gettext("Unknown"));

        let serial_value = facts
            .as_ref()
            .and_then(|f| f.serial_number.clone())
            .unwrap_or_else(|| "—".to_owned());

        let format_value = facts
            .as_ref()
            .and_then(|f| f.format.clone())
            .unwrap_or_else(|| "—".to_owned());

        for (row_idx, (k, v)) in [
            (gettext("Capacity:"), capacity_value),
            (gettext("Serial Number:"), serial_value),
            (gettext("Format:"), format_value),
        ]
        .into_iter()
        .enumerate()
        {
            let key_label = gtk::Label::new(Some(&k));
            key_label.add_css_class("ipod-meta-key");
            key_label.set_xalign(0.0);
            let val_label = gtk::Label::new(Some(&v));
            val_label.add_css_class("ipod-meta-value");
            val_label.set_xalign(0.0);
            val_label.set_selectable(true);
            grid.attach(&key_label, 0, row_idx as i32, 1, 1);
            grid.attach(&val_label, 1, row_idx as i32, 1, 1);
        }
        info_col.append(&grid);

        if let Some(facts) = facts {
            let mut extra = vec![tr_format!(gettext("{count} songs"), count = facts.songs)];
            if let Some(when) = facts.last_sync.and_then(|time| {
                let seconds = time
                    .duration_since(std::time::SystemTime::UNIX_EPOCH)
                    .ok()?
                    .as_secs();
                glib::DateTime::from_unix_local(i64::try_from(seconds).ok()?).ok()
            }) && let Ok(text) = when.format("%d/%m/%Y %H:%M")
            {
                extra.push(tr_format!(
                    gettext("last synced {when}"),
                    when = text.to_string()
                ));
            }
            let extra_label = gtk::Label::new(Some(&extra.join("  \u{b7}  ")));
            extra_label.add_css_class("dim-label");
            extra_label.add_css_class("caption");
            extra_label.set_xalign(0.0);
            extra_label.set_margin_top(3);
            info_col.append(&extra_label);
        }

        identity_box.append(&info_col);
        summary_card.append(&identity_box);

        // Columna derecha: Versión de software (solo si se pudo leer el firmware real)
        // y botones (estilo iTunes 11).
        let version_col = gtk::Box::new(gtk::Orientation::Vertical, 6);
        version_col.set_valign(gtk::Align::Center);
        version_col.set_size_request(280, -1);

        if let Some(version_value) = facts.as_ref().and_then(|f| f.software_version.as_deref()) {
            let version_heading = gtk::Label::new(Some(&tr_format!(
                gettext("Software Version {version}"),
                version = version_value
            )));
            version_heading.add_css_class("ipod-version-heading");
            version_heading.set_xalign(0.0);
            version_col.append(&version_heading);
        }

        let model_text = facts
            .map(crate::ipod_card::model_summary_line)
            .unwrap_or_else(|| gettext("iPod"));
        let model_label = gtk::Label::new(Some(&model_text));
        model_label.add_css_class("dim-label");
        model_label.add_css_class("caption");
        model_label.set_xalign(0.0);
        model_label.set_wrap(true);
        version_col.append(&model_label);

        let btn_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        btn_row.set_margin_top(6);
        btn_row.append(&self.build_forget_button(device));
        version_col.append(&btn_row);

        summary_card.append(&version_col);
        page.append(&summary_card);

        // --- Tarjeta media: Respaldos (estilo iTunes 11) ---
        let backups_title = gtk::Label::new(Some(&gettext("Backups")));
        backups_title.add_css_class("ipod-card-heading");
        backups_title.set_xalign(0.0);
        page.append(&backups_title);

        let backups_card = gtk::Box::new(gtk::Orientation::Horizontal, 24);
        backups_card.add_css_class("ipod-summary-card");
        backups_card.set_hexpand(true);

        let (backup_icon, backup_state, backup_detail) = crate::ipod_card::backup_summary();

        let backup_info = gtk::Box::new(gtk::Orientation::Vertical, 4);
        backup_info.set_hexpand(true);
        backup_info.set_valign(gtk::Align::Center);

        // Sustain300e: chip de estado de respaldo estilo upstream (edacf048, 0e0d63bd):
        // gris neutro cuando está al día, aviso del tema cuando falta o falló.
        let backup_header = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        backup_header.add_css_class("device-analysis-chip");
        backup_header.add_css_class(if backup_icon == "emblem-ok-symbolic" {
            "complete"
        } else {
            "missing"
        });
        backup_header.set_halign(gtk::Align::Start);
        let backup_img = gtk::Image::from_icon_name(backup_icon);
        backup_img.set_pixel_size(16);
        backup_header.append(&backup_img);
        let state_label = gtk::Label::new(Some(&backup_state));
        state_label.set_xalign(0.0);
        backup_header.append(&state_label);
        backup_info.append(&backup_header);

        let detail_label = gtk::Label::new(Some(&backup_detail));
        detail_label.add_css_class("dim-label");
        detail_label.add_css_class("caption");
        detail_label.set_xalign(0.0);
        detail_label.set_wrap(true);
        backup_info.append(&detail_label);

        backups_card.append(&backup_info);

        let backup_actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        backup_actions.set_valign(gtk::Align::Center);
        backup_actions.append(&self.build_backup_button(&backup_state, &backup_detail));
        backups_card.append(&backup_actions);

        page.append(&backups_card);

        // --- Tarjeta inferior: Opciones compactas ---
        let options_title = gtk::Label::new(Some(&gettext("Options")));
        options_title.add_css_class("ipod-card-heading");
        options_title.set_xalign(0.0);
        page.append(&options_title);

        let options_card = gtk::Box::new(gtk::Orientation::Vertical, 4);
        options_card.add_css_class("ipod-summary-card");
        options_card.add_css_class("ipod-options-card");
        options_card.set_hexpand(true);

        // Sustain300e: desactivado por omisión; cada sincronización conserva además
        // su vista previa y un respaldo completo verificado fuera del dispositivo.
        let allow_writes =
            gtk::CheckButton::with_label(&gettext("Allow changes to iPods (a backup is required)"));
        allow_writes.set_active(self.runtime.borrow().ipod_writes_allowed());
        allow_writes.set_sensitive(!self.runtime.borrow().device_sync_in_progress());
        {
            let panel = self.clone();
            let device = device.clone();
            allow_writes.connect_toggled(move |button| {
                let _ = panel
                    .runtime
                    .borrow_mut()
                    .set_ipod_writes_allowed(button.is_active());
                panel.request_plan(&device);
                panel.rebuild(&device);
            });
        }
        options_card.append(&allow_writes);

        // Sustain300e: opciones propias del iPod shuffle (VoiceOver con idioma, uso como disco, límite de volumen).
        if ipod_kind == crate::ipod_card::IpodKind::Shuffle {
            self.append_voiceover_option(&options_card, device);
        }

        let checked_only = gtk::CheckButton::with_label(&gettext("Sync only checked songs"));
        checked_only.add_css_class("ipod-option-check");
        checked_only.set_active(config.checked_only);
        checked_only.set_sensitive(!manual_manage);
        {
            let panel = self.clone();
            let device = device.clone();
            checked_only.connect_toggled(move |button| {
                if panel.command_controller.dispatch_succeeded(
                    ApplicationCommand::SetDeviceCheckedOnly {
                        device_id: device.id.clone(),
                        checked_only: button.is_active(),
                    },
                ) {
                    panel.request_plan(&device);
                    panel.fire_summary_refresh();
                }
                panel.rebuild(&device);
            });
        }
        options_card.append(&checked_only);

        self.append_convert_option(&options_card, device);

        let manual_check = gtk::CheckButton::with_label(&gettext("Manually manage music"));
        manual_check.add_css_class("ipod-option-check");
        manual_check.set_active(manual_manage);
        {
            let panel = self.clone();
            let device = device.clone();
            manual_check.connect_toggled(move |button| {
                panel
                    .runtime
                    .borrow_mut()
                    .set_device_manual_manage(&device.id, button.is_active());
                panel.request_plan(&device);
                panel.fire_summary_refresh();
                panel.rebuild(&device);
            });
        }
        options_card.append(&manual_check);

        // Sustain300e: "Habilitar uso como disco" en nano y shuffle; "Limitar volumen máximo" en shuffle.
        if matches!(
            ipod_kind,
            crate::ipod_card::IpodKind::Nano | crate::ipod_card::IpodKind::Shuffle
        ) {
            self.append_disk_use_option(&options_card, device);
        }
        if ipod_kind == crate::ipod_card::IpodKind::Shuffle {
            self.append_volume_limit_option(&options_card, device);
        }

        // Selector de formato en disco dentro de un expander para no recargar Resumen
        let format_expander = gtk::Expander::new(Some(&gettext("On-drive format")));
        format_expander.set_margin_top(2);
        let format_group = gtk::Box::new(gtk::Orientation::Vertical, 2);
        format_group.set_margin_top(4);
        format_group.set_margin_start(12);
        let mut anchor: Option<gtk::CheckButton> = None;
        for &layout in DeviceLayout::offered_for(config.kind) {
            let radio = gtk::CheckButton::with_label(&gettext(layout.label()));
            radio.add_css_class("ipod-option-check");
            match &anchor {
                Some(first) => radio.set_group(Some(first)),
                None => anchor = Some(radio.clone()),
            }
            radio.set_active(layout == config.layout);
            {
                let panel = self.clone();
                let device = device.clone();
                radio.connect_toggled(move |radio| {
                    if radio.is_active() {
                        if panel.command_controller.dispatch_succeeded(
                            ApplicationCommand::SetDeviceLayout {
                                device_id: device.id.clone(),
                                layout,
                            },
                        ) {
                            panel.request_plan(&device);
                        }
                        panel.rebuild(&device);
                    }
                });
            }
            format_group.append(&radio);
        }
        format_expander.set_child(Some(&format_group));
        options_card.append(&format_expander);

        page.append(&options_card);

        gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .hexpand(true)
            .vexpand(true)
            .child(&page)
            .build()
    }

    /// Sustain300e: pestaña Juegos (abre el gestor de juegos Click Wheel).
    fn build_ipod_games_tab(&self, mount_path: Option<&std::path::Path>) -> gtk::Box {
        let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
        page.set_margin_top(16);
        page.set_margin_bottom(16);
        page.set_margin_start(24);
        page.set_margin_end(24);
        page.set_hexpand(true);

        let card = gtk::Box::new(gtk::Orientation::Vertical, 12);
        card.add_css_class("ipod-summary-card");
        let title = gtk::Label::new(Some(&gettext("iPod Games")));
        title.add_css_class("heading");
        title.set_xalign(0.0);
        card.append(&title);

        let note = gtk::Label::new(Some(&gettext(
            "Manage Click Wheel games installed on this iPod.",
        )));
        note.add_css_class("dim-label");
        note.set_xalign(0.0);
        note.set_wrap(true);
        card.append(&note);

        if let Some(mount_path) = mount_path {
            let games = gtk::Button::with_label(&gettext("Games…"));
            games.add_css_class("ipod-action-button");
            games.set_halign(gtk::Align::Start);
            let mount_path = mount_path.to_path_buf();
            games.connect_clicked(move |button| {
                let parent = button.root().and_downcast::<gtk::Window>();
                crate::games_dialog::open(parent.as_ref(), &mount_path);
            });
            card.append(&games);
        }

        page.append(&card);
        page
    }

    /// Sustain300e: botón "Respaldar ahora" en la tarjeta Respaldos (muestra estado del respaldo).
    fn build_backup_button(&self, state: &str, detail: &str) -> gtk::Button {
        let button = gtk::Button::with_label(&gettext("Back Up Now"));
        button.add_css_class("ipod-action-button");
        let state = state.to_owned();
        let detail = detail.to_owned();
        button.connect_clicked(move |btn| {
            let parent = btn.root().and_downcast::<gtk::Window>();
            let alert = gtk::AlertDialog::builder()
                .message(&state)
                .detail(&detail)
                .modal(true)
                .build();
            alert.show(parent.as_ref());
        });
        button
    }

    /// Sustain300e: botón "Olvidar dispositivo" compartido entre Resumen (iPod) y la barra inferior.
    fn build_forget_button(&self, device: &ConnectedDevice) -> gtk::Button {
        let forget = gtk::Button::with_label(&gettext("Forget device"));
        forget.add_css_class("ipod-action-button");
        let panel = self.clone();
        let device_id = device.id.clone();
        forget.connect_clicked(move |_| {
            if !panel
                .command_controller
                .dispatch_succeeded(ApplicationCommand::ForgetDevice {
                    device_id: device_id.clone(),
                })
            {
                return;
            }
            Self::clear(&panel.body);
            Self::clear(&panel.bottom_bar);
            panel.current_device.replace(None);
            panel.current_device_connected.set(false);
            panel.fire_summary_refresh();
            let on_forgotten = panel.on_device_forgotten.borrow().clone();
            if let Some(on_forgotten) = on_forgotten {
                on_forgotten();
            }
        });
        forget
    }

    /// Sustain300e: "Convertir canciones de mayor calidad a [128 kbps] AAC" en una línea, como iTunes 11.
    fn append_convert_option(&self, column: &gtk::Box, device: &ConnectedDevice) {
        const RATES: [u32; 3] = [128, 192, 256];
        let runtime = self.command_controller.runtime();
        let current = runtime
            .borrow()
            .settings()
            .ui
            .device_convert_kbps
            .get(device.id.as_str())
            .copied();
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row.set_valign(gtk::Align::Center);
        let check = gtk::CheckButton::with_label(&gettext("Convert higher bit rate songs to"));
        check.add_css_class("ipod-option-check");
        check.set_active(current.is_some());
        let labels: Vec<String> = RATES.iter().map(|rate| format!("{rate} kbps")).collect();
        let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let rate = gtk::DropDown::from_strings(&label_refs);
        rate.add_css_class("ipod-inline-dropdown");
        rate.set_selected(RATES.iter().position(|r| Some(*r) == current).unwrap_or(0) as u32);
        rate.set_sensitive(current.is_some());
        rate.set_valign(gtk::Align::Center);
        let aac_label = gtk::Label::new(Some("AAC"));
        aac_label.set_valign(gtk::Align::Center);
        row.append(&check);
        row.append(&rate);
        row.append(&aac_label);
        column.append(&row);
        let save = {
            let panel = self.clone();
            let device = device.clone();
            let check = check.clone();
            let rate = rate.clone();
            Rc::new(move || {
                let runtime = panel.command_controller.runtime();
                let mut ui = runtime.borrow().settings().ui.clone();
                if check.is_active() {
                    let kbps = RATES[(rate.selected() as usize).min(RATES.len() - 1)];
                    ui.device_convert_kbps
                        .insert(device.id.as_str().to_owned(), kbps);
                } else {
                    ui.device_convert_kbps.remove(device.id.as_str());
                }
                rate.set_sensitive(check.is_active());
                let result = runtime.borrow_mut().save_ui_settings(ui);
                match result {
                    Ok(()) => {
                        panel.request_plan(&device);
                        panel.fire_summary_refresh();
                    }
                    Err(error) => panel.command_controller.report_command_error(&error),
                }
            })
        };
        let on_check = save.clone();
        check.connect_toggled(move |_| on_check());
        rate.connect_selected_notify(move |_| save());
    }

    /// Sustain300e: opción "Habilitar VoiceOver" + selector de idioma para iPod shuffle 4G.
    fn append_voiceover_option(&self, column: &gtk::Box, device: &ConnectedDevice) {
        let langs = voiceover_languages();
        let runtime = self.command_controller.runtime();
        let (enabled, saved_lang) = {
            let settings = runtime.borrow();
            let ui = &settings.settings().ui;
            let enabled = ui
                .device_voiceover_enabled
                .get(device.id.as_str())
                .copied()
                .unwrap_or(true);
            let lang = ui
                .device_voiceover_language
                .get(device.id.as_str())
                .cloned()
                .unwrap_or_else(|| "es_MX".to_owned());
            (enabled, lang)
        };

        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.set_valign(gtk::Align::Center);

        let check = gtk::CheckButton::with_label(&gettext("Enable VoiceOver"));
        check.add_css_class("ipod-option-check");
        check.set_active(enabled);

        let lang_label = gtk::Label::new(Some(&gettext("Language:")));
        lang_label.add_css_class("dim-label");
        lang_label.set_valign(gtk::Align::Center);
        lang_label.set_margin_start(8);

        let label_refs: Vec<&str> = langs.iter().map(|(_, label)| label.as_str()).collect();
        let dropdown = gtk::DropDown::from_strings(&label_refs);
        dropdown.add_css_class("ipod-inline-dropdown");
        let selected = langs
            .iter()
            .position(|(code, _)| *code == saved_lang)
            .unwrap_or(0) as u32;
        dropdown.set_selected(selected);
        dropdown.set_sensitive(enabled);
        dropdown.set_valign(gtk::Align::Center);

        row.append(&check);
        row.append(&lang_label);
        row.append(&dropdown);
        column.append(&row);

        let codes: Vec<&'static str> = langs.iter().map(|(code, _)| *code).collect();
        let save = {
            let panel = self.clone();
            let device = device.clone();
            let check = check.clone();
            let dropdown = dropdown.clone();
            Rc::new(move || {
                let is_on = check.is_active();
                dropdown.set_sensitive(is_on);
                let runtime = panel.command_controller.runtime();
                let mut ui = runtime.borrow().settings().ui.clone();
                ui.device_voiceover_enabled
                    .insert(device.id.as_str().to_owned(), is_on);
                let code = codes[(dropdown.selected() as usize).min(codes.len() - 1)];
                ui.device_voiceover_language
                    .insert(device.id.as_str().to_owned(), code.to_owned());
                if let Err(error) = runtime.borrow_mut().save_ui_settings(ui) {
                    panel.command_controller.report_command_error(&error);
                }
            })
        };
        let on_check = save.clone();
        check.connect_toggled(move |_| on_check());
        dropdown.connect_selected_notify(move |_| save());
    }

    /// Sustain300e: opción "Habilitar uso como disco" (nano 6G y shuffle 4G), estilo iTunes 11.
    fn append_disk_use_option(&self, column: &gtk::Box, device: &ConnectedDevice) {
        let enabled = self
            .command_controller
            .runtime()
            .borrow()
            .settings()
            .ui
            .device_disk_use
            .get(device.id.as_str())
            .copied()
            .unwrap_or(false);
        let check = gtk::CheckButton::with_label(&gettext("Enable disk use"));
        check.add_css_class("ipod-option-check");
        check.set_active(enabled);
        {
            let panel = self.clone();
            let device = device.clone();
            check.connect_toggled(move |button| {
                let runtime = panel.command_controller.runtime();
                let mut ui = runtime.borrow().settings().ui.clone();
                if button.is_active() {
                    ui.device_disk_use
                        .insert(device.id.as_str().to_owned(), true);
                } else {
                    ui.device_disk_use.remove(device.id.as_str());
                }
                if let Err(error) = runtime.borrow_mut().save_ui_settings(ui) {
                    panel.command_controller.report_command_error(&error);
                }
            });
        }
        column.append(&check);
    }

    /// Sustain300e: opción "Limitar volumen máximo" + deslizador para iPod shuffle 4G.
    fn append_volume_limit_option(&self, column: &gtk::Box, device: &ConnectedDevice) {
        let saved = self
            .command_controller
            .runtime()
            .borrow()
            .settings()
            .ui
            .device_volume_limit
            .get(device.id.as_str())
            .copied();
        let initial_pct = saved.unwrap_or(80).clamp(10, 100);

        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.set_valign(gtk::Align::Center);

        let check = gtk::CheckButton::with_label(&gettext("Limit maximum volume"));
        check.add_css_class("ipod-option-check");
        check.set_active(saved.is_some());

        let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 10.0, 100.0, 5.0);
        scale.add_css_class("ipod-volume-limit-scale");
        scale.set_draw_value(false);
        scale.set_value(f64::from(initial_pct));
        scale.set_size_request(150, -1);
        scale.set_sensitive(saved.is_some());
        scale.set_valign(gtk::Align::Center);

        let pct_label = gtk::Label::new(Some(&format!("{initial_pct}%")));
        pct_label.add_css_class("dim-label");
        pct_label.set_width_chars(4);
        pct_label.set_xalign(1.0);
        pct_label.set_sensitive(saved.is_some());
        pct_label.set_valign(gtk::Align::Center);

        row.append(&check);
        row.append(&scale);
        row.append(&pct_label);
        column.append(&row);

        let save = {
            let panel = self.clone();
            let device = device.clone();
            let check = check.clone();
            let scale = scale.clone();
            let pct_label = pct_label.clone();
            Rc::new(move || {
                let active = check.is_active();
                let pct = (scale.value().round() as u8).clamp(10, 100);
                scale.set_sensitive(active);
                pct_label.set_sensitive(active);
                pct_label.set_text(&format!("{pct}%"));
                let runtime = panel.command_controller.runtime();
                let mut ui = runtime.borrow().settings().ui.clone();
                if active {
                    ui.device_volume_limit
                        .insert(device.id.as_str().to_owned(), pct);
                } else {
                    ui.device_volume_limit.remove(device.id.as_str());
                }
                if let Err(error) = runtime.borrow_mut().save_ui_settings(ui) {
                    panel.command_controller.report_command_error(&error);
                }
            })
        };
        let on_check = save.clone();
        check.connect_toggled(move |_| on_check());
        scale.connect_value_changed(move |_| save());
    }

    /// Sustain300e: sección "Fotos" para el iPod Classic (casilla "Sincronizar fotos desde" + carpeta).
    fn append_photos_option(&self, column: &gtk::Box, device: &ConnectedDevice) {
        column.append(&section_label(&gettext("Photos")));
        let runtime = self.command_controller.runtime();
        let saved_folder = runtime
            .borrow()
            .settings()
            .ui
            .device_photos_folder
            .get(device.id.as_str())
            .cloned();
        let initial_folder = saved_folder.clone().unwrap_or_else(default_photos_folder);
        let chosen_folder = Rc::new(RefCell::new(initial_folder.clone()));

        let row = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let check = gtk::CheckButton::with_label(&gettext("Sync photos from"));
        check.set_active(saved_folder.is_some());

        let folder_button = gtk::Button::with_label(&folder_display_label(&initial_folder));
        folder_button.set_tooltip_text(Some(&initial_folder));
        folder_button.set_sensitive(saved_folder.is_some());
        folder_button.set_halign(gtk::Align::Start);
        folder_button.set_margin_start(26);

        let caption = gtk::Label::new(Some(&gettext("Subfolders are synced as albums.")));
        caption.set_xalign(0.0);
        caption.set_wrap(true);
        caption.add_css_class("dim-label");
        caption.set_margin_start(26);

        row.append(&check);
        row.append(&folder_button);
        row.append(&caption);
        column.append(&row);

        // Sustain300e: casillas "Sincronizar películas" y "Sincronizar series (no vistas)" para iPod Classic.
        let sync_movies_saved = self
            .command_controller
            .runtime()
            .borrow()
            .settings()
            .ui
            .device_sync_movies
            .get(device.id.as_str())
            .copied()
            .unwrap_or(false);
        let sync_movies_check = gtk::CheckButton::with_label(&gettext("Sync movies"));
        sync_movies_check.set_active(sync_movies_saved);
        {
            let panel = self.clone();
            let device = device.clone();
            sync_movies_check.connect_toggled(move |check| {
                let runtime = panel.command_controller.runtime();
                let mut ui = runtime.borrow().settings().ui.clone();
                if check.is_active() {
                    ui.device_sync_movies
                        .insert(device.id.as_str().to_owned(), true);
                } else {
                    ui.device_sync_movies.remove(device.id.as_str());
                }
                if let Err(error) = runtime.borrow_mut().save_ui_settings(ui) {
                    panel.command_controller.report_command_error(&error);
                }
            });
        }
        column.append(&sync_movies_check);

        let sync_tv_saved = self
            .command_controller
            .runtime()
            .borrow()
            .settings()
            .ui
            .device_sync_unwatched_tv_shows
            .get(device.id.as_str())
            .copied()
            .unwrap_or(false);
        let sync_tv_check = gtk::CheckButton::with_label(&gettext("Sync TV shows (unwatched)"));
        sync_tv_check.set_active(sync_tv_saved);
        {
            let panel = self.clone();
            let device = device.clone();
            sync_tv_check.connect_toggled(move |check| {
                let runtime = panel.command_controller.runtime();
                let mut ui = runtime.borrow().settings().ui.clone();
                if check.is_active() {
                    ui.device_sync_unwatched_tv_shows
                        .insert(device.id.as_str().to_owned(), true);
                } else {
                    ui.device_sync_unwatched_tv_shows.remove(device.id.as_str());
                }
                if let Err(error) = runtime.borrow_mut().save_ui_settings(ui) {
                    panel.command_controller.report_command_error(&error);
                }
            });
        }
        column.append(&sync_tv_check);

        let save = {
            let panel = self.clone();
            let device = device.clone();
            let check = check.clone();
            let folder_button = folder_button.clone();
            let chosen_folder = chosen_folder.clone();
            Rc::new(move || {
                let runtime = panel.command_controller.runtime();
                let mut ui = runtime.borrow().settings().ui.clone();
                if check.is_active() {
                    let folder = chosen_folder.borrow().clone();
                    ui.device_photos_folder
                        .insert(device.id.as_str().to_owned(), folder);
                } else {
                    ui.device_photos_folder.remove(device.id.as_str());
                }
                folder_button.set_sensitive(check.is_active());
                if let Err(error) = runtime.borrow_mut().save_ui_settings(ui) {
                    panel.command_controller.report_command_error(&error);
                }
            })
        };

        {
            let on_check = save.clone();
            check.connect_toggled(move |_| on_check());
        }
        {
            let save = save.clone();
            let folder_button_for_click = folder_button.clone();
            let chosen_folder = chosen_folder.clone();
            folder_button.connect_clicked(move |button| {
                let dialog = gtk::FileDialog::builder()
                    .title(gettext("Choose Photos Folder"))
                    .modal(true)
                    .build();
                let current = std::path::PathBuf::from(chosen_folder.borrow().as_str());
                if current.is_dir() {
                    dialog.set_initial_folder(Some(&gtk::gio::File::for_path(&current)));
                }
                let parent = button
                    .root()
                    .and_then(|root| root.downcast::<gtk::Window>().ok());
                let save = save.clone();
                let folder_button = folder_button_for_click.clone();
                let chosen_folder = chosen_folder.clone();
                dialog.select_folder(
                    parent.as_ref(),
                    None::<&gtk::gio::Cancellable>,
                    move |result| {
                        let Some(path) = result.ok().and_then(|file| file.path()) else {
                            return;
                        };
                        let text = path.to_string_lossy().into_owned();
                        folder_button.set_label(&folder_display_label(&text));
                        folder_button.set_tooltip_text(Some(&text));
                        *chosen_folder.borrow_mut() = text;
                        save();
                    },
                );
            });
        }
    }

    fn append_folder_cap(
        &self,
        container: &gtk::Box,
        device: &ConnectedDevice,
        current: FilesPerFolderCap,
    ) {
        container.append(&section_label(&gettext("Files per folder")));
        let caption = gtk::Label::new(Some(&gettext("Before chunking into numbered subfolders.")));
        caption.set_xalign(0.0);
        caption.set_wrap(true);
        caption.add_css_class("dim-label");
        container.append(&caption);

        let cap_group = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let mut anchor: Option<gtk::CheckButton> = None;
        for cap in FilesPerFolderCap::ALL {
            let radio = gtk::CheckButton::with_label(&gettext(cap.label()));
            match &anchor {
                Some(first) => radio.set_group(Some(first)),
                None => anchor = Some(radio.clone()),
            }
            // Set state before wiring the handler so this construction-time
            // activation does not dispatch a redundant command.
            radio.set_active(cap == current);
            {
                let panel = self.clone();
                let device = device.clone();
                radio.connect_toggled(move |radio| {
                    // A group emits two toggles per switch (off + on); act
                    // only on the one that became active.
                    if radio.is_active()
                        && panel.command_controller.dispatch_succeeded(
                            ApplicationCommand::SetDeviceFilesPerFolderCap {
                                device_id: device.id.clone(),
                                cap,
                            },
                        )
                    {
                        panel.request_plan(&device);
                        panel.refresh_selection_derived(&device);
                    }
                });
            }
            cap_group.append(&radio);
        }
        container.append(&cap_group);
    }

    fn append_pioneer_readiness(&self, container: &gtk::Box, device: &ConnectedDevice) {
        let section = gtk::Box::new(gtk::Orientation::Vertical, 6);
        self.populate_pioneer_readiness(&section, device);
        container.append(&section);
        // Retain the box so a background analysis completion can refill it
        // in place (see [`refresh_readiness`]).
        self.readiness_section.replace(Some(section));
    }

    /// Fill (or refill) the Pioneer "Analysis" section: one tinted chip per
    /// metric — BPM / Key / Waveform / Beat grid (ported from upstream
    /// edacf048 and 0e0d63bd).
    fn populate_pioneer_readiness(&self, section: &gtk::Box, device: &ConnectedDevice) {
        Self::clear(section);
        let readiness = self.runtime.borrow().device_analysis_readiness(&device.id);
        section.append(&section_label(&gettext("Analysis")));
        let grid = gtk::Grid::new();
        grid.set_row_spacing(6);
        grid.set_column_spacing(8);
        let metrics = [
            (gettext("BPM"), readiness.missing_bpm),
            (pgettext("musical key", "Key"), readiness.missing_key),
            (gettext("Waveform"), readiness.missing_waveform),
            (gettext("Beat grid"), readiness.missing_beat_grid),
        ];
        for (index, (name, missing)) in metrics.into_iter().enumerate() {
            let (column, row) = ((index % 2) as i32, (index / 2) as i32);
            grid.attach(&analysis_chip(&name, missing), column, row, 1, 1);
        }
        section.append(&grid);
    }

    /// Refill every part of the view that derives from the current
    /// selection and analysis state: the Pioneer readiness rows (when a
    /// Pioneer device is shown) and the bottom bar (occupation meter +
    /// pre-sync warning, both of which read the live counts). One entry
    /// point so a selection toggle and a background analysis completion
    /// can never refresh one fragment and forget the other.
    fn refresh_selection_derived(&self, device: &ConnectedDevice) {
        if let Some(section) = self.readiness_section.borrow().clone() {
            self.populate_pioneer_readiness(&section, device);
        }
        self.refresh_bottom_bar(device);
    }

    /// Recompute readiness after a background analysis run touches a track,
    /// so the BPM/Key/Waveform rows and the pre-sync warning track reality
    /// as the run progresses. A cheap no-op unless a Pioneer device view is
    /// actually on screen. The recompute is coalesced onto the next idle so
    /// a sweep of many completions costs one O(selection) pass, not one per
    /// track.
    pub(crate) fn refresh_readiness(&self) {
        if !self.root.is_mapped() || self.readiness_section.borrow().is_none() {
            return;
        }
        if self.readiness_refresh_queued.replace(true) {
            return;
        }
        let panel = self.clone();
        glib::idle_add_local_once(move || {
            panel.readiness_refresh_queued.set(false);
            // The view may have changed between scheduling and now.
            if !panel.root.is_mapped() || panel.readiness_section.borrow().is_none() {
                return;
            }
            if let Some(device) = panel.current_device.borrow().clone() {
                panel.refresh_selection_derived(&device);
            }
        });
    }

    /// Sustain300e: lista de canciones elegidas manualmente para el dispositivo,
    /// con opción de quitar cada una (solo del dispositivo, nunca de la biblioteca).
    fn build_manual_tracks_container(&self, device: &ConnectedDevice) -> gtk::Box {
        let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
        container.add_css_class("device-sync-playlist-container");
        container.set_hexpand(true);
        container.set_vexpand(true);

        let tracks = self.runtime.borrow().device_selected_tracks(&device.id);
        if tracks.is_empty() {
            let empty = gtk::Label::new(Some(&gettext(
                "Drag songs or playlists onto this device in the sidebar, then click Apply.",
            )));
            empty.set_xalign(0.0);
            empty.set_wrap(true);
            empty.add_css_class("dim-label");
            empty.set_margin_top(12);
            empty.set_margin_bottom(12);
            empty.set_margin_start(12);
            empty.set_margin_end(12);
            container.append(&empty);
            return container;
        }

        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.add_css_class("device-sync-checklist");

        for track in tracks {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.set_margin_top(4);
            row.set_margin_bottom(4);
            row.set_margin_start(8);
            row.set_margin_end(8);

            let title_text = track
                .metadata
                .title
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| gettext("Untitled"));
            let artist_text = track
                .metadata
                .artist
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("")
                .to_owned();
            let album_text = track
                .metadata
                .album
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("")
                .to_owned();
            let subtitle_text = match (artist_text.is_empty(), album_text.is_empty()) {
                (false, false) => format!("{artist_text} — {album_text}"),
                (false, true) => artist_text,
                (true, false) => album_text,
                (true, true) => String::new(),
            };

            let labels = gtk::Box::new(gtk::Orientation::Vertical, 1);
            labels.set_hexpand(true);
            let title_label = gtk::Label::new(Some(&title_text));
            title_label.set_xalign(0.0);
            title_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            labels.append(&title_label);
            if !subtitle_text.is_empty() {
                let sub = gtk::Label::new(Some(&subtitle_text));
                sub.set_xalign(0.0);
                sub.set_ellipsize(gtk::pango::EllipsizeMode::End);
                sub.add_css_class("dim-label");
                labels.append(&sub);
            }
            row.append(&labels);

            let remove_btn = gtk::Button::from_icon_name("list-remove-symbolic");
            remove_btn.add_css_class("flat");
            remove_btn.set_valign(gtk::Align::Center);
            remove_btn.set_tooltip_text(Some(&gettext("Remove from device")));
            {
                let panel = self.clone();
                let device = device.clone();
                let track_id = track.id;
                let title_for_dialog = title_text.clone();
                remove_btn.connect_clicked(move |_| {
                    let do_remove = {
                        let panel = panel.clone();
                        let device = device.clone();
                        move || {
                            if panel
                                .runtime
                                .borrow_mut()
                                .remove_device_manual_track(&device.id, track_id)
                            {
                                panel.request_plan(&device);
                                panel.fire_summary_refresh();
                                panel.rebuild(&device);
                            }
                        }
                    };
                    if let Some(parent) = panel.root.root().and_downcast::<gtk::Window>() {
                        let heading = tr_format!(
                            gettext("Remove \"{title}\" from this device?"),
                            title = title_for_dialog
                        );
                        let detail = gettext(
                            "The song will stay in your library. Click Apply to update the device.",
                        );
                        crate::confirmation::show_confirmation_alert(
                            &parent,
                            &heading,
                            &detail,
                            &gettext("Remove"),
                            do_remove,
                        );
                    } else {
                        do_remove();
                    }
                });
            }
            row.append(&remove_btn);
            list.append(&row);
        }

        let scroller = gtk::ScrolledWindow::builder()
            .min_content_height(200)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .hexpand(true)
            .vexpand(true)
            .child(&list)
            .build();
        container.append(&scroller);
        container
    }

    fn build_playlist_container(&self, device: &ConnectedDevice) -> gtk::Box {
        // The enclosing column owns the outer spacing; this is just the
        // contrasting card that fills the column height.
        let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
        container.add_css_class("device-sync-playlist-container");
        container.set_hexpand(true);
        container.set_vexpand(true);

        let runtime = self.runtime.borrow();
        let selected: std::collections::HashSet<PlaylistItem> =
            runtime.device_selection(&device.id).into_iter().collect();
        // The sidebar's order, folders left out: a folder is not synced
        // itself, only the playlists in it.
        let entries: Vec<ChecklistEntry<PlaylistItem>> = runtime
            .playlist_tree()
            .depth_first()
            .into_iter()
            .filter(|node| !matches!(node.item, PlaylistItem::Folder(_)))
            .map(|node| ChecklistEntry {
                key: node.item,
                name: node.name.clone(),
                icon: playlist_item_icon(node.item),
            })
            .collect();
        drop(runtime);

        if entries.is_empty() {
            let empty = gtk::Label::new(Some(&gettext(
                "No playlists yet. Create a playlist to sync it.",
            )));
            empty.set_xalign(0.0);
            empty.set_valign(gtk::Align::Start);
            empty.add_css_class("dim-label");
            container.append(&empty);
            return container;
        }

        let panel = self.clone();
        let device = device.clone();
        container.append(&checklist(entries, selected, move |selection| {
            if panel
                .command_controller
                .dispatch_succeeded(ApplicationCommand::SetDeviceSelection {
                    device_id: device.id.clone(),
                    selection,
                })
            {
                panel.request_plan(&device);
            }
            // The new selection changes occupation, the Sync action, the
            // Pioneer readiness counts and the status-bar summary — refresh
            // all of them in place, never touching this checklist.
            panel.refresh_selection_derived(&device);
            panel.fire_summary_refresh();
        }));
        container
    }

    fn build_artist_container(&self, device: &ConnectedDevice) -> gtk::Box {
        let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
        container.add_css_class("device-sync-playlist-container");
        container.set_hexpand(true);
        container.set_vexpand(true);

        let runtime = self.runtime.borrow();
        let saved = runtime.device_artist_selection(&device.id);
        let artists = runtime.distinct_artists();
        drop(runtime);
        let selected = ticked_artists(&artists, &saved);
        let entries: Vec<ChecklistEntry<String>> = artists
            .into_iter()
            .map(|artist| ChecklistEntry {
                name: artist.clone(),
                key: artist,
                icon: ARTIST_ICON,
            })
            .collect();

        if entries.is_empty() {
            let empty = gtk::Label::new(Some(&gettext(
                "No artists yet. Add music with artist tags to sync by artist.",
            )));
            empty.set_xalign(0.0);
            empty.set_valign(gtk::Align::Start);
            empty.add_css_class("dim-label");
            container.append(&empty);
            return container;
        }

        let panel = self.clone();
        let device = device.clone();
        container.append(&checklist(entries, selected, move |artists| {
            if panel.command_controller.dispatch_succeeded(
                ApplicationCommand::SetDeviceArtistSelection {
                    device_id: device.id.clone(),
                    artists,
                },
            ) {
                panel.request_plan(&device);
            }
            panel.refresh_selection_derived(&device);
            panel.fire_summary_refresh();
        }));
        container
    }

    /// (Re)fill the bottom bar from the current plan + device capacity.
    /// Safe to call from a playlist toggle: it only touches the bottom
    /// bar, never the checklist the toggle came from.
    fn refresh_bottom_bar(&self, device: &ConnectedDevice) {
        Self::clear(&self.bottom_bar);

        let runtime = self.runtime.borrow();
        let plan_state = runtime.device_sync_plan_state(device);
        // Pioneer hardware reads BPM/key/waveforms/beat grids from the
        // export, so warn before syncing a selection that has gaps. Other
        // layouts carry no such data, so the readiness is irrelevant and
        // left at zero.
        let is_pioneer = runtime
            .device_config(&device.id)
            .map(|config| config.layout == DeviceLayout::Pioneer)
            .unwrap_or(false);
        let is_ipod = runtime
            .device_config(&device.id)
            .map(|config| config.layout == DeviceLayout::Ipod)
            .unwrap_or(false);
        let readiness = if is_pioneer {
            runtime.device_analysis_readiness(&device.id)
        } else {
            DeviceAnalysisReadiness::default()
        };
        drop(runtime);

        let connected = self.current_device_connected.get();
        let (plan, capacity, pending) = match plan_state {
            DeviceSyncPlanState::Ready(snapshot) if connected => {
                (snapshot.plan, Some(snapshot.capacity), false)
            }
            DeviceSyncPlanState::Pending if connected => (None, None, true),
            DeviceSyncPlanState::Unavailable
            | DeviceSyncPlanState::Pending
            | DeviceSyncPlanState::Ready(_) => (None, None, false),
        };
        let selected_bytes = plan.as_ref().map(|p| p.bytes_total).unwrap_or(0);
        let total_bytes = capacity.map(|c| c.total_bytes).unwrap_or(0);
        let available_bytes = capacity.map(|c| c.available_bytes).unwrap_or(0);
        let needed_bytes = plan.as_ref().map(|p| p.space_required).unwrap_or(0);
        let over_capacity = total_bytes > 0 && needed_bytes > available_bytes;

        let (fraction, text) = if !connected {
            (0.0, gettext("Device disconnected"))
        } else if pending {
            (0.0, gettext("Calculating device sync plan..."))
        } else if capacity.is_none() {
            // Why, if the planner said, reached the user as a notification.
            (0.0, gettext("Device sync plan unavailable"))
        } else if total_bytes == 0 {
            (0.0, gettext("Device capacity unavailable"))
        } else if over_capacity {
            (
                1.0,
                tr_format!(
                    gettext("Not enough space — {needed} needed, {free} free"),
                    needed = human_bytes(needed_bytes),
                    free = human_bytes(available_bytes)
                ),
            )
        } else {
            (
                selected_bytes as f64 / total_bytes as f64,
                tr_format!(
                    // Translators: the device meter, as in "3.2 GB of 64 GB".
                    gettext("{used} of {total}"),
                    used = human_bytes(selected_bytes),
                    total = human_bytes(total_bytes)
                ),
            )
        };

        // Under capacity the meter stacks the selection by genre (or by
        // iTunes category for iPods); over capacity (or with no capacity
        // reading) it falls back to a single accent/error fill spanning `fraction`.
        let (segments, legend_segments) = if over_capacity || total_bytes == 0 {
            let single = vec![BarSegment {
                fraction,
                tint: SegmentTint::Plain,
                label: None,
                short_name: None,
            }];
            (single.clone(), single)
        } else if is_ipod {
            let (ipod_kind, cats) = match &device.target {
                sustain_app_runtime::DeviceTarget::Filesystem { mount_path } => {
                    let kind = crate::ipod_card::ipod_kind(mount_path);
                    let cats = if kind == crate::ipod_card::IpodKind::Shuffle {
                        crate::ipod_card::IpodCategoryBytes::default()
                    } else {
                        crate::ipod_card::measure_ipod_categories(mount_path)
                    };
                    (kind, cats)
                }
                sustain_app_runtime::DeviceTarget::Mtp(_) => (
                    crate::ipod_card::IpodKind::Other,
                    crate::ipod_card::IpodCategoryBytes::default(),
                ),
            };
            // Sustain300e: en Classic descontar videos medidos en el iPod si están
            // incluidos en `selected_bytes` para que Audio y Video no se solapen.
            let audio_bytes = if matches!(
                ipod_kind,
                crate::ipod_card::IpodKind::Classic | crate::ipod_card::IpodKind::Other
            ) {
                selected_bytes.saturating_sub(cats.video)
            } else {
                selected_bytes
            };
            ipod_capacity_segments(ipod_kind, audio_bytes, cats, total_bytes, available_bytes)
        } else {
            let segs = plan
                .as_ref()
                .map(|plan| genre_segments(plan, total_bytes))
                .unwrap_or_default();
            (segs.clone(), segs)
        };

        let ipod_inline_bar = is_ipod && connected && !pending && !over_capacity && total_bytes > 0;
        let bar_text = if ipod_inline_bar {
            tr_format!(gettext("{free} free"), free = human_bytes(available_bytes))
        } else {
            text
        };

        let bar = occupation_bar(segments, &bar_text, over_capacity, ipod_inline_bar);
        // Sustain300e: en iPod la barra va a todo lo ancho con etiquetas dentro de cada segmento
        // (sin leyenda debajo ni bloque "Capacidad" a la izquierda, como iTunes 11).
        let meter = gtk::Box::new(gtk::Orientation::Vertical, 6);
        meter.set_hexpand(true);
        meter.set_valign(gtk::Align::Center);
        bar.set_size_request(-1, if is_ipod { 28 } else { 34 });
        meter.append(&bar);
        if !is_ipod && let Some(legend) = occupation_legend(&legend_segments) {
            meter.append(&legend);
        }
        self.bottom_bar.append(&meter);

        // --- Actions (extreme right) ---
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        actions.set_valign(gtk::Align::Center);

        if is_ipod {
            // Sustain300e: botón Revertir junto a Aplicar/Sincronizar, como iTunes 11.
            let revert = gtk::Button::with_label(&gettext("Revert"));
            revert.add_css_class("ipod-action-button");
            revert.set_sensitive(connected && !pending);
            {
                let panel = self.clone();
                revert.connect_clicked(move |_| {
                    panel.replan();
                });
            }
            actions.append(&revert);
        } else {
            actions.append(&self.build_forget_button(device));
        }

        // Analyse the selection's missing BPM/key/waveforms. Only shown
        // when there is something analysable (always zero off Pioneer).
        if readiness.analyzable > 0 {
            let analyse = gtk::Button::with_label(&tr_format!(
                ngettext(
                    "Analyse {count} missing track",
                    "Analyse {count} missing tracks",
                    plural_count(readiness.analyzable)
                ),
                count = readiness.analyzable
            ));
            {
                let panel = self.clone();
                let device_id = device.id.clone();
                analyse.connect_clicked(move |_| {
                    panel.command_controller.dispatch_succeeded(
                        ApplicationCommand::AnalyzeDeviceTracks {
                            device_id: device_id.clone(),
                        },
                    );
                });
            }
            actions.append(&analyse);
        }

        // A sync the engine would refuse, named beside the Sync button it
        // greys out, with what the user can do about it.
        let blocker = plan.as_ref().and_then(|plan| plan.blocker);
        if let Some(blocker) = blocker {
            let reason = gtk::Label::new(Some(&sync_blocker_text(blocker)));
            reason.add_css_class("dim-label");
            reason.set_wrap(true);
            reason.set_max_width_chars(48);
            reason.set_xalign(1.0);
            actions.append(&reason);
        }

        let manual_manage = self.runtime.borrow().device_manual_manage(&device.id);
        let sync_label = if manual_manage {
            gettext("Apply")
        } else {
            gettext("Sync")
        };
        let sync = gtk::Button::with_label(&sync_label);
        sync.add_css_class("suggested-action");
        if is_ipod {
            sync.add_css_class("ipod-action-button");
        }
        sync.set_sensitive(
            connected
                && !pending
                && plan.is_some()
                && !over_capacity
                && blocker.is_none()
                && (!is_ipod || self.runtime.borrow().ipod_writes_allowed()),
        );
        {
            let command_controller = self.command_controller.clone();
            let root = self.root.clone();
            let device_id = device.id.clone();
            let remove_count = plan.as_ref().map(|p| p.to_remove.len()).unwrap_or(0);
            let warnings = PreSyncWarnings {
                missing_bpm: readiness.missing_bpm,
                missing_key: readiness.missing_key,
                missing_waveform: readiness.missing_waveform,
                missing_beat_grid: readiness.missing_beat_grid,
                remove_count,
            };
            let ipod_preview = plan.as_ref().filter(|_| is_ipod).map(|plan| tr_format!(
                gettext("iPod changes: {added} files to add, {updated} to replace, {removed} to remove. A verified backup (without music already in your library) will be saved before writing. Games, saved games and authorizations are preserved."),
                added = plan.to_copy, updated = plan.to_update, removed = plan.to_remove.len(),
            ));
            sync.connect_clicked(move |_| {
                let dispatch = {
                    let command_controller = command_controller.clone();
                    let device_id = device_id.clone();
                    move |remove_stale: bool| {
                        command_controller.dispatch_succeeded(ApplicationCommand::SyncDevice {
                            device_id: device_id.clone(),
                            remove_stale,
                        });
                    }
                };
                if let Some(preview) = &ipod_preview {
                    if let Some(parent) = root.root().and_downcast::<gtk::Window>() {
                        crate::confirmation::show_confirmation_alert(
                            &parent,
                            &gettext("Confirm iPod changes"),
                            preview,
                            &gettext("Back up and sync"),
                            move || dispatch(true),
                        );
                    }
                    return;
                }
                // Confirm before a sync that would delete stale tracks
                // (destructive) or leave analysis gaps on Pioneer hardware.
                if warnings.needs_dialog() {
                    match root.root().and_downcast::<gtk::Window>() {
                        Some(parent) => {
                            confirm_sync(&parent, warnings, move || dispatch(true));
                        }
                        // No window to host the dialog (should not happen
                        // while visible): proceed, but keep stale files
                        // rather than deleting without consent.
                        None => dispatch(warnings.remove_count == 0),
                    }
                } else {
                    dispatch(true);
                }
            });
        }
        actions.append(&sync);
        self.bottom_bar.append(&actions);
    }
}

/// Sustain300e: pestañas de la tarjeta del iPod según el modelo, como iTunes 11.
/// - Classic: Resumen, Música, Podcasts, Películas, Fotos, Juegos, En este iPod.
/// - nano 6G: Resumen, Música, Podcasts, Fotos, En este iPod (sin Películas ni Juegos).
/// - shuffle 4G: Resumen, Música, Podcasts.
fn ipod_tabs_for_kind(kind: crate::ipod_card::IpodKind) -> Vec<(&'static str, String)> {
    match kind {
        crate::ipod_card::IpodKind::Shuffle => vec![
            ("summary", gettext("Summary")),
            ("music", gettext("Music")),
            ("podcasts", gettext("Podcasts")),
        ],
        crate::ipod_card::IpodKind::Nano => vec![
            ("summary", gettext("Summary")),
            ("music", gettext("Music")),
            ("podcasts", gettext("Podcasts")),
            ("photos", gettext("Photos")),
            ("on_this_ipod", gettext("On This iPod")),
        ],
        crate::ipod_card::IpodKind::Classic | crate::ipod_card::IpodKind::Other => vec![
            ("summary", gettext("Summary")),
            ("info", gettext("Info")),
            ("music", gettext("Music")),
            ("podcasts", gettext("Podcasts")),
            ("movies", gettext("Movies")),
            ("photos", gettext("Photos")),
            ("games", gettext("Games")),
            ("on_this_ipod", gettext("On This iPod")),
        ],
    }
}

/// Sustain300e: idiomas disponibles para VoiceOver en iPod shuffle.
fn voiceover_languages() -> Vec<(&'static str, String)> {
    vec![
        ("es_MX", gettext("Spanish (Mexico)")),
        ("es_ES", gettext("Spanish (Spain)")),
        ("en_US", gettext("English (United States)")),
        ("en_GB", gettext("English (United Kingdom)")),
        ("fr_FR", gettext("French")),
        ("de_DE", gettext("German")),
        ("it_IT", gettext("Italian")),
        ("pt_BR", gettext("Portuguese (Brazil)")),
        ("ja_JP", gettext("Japanese")),
    ]
}

/// Sustain300e: carpeta de fotos por omisión (`~/Imágenes`, o la carpeta de imágenes del usuario).
fn default_photos_folder() -> String {
    if let Some(home) = std::env::var_os("HOME") {
        let imagenes = std::path::PathBuf::from(&home).join("Imágenes");
        if imagenes.is_dir() {
            return imagenes.to_string_lossy().into_owned();
        }
        if let Some(dir) = gtk::glib::user_special_dir(gtk::glib::UserDirectory::Pictures) {
            return dir.to_string_lossy().into_owned();
        }
        return imagenes.to_string_lossy().into_owned();
    }
    "~/Imágenes".to_owned()
}

/// Sustain300e: muestra el último componente de la ruta (o la ruta entera si no tiene nombre)
/// para que el botón quepa bien en la tarjeta a 1366×768.
fn folder_display_label(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| path.to_owned())
}

fn section_label(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.add_css_class("device-sync-section");
    label.set_xalign(0.0);
    label.set_margin_top(8);
    label
}

/// Sustain300e: chip de estado de análisis portado de upstream (edacf048,
/// 0e0d63bd): nombre de la métrica con marca de verificación en gris neutro
/// si está completa, o conteo de pistas faltantes en color de aviso.
fn analysis_chip(name: &str, missing: usize) -> gtk::Box {
    let chip = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    chip.add_css_class("device-analysis-chip");
    chip.set_valign(gtk::Align::Center);

    let name_label = gtk::Label::new(Some(name));
    name_label.set_xalign(0.0);
    chip.append(&name_label);

    let state = if missing == 0 {
        chip.add_css_class("complete");
        let tick = gtk::Image::from_icon_name("object-select-symbolic");
        tick.set_pixel_size(14);
        chip.append(&tick);
        tr_format!(gettext("{metric}: complete"), metric = name)
    } else {
        chip.add_css_class("missing");
        let count = gtk::Label::new(Some(&grouped(missing as u64)));
        count.add_css_class("numeric");
        chip.append(&count);
        tr_format!(
            npgettext(
                "analysis coverage",
                "{metric}: {count} track missing",
                "{metric}: {count} tracks missing",
                plural_count(missing)
            ),
            metric = name,
            count = grouped(missing as u64)
        )
    };
    chip.set_tooltip_text(Some(&state));
    chip.set_accessible_role(gtk::AccessibleRole::Img);
    chip.update_property(&[gtk::accessible::Property::Label(&state)]);
    chip
}

/// Width of the right-hand settings column.
const SETTINGS_COLUMN_WIDTH: i32 = 260;

const ARTIST_ICON: &str = "avatar-default-symbolic";

/// One coloured run of the occupation bar, as a fraction of the device
/// capacity. The tint is resolved at draw time so the meter tracks the
/// live theme accent and light/dark appearance. `label`, when present,
/// is the hover tooltip naming the slice (e.g. its genre and size).
#[derive(Clone)]
struct BarSegment {
    fraction: f64,
    tint: SegmentTint,
    label: Option<String>,
    /// Sustain300e: nombre corto pintado dentro del segmento en la barra estilo iTunes 11.
    short_name: Option<String>,
}

/// How a segment is coloured, resolved against the drawing area's live
/// colour (the theme accent, or the error colour when over capacity) so
/// nothing is baked in and the meter follows the system accent in both
/// light and dark themes.
#[derive(Clone, Copy)]
enum SegmentTint {
    /// The accent (or error colour) verbatim — the single fill shown when
    /// over capacity or when the device capacity is unknown.
    Plain,
    /// The accent rotated this many degrees around the hue wheel, for the
    /// genre palette. `0.0` is the largest genre; each further genre steps
    /// one palette slot.
    AccentHue(f64),
    /// A neutral grey for the aggregated "other genres" tail.
    Muted,
    /// Sustain300e: color fijo por categoría de iTunes (Audio, Video, Fotos, Juegos, Otros).
    Rgb(f64, f64, f64),
}

/// The genre palette size: the largest 8 genres get distinct accent-
/// derived hues; everything past that aggregates into one grey segment.
const GENRE_PALETTE_CAP: usize = 8;

/// Resolve a [`SegmentTint`] to an opaque `(r, g, b)` against the live
/// `accent` colour. Hues are spread from the accent so the palette
/// honours the user's system accent; the muted tail is a theme-neutral
/// grey ([`crate::chart::MUTED_GREY`]).
fn resolve_tint(tint: SegmentTint, accent: gdk::RGBA) -> (f64, f64, f64) {
    match tint {
        SegmentTint::Plain => (
            accent.red() as f64,
            accent.green() as f64,
            accent.blue() as f64,
        ),
        // The shared categorical palette (also used by the Statistics
        // donuts): the accent rotated around the hue wheel, kept vivid and
        // legible at this meter's translucency.
        SegmentTint::AccentHue(degrees) => crate::chart::categorical_color(accent, degrees),
        SegmentTint::Muted => crate::chart::MUTED_GREY,
        SegmentTint::Rgb(r, g, b) => (r, g, b),
    }
}

/// Sustain300e: construye los segmentos de la barra de capacidad estilo iTunes
/// según el modelo (Classic: Audio/Video/Fotos/Juegos/Otros; nano 6G: Audio/Fotos/Otros;
/// shuffle 4G: Audio/Otros) y la leyenda completa incluyendo Libre (gris).
fn ipod_capacity_segments(
    kind: crate::ipod_card::IpodKind,
    audio_bytes: u64,
    categories: crate::ipod_card::IpodCategoryBytes,
    total_bytes: u64,
    available_bytes: u64,
) -> (Vec<BarSegment>, Vec<BarSegment>) {
    if total_bytes == 0 {
        return (Vec::new(), Vec::new());
    }
    let used_disk = total_bytes.saturating_sub(available_bytes);
    let (video_bytes, photos_bytes, games_bytes) = match kind {
        crate::ipod_card::IpodKind::Shuffle => (0, 0, 0),
        crate::ipod_card::IpodKind::Nano => (0, categories.photos, 0),
        crate::ipod_card::IpodKind::Classic | crate::ipod_card::IpodKind::Other => {
            (categories.video, categories.photos, categories.games)
        }
    };
    let known = audio_bytes
        .saturating_add(video_bytes)
        .saturating_add(photos_bytes)
        .saturating_add(games_bytes);
    let other_bytes = used_disk.saturating_sub(known);

    let mut items = vec![(
        gettext("Audio"),
        audio_bytes,
        SegmentTint::Rgb(0.35, 0.61, 0.85),
    )];
    if matches!(
        kind,
        crate::ipod_card::IpodKind::Classic | crate::ipod_card::IpodKind::Other
    ) {
        items.push((
            gettext("Video"),
            video_bytes,
            SegmentTint::Rgb(0.61, 0.35, 0.71),
        ));
    }
    if matches!(
        kind,
        crate::ipod_card::IpodKind::Classic
            | crate::ipod_card::IpodKind::Nano
            | crate::ipod_card::IpodKind::Other
    ) {
        items.push((
            gettext("Photos"),
            photos_bytes,
            SegmentTint::Rgb(0.90, 0.49, 0.13),
        ));
    }
    if matches!(
        kind,
        crate::ipod_card::IpodKind::Classic | crate::ipod_card::IpodKind::Other
    ) {
        items.push((
            gettext("Games"),
            games_bytes,
            SegmentTint::Rgb(0.42, 0.69, 0.30),
        ));
    }
    items.push((
        gettext("Other"),
        other_bytes,
        SegmentTint::Rgb(0.92, 0.74, 0.10),
    ));

    let mut bar = Vec::new();
    let mut legend = Vec::new();
    for (name, bytes, tint) in items {
        let seg = BarSegment {
            fraction: bytes as f64 / total_bytes as f64,
            tint,
            label: Some(format!("{name} {}", human_bytes(bytes))),
            short_name: Some(name),
        };
        if bytes > 0 {
            bar.push(seg.clone());
        }
        legend.push(seg);
    }
    legend.push(BarSegment {
        fraction: available_bytes as f64 / total_bytes as f64,
        tint: SegmentTint::Muted,
        label: Some(format!(
            "{} {}",
            gettext("Free"),
            human_bytes(available_bytes)
        )),
        short_name: None,
    });
    (bar, legend)
}

/// Build the occupation bar's per-genre segments from a sync plan. The
/// largest [`GENRE_PALETTE_CAP`] genres each get an accent-derived hue
/// (largest first); any remainder collapses into one trailing grey
/// "other" segment. Each fraction is the genre's share of the whole
/// device, so the stack spans exactly the `selected / total` width it
/// replaces (the breakdown sums to the plan's `bytes_total`).
fn genre_segments(plan: &SyncPlan, total_bytes: u64) -> Vec<BarSegment> {
    if total_bytes == 0 {
        return Vec::new();
    }
    let hue_step = 360.0 / GENRE_PALETTE_CAP as f64;
    let mut segments = Vec::new();
    let mut other_bytes = 0u64;
    let mut other_count = 0usize;
    for (rank, genre) in plan.genre_bytes.iter().enumerate() {
        if rank < GENRE_PALETTE_CAP {
            let unknown = gettext("Unknown");
            let name = genre.genre.as_deref().unwrap_or(&unknown);
            segments.push(BarSegment {
                fraction: genre.bytes as f64 / total_bytes as f64,
                tint: SegmentTint::AccentHue(rank as f64 * hue_step),
                label: Some(format!("{name} — {}", human_bytes(genre.bytes))),
                short_name: None,
            });
        } else {
            other_bytes += genre.bytes;
            other_count += 1;
        }
    }
    if other_bytes > 0 {
        segments.push(BarSegment {
            fraction: other_bytes as f64 / total_bytes as f64,
            tint: SegmentTint::Muted,
            label: Some(tr_format!(
                ngettext(
                    "{count} other genre — {size}",
                    "{count} other genres — {size}",
                    plural_count(other_count)
                ),
                count = other_count,
                size = human_bytes(other_bytes)
            )),
            short_name: None,
        });
    }
    segments
}

/// Sustain300e: la leyenda de la barra: un punto del mismo color y el
/// nombre de cada género (con su tamaño), en una línea que se ajusta.
fn occupation_legend(segments: &[BarSegment]) -> Option<gtk::Widget> {
    let labelled: Vec<_> = segments.iter().filter(|s| s.label.is_some()).collect();
    if labelled.is_empty() {
        return None;
    }
    let flow = gtk::FlowBox::new();
    flow.set_selection_mode(gtk::SelectionMode::None);
    flow.set_max_children_per_line(10);
    flow.set_column_spacing(12);
    flow.set_row_spacing(2);
    flow.set_homogeneous(false);
    flow.set_can_target(false);
    for segment in labelled {
        let item = gtk::Box::new(gtk::Orientation::Horizontal, 5);
        let dot = gtk::DrawingArea::new();
        dot.add_css_class("device-occupation-fill");
        dot.set_content_width(10);
        dot.set_content_height(10);
        dot.set_valign(gtk::Align::Center);
        let tint = segment.tint;
        dot.set_draw_func(move |area, cr, w, h| {
            let (r, g, b) = resolve_tint(tint, area.color());
            cr.set_source_rgba(r, g, b, 0.75);
            cr.arc(
                w as f64 / 2.0,
                h as f64 / 2.0,
                5.0,
                0.0,
                std::f64::consts::TAU,
            );
            let _ = cr.fill();
        });
        item.append(&dot);
        let text = gtk::Label::new(segment.label.as_deref());
        text.add_css_class("caption");
        text.add_css_class("dim-label");
        item.append(&text);
        flow.insert(&item, -1);
    }
    Some(flow.upcast())
}

/// The disk-occupation meter: a button-height, button-radius pill that
/// paints `segments` left-to-right over a faint trough and centres `text`
/// over them. Trough/fill colours and the rounded clip come from CSS so
/// the meter tracks the theme and matches the adjacent buttons; over
/// capacity it switches to the theme's error colour. Returned as a plain
/// widget so the bottom bar's horizontal box stretches it to the button
/// height.
fn occupation_bar(
    segments: Vec<BarSegment>,
    text: &str,
    over_capacity: bool,
    inline_ipod_labels: bool,
) -> gtk::Widget {
    let frame = gtk::Overlay::new();
    frame.add_css_class("device-occupation-bar");
    if inline_ipod_labels {
        frame.add_css_class("ipod-occupation-bar");
    }
    frame.set_hexpand(true);
    // Clip the fill to the CSS border-radius.
    frame.set_overflow(gtk::Overflow::Hidden);

    let fill = gtk::DrawingArea::new();
    fill.add_css_class("device-occupation-fill");
    if over_capacity {
        frame.add_css_class("over-capacity");
        fill.add_css_class("over-capacity");
    }
    // hexpand only: the bar fills the row's height through the default
    // valign=Fill, NOT vexpand — vexpand would propagate up through the
    // Overlay to the bottom bar and make the whole footer claim vertical
    // space, ballooning it (and the buttons) far past the button height.
    fill.set_hexpand(true);
    let draw_segments = segments.clone();
    let free_text = text.to_owned();
    fill.set_draw_func(move |area, cr, width, height| {
        let w = width as f64;
        let h = height as f64;
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let accent = area.color();
        let alpha = if inline_ipod_labels { 0.88 } else { 0.45 };
        let mut x = 0.0;
        for segment in &draw_segments {
            let segment_width = (segment.fraction.clamp(0.0, 1.0) * w).min(w - x);
            if segment_width <= 0.0 {
                continue;
            }
            let (r, g, b) = resolve_tint(segment.tint, accent);
            cr.set_source_rgba(r, g, b, alpha);
            cr.rectangle(x, 0.0, segment_width, h);
            let _ = cr.fill();

            if inline_ipod_labels {
                // Separador sutil entre segmentos
                if x > 0.0 {
                    cr.set_source_rgba(0.0, 0.0, 0.0, 0.14);
                    cr.rectangle(x, 0.0, 1.0, h);
                    let _ = cr.fill();
                }
                // Sustain300e: nombre de la categoría dentro del segmento si cabe.
                if let Some(name) = &segment.short_name {
                    cr.select_font_face(
                        "Sans",
                        gtk::cairo::FontSlant::Normal,
                        gtk::cairo::FontWeight::Bold,
                    );
                    cr.set_font_size(11.0);
                    if let Ok(ext) = cr.text_extents(name)
                        && segment_width >= ext.width() + 12.0
                    {
                        cr.set_source_rgba(1.0, 1.0, 1.0, 0.96);
                        let tx = x + 6.0;
                        let ty = (h + ext.height()) / 2.0 - 0.5;
                        cr.move_to(tx, ty);
                        let _ = cr.show_text(name);
                    }
                }
            }
            x += segment_width;
        }

        // Sustain300e: texto "X GB libres" en la zona libre de la barra de iPod.
        if inline_ipod_labels && !free_text.is_empty() {
            let free_width = w - x;
            cr.select_font_face(
                "Sans",
                gtk::cairo::FontSlant::Normal,
                gtk::cairo::FontWeight::Normal,
            );
            cr.set_font_size(11.0);
            if let Ok(ext) = cr.text_extents(&free_text)
                && free_width >= ext.width() + 12.0
            {
                let fg = area.parent().map(|p| p.color()).unwrap_or(accent);
                cr.set_source_rgba(fg.red() as f64, fg.green() as f64, fg.blue() as f64, 0.78);
                let tx = x + (free_width - ext.width()) / 2.0;
                let ty = (h + ext.height()) / 2.0 - 0.5;
                cr.move_to(tx, ty);
                let _ = cr.show_text(&free_text);
            }
        }
    });
    frame.set_child(Some(&fill));

    let label = gtk::Label::new(Some(text));
    label.add_css_class("device-occupation-label");
    label.set_hexpand(true);
    label.set_halign(gtk::Align::Fill);
    label.set_xalign(0.5);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_margin_start(10);
    label.set_margin_end(10);
    if !inline_ipod_labels {
        frame.add_overlay(&label);
    }

    // Name the genre slice under the pointer with a popover whose arrow
    // points at that slice — unlike a plain tooltip (which floats by the
    // cursor with no anchor), it tracks the segment it describes. The fill
    // and label are made input-transparent so the frame is the unambiguous
    // hover target. Only built when some segment carries a label; segments
    // with none (the single over-capacity fill) pop it back down.
    if segments.iter().any(|s| s.label.is_some()) {
        fill.set_can_target(false);
        label.set_can_target(false);

        let tip_label = gtk::Label::new(None);
        tip_label.set_margin_top(4);
        tip_label.set_margin_bottom(4);
        tip_label.set_margin_start(8);
        tip_label.set_margin_end(8);
        let popover = gtk::Popover::new();
        popover.set_autohide(false);
        popover.set_position(gtk::PositionType::Top);
        popover.set_child(Some(&tip_label));
        popover.set_parent(&frame);
        // A popover attached with `set_parent` must be unparented before
        // its parent is finalized, or GTK warns and leaks the surface. The
        // bottom bar rebuilds this frame on every selection change. Guard
        // against a double unparent in case dispose already detached it.
        {
            let popover = popover.clone();
            frame.connect_destroy(move |_| {
                if popover.parent().is_some() {
                    popover.unparent();
                }
            });
        }

        let motion = gtk::EventControllerMotion::new();
        // Index of the slice the popover currently points at, so moving
        // within one slice doesn't re-pop it; `usize::MAX` means hidden.
        let shown = Rc::new(Cell::new(usize::MAX));
        {
            // Weak frame ref: capturing it strongly here would cycle
            // (frame → controller → closure → frame) and leak the bar.
            let frame = frame.downgrade();
            let segments = segments.clone();
            let popover = popover.clone();
            let shown = shown.clone();
            motion.connect_motion(move |_, x, _y| {
                let Some(frame) = frame.upgrade() else {
                    return;
                };
                let w = frame.width() as f64;
                let height = frame.height();
                if w <= 0.0 {
                    return;
                }
                let mut start = 0.0;
                for (index, segment) in segments.iter().enumerate() {
                    let segment_width = (segment.fraction.clamp(0.0, 1.0) * w).min(w - start);
                    if segment_width <= 0.0 {
                        continue;
                    }
                    if x >= start && x < start + segment_width {
                        match &segment.label {
                            Some(text) if shown.replace(index) != index => {
                                tip_label.set_text(text);
                                popover.set_pointing_to(Some(&gdk::Rectangle::new(
                                    start as i32,
                                    0,
                                    segment_width as i32,
                                    height,
                                )));
                                popover.popup();
                            }
                            Some(_) => {}
                            None => {
                                shown.set(usize::MAX);
                                popover.popdown();
                            }
                        }
                        return;
                    }
                    start += segment_width;
                }
                shown.set(usize::MAX);
                popover.popdown();
            });
        }
        {
            let popover = popover.clone();
            motion.connect_leave(move |_| {
                shown.set(usize::MAX);
                popover.popdown();
            });
        }
        frame.add_controller(motion);
    }

    frame.upcast()
}

/// What the user should be told before a sync proceeds. A removal count
/// (stale tracks that would be deleted — destructive) and the Pioneer
/// analysis gaps (BPM/key/waveform/beat grid the hardware will show as
/// missing). Zero across the board means no dialog is needed.
#[derive(Clone, Copy)]
struct PreSyncWarnings {
    missing_bpm: usize,
    missing_key: usize,
    missing_waveform: usize,
    missing_beat_grid: usize,
    remove_count: usize,
}

impl PreSyncWarnings {
    /// Whether any selected track lacks BPM, key, waveform or beat grid.
    fn analysis_incomplete(&self) -> bool {
        self.missing_bpm + self.missing_key + self.missing_waveform + self.missing_beat_grid > 0
    }

    /// Whether the sync warrants a confirmation modal at all.
    fn needs_dialog(&self) -> bool {
        self.remove_count > 0 || self.analysis_incomplete()
    }

    /// The caution sentence about analysis gaps, or `None` when complete.
    fn analysis_sentence(&self) -> Option<String> {
        if !self.analysis_incomplete() {
            return None;
        }
        let mut parts = Vec::new();
        if self.missing_bpm > 0 {
            parts.push(tr_format!(
                gettext("{count} missing BPM"),
                count = self.missing_bpm
            ));
        }
        if self.missing_key > 0 {
            parts.push(tr_format!(
                gettext("{count} missing key"),
                count = self.missing_key
            ));
        }
        if self.missing_waveform > 0 {
            parts.push(tr_format!(
                gettext("{count} missing waveform"),
                count = self.missing_waveform
            ));
        }
        if self.missing_beat_grid > 0 {
            parts.push(tr_format!(
                gettext("{count} missing beat grid"),
                count = self.missing_beat_grid
            ));
        }
        Some(tr_format!(
            gettext(
                "Some selected tracks are not fully analysed ({gaps}). They will still sync, \
                 but that information will be missing on Pioneer players. Run Analyse first \
                 to fill the gaps."
            ),
            gaps = phrase_list(&parts)
        ))
    }

    /// The destructive sentence about stale removals, or `None`.
    fn removal_sentence(&self) -> Option<String> {
        if self.remove_count == 0 {
            return None;
        }
        Some(tr_format!(
            ngettext(
                "Syncing will remove {count} track from this device that is no longer in your selected playlists.",
                "Syncing will remove {count} tracks from this device that are no longer in your selected playlists.",
                plural_count(self.remove_count)
            ),
            count = self.remove_count
        ))
    }
}

/// Confirm a sync that has something the user should weigh first: stale
/// removals (destructive) and/or Pioneer analysis gaps (a caution).
/// `on_confirm` fires only on the proceed button.
fn confirm_sync(parent: &gtk::Window, warnings: PreSyncWarnings, on_confirm: impl Fn() + 'static) {
    // Analysis caution first (informational), then the removal warning
    // (destructive) closest to the action button.
    let detail = [warnings.analysis_sentence(), warnings.removal_sentence()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n\n");
    // Removals delete files, so keep the stronger wording; an analysis-only
    // caution is a plain "proceed anyway".
    let confirm_label = if warnings.remove_count > 0 {
        gettext("Sync and remove")
    } else {
        gettext("Sync anyway")
    };

    crate::confirmation::show_confirmation_alert(
        parent,
        &gettext("Sync device"),
        &detail,
        &confirm_label,
        on_confirm,
    );
}

/// Format a byte count in SI units (powers of 1000), matching how the
/// desktop reports disk sizes so "14.9 GB" lines up with the file
/// manager.
fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// The listed artists a saved selection ticks. The list shows each artist
/// under one spelling; a selection saved under another spelling of the
/// name ("DAFT PUNK" for "Daft Punk") ticks that entry.
fn ticked_artists(listed: &[String], saved: &[String]) -> std::collections::HashSet<String> {
    let saved: std::collections::HashSet<CollationKey> = saved
        .iter()
        .map(|artist| CollationKey::new(artist))
        .collect();
    listed
        .iter()
        .filter(|artist| saved.contains(&CollationKey::new(artist)))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::ticked_artists;

    #[test]
    fn a_saved_artist_ticks_its_entry_whatever_spelling_it_was_saved_with() {
        let listed = ["Air", "Daft Punk", "Zero 7"].map(str::to_owned);
        let saved = ["DAFT PUNK", "air", "Gone From The Library"].map(str::to_owned);

        assert_eq!(
            ticked_artists(&listed, &saved),
            HashSet::from(["Air".to_owned(), "Daft Punk".to_owned()])
        );
    }

    #[test]
    fn ipod_capacity_segments_splits_categories_and_free() {
        use crate::ipod_card::IpodKind;

        let cats = crate::ipod_card::IpodCategoryBytes {
            video: 0,
            photos: 2_000_000_000,
            games: 1_000_000_000,
        };
        // Classic: 100 GB total, 40 GB libres -> 60 GB usados; audio 50 GB, fotos 2 GB, juegos 1 GB -> otros 7 GB
        let (bar, legend) = super::ipod_capacity_segments(
            IpodKind::Classic,
            50_000_000_000,
            cats,
            100_000_000_000,
            40_000_000_000,
        );
        // Video es 0, así que la barra tiene 4 segmentos activos (Audio, Fotos, Juegos, Otros)
        assert_eq!(bar.len(), 4);
        // La leyenda de Classic muestra las 6 categorías (Audio, Video, Fotos, Juegos, Otros, Libre)
        assert_eq!(legend.len(), 6);
        assert!((bar[0].fraction - 0.50).abs() < 1e-6);
        assert!((bar[3].fraction - 0.07).abs() < 1e-6);
        assert!((legend[5].fraction - 0.40).abs() < 1e-6);

        // nano 6G: 16 GB total, 6 GB libres -> 10 GB usados; audio 8 GB, fotos 1 GB -> otros 1 GB
        let (nano_bar, nano_legend) = super::ipod_capacity_segments(
            IpodKind::Nano,
            8_000_000_000,
            crate::ipod_card::IpodCategoryBytes {
                video: 0,
                photos: 1_000_000_000,
                games: 0,
            },
            16_000_000_000,
            6_000_000_000,
        );
        assert_eq!(nano_bar.len(), 3); // Audio, Fotos, Otros
        assert_eq!(nano_legend.len(), 4); // Audio, Fotos, Otros, Libre
        assert!((nano_bar[0].fraction - 0.50).abs() < 1e-6);

        // shuffle 4G: 2 GB total, 500 MB libres -> 1.5 GB usados; audio 1.2 GB -> otros 300 MB
        let (shuffle_bar, shuffle_legend) = super::ipod_capacity_segments(
            IpodKind::Shuffle,
            1_200_000_000,
            crate::ipod_card::IpodCategoryBytes::default(),
            2_000_000_000,
            500_000_000,
        );
        assert_eq!(shuffle_bar.len(), 2); // Audio, Otros
        assert_eq!(shuffle_legend.len(), 3); // Audio, Otros, Libre
        assert!((shuffle_bar[0].fraction - 0.60).abs() < 1e-6);
        assert!((shuffle_bar[1].fraction - 0.15).abs() < 1e-6);
    }

    #[test]
    fn ipod_tabs_match_model_capabilities() {
        use crate::ipod_card::IpodKind;

        let classic_ids: Vec<&str> = super::ipod_tabs_for_kind(IpodKind::Classic)
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(
            classic_ids,
            vec![
                "summary",
                "info",
                "music",
                "podcasts",
                "movies",
                "photos",
                "games",
                "on_this_ipod"
            ]
        );

        let nano_ids: Vec<&str> = super::ipod_tabs_for_kind(IpodKind::Nano)
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(
            nano_ids,
            vec!["summary", "music", "podcasts", "photos", "on_this_ipod"]
        );

        let shuffle_ids: Vec<&str> = super::ipod_tabs_for_kind(IpodKind::Shuffle)
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(shuffle_ids, vec!["summary", "music", "podcasts"]);
    }
}
