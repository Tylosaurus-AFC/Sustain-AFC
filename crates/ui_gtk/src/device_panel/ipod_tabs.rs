// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: pestañas estilo iTunes 11 para la tarjeta del iPod:
//! Música (Biblioteca completa / Listas, artistas, álbumes y géneros + Autorrelleno manual),
//! Podcasts (política de episodios + selección de podcasts),
//! Películas (Películas y Series con modo Todas / No vistas / Seleccionadas)
//! y Fotos (carpeta origen + Todas las carpetas / Carpetas seleccionadas).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;

use gtk::prelude::*;

use sustain_app_runtime::{
    CollationKey, ConnectedDevice, DeviceAlbumSelection, DeviceSyncOptions, DeviceSyncPlanState,
    DeviceVideoSyncMode, MediaType, PlaylistItem,
};
use sustain_i18n::{gettext, npgettext, plural_count, tr_format};

use super::checklist::{ChecklistEntry, checklist};
use super::{
    DeviceSyncPanel, default_photos_folder, folder_display_label, section_label, ticked_artists,
};

const GENRE_ICON: &str = "emblem-music-symbolic";
const ALBUM_ICON: &str = "media-optical-symbolic";
const PODCAST_ICON: &str = "audio-input-microphone-symbolic";
const VIDEO_ICON: &str = "video-x-generic-symbolic";
const PHOTO_FOLDER_ICON: &str = "folder-pictures-symbolic";

impl DeviceSyncPanel {
    /// Sustain300e: aplica una mutación a `DeviceSyncOptions`, refresca el plan y los totales.
    fn mutate_sync_options(
        &self,
        device: &ConnectedDevice,
        update: impl FnOnce(&mut DeviceSyncOptions),
    ) {
        let result = self
            .runtime
            .borrow_mut()
            .update_device_sync_options(&device.id, update);
        match result {
            Ok(()) => {
                self.request_plan(device);
                self.refresh_selection_derived(device);
                self.fire_summary_refresh();
            }
            Err(error) => {
                self.command_controller.report_command_error(&error);
            }
        }
    }

    /// Sustain300e: pestaña Música estilo iTunes 11.
    /// - Modo automático: casilla "Sincronizar música" con conteo, radios de biblioteca completa
    ///   o selección (listas, artistas, álbumes y géneros), incluir videos musicales, rellenar
    ///   espacio libre y cuadrícula 2×2 de listas de verificación táctiles.
    /// - Modo manual: canciones en el dispositivo + barra de Autorrelleno estilo iTunes 11.
    pub(super) fn build_ipod_music_tab(
        &self,
        device: &ConnectedDevice,
        manual_manage: bool,
        facts: Option<&crate::ipod_card::IpodFacts>,
    ) -> gtk::Box {
        let page = gtk::Box::new(gtk::Orientation::Vertical, 10);
        page.add_css_class("ipod-tab-page");
        page.set_margin_top(14);
        page.set_margin_bottom(14);
        page.set_margin_start(22);
        page.set_margin_end(22);
        page.set_hexpand(true);
        page.set_vexpand(true);

        if manual_manage {
            let manual_column = gtk::Box::new(gtk::Orientation::Vertical, 6);
            manual_column.set_hexpand(true);
            manual_column.set_vexpand(true);
            manual_column.append(&section_label(&gettext("Songs on this device")));
            manual_column.append(&self.build_manual_tracks_container(device));
            page.append(&manual_column);

            page.append(&self.build_ipod_autofill_bar(device, facts));
            return page;
        }

        let opts = self.runtime.borrow().device_sync_options(&device.id);
        let selected_count = self
            .runtime
            .borrow()
            .device_selected_tracks(&device.id)
            .len();

        // Cabecera: "Sincronizar música" + conteo de canciones seleccionadas
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        header.set_valign(gtk::Align::Center);

        let sync_music_check = gtk::CheckButton::with_label(&gettext("Sync Music"));
        sync_music_check.add_css_class("ipod-tab-master-check");
        sync_music_check.set_active(opts.sync_music);
        header.append(&sync_music_check);

        let count_label = gtk::Label::new(Some(&format_song_count(selected_count)));
        count_label.add_css_class("dim-label");
        count_label.set_valign(gtk::Align::Center);
        header.append(&count_label);
        page.append(&header);

        // Tarjeta de opciones de sincronización musical
        let options_card = gtk::Box::new(gtk::Orientation::Vertical, 4);
        options_card.add_css_class("ipod-summary-card");
        options_card.add_css_class("ipod-options-card");
        options_card.set_sensitive(opts.sync_music);

        let entire_radio = gtk::CheckButton::with_label(&gettext("Entire music library"));
        entire_radio.add_css_class("ipod-option-check");
        let selected_radio = gtk::CheckButton::with_label(&gettext(
            "Selected playlists, artists, albums, and genres",
        ));
        selected_radio.add_css_class("ipod-option-check");
        selected_radio.set_group(Some(&entire_radio));
        entire_radio.set_active(opts.entire_music_library);
        selected_radio.set_active(!opts.entire_music_library);

        let extras_row = gtk::Box::new(gtk::Orientation::Horizontal, 18);
        extras_row.set_margin_top(2);

        let include_mv_check = gtk::CheckButton::with_label(&gettext("Include music videos"));
        include_mv_check.add_css_class("ipod-option-check");
        include_mv_check.set_active(opts.include_music_videos);

        let fill_free_check =
            gtk::CheckButton::with_label(&gettext("Automatically fill free space with songs"));
        fill_free_check.add_css_class("ipod-option-check");
        fill_free_check.set_active(opts.fill_free_space);
        fill_free_check.set_sensitive(!opts.entire_music_library);

        extras_row.append(&include_mv_check);
        extras_row.append(&fill_free_check);

        options_card.append(&entire_radio);
        options_card.append(&selected_radio);
        options_card.append(&extras_row);
        page.append(&options_card);

        // Cuadrícula 2×2: Listas, Artistas, Géneros, Álbumes
        let grid = gtk::Grid::new();
        grid.set_row_spacing(10);
        grid.set_column_spacing(16);
        grid.set_column_homogeneous(true);
        grid.set_row_homogeneous(true);
        grid.set_hexpand(true);
        grid.set_vexpand(true);
        grid.set_sensitive(opts.sync_music && !opts.entire_music_library);

        let playlists_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
        playlists_box.set_hexpand(true);
        playlists_box.set_vexpand(true);
        playlists_box.append(&section_label(&gettext("Playlists")));
        playlists_box.append(&self.build_playlist_container(device));
        grid.attach(&playlists_box, 0, 0, 1, 1);

        let artists_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
        artists_box.set_hexpand(true);
        artists_box.set_vexpand(true);
        artists_box.append(&section_label(&gettext("Artists")));
        artists_box.append(&self.build_artist_container(device));
        grid.attach(&artists_box, 1, 0, 1, 1);

        let genres_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
        genres_box.set_hexpand(true);
        genres_box.set_vexpand(true);
        genres_box.append(&section_label(&gettext("Genres")));
        genres_box.append(&self.build_genre_container(device, &count_label));
        grid.attach(&genres_box, 0, 1, 1, 1);

        let albums_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
        albums_box.set_hexpand(true);
        albums_box.set_vexpand(true);
        albums_box.append(&section_label(&gettext("Albums")));
        albums_box.append(&self.build_album_container(device, &count_label));
        grid.attach(&albums_box, 1, 1, 1, 1);

        page.append(&grid);

        // Conexiones reactivas de controles de la pestaña Música
        {
            let panel = self.clone();
            let device = device.clone();
            let options_card = options_card.clone();
            let grid = grid.clone();
            let entire_radio = entire_radio.clone();
            let count_label = count_label.clone();
            sync_music_check.connect_toggled(move |check| {
                let active = check.is_active();
                options_card.set_sensitive(active);
                grid.set_sensitive(active && !entire_radio.is_active());
                panel.mutate_sync_options(&device, |o| o.sync_music = active);
                let count = panel
                    .runtime
                    .borrow()
                    .device_selected_tracks(&device.id)
                    .len();
                count_label.set_text(&format_song_count(count));
            });
        }
        {
            let panel = self.clone();
            let device = device.clone();
            let grid = grid.clone();
            let fill_free_check = fill_free_check.clone();
            let sync_music_check = sync_music_check.clone();
            let count_label = count_label.clone();
            entire_radio.connect_toggled(move |radio| {
                let entire = radio.is_active();
                fill_free_check.set_sensitive(!entire);
                grid.set_sensitive(sync_music_check.is_active() && !entire);
                panel.mutate_sync_options(&device, |o| o.entire_music_library = entire);
                let count = panel
                    .runtime
                    .borrow()
                    .device_selected_tracks(&device.id)
                    .len();
                count_label.set_text(&format_song_count(count));
            });
        }
        {
            let panel = self.clone();
            let device = device.clone();
            let count_label = count_label.clone();
            include_mv_check.connect_toggled(move |check| {
                let include = check.is_active();
                panel.mutate_sync_options(&device, |o| o.include_music_videos = include);
                let count = panel
                    .runtime
                    .borrow()
                    .device_selected_tracks(&device.id)
                    .len();
                count_label.set_text(&format_song_count(count));
            });
        }
        {
            let panel = self.clone();
            let device = device.clone();
            fill_free_check.connect_toggled(move |check| {
                let fill = check.is_active();
                panel.mutate_sync_options(&device, |o| o.fill_free_space = fill);
            });
        }

        page
    }

    /// Sustain300e: barra de Autorrelleno en modo manual estilo iTunes 11.
    fn build_ipod_autofill_bar(
        &self,
        device: &ConnectedDevice,
        facts: Option<&crate::ipod_card::IpodFacts>,
    ) -> gtk::Box {
        let card = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        card.add_css_class("ipod-summary-card");
        card.add_css_class("ipod-options-card");
        card.set_valign(gtk::Align::Center);

        let label = gtk::Label::new(Some(&gettext("Autofill from:")));
        label.set_valign(gtk::Align::Center);
        card.append(&label);

        let mut source_labels = vec![gettext("Music")];
        let mut source_items: Vec<Option<PlaylistItem>> = vec![None];
        {
            let runtime = self.runtime.borrow();
            for node in runtime.playlist_tree().depth_first() {
                if !matches!(node.item, PlaylistItem::Folder(_)) {
                    source_labels.push(node.name.clone());
                    source_items.push(Some(node.item));
                }
            }
        }
        let label_refs: Vec<&str> = source_labels.iter().map(String::as_str).collect();
        let dropdown = gtk::DropDown::from_strings(&label_refs);
        dropdown.add_css_class("ipod-inline-dropdown");
        dropdown.set_valign(gtk::Align::Center);
        dropdown.set_hexpand(true);
        card.append(&dropdown);

        let autofill_btn = gtk::Button::with_label(&gettext("Autofill"));
        autofill_btn.add_css_class("ipod-action-button");
        autofill_btn.set_valign(gtk::Align::Center);
        {
            let panel = self.clone();
            let device = device.clone();
            let dropdown = dropdown.clone();
            let facts_capacity = facts.filter(|f| f.total_bytes > 0).map(|f| f.total_bytes);
            autofill_btn.connect_clicked(move |_| {
                let idx = dropdown.selected() as usize;
                let source = source_items.get(idx).copied().flatten();
                let capacity = {
                    let rt = panel.runtime.borrow();
                    match rt.device_sync_plan_state(&device) {
                        DeviceSyncPlanState::Ready(snap) if snap.capacity.total_bytes > 0 => {
                            Some(snap.capacity.total_bytes)
                        }
                        _ => facts_capacity,
                    }
                };
                let added = panel
                    .runtime
                    .borrow_mut()
                    .autofill_device_manual_tracks(&device.id, source, capacity);
                if added > 0 {
                    panel.request_plan(&device);
                    panel.fire_summary_refresh();
                    panel.rebuild(&device);
                }
            });
        }
        card.append(&autofill_btn);
        card
    }

    /// Sustain300e: lista de géneros con casillas para la pestaña Música del iPod.
    fn build_genre_container(
        &self,
        device: &ConnectedDevice,
        count_label: &gtk::Label,
    ) -> gtk::Box {
        let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
        container.add_css_class("device-sync-playlist-container");
        container.add_css_class("ipod-quadrant-container");
        container.set_hexpand(true);
        container.set_vexpand(true);

        let runtime = self.runtime.borrow();
        let saved = runtime.device_sync_options(&device.id).selected_genres;
        let genres = runtime.distinct_genres();
        drop(runtime);

        let selected = ticked_artists(&genres, &saved);
        let entries: Vec<ChecklistEntry<String>> = genres
            .into_iter()
            .map(|genre| ChecklistEntry {
                name: genre.clone(),
                key: genre,
                icon: GENRE_ICON,
            })
            .collect();

        if entries.is_empty() {
            let empty = gtk::Label::new(Some(&gettext(
                "No genres yet. Add music with genre tags to sync by genre.",
            )));
            empty.set_xalign(0.0);
            empty.set_valign(gtk::Align::Start);
            empty.set_wrap(true);
            empty.add_css_class("dim-label");
            container.append(&empty);
            return container;
        }

        let panel = self.clone();
        let device = device.clone();
        let count_label = count_label.clone();
        container.append(&checklist(entries, selected, move |selected_genres| {
            panel.mutate_sync_options(&device, |o| o.selected_genres = selected_genres);
            let count = panel
                .runtime
                .borrow()
                .device_selected_tracks(&device.id)
                .len();
            count_label.set_text(&format_song_count(count));
        }));
        container
    }

    /// Sustain300e: lista de álbumes con casillas para la pestaña Música del iPod.
    fn build_album_container(
        &self,
        device: &ConnectedDevice,
        count_label: &gtk::Label,
    ) -> gtk::Box {
        let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
        container.add_css_class("device-sync-playlist-container");
        container.add_css_class("ipod-quadrant-container");
        container.set_hexpand(true);
        container.set_vexpand(true);

        let runtime = self.runtime.borrow();
        let saved = runtime.device_sync_options(&device.id).selected_albums;
        let albums = runtime.distinct_albums();
        drop(runtime);

        let selected = ticked_albums(&albums, &saved);
        let entries: Vec<ChecklistEntry<DeviceAlbumSelection>> = albums
            .into_iter()
            .map(|sel| {
                let name = if sel.artist.is_empty() {
                    sel.album.clone()
                } else {
                    format!("{} — {}", sel.album, sel.artist)
                };
                ChecklistEntry {
                    key: sel,
                    name,
                    icon: ALBUM_ICON,
                }
            })
            .collect();

        if entries.is_empty() {
            let empty = gtk::Label::new(Some(&gettext(
                "No albums yet. Add music with album tags to sync by album.",
            )));
            empty.set_xalign(0.0);
            empty.set_valign(gtk::Align::Start);
            empty.set_wrap(true);
            empty.add_css_class("dim-label");
            container.append(&empty);
            return container;
        }

        let panel = self.clone();
        let device = device.clone();
        let count_label = count_label.clone();
        container.append(&checklist(entries, selected, move |selected_albums| {
            panel.mutate_sync_options(&device, |o| o.selected_albums = selected_albums);
            let count = panel
                .runtime
                .borrow()
                .device_selected_tracks(&device.id)
                .len();
            count_label.set_text(&format_song_count(count));
        }));
        container
    }

    /// Sustain300e: pestaña Podcasts estilo iTunes 11 (activar sincronización, política de
    /// episodios recientes/sin escuchar, y elegir todos o podcasts seleccionados).
    pub(super) fn build_ipod_podcasts_tab(&self, device: &ConnectedDevice) -> gtk::Box {
        use sustain_library_store::podcasts::{PodcastStoreCommand as C, PodcastStoreReply as R};

        let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
        page.add_css_class("ipod-tab-page");
        page.set_margin_top(14);
        page.set_margin_bottom(14);
        page.set_margin_start(22);
        page.set_margin_end(22);
        page.set_hexpand(true);
        page.set_vexpand(true);

        let store = self.runtime.borrow().podcast_library_store();
        let Some(store) = store else {
            let card = gtk::Box::new(gtk::Orientation::Vertical, 8);
            card.add_css_class("ipod-summary-card");
            let note = gtk::Label::new(Some(&gettext("Podcast library is unavailable.")));
            note.add_css_class("dim-label");
            note.set_xalign(0.0);
            card.append(&note);
            page.append(&card);
            return page;
        };

        let mode = match store.podcast_command(C::DevicePolicy(device.id.as_str().into())) {
            Ok(R::DevicePolicy(m)) => m,
            _ => 0,
        };
        let subscriptions = match store.podcast_command(C::List) {
            Ok(R::Subscriptions(list)) => list,
            _ => Vec::new(),
        };
        let opts = self.runtime.borrow().device_sync_options(&device.id);
        let enabled_init = mode != 0;

        let sync_check = gtk::CheckButton::with_label(&gettext("Sync Podcasts"));
        sync_check.add_css_class("ipod-tab-master-check");
        sync_check.set_active(enabled_init);
        page.append(&sync_check);

        let options_card = gtk::Box::new(gtk::Orientation::Vertical, 6);
        options_card.add_css_class("ipod-summary-card");
        options_card.add_css_class("ipod-options-card");
        options_card.set_sensitive(enabled_init);

        let policy_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        policy_row.set_valign(gtk::Align::Center);
        let include_label = gtk::Label::new(Some(&gettext("Automatically include")));
        include_label.set_valign(gtk::Align::Center);
        let policy_dropdown = gtk::DropDown::from_strings(&[
            &gettext("All unplayed"),
            &gettext("1 most recent"),
            &gettext("3 most recent"),
            &gettext("5 most recent"),
        ]);
        policy_dropdown.add_css_class("ipod-inline-dropdown");
        policy_dropdown.set_valign(gtk::Align::Center);
        policy_dropdown.set_selected(match mode {
            1 => 1,
            3 => 2,
            5 => 3,
            _ => 0,
        });
        policy_row.append(&include_label);
        policy_row.append(&policy_dropdown);
        options_card.append(&policy_row);

        let all_radio = gtk::CheckButton::with_label(&gettext("All podcasts"));
        all_radio.add_css_class("ipod-option-check");
        let selected_radio = gtk::CheckButton::with_label(&gettext("Selected podcasts"));
        selected_radio.add_css_class("ipod-option-check");
        selected_radio.set_group(Some(&all_radio));
        all_radio.set_active(!opts.podcasts_selected_only);
        selected_radio.set_active(opts.podcasts_selected_only);
        options_card.append(&all_radio);
        options_card.append(&selected_radio);
        page.append(&options_card);

        let list_container = gtk::Box::new(gtk::Orientation::Vertical, 0);
        list_container.add_css_class("device-sync-playlist-container");
        list_container.set_hexpand(true);
        list_container.set_vexpand(true);
        list_container.set_sensitive(enabled_init && opts.podcasts_selected_only);

        if subscriptions.is_empty() {
            let empty = gtk::Label::new(Some(&gettext(
                "No podcast subscriptions yet. Subscribe to podcasts in the Podcasts section.",
            )));
            empty.set_xalign(0.0);
            empty.set_valign(gtk::Align::Start);
            empty.set_wrap(true);
            empty.add_css_class("dim-label");
            list_container.append(&empty);
        } else {
            let mut entries: Vec<ChecklistEntry<i64>> = subscriptions
                .into_iter()
                .map(|sub| {
                    let title = if sub.feed.title.trim().is_empty() {
                        sub.feed_url
                    } else {
                        sub.feed.title
                    };
                    ChecklistEntry {
                        key: sub.id,
                        name: title,
                        icon: PODCAST_ICON,
                    }
                })
                .collect();
            entries.sort_by(|a, b| CollationKey::new(&a.name).cmp(&CollationKey::new(&b.name)));
            let selected: HashSet<i64> = opts.selected_podcast_ids.into_iter().collect();
            let panel = self.clone();
            let device = device.clone();
            list_container.append(&checklist(entries, selected, move |ids| {
                panel.mutate_sync_options(&device, |o| o.selected_podcast_ids = ids);
            }));
        }
        page.append(&list_container);

        let save_policy: Rc<dyn Fn()> = Rc::new({
            let store = store.clone();
            let sync_check = sync_check.clone();
            let policy_dropdown = policy_dropdown.clone();
            let options_card = options_card.clone();
            let list_container = list_container.clone();
            let selected_radio = selected_radio.clone();
            let device = device.clone();
            let panel = self.clone();
            move || {
                let active = sync_check.is_active();
                options_card.set_sensitive(active);
                list_container.set_sensitive(active && selected_radio.is_active());
                let new_mode = if active {
                    match policy_dropdown.selected() {
                        1 => 1,
                        2 => 3,
                        3 => 5,
                        _ => -1,
                    }
                } else {
                    0
                };
                if store
                    .podcast_command(C::SetDevicePolicy {
                        device: device.id.as_str().into(),
                        mode: new_mode,
                    })
                    .is_ok()
                {
                    panel.request_plan(&device);
                    panel.refresh_selection_derived(&device);
                }
            }
        });
        sync_check.connect_toggled({
            let save_policy = save_policy.clone();
            move |_| save_policy()
        });
        policy_dropdown.connect_selected_notify(move |_| save_policy());

        {
            let panel = self.clone();
            let device = device.clone();
            let sync_check = sync_check.clone();
            let list_container = list_container.clone();
            selected_radio.connect_toggled(move |radio| {
                let only_selected = radio.is_active();
                list_container.set_sensitive(sync_check.is_active() && only_selected);
                panel.mutate_sync_options(&device, |o| o.podcasts_selected_only = only_selected);
            });
        }

        page
    }

    /// Sustain300e: pestaña Películas estilo iTunes 11 para iPod Classic:
    /// tarjetas separadas para Películas y Series con modo (Todas / No vistas / Seleccionadas)
    /// y lista táctil de selección individual.
    pub(super) fn build_ipod_movies_tab(
        &self,
        device: &ConnectedDevice,
        is_classic: bool,
    ) -> gtk::ScrolledWindow {
        let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
        page.add_css_class("ipod-tab-page");
        page.set_margin_top(14);
        page.set_margin_bottom(14);
        page.set_margin_start(22);
        page.set_margin_end(22);
        page.set_hexpand(true);

        if !is_classic {
            let card = gtk::Box::new(gtk::Orientation::Vertical, 8);
            card.add_css_class("ipod-summary-card");
            let title = gtk::Label::new(Some(&gettext("Movies & TV Shows")));
            title.add_css_class("heading");
            title.set_xalign(0.0);
            let note = gtk::Label::new(Some(&gettext(
                "Video sync is available on iPod classic models.",
            )));
            note.add_css_class("dim-label");
            note.set_xalign(0.0);
            note.set_wrap(true);
            card.append(&title);
            card.append(&note);
            page.append(&card);
            return scrolled_page(&page);
        }

        let (sync_movies_saved, sync_tv_saved, opts, movie_entries, tv_show_names) = {
            let runtime = self.runtime.borrow();
            let ui = &runtime.settings().ui;
            let sync_movies = ui
                .device_sync_movies
                .get(device.id.as_str())
                .copied()
                .unwrap_or(false);
            let sync_tv = ui
                .device_sync_unwatched_tv_shows
                .get(device.id.as_str())
                .copied()
                .unwrap_or(false);
            let opts = runtime.device_sync_options(&device.id);

            let mut movie_ids = runtime.tracks_by_media_type(MediaType::Movie);
            movie_ids.extend(runtime.tracks_by_media_type(MediaType::HomeVideo));
            let mut seen_movies = HashSet::new();
            let mut movies: Vec<(i64, String)> = movie_ids
                .into_iter()
                .filter(|id| seen_movies.insert(*id))
                .filter_map(|id| {
                    let track = runtime.library_track(id)?;
                    let title = track
                        .metadata
                        .title
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .unwrap_or_else(|| gettext("Untitled"));
                    Some((id.get(), title))
                })
                .collect();
            movies.sort_by(|a, b| CollationKey::new(&a.1).cmp(&CollationKey::new(&b.1)));

            let mut show_names_raw = Vec::new();
            for id in runtime.tracks_by_media_type(MediaType::TvShow) {
                let Some(track) = runtime.library_track(id) else {
                    continue;
                };
                let show = runtime
                    .song_options(id)
                    .ok()
                    .and_then(|o| o.tv_show)
                    .or_else(|| track.metadata.album.clone())
                    .unwrap_or_default();
                let show = show.trim();
                if !show.is_empty() {
                    show_names_raw.push(show.to_owned());
                }
            }
            let tv_shows = distinct_collated_names(&show_names_raw);
            (sync_movies, sync_tv, opts, movies, tv_shows)
        };

        // --- Tarjeta Películas ---
        let movies_card = gtk::Box::new(gtk::Orientation::Vertical, 8);
        movies_card.add_css_class("ipod-summary-card");

        let movies_row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        movies_row.set_valign(gtk::Align::Center);
        let sync_movies_check = gtk::CheckButton::with_label(&gettext("Sync movies"));
        sync_movies_check.add_css_class("ipod-tab-master-check");
        sync_movies_check.set_active(sync_movies_saved);
        movies_row.append(&sync_movies_check);

        let movies_mode_dd = video_mode_dropdown(opts.movies_mode);
        movies_mode_dd.set_sensitive(sync_movies_saved);
        movies_row.append(&movies_mode_dd);
        movies_card.append(&movies_row);

        let movies_list_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        movies_list_box.add_css_class("device-sync-playlist-container");
        movies_list_box.add_css_class("ipod-video-list-container");
        movies_list_box
            .set_sensitive(sync_movies_saved && opts.movies_mode == DeviceVideoSyncMode::Selected);

        if movie_entries.is_empty() {
            let empty = gtk::Label::new(Some(&gettext("No movies in your library yet.")));
            empty.add_css_class("dim-label");
            empty.set_xalign(0.0);
            movies_list_box.append(&empty);
        } else {
            let entries: Vec<ChecklistEntry<i64>> = movie_entries
                .into_iter()
                .map(|(id, title)| ChecklistEntry {
                    key: id,
                    name: title,
                    icon: VIDEO_ICON,
                })
                .collect();
            let selected: HashSet<i64> = opts.selected_movie_ids.into_iter().collect();
            let panel = self.clone();
            let device = device.clone();
            movies_list_box.append(&checklist(entries, selected, move |ids| {
                panel.mutate_sync_options(&device, |o| o.selected_movie_ids = ids);
            }));
        }
        movies_card.append(&movies_list_box);
        page.append(&movies_card);

        // --- Tarjeta Series de TV ---
        let tv_card = gtk::Box::new(gtk::Orientation::Vertical, 8);
        tv_card.add_css_class("ipod-summary-card");

        let tv_row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        tv_row.set_valign(gtk::Align::Center);
        let sync_tv_check = gtk::CheckButton::with_label(&gettext("Sync TV shows"));
        sync_tv_check.add_css_class("ipod-tab-master-check");
        sync_tv_check.set_active(sync_tv_saved);
        tv_row.append(&sync_tv_check);

        let tv_mode_dd = video_mode_dropdown(opts.tv_shows_mode);
        tv_mode_dd.set_sensitive(sync_tv_saved);
        tv_row.append(&tv_mode_dd);
        tv_card.append(&tv_row);

        let tv_list_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        tv_list_box.add_css_class("device-sync-playlist-container");
        tv_list_box.add_css_class("ipod-video-list-container");
        tv_list_box
            .set_sensitive(sync_tv_saved && opts.tv_shows_mode == DeviceVideoSyncMode::Selected);

        if tv_show_names.is_empty() {
            let empty = gtk::Label::new(Some(&gettext("No TV shows in your library yet.")));
            empty.add_css_class("dim-label");
            empty.set_xalign(0.0);
            tv_list_box.append(&empty);
        } else {
            let selected = ticked_artists(&tv_show_names, &opts.selected_tv_shows);
            let entries: Vec<ChecklistEntry<String>> = tv_show_names
                .into_iter()
                .map(|show| ChecklistEntry {
                    name: show.clone(),
                    key: show,
                    icon: VIDEO_ICON,
                })
                .collect();
            let panel = self.clone();
            let device = device.clone();
            tv_list_box.append(&checklist(entries, selected, move |shows| {
                panel.mutate_sync_options(&device, |o| o.selected_tv_shows = shows);
            }));
        }
        tv_card.append(&tv_list_box);
        page.append(&tv_card);

        // Conexiones de Películas
        {
            let panel = self.clone();
            let device = device.clone();
            let movies_mode_dd = movies_mode_dd.clone();
            let movies_list_box = movies_list_box.clone();
            sync_movies_check.connect_toggled(move |check| {
                let active = check.is_active();
                movies_mode_dd.set_sensitive(active);
                movies_list_box.set_sensitive(
                    active
                        && dropdown_to_video_mode(movies_mode_dd.selected())
                            == DeviceVideoSyncMode::Selected,
                );
                let res = {
                    let runtime = panel.command_controller.runtime();
                    let mut ui = runtime.borrow().settings().ui.clone();
                    if active {
                        ui.device_sync_movies
                            .insert(device.id.as_str().to_owned(), true);
                    } else {
                        ui.device_sync_movies.remove(device.id.as_str());
                    }
                    runtime.borrow_mut().save_ui_settings(ui)
                };
                match res {
                    Ok(()) => {
                        panel.request_plan(&device);
                        panel.refresh_selection_derived(&device);
                    }
                    Err(error) => panel.command_controller.report_command_error(&error),
                }
            });
        }
        {
            let panel = self.clone();
            let device = device.clone();
            let sync_movies_check = sync_movies_check.clone();
            let movies_list_box = movies_list_box.clone();
            movies_mode_dd.connect_selected_notify(move |dd| {
                let mode = dropdown_to_video_mode(dd.selected());
                movies_list_box.set_sensitive(
                    sync_movies_check.is_active() && mode == DeviceVideoSyncMode::Selected,
                );
                panel.mutate_sync_options(&device, |o| o.movies_mode = mode);
            });
        }

        // Conexiones de Series de TV
        {
            let panel = self.clone();
            let device = device.clone();
            let tv_mode_dd = tv_mode_dd.clone();
            let tv_list_box = tv_list_box.clone();
            sync_tv_check.connect_toggled(move |check| {
                let active = check.is_active();
                tv_mode_dd.set_sensitive(active);
                tv_list_box.set_sensitive(
                    active
                        && dropdown_to_video_mode(tv_mode_dd.selected())
                            == DeviceVideoSyncMode::Selected,
                );
                let res = {
                    let runtime = panel.command_controller.runtime();
                    let mut ui = runtime.borrow().settings().ui.clone();
                    if active {
                        ui.device_sync_unwatched_tv_shows
                            .insert(device.id.as_str().to_owned(), true);
                    } else {
                        ui.device_sync_unwatched_tv_shows.remove(device.id.as_str());
                    }
                    runtime.borrow_mut().save_ui_settings(ui)
                };
                match res {
                    Ok(()) => {
                        panel.request_plan(&device);
                        panel.refresh_selection_derived(&device);
                    }
                    Err(error) => panel.command_controller.report_command_error(&error),
                }
            });
        }
        {
            let panel = self.clone();
            let device = device.clone();
            let sync_tv_check = sync_tv_check.clone();
            let tv_list_box = tv_list_box.clone();
            tv_mode_dd.connect_selected_notify(move |dd| {
                let mode = dropdown_to_video_mode(dd.selected());
                tv_list_box.set_sensitive(
                    sync_tv_check.is_active() && mode == DeviceVideoSyncMode::Selected,
                );
                panel.mutate_sync_options(&device, |o| o.tv_shows_mode = mode);
            });
        }

        scrolled_page(&page)
    }

    /// Sustain300e: pestaña Fotos estilo iTunes 11 (carpeta origen + Todas las carpetas /
    /// Carpetas seleccionadas con lista táctil de subcarpetas).
    pub(super) fn build_ipod_photos_tab(
        &self,
        device: &ConnectedDevice,
        ipod_kind: crate::ipod_card::IpodKind,
    ) -> gtk::Box {
        let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
        page.add_css_class("ipod-tab-page");
        page.set_margin_top(14);
        page.set_margin_bottom(14);
        page.set_margin_start(22);
        page.set_margin_end(22);
        page.set_hexpand(true);
        page.set_vexpand(true);

        if !matches!(
            ipod_kind,
            crate::ipod_card::IpodKind::Classic | crate::ipod_card::IpodKind::Nano
        ) {
            let card = gtk::Box::new(gtk::Orientation::Vertical, 8);
            card.add_css_class("ipod-summary-card");
            let title = gtk::Label::new(Some(&gettext("Photos")));
            title.add_css_class("heading");
            title.set_xalign(0.0);
            let note = gtk::Label::new(Some(&gettext(
                "Photo sync is available on iPod classic and iPod nano models.",
            )));
            note.add_css_class("dim-label");
            note.set_xalign(0.0);
            note.set_wrap(true);
            card.append(&title);
            card.append(&note);
            page.append(&card);
            return page;
        }

        let (saved_folder, opts) = {
            let runtime = self.runtime.borrow();
            let folder = runtime
                .settings()
                .ui
                .device_photos_folder
                .get(device.id.as_str())
                .cloned();
            let opts = runtime.device_sync_options(&device.id);
            (folder, opts)
        };
        let enabled_init = saved_folder.is_some();
        let initial_folder = saved_folder.unwrap_or_else(default_photos_folder);
        let chosen_folder = Rc::new(RefCell::new(initial_folder.clone()));

        // Fila superior: casilla "Sincronizar fotos desde" + botón de carpeta en la misma línea
        let header_row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        header_row.set_valign(gtk::Align::Center);

        let sync_check = gtk::CheckButton::with_label(&gettext("Sync photos from"));
        sync_check.add_css_class("ipod-tab-master-check");
        sync_check.set_active(enabled_init);
        header_row.append(&sync_check);

        let folder_button = gtk::Button::with_label(&folder_display_label(&initial_folder));
        folder_button.add_css_class("ipod-action-button");
        folder_button.set_tooltip_text(Some(&initial_folder));
        folder_button.set_sensitive(enabled_init);
        folder_button.set_valign(gtk::Align::Center);
        header_row.append(&folder_button);
        page.append(&header_row);

        let options_card = gtk::Box::new(gtk::Orientation::Vertical, 4);
        options_card.add_css_class("ipod-summary-card");
        options_card.add_css_class("ipod-options-card");
        options_card.set_sensitive(enabled_init);

        let all_radio = gtk::CheckButton::with_label(&gettext("All folders"));
        all_radio.add_css_class("ipod-option-check");
        let selected_radio = gtk::CheckButton::with_label(&gettext("Selected folders"));
        selected_radio.add_css_class("ipod-option-check");
        selected_radio.set_group(Some(&all_radio));
        all_radio.set_active(!opts.photos_selected_only);
        selected_radio.set_active(opts.photos_selected_only);

        let caption = gtk::Label::new(Some(&gettext("Subfolders are synced as albums.")));
        caption.set_xalign(0.0);
        caption.set_wrap(true);
        caption.add_css_class("dim-label");
        caption.add_css_class("caption");
        caption.set_margin_top(2);

        options_card.append(&all_radio);
        options_card.append(&selected_radio);
        options_card.append(&caption);
        page.append(&options_card);

        let folders_container = gtk::Box::new(gtk::Orientation::Vertical, 0);
        folders_container.add_css_class("device-sync-playlist-container");
        folders_container.set_hexpand(true);
        folders_container.set_vexpand(true);
        folders_container.set_sensitive(enabled_init && opts.photos_selected_only);

        let subfolders = scan_photo_subfolders(Path::new(&initial_folder));
        if subfolders.is_empty() {
            let empty = gtk::Label::new(Some(&gettext(
                "No photo folders found in the selected directory.",
            )));
            empty.set_xalign(0.0);
            empty.set_valign(gtk::Align::Start);
            empty.set_wrap(true);
            empty.add_css_class("dim-label");
            folders_container.append(&empty);
        } else {
            let entries: Vec<ChecklistEntry<String>> = subfolders
                .into_iter()
                .map(|(key, name)| ChecklistEntry {
                    key,
                    name,
                    icon: PHOTO_FOLDER_ICON,
                })
                .collect();
            let selected: HashSet<String> = opts.selected_photo_folders.into_iter().collect();
            let panel = self.clone();
            let device = device.clone();
            folders_container.append(&checklist(entries, selected, move |folders| {
                panel.mutate_sync_options(&device, |o| o.selected_photo_folders = folders);
            }));
        }
        page.append(&folders_container);

        let save_folder = {
            let panel = self.clone();
            let device = device.clone();
            let sync_check = sync_check.clone();
            let folder_button = folder_button.clone();
            let options_card = options_card.clone();
            let folders_container = folders_container.clone();
            let selected_radio = selected_radio.clone();
            let chosen_folder = chosen_folder.clone();
            Rc::new(move |rebuild_after: bool| {
                let active = sync_check.is_active();
                folder_button.set_sensitive(active);
                options_card.set_sensitive(active);
                folders_container.set_sensitive(active && selected_radio.is_active());
                let res = {
                    let runtime = panel.command_controller.runtime();
                    let mut ui = runtime.borrow().settings().ui.clone();
                    if active {
                        let folder = chosen_folder.borrow().clone();
                        ui.device_photos_folder
                            .insert(device.id.as_str().to_owned(), folder);
                    } else {
                        ui.device_photos_folder.remove(device.id.as_str());
                    }
                    runtime.borrow_mut().save_ui_settings(ui)
                };
                match res {
                    Ok(()) => {
                        panel.request_plan(&device);
                        if rebuild_after {
                            panel.rebuild(&device);
                        } else {
                            panel.refresh_selection_derived(&device);
                        }
                    }
                    Err(error) => panel.command_controller.report_command_error(&error),
                }
            })
        };

        {
            let save_folder = save_folder.clone();
            sync_check.connect_toggled(move |_| save_folder(false));
        }
        {
            let save_folder = save_folder.clone();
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
                let save_folder = save_folder.clone();
                let chosen_folder = chosen_folder.clone();
                dialog.select_folder(
                    parent.as_ref(),
                    None::<&gtk::gio::Cancellable>,
                    move |result| {
                        let Some(path) = result.ok().and_then(|file| file.path()) else {
                            return;
                        };
                        *chosen_folder.borrow_mut() = path.to_string_lossy().into_owned();
                        save_folder(true);
                    },
                );
            });
        }
        {
            let panel = self.clone();
            let device = device.clone();
            let sync_check = sync_check.clone();
            let folders_container = folders_container.clone();
            selected_radio.connect_toggled(move |radio| {
                let only_selected = radio.is_active();
                folders_container.set_sensitive(sync_check.is_active() && only_selected);
                panel.mutate_sync_options(&device, |o| o.photos_selected_only = only_selected);
            });
        }

        page
    }
}

fn scrolled_page(child: &gtk::Box) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .hexpand(true)
        .vexpand(true)
        .child(child)
        .build()
}

fn format_song_count(count: usize) -> String {
    tr_format!(
        npgettext(
            "count of songs",
            "{count} song",
            "{count} songs",
            plural_count(count)
        ),
        count = count
    )
}

fn video_mode_dropdown(mode: DeviceVideoSyncMode) -> gtk::DropDown {
    let dropdown = gtk::DropDown::from_strings(&[
        &gettext("All"),
        &gettext("Unwatched"),
        &gettext("Selected"),
    ]);
    dropdown.add_css_class("ipod-inline-dropdown");
    dropdown.set_valign(gtk::Align::Center);
    dropdown.set_selected(match mode {
        DeviceVideoSyncMode::All => 0,
        DeviceVideoSyncMode::Unwatched => 1,
        DeviceVideoSyncMode::Selected => 2,
    });
    dropdown
}

fn dropdown_to_video_mode(selected: u32) -> DeviceVideoSyncMode {
    match selected {
        0 => DeviceVideoSyncMode::All,
        1 => DeviceVideoSyncMode::Unwatched,
        _ => DeviceVideoSyncMode::Selected,
    }
}

/// Sustain300e: empareja álbumes guardados con los listados sin sensibilidad a mayúsculas.
fn ticked_albums(
    listed: &[DeviceAlbumSelection],
    saved: &[DeviceAlbumSelection],
) -> HashSet<DeviceAlbumSelection> {
    let saved_keys: HashSet<(CollationKey, CollationKey)> = saved
        .iter()
        .map(|a| (CollationKey::new(&a.album), CollationKey::new(&a.artist)))
        .collect();
    listed
        .iter()
        .filter(|a| {
            saved_keys.contains(&(CollationKey::new(&a.album), CollationKey::new(&a.artist)))
        })
        .cloned()
        .collect()
}

/// Sustain300e: deduplica y ordena nombres (p. ej. series de TV) por clave de colación.
fn distinct_collated_names(raw: &[String]) -> Vec<String> {
    let mut by_key: HashMap<CollationKey, String> = HashMap::new();
    for name in raw {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            continue;
        }
        by_key
            .entry(CollationKey::new(trimmed))
            .or_insert_with(|| trimmed.to_owned());
    }
    let mut items: Vec<(CollationKey, String)> = by_key.into_iter().collect();
    items.sort_by(|a, b| a.0.cmp(&b.0));
    items.into_iter().map(|(_, name)| name).collect()
}

/// Sustain300e: devuelve las carpetas disponibles para sincronizar fotos en `folder`
/// (clave `""` para fotos sueltas en la raíz, y el nombre de cada subcarpeta ordenada).
fn scan_photo_subfolders(folder: &Path) -> Vec<(String, String)> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut has_root_images = false;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                subdirs.push(name.to_owned());
            }
        } else if is_image_file(&path) {
            has_root_images = true;
        }
    }
    subdirs.sort_by(|a, b| CollationKey::new(a).cmp(&CollationKey::new(b)));
    let mut result = Vec::new();
    if has_root_images {
        result.push((String::new(), gettext("Root folder")));
    }
    for name in subdirs {
        result.push((name.clone(), name));
    }
    result
}

fn is_image_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "png" | "bmp" | "gif" | "webp" | "tif" | "tiff"
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticked_albums_matches_case_insensitively() {
        let listed = vec![
            DeviceAlbumSelection {
                album: "Discovery".to_owned(),
                artist: "Daft Punk".to_owned(),
            },
            DeviceAlbumSelection {
                album: "Homework".to_owned(),
                artist: "Daft Punk".to_owned(),
            },
        ];
        let saved = vec![DeviceAlbumSelection {
            album: "DISCOVERY".to_owned(),
            artist: "daft punk".to_owned(),
        }];
        let ticked = ticked_albums(&listed, &saved);
        assert_eq!(ticked.len(), 1);
        assert!(ticked.contains(&listed[0]));
    }

    #[test]
    fn distinct_collated_names_deduplicates_and_sorts() {
        let raw = vec![
            "The Office".to_owned(),
            "the office".to_owned(),
            "Breaking Bad".to_owned(),
            "   ".to_owned(),
        ];
        assert_eq!(
            distinct_collated_names(&raw),
            vec!["Breaking Bad".to_owned(), "The Office".to_owned()]
        );
    }

    #[test]
    fn scan_photo_subfolders_lists_root_and_sorted_subdirs() {
        let dir = std::env::temp_dir().join(format!(
            "sustain300e_ipod_tabs_photos_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        std::fs::write(dir.join("cover.jpg"), b"x").expect("root img");
        std::fs::create_dir(dir.join("Viaje")).expect("viaje");
        std::fs::create_dir(dir.join("Familia")).expect("familia");

        let found = scan_photo_subfolders(&dir);
        let keys: Vec<&str> = found.iter().map(|(k, _)| k.as_str()).collect();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(keys, vec!["", "Familia", "Viaje"]);
    }
}
