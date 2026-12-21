// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: artistas, géneros y compositores con los bloques de álbum existentes.
use super::palettes::SectionPalettes;
use super::*;
use crate::{
    content_stack::ContentStack,
    playlists_header::header_icon_button,
    sidebar::PlaylistSidebar,
    status_bar::{duration_text, songs_text},
    track_summary::TrackSummary,
};
use std::collections::BTreeMap;
use sustain_app_runtime::{CollationKey, Track, TrackMetadata, normalize_query};

/// Sustain300e: ancho mínimo y por defecto de la lista de artistas (portado de 4640094b).
const ARTIST_LIST_MIN_WIDTH: i32 = 170;
const ARTIST_LIST_DEFAULT_WIDTH: i32 = 220;
/// Tamaño de carátula de álbum en el detalle de Artistas (proporcionado a 1366×768).
const ARTIST_ALBUM_COVER_SIZE: i32 = ALBUM_TILE_COVER_SIZE;

thread_local! {
    static LAST_ARTIST_LIST_WIDTH: Cell<Option<u32>> = const { Cell::new(None) };
}

/// Sustain300e: devuelve el último ancho de la lista de artistas para persistirlo en `sustain.toml`.
pub(crate) fn list_width(fallback: Option<u32>) -> Option<u32> {
    LAST_ARTIST_LIST_WIDTH.with(Cell::get).or(fallback)
}

#[derive(Clone, Copy, Debug)]
enum Facet {
    Artist,
    Genre,
    Composer,
}

fn facet_text(metadata: &TrackMetadata, facet: Facet) -> &str {
    let value = match facet {
        Facet::Artist => metadata
            .album_artist
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or(metadata.artist.as_deref()),
        Facet::Genre => metadata.genre.as_deref(),
        Facet::Composer => metadata.composer.as_deref(),
    };
    value.unwrap_or_default().trim()
}

struct Group {
    key: CollationKey,
    label: String,
    tracks: Vec<Track>,
}

fn groups(tracks: impl Iterator<Item = Track>, facet: Facet) -> Vec<Group> {
    let mut groups = BTreeMap::<CollationKey, Group>::new();
    for track in tracks {
        let label = facet_text(&track.metadata, facet);
        let key = CollationKey::new(&normalize_query(label));
        groups
            .entry(key.clone())
            .or_insert_with(|| Group {
                key,
                label: if label.is_empty() {
                    gettext("Unknown")
                } else {
                    label.into()
                },
                tracks: Vec::new(),
            })
            .tracks
            .push(track);
    }
    // Sustain300e: "Desconocido" al final, como en iTunes.
    let (mut known, unknown): (Vec<_>, Vec<_>) = {
        let empty = CollationKey::new("");
        groups.into_values().partition(|g| g.key != empty)
    };
    known.extend(unknown);
    known
}

#[cfg(test)]
thread_local! { static BUILT_ROWS: Cell<usize> = const { Cell::new(0) }; }

struct Browser {
    root: gtk::Box,
    model: gtk::StringList,
    selection: gtk::SingleSelection,
    header_title: gtk::Label,
    header_subtitle: gtk::Label,
    play_button: gtk::Button,
    shuffle_button: gtk::Button,
    detail: gtk::Box,
    facet_views: gtk::Stack,
    list: gtk::ListView,
    genre_grid: gtk::GridView,
    columns: gtk::Paned,
    detail_scroll: gtk::ScrolledWindow,
    view: AlbumsView,
    palettes: SectionPalettes,
    facet: Cell<Facet>,
    selected: RefCell<Option<CollationKey>>,
    groups: RefCell<Vec<Group>>,
    shown_track_ids: RefCell<Vec<TrackId>>,
    artist_list_width: Cell<i32>,
    rebuilding: Cell<bool>,
    queued: Cell<bool>,
    // Sustain300e: conserva el resultado y descarta trabajos anteriores a una invalidación.
    dirty: Cell<bool>,
    generation: Cell<u64>,
    detail_generation: Cell<u64>,
}

pub(crate) fn install(stack: &ContentStack, sidebar: &PlaylistSidebar, view: &AlbumsView) {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
    root.add_css_class("artists-browser");
    let selector = gtk::DropDown::from_strings(&[
        &gettext("Artists"),
        &gettext("Genres"),
        &gettext("Composers"),
    ]);
    selector.set_halign(gtk::Align::Center);
    root.append(&selector);
    let saved_width = view
        .runtime
        .borrow()
        .settings()
        .ui
        .artist_list_width
        .and_then(|width| i32::try_from(width).ok())
        .map_or(ARTIST_LIST_DEFAULT_WIDTH, |width| {
            width.max(ARTIST_LIST_MIN_WIDTH)
        });
    let columns = gtk::Paned::new(gtk::Orientation::Horizontal);
    columns.set_position(saved_width);
    columns.set_resize_start_child(false);
    columns.set_shrink_start_child(false);
    columns.set_resize_end_child(true);
    columns.set_shrink_end_child(false);
    columns.set_vexpand(true);
    let model = gtk::StringList::new(&[]);
    let selection = gtk::SingleSelection::new(Some(model.clone()));
    let factory = gtk::SignalListItemFactory::new();
    let list = gtk::ListView::new(Some(selection.clone()), Some(factory.clone()));
    list.add_css_class("artist-list");
    let left = gtk::ScrolledWindow::new();
    left.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    left.set_kinetic_scrolling(true);
    left.set_min_content_width(ARTIST_LIST_MIN_WIDTH);
    left.set_child(Some(&list));
    // Sustain300e: los géneros usan mosaicos reciclados y la misma selección.
    let genre_factory = gtk::SignalListItemFactory::new();
    let genre_grid = gtk::GridView::new(None::<gtk::SelectionModel>, Some(genre_factory.clone()));
    genre_grid.set_min_columns(2);
    genre_grid.set_max_columns(2);
    let genre_scroll = gtk::ScrolledWindow::new();
    genre_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    genre_scroll.set_kinetic_scrolling(true);
    genre_scroll.set_child(Some(&genre_grid));
    let facet_views = gtk::Stack::new();
    facet_views.set_hhomogeneous(false);
    facet_views.set_vhomogeneous(false);
    facet_views.add_named(&left, Some("list"));
    facet_views.add_named(&genre_scroll, Some("mosaic"));
    columns.set_start_child(Some(&facet_views));
    // Sustain300e: cabecera opaca fija arriba con resumen y botones Reproducir/Aleatorio (portado de 24ab5c6a).
    let (group_header, header_title, header_subtitle, play_button, shuffle_button) =
        build_group_header();
    let detail = gtk::Box::new(gtk::Orientation::Vertical, 16);
    detail.set_margin_start(12);
    detail.set_margin_end(12);
    detail.set_margin_top(12);
    detail.set_margin_bottom(12);
    let detail_scroll = gtk::ScrolledWindow::new();
    detail_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    detail_scroll.set_kinetic_scrolling(true);
    detail_scroll.set_vexpand(true);
    detail_scroll.set_child(Some(&detail));
    let detail_pane = gtk::Box::new(gtk::Orientation::Vertical, 0);
    detail_pane.set_hexpand(true);
    detail_pane.set_vexpand(true);
    detail_pane.append(&group_header);
    detail_pane.append(&detail_scroll);
    columns.set_end_child(Some(&detail_pane));
    root.append(&columns);
    root.set_visible(false);
    stack.widget().add_named(&root, Some("artists"));
    let browser = Rc::new(Browser {
        root,
        model,
        selection,
        header_title,
        header_subtitle,
        play_button,
        shuffle_button,
        detail,
        facet_views,
        list,
        genre_grid,
        columns,
        detail_scroll,
        view: view.clone(),
        palettes: SectionPalettes::default(),
        facet: Cell::new(Facet::Artist),
        selected: RefCell::new(None),
        groups: RefCell::new(Vec::new()),
        shown_track_ids: RefCell::new(Vec::new()),
        artist_list_width: Cell::new(saved_width),
        rebuilding: Cell::new(false),
        queued: Cell::new(false),
        dirty: Cell::new(true),
        generation: Cell::new(0),
        detail_generation: Cell::new(0),
    });
    for (button, shuffle) in [
        (&browser.play_button, false),
        (&browser.shuffle_button, true),
    ] {
        let weak = Rc::downgrade(&browser);
        button.connect_clicked(move |_| {
            if let Some(browser) = weak.upgrade() {
                browser.play_shown_group(shuffle);
            }
        });
    }
    let weak = Rc::downgrade(&browser);
    browser.columns.connect_position_notify(move |paned| {
        if let Some(browser) = weak.upgrade()
            && !browser.rebuilding.get()
            && !matches!(browser.facet.get(), Facet::Genre)
        {
            let width = paned.position().max(ARTIST_LIST_MIN_WIDTH);
            browser.artist_list_width.set(width);
            LAST_ARTIST_LIST_WIDTH.with(|saved| saved.set(Some(width as u32)));
        }
    });
    // Sustain300e: GTK recicla filas y calcula los albumes solo al enlazarlas.
    for factory in [factory, genre_factory] {
        let weak = Rc::downgrade(&browser);
        factory.connect_bind(move |_, object| {
            let item = object.downcast_ref::<gtk::ListItem>().expect("fila");
            if let Some(browser) = weak.upgrade() {
                browser.bind_row(item);
            }
        });
        factory.connect_unbind(|_, object| {
            object
                .downcast_ref::<gtk::ListItem>()
                .expect("fila")
                .set_child(None::<&gtk::Widget>);
        });
    }
    let weak = Rc::downgrade(&browser);
    selector.connect_selected_notify(move |selector| {
        if let Some(browser) = weak.upgrade() {
            browser.facet.set(match selector.selected() {
                1 => Facet::Genre,
                2 => Facet::Composer,
                _ => Facet::Artist,
            });
            browser.selected.borrow_mut().take();
            browser.invalidate();
            browser.refresh();
        }
    });
    let weak = Rc::downgrade(&browser);
    browser.selection.connect_selected_notify(move |selection| {
        if let Some(browser) = weak.upgrade()
            && !browser.rebuilding.get()
        {
            *browser.selected.borrow_mut() = {
                browser
                    .groups
                    .borrow()
                    .get(selection.selected() as usize)
                    .map(|g| g.key.clone())
            };
            browser.show_group();
            browser.detail_scroll.vadjustment().set_value(0.0);
        }
    });
    let weak = Rc::downgrade(&browser);
    *view.browser_refresh.borrow_mut() = Some(Rc::new(move || {
        let Some(browser) = weak.upgrade() else {
            return;
        };
        browser.invalidate();
        if browser.root.is_mapped() && !browser.queued.replace(true) {
            let weak = Rc::downgrade(&browser);
            glib::idle_add_local_once(move || {
                if let Some(browser) = weak.upgrade() {
                    browser.queued.set(false);
                    if browser.root.is_mapped() {
                        browser.refresh();
                    }
                }
            });
        }
    }));
    let stack_for_row = stack.clone();
    sidebar.add_artists_navigation(Rc::new(move || {
        stack_for_row.set_visible_child_name("artists")
    }));
    let page = browser.clone();
    stack.connect_visible_child_name_notify(move |stack| {
        if stack.visible_child_name().as_deref() == Some("artists") {
            page.refresh();
        }
    });
}

impl Browser {
    fn invalidate(&self) {
        self.dirty.set(true);
        self.generation.set(self.generation.get().wrapping_add(1));
    }

    fn refresh(self: &Rc<Self>) {
        if !self.dirty.replace(false) {
            return;
        }
        let profile = sustain_profiler::ProfileScope::start();
        let runtime = self.view.runtime.borrow();
        let query = normalize_query(&self.view.search_text.borrow());
        let tracks: Vec<_> = runtime
            .library_tracks()
            .iter()
            .filter(|track| runtime.search_matches(track.id, &query))
            .cloned()
            .collect();
        drop(runtime);
        sustain_profiler::profile_mark!(
            profile,
            "artists: snapshot ready ({} tracks)",
            tracks.len()
        );
        let facet = self.facet.get();
        let generation = self.generation.get();
        let weak = Rc::downgrade(self);
        // Sustain300e: normalización y agrupación fuera del hilo de GTK, sin sondeo.
        glib::MainContext::default().spawn_local(async move {
            let result = gio::spawn_blocking(move || {
                let profile = sustain_profiler::ProfileScope::start();
                let grouped = groups(tracks.into_iter(), facet);
                sustain_profiler::profile_mark!(
                    profile,
                    "artists: grouped ({} groups)",
                    grouped.len()
                );
                grouped
            })
            .await;
            let Some(browser) = weak.upgrade() else {
                return;
            };
            if browser.generation.get() != generation {
                return;
            }
            match result {
                Ok(groups) => browser.apply_groups(groups),
                Err(_) => browser.dirty.set(true),
            }
        });
    }

    fn apply_groups(self: &Rc<Self>, groups: Vec<Group>) {
        let profile = sustain_profiler::ProfileScope::start();
        self.rebuilding.set(true);
        let selected = self.selected.borrow().clone();
        let index = groups
            .iter()
            .position(|g| Some(&g.key) == selected.as_ref())
            .unwrap_or(0);
        *self.selected.borrow_mut() = groups.get(index).map(|g| g.key.clone());
        let genre = matches!(self.facet.get(), Facet::Genre);
        // Sustain300e: el modo oculto no debe construir filas ni solicitar carátulas.
        if genre {
            self.list.set_model(None::<&gtk::SelectionModel>);
        } else {
            self.genre_grid.set_model(None::<&gtk::SelectionModel>);
        }
        self.facet_views
            .set_visible_child_name(if genre { "mosaic" } else { "list" });
        self.columns.set_position(if genre {
            300
        } else {
            self.artist_list_width.get().max(ARTIST_LIST_MIN_WIDTH)
        });
        let labels: Vec<_> = groups.iter().map(|g| g.label.clone()).collect();
        *self.groups.borrow_mut() = groups;
        self.model.splice(
            0,
            self.model.n_items(),
            &labels.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        if genre {
            self.genre_grid.set_model(Some(&self.selection));
        } else {
            self.list.set_model(Some(&self.selection));
        }
        self.selection.set_selected(index as u32);
        self.rebuilding.set(false);
        self.show_group();
        sustain_profiler::profile_mark!(profile, "artists: model and detail ready");
    }

    fn bind_row(&self, item: &gtk::ListItem) {
        #[cfg(test)]
        BUILT_ROWS.with(|count| count.set(count.get() + 1));
        let groups = self.groups.borrow();
        let Some(group) = groups.get(item.position() as usize) else {
            return;
        };
        let genre = matches!(self.facet.get(), Facet::Genre);
        let row = gtk::Box::new(
            if genre {
                gtk::Orientation::Vertical
            } else {
                gtk::Orientation::Horizontal
            },
            8,
        );
        row.set_size_request(-1, 60);
        row.add_css_class("artist-facet-row");
        // Sustain300e: permite arrastrar un artista/género/compositor al iPod o a una lista.
        let track_ids: Vec<TrackId> = group.tracks.iter().map(|t| t.id).collect();
        if !track_ids.is_empty() {
            let drag_source = gtk::DragSource::new();
            drag_source.set_actions(gtk::gdk::DragAction::COPY);
            drag_source.connect_prepare(move |_source, _x, _y| {
                let payload = crate::sidebar::tracks_drag_payload(&track_ids);
                Some(gtk::gdk::ContentProvider::for_value(&payload.to_value()))
            });
            row.add_controller(drag_source);
        }
        let runtime = self.view.runtime.borrow();
        let albums = group_albums(
            &group.tracks,
            runtime.settings().library_path(),
            runtime.settings().library.honor_sort_tags,
        );
        drop(runtime);
        // Sustain300e: mosaico acotado a cuatro álbumes; solo se carga en filas visibles.
        if matches!(self.facet.get(), Facet::Genre) {
            let mosaic = gtk::Grid::new();
            mosaic.add_css_class("genre-mosaic");
            mosaic.set_size_request(112, 112);
            mosaic.set_halign(gtk::Align::Center);
            for index in 0..4 {
                let cover = self.thumbnail(albums.get(index), 56);
                mosaic.attach(&cover, (index % 2) as i32, (index / 2) as i32, 1, 1);
            }
            row.append(&mosaic);
        } else {
            row.append(&self.thumbnail(albums.first(), 48));
        }
        let labels = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let title = label(&group.label);
        labels.append(&title);
        let count = label(&album_count_text(albums.len()));
        count.add_css_class("dim-label");
        labels.append(&count);
        row.append(&labels);
        item.set_child(Some(&row));
    }

    fn thumbnail(&self, album: Option<&AlbumViewModel>, size: i32) -> gtk::Overlay {
        let cover = build_cover_widget(size, "album-cover");
        if let Some(source) = album.and_then(|album| album.artwork_source.clone()) {
            let weak = cover.downgrade();
            self.view.artwork_loader.request_thumbnail(
                source,
                Box::new(move |decoded| {
                    if let Some(cover) = weak.upgrade() {
                        apply_cover_texture(&cover, decoded.tile_texture, size);
                    }
                }),
            );
        }
        cover
    }

    fn play_shown_group(&self, shuffle: bool) {
        let ordered_track_ids = self.shown_track_ids.borrow().clone();
        if ordered_track_ids.is_empty() {
            return;
        }
        crate::list_playback::play_list(
            &self.view.command_controller,
            PlaybackQueueRequest {
                source: PlaybackQueueSource::Album,
                ordered_track_ids,
            },
            shuffle,
            &self.view.playback_changed,
        );
    }

    fn bind_album_cover(
        self: &Rc<Self>,
        block: &gtk::Box,
        album: &AlbumViewModel,
        size: i32,
        generation: u64,
    ) -> gtk::Overlay {
        let cover = build_cover_widget(size, "album-cover");
        let Some(source) = album.artwork_source.clone() else {
            return cover;
        };
        if let Some(decoded) = self.view.artwork_loader.cached(&source) {
            apply_cover_texture(&cover, decoded.tile_texture, size);
            if let Some(palette) = decoded.palette {
                block.add_css_class(&self.palettes.acquire(palette));
            }
            return cover;
        }
        let weak_browser = Rc::downgrade(self);
        let weak_cover = cover.downgrade();
        let weak_block = block.downgrade();
        self.view.artwork_loader.request(
            source,
            Box::new(move |decoded| {
                let Some(browser) = weak_browser.upgrade() else {
                    return;
                };
                if browser.detail_generation.get() != generation {
                    return;
                }
                if let Some(cover) = weak_cover.upgrade() {
                    apply_cover_texture(&cover, decoded.tile_texture, size);
                }
                if let (Some(block), Some(palette)) = (weak_block.upgrade(), decoded.palette) {
                    block.add_css_class(&browser.palettes.acquire(palette));
                }
            }),
        );
        cover
    }

    fn show_group(self: &Rc<Self>) {
        let generation = self.detail_generation.get().wrapping_add(1);
        self.detail_generation.set(generation);
        self.palettes.clear();
        while let Some(child) = self.detail.first_child() {
            self.detail.remove(&child);
        }
        let groups = self.groups.borrow();
        let selected = self.selected.borrow();
        let Some(group) = groups.iter().find(|g| Some(&g.key) == selected.as_ref()) else {
            self.header_title.set_text("");
            self.header_subtitle.set_text("");
            self.play_button.set_sensitive(false);
            self.shuffle_button.set_sensitive(false);
            self.shown_track_ids.borrow_mut().clear();
            self.detail.append(&label(&gettext("No results")));
            return;
        };
        let runtime = self.view.runtime.borrow();
        let albums = group_albums(
            &group.tracks,
            runtime.settings().library_path(),
            runtime.settings().library.honor_sort_tags,
        );
        drop(runtime);
        let summary = TrackSummary::of_tracks(&group.tracks);
        self.header_title.set_text(&group.label);
        self.header_subtitle
            .set_text(&group_summary_text(albums.len(), summary));
        let ordered_ids: Vec<TrackId> = albums
            .iter()
            .flat_map(|album| album.tracks.iter().map(|track| track.id))
            .collect();
        let has_tracks = !ordered_ids.is_empty();
        self.play_button.set_sensitive(has_tracks);
        self.shuffle_button.set_sensitive(has_tracks);
        *self.shown_track_ids.borrow_mut() = ordered_ids;
        for album in albums {
            let block = gtk::Box::new(gtk::Orientation::Horizontal, 16);
            block.add_css_class("artist-album-block");
            let artwork = gtk::Box::new(gtk::Orientation::Vertical, 6);
            artwork.set_valign(gtk::Align::Start);
            artwork.append(&self.bind_album_cover(
                &block,
                &album,
                ARTIST_ALBUM_COVER_SIZE,
                generation,
            ));
            let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
            body.set_hexpand(true);
            let title = label(&album.title);
            title.add_css_class("heading");
            title.add_css_class("album-detail-palette-primary");
            let header = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            header.add_css_class("artist-album-header");
            header.append(&title);
            if let Some(year) = album.year {
                let year = gtk::Label::new(Some(&year.to_string()));
                year.add_css_class("dim-label");
                year.add_css_class("album-detail-palette-secondary");
                header.append(&year);
            }
            body.append(&header);
            if !matches!(self.facet.get(), Facet::Artist) {
                let artist = label(&album.artist);
                artist.add_css_class("dim-label");
                artist.add_css_class("album-detail-palette-secondary");
                body.append(&artist);
            }
            if let Some(track) = album.tracks.first() {
                artwork.append(&crate::album_rating::album_rating_widget(
                    &self.view.runtime,
                    &self.view.command_controller,
                    track.id,
                ));
            }
            block.append(&artwork);
            let tracks = AlbumTrackListView::new(
                &album.tracks,
                album.tracks.iter().map(|t| t.id).collect(),
                self.view.context_menu.clone(),
                self.view.command_controller.clone(),
                self.view.playback_changed.clone(),
                self.view.locate_missing_track.clone(),
                self.view.playing_track_id.get(),
            );
            body.append(&tracks.widget());
            block.append(&body);
            self.detail.append(&block);
        }
    }
}

/// Sustain300e: cabecera opaca fija del artista/género/compositor con Reproducir y Aleatorio (portado de 24ab5c6a).
fn build_group_header() -> (gtk::Box, gtk::Label, gtk::Label, gtk::Button, gtk::Button) {
    let header = gtk::Box::new(gtk::Orientation::Vertical, 2);
    header.add_css_class("playlists-header");
    header.add_css_class("artist-header");
    let title_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let title = gtk::Label::new(None);
    title.add_css_class("playlists-header-title");
    title.add_css_class("artist-group-heading");
    title.set_xalign(0.0);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    title_row.append(&title);
    let play_button = header_icon_button(
        "media-playback-start-symbolic",
        &sustain_i18n::pgettext("playback control", "Play"),
    );
    play_button.set_sensitive(false);
    title_row.append(&play_button);
    let shuffle_button = header_icon_button(
        "media-playlist-shuffle-symbolic",
        &sustain_i18n::pgettext("playback control", "Shuffle"),
    );
    shuffle_button.set_sensitive(false);
    title_row.append(&shuffle_button);
    header.append(&title_row);
    let subtitle = gtk::Label::new(None);
    subtitle.add_css_class("playlists-header-subtitle");
    subtitle.set_xalign(0.0);
    subtitle.set_ellipsize(gtk::pango::EllipsizeMode::End);
    header.append(&subtitle);
    (header, title, subtitle, play_button, shuffle_button)
}

fn group_summary_text(album_count: usize, summary: TrackSummary) -> String {
    let mut parts = vec![
        album_count_text(album_count),
        songs_text(summary.track_count),
    ];
    if summary.duration_seconds > 0 {
        let duration = duration_text(summary.duration_seconds);
        parts.push(duration);
    }
    sustain_i18n::phrase_list(&parts)
}

// Sustain300e: el recuento describe álbumes, no canciones, también en la lista lateral.
fn album_count_text(count: usize) -> String {
    if count == 1 {
        gettext("1 album")
    } else {
        sustain_i18n::tr_format!(gettext("{count} albums"), count = count)
    }
}

fn label(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_width_chars(1);
    label
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn page_navigation_selector_and_search_use_the_library() {
        exercise_browser(2);
    }

    #[test]
    fn opening_2000_artists_builds_at_most_256_rows() {
        exercise_browser(2000);
    }

    fn wait_for_items(selection: &gtk::SingleSelection, expected: u32) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while selection.n_items() != expected && std::time::Instant::now() < deadline {
            glib::MainContext::default().iteration(false);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(selection.n_items(), expected);
    }

    fn exercise_browser(count: i64) {
        crate::test_support::with_gtk(move || {
            use crate::{
                command_controller::UiCommandController,
                track_context::{TrackContextActionSet, TrackContextInvocationState},
            };
            let runtime = crate::test_support::runtime_with_tracks(
                (1..=count)
                    .map(|id| track(id, &format!("Artista {id:04}"), None, "Album"))
                    .collect(),
            );
            let window = gtk::Window::new();
            let context = TrackRowContextMenu::new(
                TrackContextActionSet::new(Vec::new()),
                window.clone(),
                TrackContextInvocationState::default(),
            );
            let cache =
                std::env::temp_dir().join(format!("sustain-artists-test-{}", std::process::id()));
            let loader = ArtworkLoader::new(
                runtime
                    .borrow()
                    .metadata_service()
                    .expect("servicio de prueba"),
                cache.clone(),
            );
            let view = AlbumsView::new(
                runtime.clone(),
                Rc::new(UiCommandController::new(runtime.clone())),
                Rc::new(|| {}),
                context,
                Rc::new(|_, _| {}),
                loader,
            );
            let songs = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let stack = ContentStack::with_songs_view(&songs);
            let sidebar = PlaylistSidebar::new(runtime, false);
            BUILT_ROWS.with(|count| count.set(0));
            install(&stack, &sidebar, &view);
            stack.set_visible_child_name("artists");
            let root = stack
                .widget()
                .child_by_name("artists")
                .expect("vista de artistas");
            let selector = root
                .first_child()
                .expect("selector")
                .downcast::<gtk::DropDown>()
                .expect("selector de modos");
            let pane = selector
                .next_sibling()
                .expect("columnas")
                .downcast::<gtk::Paned>()
                .expect("columnas ajustables");
            fn find_list(widget: &gtk::Widget) -> Option<gtk::ListView> {
                if let Ok(list) = widget.clone().downcast::<gtk::ListView>() {
                    return Some(list);
                }
                let mut child = widget.first_child();
                while let Some(widget) = child {
                    if let Some(list) = find_list(&widget) {
                        return Some(list);
                    }
                    child = widget.next_sibling();
                }
                None
            }
            let list = find_list(&pane.start_child().expect("lista izquierda")).expect("grupos");
            let selection = list
                .model()
                .expect("modelo de artistas")
                .downcast::<gtk::SingleSelection>()
                .expect("seleccion de artistas");
            wait_for_items(&selection, count as u32);
            window.set_default_size(1100, 650);
            window.set_child(Some(stack.widget()));
            window.present();
            crate::test_support::wait_for_layout(&window, || {
                let built = BUILT_ROWS.with(Cell::get);
                (built > 0 && list.width() > 0 && list.height() > 0).then_some((
                    built,
                    list.width(),
                    list.height(),
                ))
            });
            let built = BUILT_ROWS.with(Cell::get);
            assert!(built > 0, "se construyeron filas visibles");
            assert!(
                built <= 256,
                "limite de 256 filas para 2000 artistas: {}",
                built
            );
            if count == 2000 {
                println!(
                    "test apertura sintetica: {} filas para 2000 artistas",
                    built
                );
                window.destroy();
                let _ = std::fs::remove_dir_all(cache);
                return;
            }
            // Sustain300e: volver a entrar reutiliza filas y selección.
            let cached_model = selection.model().expect("modelo cacheado");
            let changes = Rc::new(Cell::new(0));
            let observed = changes.clone();
            cached_model.connect_items_changed(move |_, _, _, _| observed.set(observed.get() + 1));
            selection.set_selected(1);
            stack.set_visible_child_name(crate::SONGS_VIEW);
            stack.set_visible_child_name("artists");
            assert_eq!(selection.selected(), 1);
            assert_eq!(
                changes.get(),
                0,
                "no se reconstruye la agrupación al volver"
            );
            window.set_child(Some(stack.widget()));
            assert!(root.measure(gtk::Orientation::Horizontal, 650).0 <= 1100);
            snapshot_modes(&window, &root, "artists");
            // Dos trabajos seguidos: el resultado antiguo no debe reemplazar al actual.
            selector.set_selected(2);
            selector.set_selected(0);
            wait_for_items(&selection, count as u32);
            selector.set_selected(1);
            wait_for_items(&selection, 1);
            let facets = pane
                .start_child()
                .expect("navegador")
                .downcast::<gtk::Stack>()
                .expect("modos");
            assert_eq!(facets.visible_child_name().as_deref(), Some("mosaic"));
            crate::test_support::wait_for_layout(&window, || {
                find_css(&root, "genre-mosaic")
                    .filter(|mosaic| mosaic.width() >= 112)
                    .map(|mosaic| (mosaic.width(), mosaic.height()))
            });
            let mosaic = find_css(&root, "genre-mosaic").expect("mosaico de genero");
            let mut cell = mosaic.first_child();
            let mut covers = 0;
            while let Some(cover) = cell {
                covers += 1;
                cell = cover.next_sibling();
            }
            snapshot_modes(&window, &root, "genres");
            assert_eq!(covers, 4, "cuatro caratulas, incluso con albumes ausentes");
            assert!(root.measure(gtk::Orientation::Horizontal, 650).0 <= 1100);

            selector.set_selected(2);
            wait_for_items(&selection, 1);
            stack.set_visible_child_name(crate::SONGS_VIEW);
            view.set_search_text("inexistente".into());
            stack.set_visible_child_name("artists");
            wait_for_items(&selection, 0);
            window.destroy();
            let _ = std::fs::remove_dir_all(cache);
        });
    }

    // Sustain300e: capturas reproducibles de ambos temas, solo con datos sintéticos.
    fn snapshot_modes(window: &gtk::Window, root: &gtk::Widget, mode: &str) {
        let settings = gtk::Settings::default().expect("ajustes GTK");
        let original = settings.is_gtk_application_prefer_dark_theme();
        for dark in [false, true] {
            settings.set_gtk_application_prefer_dark_theme(dark);
            crate::test_support::wait_for_layout(window, || Some((root.width(), root.height())));
            let paintable = gtk::WidgetPaintable::new(Some(root));
            let snapshot = gtk::Snapshot::new();
            paintable.snapshot(&snapshot, f64::from(root.width()), f64::from(root.height()));
            let node = snapshot.to_node().expect("vista renderizada");
            let texture = window
                .renderer()
                .expect("renderizador")
                .render_texture(&node, None);
            let theme = if dark { "dark" } else { "light" };
            texture
                .save_to_png(std::env::temp_dir().join(format!("sustain-{mode}-{theme}.png")))
                .expect("captura");
        }
        settings.set_gtk_application_prefer_dark_theme(original);
    }

    fn find_css(widget: &gtk::Widget, class: &str) -> Option<gtk::Widget> {
        if widget.has_css_class(class) {
            return Some(widget.clone());
        }
        let mut child = widget.first_child();
        while let Some(widget) = child {
            if let Some(found) = find_css(&widget, class) {
                return Some(found);
            }
            child = widget.next_sibling();
        }
        None
    }

    fn track(id: i64, artist: &str, album_artist: Option<&str>, album: &str) -> Track {
        use sustain_app_runtime::{PlayStatistics, Rating, TrackLocation, TrackRelativePath};
        Track {
            id: TrackId::new(id).expect("id de prueba"),
            location: TrackLocation::available(
                TrackRelativePath::new(format!("{id}.flac")).expect("ruta de prueba"),
            ),
            metadata: TrackMetadata {
                artist: Some(artist.into()),
                album_artist: album_artist.map(str::to_owned),
                album: Some(album.into()),
                year: Some(1985),
                title: Some(format!("Cancion de prueba {id}")),
                ..Default::default()
            },
            rating: Rating::unrated(),
            statistics: PlayStatistics::default(),
            file_size_bytes: None,
            has_embedded_artwork: None,
            checked: true,
            file_modified_at: None,
        }
    }

    #[test]
    fn profile_grouping_4919_tracks_and_1500_artists() {
        let tracks: Vec<_> = (1..=4919)
            .map(|id| track(id, &format!("Artista {}", id % 1500), None, "Album"))
            .collect();
        let start = std::time::Instant::now();
        let grouped = groups(tracks.into_iter(), Facet::Artist);
        let grouping = start.elapsed();
        let start = std::time::Instant::now();
        let albums: usize = grouped
            .iter()
            .map(|group| group_albums(&group.tracks, None, true).len())
            .sum();
        println!(
            "4919 pistas: agrupar {:?}; albumes de 1500 artistas {:?}",
            grouping,
            start.elapsed()
        );
        assert_eq!(grouped.len(), 1500);
        assert_eq!(albums, 1500);
    }

    #[test]
    fn grouping_combines_accents_case_and_album_artist_across_albums() {
        let tracks = vec![
            track(1, "Invitado", Some("\u{00c1}RBOL"), "Uno"),
            track(2, "arbol", None, "Dos"),
            track(3, "Otro", None, "Tres"),
        ];
        let grouped = groups(tracks.into_iter(), Facet::Artist);
        assert_eq!(grouped.len(), 2);
        assert_eq!(
            grouped[0].tracks.iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![
                TrackId::new(1).expect("id de prueba"),
                TrackId::new(2).expect("id de prueba")
            ]
        );
        assert_eq!(group_albums(&grouped[0].tracks, None, true).len(), 2);
    }

    #[test]
    fn missing_genres_and_composers_form_one_unknown_group() {
        for facet in [Facet::Genre, Facet::Composer] {
            let grouped = groups(
                vec![track(1, "Uno", None, "A"), track(2, "Dos", None, "B")].into_iter(),
                facet,
            );
            assert_eq!(grouped.len(), 1);
            assert_eq!(grouped[0].tracks.len(), 2);
            assert_eq!(
                grouped.last().expect("grupo desconocido").label,
                gettext("Unknown")
            );
        }
    }

    #[test]
    fn facets_prefer_album_artist_and_fall_back_on_empty_tags() {
        let mut metadata = TrackMetadata {
            artist: Some("Solo".into()),
            album_artist: Some(" Banda ".into()),
            genre: Some("Rock".into()),
            composer: Some("Autor".into()),
            ..Default::default()
        };
        assert_eq!(facet_text(&metadata, Facet::Artist), "Banda");
        assert_eq!(facet_text(&metadata, Facet::Genre), "Rock");
        assert_eq!(facet_text(&metadata, Facet::Composer), "Autor");
        metadata.album_artist = Some("  ".into());
        assert_eq!(facet_text(&metadata, Facet::Artist), "Solo");
        metadata.artist = None;
        assert_eq!(facet_text(&metadata, Facet::Artist), "");
        assert_eq!(normalize_query("\u{00c1}RBOL"), normalize_query("arbol"));
    }
}
