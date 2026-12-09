// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: pestaña «En este iPod» estilo iTunes 11.
//!
//! Muestra el contenido real leído del catálogo del iPod (`iTunesDB` / `iTunesCDB`):
//! canciones, podcasts, videos, listas y Mezclas Genius, usando la tabla de canciones
//! de Sustain (`TrackTable`), búsqueda en vivo y totales. Es solo lectura salvo
//! «Quitar del iPod» cuando el dispositivo está en modo manual.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use gtk::prelude::*;
use sustain_app_runtime::{ConnectedDevice, TrackId};
use sustain_i18n::{gettext, ngettext, tr_format};
use sustain_ipod::{DeviceContents, DeviceMediaKind, DeviceTrack};

use crate::device_panel::DeviceSyncPanel;
use crate::track_summary::TrackSummary;
use crate::track_table::{TrackTable, TrackTableRow, build_track_table};

/// Categoría o lista seleccionada en el panel izquierdo de «En este iPod».
#[derive(Clone, Debug, Eq, PartialEq)]
enum Section {
    Songs,
    Podcasts,
    Videos,
    Playlist(usize),
    GeniusMix(usize),
}

/// Lee el catálogo real del iPod desde `mount_path` (`iTunesDB` o `iTunesCDB`).
pub(super) fn load_device_contents(mount_path: &Path) -> Option<DeviceContents> {
    let itunes_dir = mount_path.join("iPod_Control").join("iTunes");
    for name in ["iTunesDB", "iTunesCDB"] {
        let path = itunes_dir.join(name);
        if let Ok(bytes) = std::fs::read(&path)
            && let Some(contents) = sustain_ipod::read_contents(&bytes)
        {
            return Some(contents);
        }
    }
    None
}

fn normalized_key(title: &str, artist: &str, album: &str) -> (String, String, String) {
    (
        title.trim().to_lowercase(),
        artist.trim().to_lowercase(),
        album.trim().to_lowercase(),
    )
}

fn matches_query(track: &DeviceTrack, query_lower: &str) -> bool {
    if query_lower.is_empty() {
        return true;
    }
    track.title.to_lowercase().contains(query_lower)
        || track.artist.to_lowercase().contains(query_lower)
        || track.album.to_lowercase().contains(query_lower)
        || track.genre.to_lowercase().contains(query_lower)
}

fn format_totals(summary: TrackSummary) -> String {
    let count_text = tr_format!(
        ngettext("{count} item", "{count} items", summary.track_count as u32),
        count = summary.track_count
    );
    let duration_text = format_duration_short(summary.duration_seconds);
    let size_text = format_size_short(summary.size_bytes);
    format!("{count_text} · {duration_text} · {size_text}")
}

fn format_duration_short(total_seconds: u64) -> String {
    let days = total_seconds / 86_400;
    let hours = (total_seconds % 86_400) / 3_600;
    let minutes = (total_seconds % 3_600) / 60;
    let seconds = total_seconds % 60;
    if days > 0 {
        tr_format!(gettext("{days} d {hours} h"), days = days, hours = hours)
    } else if hours > 0 {
        tr_format!(
            gettext("{hours} h {minutes} min"),
            hours = hours,
            minutes = minutes
        )
    } else if minutes > 0 {
        tr_format!(
            gettext("{minutes} min {seconds} s"),
            minutes = minutes,
            seconds = seconds
        )
    } else {
        tr_format!(gettext("{seconds} s"), seconds = seconds)
    }
}

fn format_size_short(bytes: u64) -> String {
    const KB: f64 = 1_000.0;
    const MB: f64 = 1_000_000.0;
    const GB: f64 = 1_000_000_000.0;
    let value = bytes as f64;
    if value >= GB {
        format!("{:.2} GB", value / GB)
    } else if value >= MB {
        format!("{:.1} MB", value / MB)
    } else if value >= KB {
        format!("{:.0} KB", value / KB)
    } else {
        format!("{bytes} B")
    }
}

fn rows_for_section(
    contents: &DeviceContents,
    tracks_by_id: &HashMap<u32, &DeviceTrack>,
    manual_lookup: &HashMap<(String, String, String), TrackId>,
    section: &Section,
    query: &str,
) -> Vec<TrackTableRow> {
    let query_lower = query.trim().to_lowercase();
    let to_row = |track: &DeviceTrack| {
        let lib_id = manual_lookup
            .get(&normalized_key(&track.title, &track.artist, &track.album))
            .copied();
        TrackTableRow::from_device_track(track, lib_id)
    };

    match section {
        Section::Songs => contents
            .tracks
            .iter()
            .filter(|t| {
                matches!(
                    t.media_kind,
                    DeviceMediaKind::Music | DeviceMediaKind::Audiobook
                )
            })
            .filter(|t| matches_query(t, &query_lower))
            .map(to_row)
            .collect(),
        Section::Podcasts => contents
            .tracks
            .iter()
            .filter(|t| t.media_kind == DeviceMediaKind::Podcast)
            .filter(|t| matches_query(t, &query_lower))
            .map(to_row)
            .collect(),
        Section::Videos => contents
            .tracks
            .iter()
            .filter(|t| t.media_kind == DeviceMediaKind::Video)
            .filter(|t| matches_query(t, &query_lower))
            .map(to_row)
            .collect(),
        Section::Playlist(index) => contents
            .playlists
            .get(*index)
            .map(|pl| {
                pl.track_ids
                    .iter()
                    .filter_map(|tid| tracks_by_id.get(tid).copied())
                    .filter(|t| matches_query(t, &query_lower))
                    .map(to_row)
                    .collect()
            })
            .unwrap_or_default(),
        Section::GeniusMix(index) => contents
            .genius_mixes
            .get(*index)
            .map(|mix| {
                mix.track_ids
                    .iter()
                    .filter_map(|tid| tracks_by_id.get(tid).copied())
                    .filter(|t| matches_query(t, &query_lower))
                    .map(to_row)
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// Construye la página «En este iPod» dentro de la tarjeta del dispositivo.
pub(super) fn build_on_this_ipod_tab(
    panel: &DeviceSyncPanel,
    device: &ConnectedDevice,
    manual_manage: bool,
    mount_path: Option<&Path>,
) -> gtk::Box {
    let page = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    page.add_css_class("ipod-on-device-page");
    page.set_hexpand(true);
    page.set_vexpand(true);

    let Some(contents) = mount_path.and_then(load_device_contents) else {
        let empty = gtk::Label::new(Some(&gettext(
            "No readable iPod catalogue was found on this device.",
        )));
        empty.add_css_class("dim-label");
        empty.set_hexpand(true);
        empty.set_vexpand(true);
        empty.set_halign(gtk::Align::Center);
        empty.set_valign(gtk::Align::Center);
        page.append(&empty);
        return page;
    };

    // Mapa para vincular pistas del iPod con las seleccionadas manualmente en la biblioteca.
    let mut manual_lookup: HashMap<(String, String, String), TrackId> = HashMap::new();
    if manual_manage {
        for track in panel.runtime.borrow().device_selected_tracks(&device.id) {
            let key = normalized_key(
                track.metadata.title.as_deref().unwrap_or(""),
                track.metadata.artist.as_deref().unwrap_or(""),
                track.metadata.album.as_deref().unwrap_or(""),
            );
            manual_lookup.entry(key).or_insert(track.id);
        }
    }

    let contents = Rc::new(contents);
    let manual_lookup = Rc::new(manual_lookup);

    // Columna izquierda compacta con categorías del iPod (Canciones, Podcasts, Videos, Listas, Mezclas Genius).
    let nav_list = gtk::ListBox::new();
    nav_list.set_selection_mode(gtk::SelectionMode::Single);
    nav_list.add_css_class("navigation-sidebar");
    nav_list.add_css_class("ipod-on-device-nav");

    let mut sections: Vec<Section> = Vec::new();
    let song_count = contents
        .tracks
        .iter()
        .filter(|t| {
            matches!(
                t.media_kind,
                DeviceMediaKind::Music | DeviceMediaKind::Audiobook
            )
        })
        .count();
    let podcast_count = contents
        .tracks
        .iter()
        .filter(|t| t.media_kind == DeviceMediaKind::Podcast)
        .count();
    let video_count = contents
        .tracks
        .iter()
        .filter(|t| t.media_kind == DeviceMediaKind::Video)
        .count();

    append_nav_row(
        &nav_list,
        "audio-x-generic-symbolic",
        &gettext("Songs"),
        song_count,
    );
    sections.push(Section::Songs);

    append_nav_row(
        &nav_list,
        "audio-input-microphone-symbolic",
        &gettext("Podcasts"),
        podcast_count,
    );
    sections.push(Section::Podcasts);

    append_nav_row(
        &nav_list,
        "video-x-generic-symbolic",
        &gettext("Videos"),
        video_count,
    );
    sections.push(Section::Videos);

    if !contents.playlists.is_empty() {
        append_nav_header(&nav_list, &gettext("Playlists"));
        for (idx, pl) in contents.playlists.iter().enumerate() {
            let name = if pl.name.is_empty() {
                gettext("Untitled")
            } else {
                pl.name.clone()
            };
            append_nav_row(&nav_list, "view-list-symbolic", &name, pl.track_ids.len());
            sections.push(Section::Playlist(idx));
        }
    }

    if !contents.genius_mixes.is_empty() {
        append_nav_header(&nav_list, &gettext("Genius Mixes"));
        for (idx, mix) in contents.genius_mixes.iter().enumerate() {
            let name = if mix.name.is_empty() {
                gettext("Untitled")
            } else {
                mix.name.clone()
            };
            append_nav_row(&nav_list, "view-grid-symbolic", &name, mix.track_ids.len());
            sections.push(Section::GeniusMix(idx));
        }
    }

    let nav_scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .min_content_width(185)
        .max_content_width(210)
        .vexpand(true)
        .child(&nav_list)
        .build();
    nav_scroller.add_css_class("ipod-on-device-nav-scroller");
    page.append(&nav_scroller);

    let sep = gtk::Separator::new(gtk::Orientation::Vertical);
    page.append(&sep);

    // Columna derecha: barra de búsqueda + botón quitar (solo modo manual) + TrackTable + barra de totales.
    let right = gtk::Box::new(gtk::Orientation::Vertical, 0);
    right.set_hexpand(true);
    right.set_vexpand(true);

    let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    toolbar.add_css_class("ipod-on-device-toolbar");
    toolbar.set_margin_top(8);
    toolbar.set_margin_bottom(8);
    toolbar.set_margin_start(12);
    toolbar.set_margin_end(12);

    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some(&gettext("Search on this iPod…")));
    search.set_hexpand(true);
    toolbar.append(&search);

    let remove_btn = if manual_manage {
        let btn = gtk::Button::with_label(&gettext("Remove from iPod"));
        btn.add_css_class("destructive-action");
        btn.set_sensitive(false);
        toolbar.append(&btn);
        Some(btn)
    } else {
        None
    };

    right.append(&toolbar);

    let initial_rows = {
        let tracks_by_id: HashMap<u32, &DeviceTrack> =
            contents.tracks.iter().map(|t| (t.track_id, t)).collect();
        rows_for_section(
            &contents,
            &tracks_by_id,
            &manual_lookup,
            &Section::Songs,
            "",
        )
    };
    let initial_summary = TrackSummary::of_rows(&initial_rows);

    let table: TrackTable = build_track_table(initial_rows, None, None, None, None, None);
    let table_widget = table.widget();
    table_widget.set_hexpand(true);
    table_widget.set_vexpand(true);
    right.append(&table_widget);

    let totals_bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    totals_bar.add_css_class("ipod-on-device-totals");
    totals_bar.set_margin_top(6);
    totals_bar.set_margin_bottom(6);
    totals_bar.set_margin_start(12);
    totals_bar.set_margin_end(12);
    let totals_label = gtk::Label::new(Some(&format_totals(initial_summary)));
    totals_label.add_css_class("dim-label");
    totals_label.set_halign(gtk::Align::Center);
    totals_label.set_hexpand(true);
    totals_bar.append(&totals_label);
    right.append(&totals_bar);

    page.append(&right);

    let current_section = Rc::new(RefCell::new(Section::Songs));
    let current_query = Rc::new(RefCell::new(String::new()));

    let refresh_table: Rc<dyn Fn()> = {
        let contents = contents.clone();
        let manual_lookup = manual_lookup.clone();
        let current_section = current_section.clone();
        let current_query = current_query.clone();
        let table = table.clone();
        let totals_label = totals_label.clone();
        Rc::new(move || {
            let tracks_by_id: HashMap<u32, &DeviceTrack> =
                contents.tracks.iter().map(|t| (t.track_id, t)).collect();
            let rows = rows_for_section(
                &contents,
                &tracks_by_id,
                &manual_lookup,
                &current_section.borrow(),
                &current_query.borrow(),
            );
            let summary = TrackSummary::of_rows(&rows);
            table.replace_rows(rows);
            totals_label.set_text(&format_totals(summary));
        })
    };

    // Mapear índice visible de ListBoxRow (saltando encabezados no seleccionables) a Section.
    let mut row_sections: Vec<Option<Section>> = Vec::new();
    let mut sec_iter = sections.into_iter();
    let mut child = nav_list.first_child();
    while let Some(widget) = child {
        if let Some(row) = widget.downcast_ref::<gtk::ListBoxRow>() {
            if row.is_selectable() {
                row_sections.push(sec_iter.next());
            } else {
                row_sections.push(None);
            }
        }
        child = widget.next_sibling();
    }
    let row_sections = Rc::new(row_sections);

    if let Some(first_row) = nav_list.row_at_index(0) {
        nav_list.select_row(Some(&first_row));
    }

    {
        let current_section = current_section.clone();
        let refresh_table = refresh_table.clone();
        let row_sections = row_sections.clone();
        nav_list.connect_row_selected(move |_, row| {
            let Some(row) = row else {
                return;
            };
            let idx = usize::try_from(row.index()).unwrap_or(usize::MAX);
            if let Some(Some(section)) = row_sections.get(idx) {
                *current_section.borrow_mut() = section.clone();
                refresh_table();
            }
        });
    }

    {
        let current_query = current_query.clone();
        let refresh_table = refresh_table.clone();
        search.connect_search_changed(move |entry| {
            *current_query.borrow_mut() = entry.text().to_string();
            refresh_table();
        });
    }

    if let Some(remove_btn) = remove_btn {
        {
            let table_for_sel = table.clone();
            let remove_btn_for_sel = remove_btn.clone();
            table.on_selection_changed(move || {
                remove_btn_for_sel.set_sensitive(!table_for_sel.selected_track_ids().is_empty());
            });
        }
        let panel = panel.clone();
        let device = device.clone();
        let table = table.clone();
        remove_btn.connect_clicked(move |_| {
            let selected = table.selected_track_ids();
            if selected.is_empty() {
                return;
            }
            let count = selected.len();
            let do_remove = {
                let panel = panel.clone();
                let device = device.clone();
                let selected = selected.clone();
                move || {
                    let mut removed_any = false;
                    {
                        let mut runtime = panel.runtime.borrow_mut();
                        for track_id in &selected {
                            if runtime.remove_device_manual_track(&device.id, *track_id) {
                                removed_any = true;
                            }
                        }
                    }
                    if removed_any {
                        panel.request_plan(&device);
                        panel.fire_summary_refresh();
                        panel.rebuild(&device);
                    }
                }
            };
            if let Some(parent) = panel.root.root().and_downcast::<gtk::Window>() {
                let heading = tr_format!(
                    ngettext(
                        "Remove {count} song from this iPod?",
                        "Remove {count} songs from this iPod?",
                        count as u32
                    ),
                    count = count
                );
                let detail = gettext(
                    "The songs will stay in your library. Click Apply to update the device.",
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

    page
}

fn append_nav_header(list: &gtk::ListBox, title: &str) {
    let label = gtk::Label::new(Some(title));
    label.set_xalign(0.0);
    label.add_css_class("ipod-on-device-nav-header");
    label.set_margin_top(10);
    label.set_margin_bottom(2);
    label.set_margin_start(10);
    label.set_margin_end(8);
    let row = gtk::ListBoxRow::new();
    row.set_selectable(false);
    row.set_activatable(false);
    row.set_child(Some(&label));
    list.append(&row);
}

fn append_nav_row(list: &gtk::ListBox, icon_name: &str, title: &str, count: usize) {
    let hbox = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    hbox.set_margin_top(5);
    hbox.set_margin_bottom(5);
    hbox.set_margin_start(8);
    hbox.set_margin_end(8);

    let icon = gtk::Image::from_icon_name(icon_name);
    icon.set_pixel_size(16);
    hbox.append(&icon);

    let label = gtk::Label::new(Some(title));
    label.set_xalign(0.0);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_hexpand(true);
    hbox.append(&label);

    let count_label = gtk::Label::new(Some(&count.to_string()));
    count_label.add_css_class("dim-label");
    count_label.add_css_class("numeric");
    hbox.append(&count_label);

    let row = gtk::ListBoxRow::new();
    row.set_child(Some(&hbox));
    list.append(&row);
}
