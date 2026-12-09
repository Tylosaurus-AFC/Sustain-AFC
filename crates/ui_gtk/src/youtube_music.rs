// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Sustain300e: vista Biblioteca → YouTube Music (streaming de solo audio y
//! descarga a la carpeta de entrada de canciones nuevas, sin trabajo en reposo).

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    thread,
    time::Duration,
};

use gtk::{gdk, glib, pango, prelude::*};
use sustain_app_runtime::{
    YoutubeMusicEntry, YoutubeMusicError, YoutubeMusicSearchKind,
    incoming::incoming_dir,
    youtube_music::{
        download_youtube_music_to_incoming, fetch_thumbnail_bytes, resolve_youtube_music_entry,
        search_youtube_music,
    },
};
use sustain_i18n::{gettext, tr_format};

use crate::{
    PlaybackChangedCallback, SharedRuntime, content_stack::ContentStack, sidebar::PlaylistSidebar,
};

const THUMBNAIL_SIZE: i32 = 48;

pub(crate) fn install(
    stack: &ContentStack,
    sidebar: &PlaylistSidebar,
    runtime: SharedRuntime,
    changed: PlaybackChangedCallback,
) {
    let page = YoutubeMusicPage::new(runtime, changed);
    stack.widget().add_named(&page.root, Some("youtube-music"));
    // Sustain300e: mantener vivo `Rc<YoutubeMusicPage>` en el callback de navegación
    // para que las señales internas (que usan `Weak`) no queden huérfanas al salir de `install`.
    sidebar.add_youtube_music_navigation(Rc::new({
        let stack = stack.clone();
        let page = Rc::clone(&page);
        move || {
            stack.set_visible_child_name("youtube-music");
            page.search_entry.grab_focus();
        }
    }));
}

struct YoutubeMusicPage {
    root: gtk::Box,
    search_entry: gtk::SearchEntry,
    search_button: gtk::Button,
    spinner: gtk::Spinner,
    kind: Cell<YoutubeMusicSearchKind>,
    status_label: gtk::Label,
    results_box: gtk::ListBox,
    empty_label: gtk::Label,
    search_generation: Cell<u64>,
    thumbnails: RefCell<HashMap<String, gtk::Picture>>,
    runtime: SharedRuntime,
    changed: PlaybackChangedCallback,
}

impl YoutubeMusicPage {
    fn new(runtime: SharedRuntime, changed: PlaybackChangedCallback) -> Rc<Self> {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.add_css_class("youtube-music-page");
        root.set_hexpand(true);
        root.set_vexpand(true);
        root.set_margin_top(14);
        root.set_margin_bottom(14);
        root.set_margin_start(18);
        root.set_margin_end(18);

        // Cabecera: título y barra de búsqueda
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        header.set_valign(gtk::Align::Center);

        let title = gtk::Label::new(Some(&gettext("YouTube Music")));
        title.add_css_class("title-2");
        title.set_xalign(0.0);
        header.append(&title);

        let search_entry = gtk::SearchEntry::new();
        search_entry.set_hexpand(true);
        search_entry.set_placeholder_text(Some(&gettext(
            "Search songs, albums, artists, or paste a YouTube Music link",
        )));
        header.append(&search_entry);

        let search_button = gtk::Button::with_label(&gettext("Search"));
        search_button.add_css_class("suggested-action");
        header.append(&search_button);

        root.append(&header);

        // Filtros de búsqueda (Canciones / Álbumes / Artistas) + estado
        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        controls.set_valign(gtk::Align::Center);

        let filter_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        filter_box.add_css_class("linked");

        let songs_btn = gtk::ToggleButton::with_label(&gettext("Songs"));
        songs_btn.set_active(true);
        let albums_btn = gtk::ToggleButton::with_label(&gettext("Albums"));
        albums_btn.set_group(Some(&songs_btn));
        let artists_btn = gtk::ToggleButton::with_label(&gettext("Artists"));
        artists_btn.set_group(Some(&songs_btn));

        filter_box.append(&songs_btn);
        filter_box.append(&albums_btn);
        filter_box.append(&artists_btn);
        controls.append(&filter_box);

        let spinner = gtk::Spinner::new();
        spinner.set_visible(false);
        controls.append(&spinner);

        let status_label = gtk::Label::new(Some(&gettext(
            "Public YouTube Music catalog — audio-only streaming, no account required.",
        )));
        status_label.add_css_class("dim-label");
        status_label.set_hexpand(true);
        status_label.set_xalign(0.0);
        status_label.set_ellipsize(pango::EllipsizeMode::End);
        controls.append(&status_label);

        root.append(&controls);

        // Lista de resultados
        let scrolled = gtk::ScrolledWindow::new();
        scrolled.add_css_class(crate::STATUS_BAR_INSET);
        scrolled.set_hexpand(true);
        scrolled.set_vexpand(true);
        scrolled.set_hscrollbar_policy(gtk::PolicyType::Never);

        let results_box = gtk::ListBox::new();
        results_box.add_css_class("youtube-music-results");
        results_box.set_selection_mode(gtk::SelectionMode::None);

        let empty_label = gtk::Label::new(Some(&gettext(
            "Search above to stream audio or save tracks to your incoming folder.",
        )));
        empty_label.add_css_class("dim-label");
        empty_label.set_wrap(true);
        empty_label.set_margin_top(36);
        empty_label.set_margin_bottom(36);
        empty_label.set_margin_start(16);
        empty_label.set_margin_end(16);
        results_box.set_placeholder(Some(&empty_label));

        scrolled.set_child(Some(&results_box));
        root.append(&scrolled);

        let page = Rc::new(Self {
            root,
            search_entry: search_entry.clone(),
            search_button: search_button.clone(),
            spinner,
            kind: Cell::new(YoutubeMusicSearchKind::Songs),
            status_label,
            results_box,
            empty_label,
            search_generation: Cell::new(0),
            thumbnails: RefCell::new(HashMap::new()),
            runtime,
            changed,
        });

        songs_btn.connect_toggled({
            let page = Rc::downgrade(&page);
            move |btn| {
                if btn.is_active()
                    && let Some(page) = page.upgrade()
                {
                    page.switch_search_kind(YoutubeMusicSearchKind::Songs);
                }
            }
        });
        albums_btn.connect_toggled({
            let page = Rc::downgrade(&page);
            move |btn| {
                if btn.is_active()
                    && let Some(page) = page.upgrade()
                {
                    page.switch_search_kind(YoutubeMusicSearchKind::Albums);
                }
            }
        });
        artists_btn.connect_toggled({
            let page = Rc::downgrade(&page);
            move |btn| {
                if btn.is_active()
                    && let Some(page) = page.upgrade()
                {
                    page.switch_search_kind(YoutubeMusicSearchKind::Artists);
                }
            }
        });

        search_entry.connect_activate({
            let page = Rc::downgrade(&page);
            move |_| {
                if let Some(page) = page.upgrade() {
                    page.trigger_search();
                }
            }
        });
        search_button.connect_clicked({
            let page = Rc::downgrade(&page);
            move |_| {
                if let Some(page) = page.upgrade() {
                    page.trigger_search();
                }
            }
        });

        page
    }

    fn switch_search_kind(self: &Rc<Self>, kind: YoutubeMusicSearchKind) {
        let changed = self.kind.replace(kind) != kind;
        if changed && !self.search_entry.text().trim().is_empty() {
            self.trigger_search();
        }
    }

    fn trigger_search(self: &Rc<Self>) {
        let query = self.search_entry.text().to_string();
        if query.trim().is_empty() {
            self.set_status_info(&gettext("Enter a song, album, artist, or link to search."));
            return;
        }
        let kind = self.kind.get();
        let generation = self.search_generation.get().wrapping_add(1);
        self.search_generation.set(generation);
        self.search_button.set_sensitive(false);
        self.spinner.set_visible(true);
        self.spinner.start();
        let searching = gettext("Searching…");
        self.set_status_info(&searching);
        self.empty_label.remove_css_class("error");
        self.empty_label.add_css_class("dim-label");
        self.empty_label.set_text(&searching);

        let (sender, receiver) =
            async_channel::bounded::<Result<Vec<YoutubeMusicEntry>, YoutubeMusicError>>(1);
        thread::spawn(move || {
            let result = search_youtube_music(&query, kind);
            let _ = sender.send_blocking(result);
        });

        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Ok(result) = receiver.recv().await else {
                return;
            };
            let Some(page) = weak.upgrade() else {
                return;
            };
            if page.search_generation.get() != generation {
                return;
            }
            page.spinner.stop();
            page.spinner.set_visible(false);
            page.search_button.set_sensitive(true);
            match result {
                Ok(entries) => page.populate_results(entries, generation),
                Err(error) => {
                    let message = error_message(&error);
                    page.set_status_error(&message);
                    page.clear_results();
                    page.empty_label.remove_css_class("dim-label");
                    page.empty_label.add_css_class("error");
                    page.empty_label.set_text(&message);
                }
            }
        });
    }

    fn set_status_info(&self, message: &str) {
        self.status_label.remove_css_class("error");
        self.status_label.add_css_class("dim-label");
        self.status_label.set_text(message);
    }

    fn set_status_error(&self, message: &str) {
        self.status_label.remove_css_class("dim-label");
        self.status_label.add_css_class("error");
        self.status_label.set_text(message);
    }

    fn clear_results(&self) {
        while let Some(child) = self.results_box.first_child() {
            self.results_box.remove(&child);
        }
        self.thumbnails.borrow_mut().clear();
    }

    fn populate_results(self: &Rc<Self>, entries: Vec<YoutubeMusicEntry>, generation: u64) {
        self.clear_results();

        if entries.is_empty() {
            self.empty_label.remove_css_class("error");
            self.empty_label.add_css_class("dim-label");
            self.empty_label.set_text(&gettext("No results found."));
            self.set_status_info(&gettext("No results found."));
            return;
        }

        let count = entries.len();
        self.set_status_info(&tr_format!(gettext("{count} results"), count = count));

        let mut thumb_requests = Vec::new();
        for entry in entries {
            if let Some(url) = entry.thumbnail_url.clone() {
                thumb_requests.push((entry.video_id.clone(), url));
            }
            let row = self.build_result_row(entry);
            self.results_box.append(&row);
        }

        if !thumb_requests.is_empty() {
            self.load_thumbnails(thumb_requests, generation);
        }
    }

    fn load_thumbnails(self: &Rc<Self>, requests: Vec<(String, String)>, generation: u64) {
        let (sender, receiver) = async_channel::bounded::<(String, Vec<u8>)>(16);
        thread::spawn(move || {
            for (video_id, url) in requests {
                if let Some(bytes) = fetch_thumbnail_bytes(&url)
                    && sender.send_blocking((video_id, bytes)).is_err()
                {
                    break;
                }
            }
        });

        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok((video_id, bytes)) = receiver.recv().await {
                let Some(page) = weak.upgrade() else {
                    return;
                };
                if page.search_generation.get() != generation {
                    return;
                }
                if let Some(picture) = page.thumbnails.borrow().get(&video_id)
                    && let Ok(texture) = gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes))
                {
                    picture.set_paintable(Some(&texture));
                }
            }
        });
    }

    fn build_result_row(self: &Rc<Self>, entry: YoutubeMusicEntry) -> gtk::ListBoxRow {
        let row = gtk::ListBoxRow::new();
        row.set_activatable(false);
        row.add_css_class("youtube-music-row");

        let container = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        container.set_valign(gtk::Align::Center);
        container.set_margin_top(6);
        container.set_margin_bottom(6);
        container.set_margin_start(8);
        container.set_margin_end(8);

        // Carátula
        let thumb_frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
        thumb_frame.add_css_class("youtube-music-thumb");
        thumb_frame.set_size_request(THUMBNAIL_SIZE, THUMBNAIL_SIZE);
        thumb_frame.set_overflow(gtk::Overflow::Hidden);

        let picture = gtk::Picture::new();
        picture.set_size_request(THUMBNAIL_SIZE, THUMBNAIL_SIZE);
        picture.set_content_fit(gtk::ContentFit::Cover);
        picture.set_can_shrink(true);
        thumb_frame.append(&picture);
        container.append(&thumb_frame);

        self.thumbnails
            .borrow_mut()
            .insert(entry.video_id.clone(), picture);

        // Metadatos (título, artista / álbum)
        let text_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
        text_box.set_hexpand(true);
        text_box.set_valign(gtk::Align::Center);

        let title_label = gtk::Label::new(Some(&entry.title));
        title_label.set_xalign(0.0);
        title_label.set_ellipsize(pango::EllipsizeMode::End);
        title_label.add_css_class("youtube-music-title");
        text_box.append(&title_label);

        let subtitle = format_subtitle(&entry);
        if !subtitle.is_empty() {
            let sub_label = gtk::Label::new(Some(&subtitle));
            sub_label.set_xalign(0.0);
            sub_label.set_ellipsize(pango::EllipsizeMode::End);
            sub_label.add_css_class("dim-label");
            text_box.append(&sub_label);
        }
        container.append(&text_box);

        // Sustain300e: álbumes y artistas son navegación, no pistas reproducibles.
        if entry.watch_url.contains("/browse/") {
            let open = gtk::Button::with_label(&gettext("Show"));
            open.connect_clicked({
                let page = Rc::downgrade(self);
                move |_| {
                    if let Some(page) = page.upgrade() {
                        page.search_entry.set_text(&entry.watch_url);
                        page.trigger_search();
                    }
                }
            });
            container.append(&open);
            row.set_child(Some(&container));
            return row;
        }

        // Duración
        let duration_label = gtk::Label::new(Some(&format_duration(entry.duration)));
        duration_label.add_css_class("dim-label");
        duration_label.add_css_class("numeric");
        duration_label.set_width_chars(6);
        duration_label.set_xalign(1.0);
        container.append(&duration_label);

        // Botón Reproducir (streaming de solo audio)
        let play_btn = gtk::Button::from_icon_name("media-playback-start-symbolic");
        play_btn.set_tooltip_text(Some(&gettext("Play")));
        play_btn.add_css_class("flat");
        play_btn.connect_clicked({
            let page = Rc::downgrade(self);
            let entry = entry.clone();
            move |btn| {
                if let Some(page) = page.upgrade() {
                    page.start_stream(entry.clone(), false, btn.clone());
                }
            }
        });
        container.append(&play_btn);

        // Botón Agregar a la cola
        let queue_btn = gtk::Button::from_icon_name("list-add-symbolic");
        queue_btn.set_tooltip_text(Some(&gettext("Add to Queue")));
        queue_btn.add_css_class("flat");
        queue_btn.connect_clicked({
            let page = Rc::downgrade(self);
            let entry = entry.clone();
            move |btn| {
                if let Some(page) = page.upgrade() {
                    page.start_stream(entry.clone(), true, btn.clone());
                }
            }
        });
        container.append(&queue_btn);

        // Botón Agregar a la biblioteca (descarga a la carpeta de canciones nuevas)
        let add_btn = gtk::Button::with_label(&gettext("Add to Library"));
        add_btn.set_tooltip_text(Some(&gettext(
            "Download audio to the incoming new-songs folder",
        )));
        add_btn.connect_clicked({
            let page = Rc::downgrade(self);
            let entry = entry.clone();
            move |btn| {
                if let Some(page) = page.upgrade() {
                    page.download_to_incoming(entry.clone(), btn.clone());
                }
            }
        });
        container.append(&add_btn);

        row.set_child(Some(&container));
        row
    }

    fn start_stream(
        self: &Rc<Self>,
        entry: YoutubeMusicEntry,
        enqueue_only: bool,
        button: gtk::Button,
    ) {
        button.set_sensitive(false);
        self.status_label.set_text(&tr_format!(
            gettext("Loading audio stream for {title}…"),
            title = entry.title
        ));

        let entry_for_thread = entry.clone();
        let (sender, receiver) =
            async_channel::bounded::<Result<(YoutubeMusicEntry, String), YoutubeMusicError>>(1);
        thread::spawn(move || {
            let result = resolve_youtube_music_entry(entry_for_thread);
            let _ = sender.send_blocking(result);
        });

        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Ok(result) = receiver.recv().await else {
                return;
            };
            button.set_sensitive(true);
            let Some(page) = weak.upgrade() else {
                return;
            };
            match result {
                Ok((entry, stream_url)) => {
                    let title = entry.title.clone();
                    let play_result = if enqueue_only {
                        page.runtime
                            .borrow_mut()
                            .enqueue_youtube_music(entry, stream_url, false)
                    } else {
                        page.runtime
                            .borrow_mut()
                            .play_youtube_music(entry, stream_url)
                    };
                    match play_result {
                        Ok(_) => {
                            (page.changed)();
                            if enqueue_only {
                                page.status_label.set_text(&tr_format!(
                                    gettext("Added {title} to the queue."),
                                    title = title
                                ));
                            } else {
                                page.status_label.set_text(&tr_format!(
                                    gettext("Playing {title}"),
                                    title = title
                                ));
                            }
                        }
                        Err(_) => {
                            page.status_label
                                .set_text(&gettext("Could not start audio playback."));
                        }
                    }
                }
                Err(error) => {
                    page.status_label.set_text(&error_message(&error));
                }
            }
        });
    }

    fn download_to_incoming(self: &Rc<Self>, entry: YoutubeMusicEntry, button: gtk::Button) {
        button.set_sensitive(false);
        button.set_label(&gettext("Downloading…"));
        self.status_label.set_text(&tr_format!(
            gettext("Downloading {title} to the incoming folder…"),
            title = entry.title
        ));

        let target_dir = incoming_dir();
        let entry_for_thread = entry.clone();
        let (sender, receiver) =
            async_channel::bounded::<Result<std::path::PathBuf, YoutubeMusicError>>(1);
        thread::spawn(move || {
            let result = download_youtube_music_to_incoming(&entry_for_thread, &target_dir);
            let _ = sender.send_blocking(result);
        });

        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Ok(result) = receiver.recv().await else {
                return;
            };
            let Some(page) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(path) => {
                    button.set_label(&gettext("Saved to Incoming"));
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&entry.title);
                    page.status_label.set_text(&tr_format!(
                        gettext("Saved {name} to the incoming new-songs folder."),
                        name = name
                    ));
                }
                Err(error) => {
                    button.set_sensitive(true);
                    button.set_label(&gettext("Add to Library"));
                    page.status_label.set_text(&error_message(&error));
                }
            }
        });
    }
}

fn format_subtitle(entry: &YoutubeMusicEntry) -> String {
    let artist = entry.artist.trim();
    let album = entry.album.as_deref().map(str::trim).unwrap_or_default();
    match (artist.is_empty(), album.is_empty()) {
        (false, false) => format!("{artist} — {album}"),
        (false, true) => artist.to_owned(),
        (true, false) => album.to_owned(),
        (true, true) => String::new(),
    }
}

fn format_duration(duration: Option<Duration>) -> String {
    let Some(duration) = duration else {
        return "--:--".to_owned();
    };
    let total = duration.as_secs();
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

fn error_message(error: &YoutubeMusicError) -> String {
    match error {
        YoutubeMusicError::EmptyQuery => gettext("Enter a song, album, artist, or link to search."),
        YoutubeMusicError::YtDlpUnavailable => gettext("yt-dlp is not available on this system."),
        YoutubeMusicError::SearchFailed(detail) => {
            with_error_detail(gettext("YouTube Music search failed."), detail)
        }
        YoutubeMusicError::StreamResolutionFailed(detail) => {
            with_error_detail(gettext("Could not resolve audio stream URL."), detail)
        }
        YoutubeMusicError::DownloadFailed(detail) => {
            with_error_detail(gettext("Could not download audio track."), detail)
        }
        YoutubeMusicError::IncomingDirUnavailable(detail) => with_error_detail(
            gettext("The incoming new-songs folder is not available."),
            detail,
        ),
    }
}

fn with_error_detail(base: String, detail: &str) -> String {
    let first_line = detail
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    if first_line.is_empty() {
        return base;
    }
    let summary: String = first_line.chars().take(160).collect();
    format!("{base} {summary}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_duration_and_subtitle_cleanly() {
        assert_eq!(format_duration(None), "--:--");
        assert_eq!(format_duration(Some(Duration::from_secs(65))), "1:05");
        assert_eq!(format_duration(Some(Duration::from_secs(3661))), "1:01:01");

        let entry = YoutubeMusicEntry {
            video_id: "dQw4w9WgXcQ".to_owned(),
            title: "Track".to_owned(),
            artist: "Artist".to_owned(),
            album: Some("Album".to_owned()),
            duration: Some(Duration::from_secs(180)),
            thumbnail_url: None,
            watch_url: "https://music.youtube.com/watch?v=dQw4w9WgXcQ".to_owned(),
        };
        assert_eq!(format_subtitle(&entry), "Artist — Album");
    }
}
