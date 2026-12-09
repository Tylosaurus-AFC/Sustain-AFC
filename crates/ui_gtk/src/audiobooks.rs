// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: audiolibros al estilo iTunes 11: cuadrícula de portadas y detalle
//! con progreso, marcador, velocidad y capítulos.
use crate::{
    PlaybackChangedCallback, SharedRuntime, content_stack::ContentStack, sidebar::PlaylistSidebar,
};
use gtk::{glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap},
    rc::Rc,
    time::Duration,
};
use sustain_app_runtime::{ApplicationCommand, NotificationCategory, NotificationSeverity};
use sustain_domain::{
    PlayableId, PlaybackCommand, PlaybackQueueRequest, PlaybackQueueSource, PlaybackState, Track,
    TrackId,
};
use sustain_i18n::{gettext, tr_format};
use sustain_metadata::{LoftyMetadataService, MetadataService};

const RATES: [f64; 5] = [0.75, 1.0, 1.25, 1.5, 2.0];
const HUES: u32 = 72;
const LIST_COVER: i32 = 44;
const DETAIL_COVER: i32 = 180;

struct Book {
    author: String,
    title: String,
    tracks: Vec<Track>,
    total: Duration,
}

/// Portada: la del archivo o una generada con título y autor.
struct Cover {
    stack: gtk::Stack,
    picture: gtk::Picture,
}

impl Cover {
    fn new(size: i32, title: &str, author: &str, texture: Option<&gtk::gdk::Texture>) -> Self {
        install_hue_css();
        let stack = gtk::Stack::new();
        stack.set_size_request(size, size);
        stack.set_halign(gtk::Align::Center);
        stack.set_valign(gtk::Align::Start);
        stack.set_overflow(gtk::Overflow::Hidden);
        stack.add_css_class("audiobook-cover");
        let generated = gtk::Box::new(gtk::Orientation::Vertical, 4);
        generated.add_css_class(&format!("bookhue-{}", hue_index(title)));
        generated.set_size_request(size, size);
        let scale = if size > 150 {
            "title-3"
        } else {
            "caption-heading"
        };
        let heading = gtk::Label::new(Some(title));
        heading.add_css_class(scale);
        heading.add_css_class("audiobook-cover-text");
        heading.set_wrap(true);
        heading.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        heading.set_lines(4);
        heading.set_ellipsize(gtk::pango::EllipsizeMode::End);
        heading.set_justify(gtk::Justification::Center);
        heading.set_margin_top(10);
        heading.set_margin_start(8);
        heading.set_margin_end(8);
        heading.set_vexpand(true);
        heading.set_valign(gtk::Align::Center);
        let by = gtk::Label::new(Some(author));
        by.add_css_class("caption");
        by.add_css_class("audiobook-cover-text");
        by.set_ellipsize(gtk::pango::EllipsizeMode::End);
        by.set_margin_bottom(10);
        by.set_margin_start(8);
        by.set_margin_end(8);
        generated.append(&heading);
        generated.append(&by);
        stack.add_named(&generated, Some("generated"));
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Cover);
        picture.set_can_shrink(true);
        picture.set_size_request(size, size);
        stack.add_named(&picture, Some("image"));
        let cover = Self { stack, picture };
        if let Some(texture) = texture {
            cover.set_texture(texture);
        }
        cover
    }

    fn set_texture(&self, texture: &gtk::gdk::Texture) {
        self.picture.set_paintable(Some(texture));
        self.stack.set_visible_child_name("image");
    }
}

fn hue_index(title: &str) -> u32 {
    // FNV-1a: estable entre ejecuciones, a diferencia de `DefaultHasher` con semilla.
    let mut hash: u32 = 0x811c_9dc5;
    for byte in title.to_lowercase().bytes() {
        hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    }
    hash % HUES
}

fn install_hue_css() {
    thread_local!(static DONE: Cell<bool> = const { Cell::new(false) });
    if DONE.with(|done| done.replace(true)) {
        return;
    }
    let mut css = String::from(
        ".audiobook-cover { border-radius: 6px; box-shadow: 0 2px 8px alpha(black, 0.35); }\
         .audiobook-cover-text { color: white; text-shadow: 0 1px 2px alpha(black, 0.5); }",
    );
    for index in 0..HUES {
        css.push_str(&format!(
            ".bookhue-{index} {{ background-color: hsl({}, 45%, 34%); }}",
            index * 360 / HUES
        ));
    }
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&css);
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

#[derive(Default)]
struct State {
    textures: Vec<Option<gtk::gdk::Texture>>,
    /// Capítulos leídos por pista: (título, inicio dentro de la pista).
    chapters: HashMap<TrackId, Vec<(String, Duration)>>,
    selected: Option<usize>,
}

struct Ctx {
    runtime: SharedRuntime,
    changed: PlaybackChangedCallback,
    books: Vec<Book>,
    state: RefCell<State>,
    covers: Vec<Cover>,
    detail: gtk::Box,
    rate: Cell<f64>,
    signature: Cell<(usize, u64, bool)>,
}

struct Entry {
    track: TrackId,
    local_start: Duration,
    abs_start: Duration,
    title: String,
}

struct Progress {
    position: Duration,
    resume: TrackId,
    playing: bool,
    started: bool,
}

pub(crate) fn install(
    stack: &ContentStack,
    sidebar: &PlaylistSidebar,
    runtime: SharedRuntime,
    changed: PlaybackChangedCallback,
) {
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    holder.set_vexpand(true);
    holder.set_hexpand(true);
    stack.widget().add_named(&holder, Some("audiobooks"));
    sidebar.add_audiobooks_navigation(Rc::new({
        let stack = stack.clone();
        move || {
            stack.set_visible_child_name("audiobooks");
            while let Some(child) = holder.first_child() {
                holder.remove(&child);
            }
            let books = collect_books(&runtime);
            if books.is_empty() {
                let empty = gtk::Label::new(Some(&gettext(
                    "Import an M4B file or choose Audiobook in Get Info → Options.",
                )));
                empty.set_vexpand(true);
                empty.set_wrap(true);
                empty.add_css_class("dim-label");
                holder.append(&empty);
                return;
            }
            holder.append(&build_view(&runtime, &changed, books));
        }
    }));
}

fn collect_books(runtime: &SharedRuntime) -> Vec<Book> {
    let mut groups: BTreeMap<(String, String), Vec<Track>> = BTreeMap::new();
    let runtime = runtime.borrow();
    for track in runtime.library_tracks() {
        if !runtime.song_options(track.id).is_ok_and(|o| o.audiobook) {
            continue;
        }
        let author = track
            .metadata
            .album_artist
            .as_ref()
            .or(track.metadata.artist.as_ref())
            .cloned()
            .unwrap_or_default();
        let title = track
            .metadata
            .album
            .as_ref()
            .or(track.metadata.title.as_ref())
            .cloned()
            .unwrap_or_default();
        groups
            .entry((author, title))
            .or_default()
            .push(track.clone());
    }
    groups
        .into_iter()
        .map(|((author, title), mut tracks)| {
            tracks.sort_by_key(|t| {
                (
                    t.metadata.disc_number.unwrap_or(0),
                    t.metadata.track_number.unwrap_or(0),
                    t.id,
                )
            });
            let total = tracks
                .iter()
                .map(|t| t.metadata.duration.unwrap_or_default())
                .sum();
            Book {
                author,
                title,
                tracks,
                total,
            }
        })
        .collect()
}

fn build_view(
    runtime: &SharedRuntime,
    changed: &PlaybackChangedCallback,
    books: Vec<Book>,
) -> gtk::Widget {
    // Sustain300e: lista "Audiobooks" estilo iTunes (portada pequeña, título y autor).
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::Single);
    list.set_activate_on_single_click(true);
    list.add_css_class("navigation-sidebar");
    let mut covers = Vec::new();
    for book in &books {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        row.set_margin_top(4);
        row.set_margin_bottom(4);
        row.set_margin_start(8);
        row.set_margin_end(8);
        let cover = Cover::new(LIST_COVER, &book.title, &book.author, None);
        cover.stack.set_valign(gtk::Align::Center);
        row.append(&cover.stack);
        let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
        text.set_valign(gtk::Align::Center);
        let title = gtk::Label::new(Some(&book.title));
        title.set_xalign(0.0);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        title.add_css_class("heading");
        let author = gtk::Label::new(Some(&book.author));
        author.set_xalign(0.0);
        author.set_ellipsize(gtk::pango::EllipsizeMode::End);
        author.add_css_class("dim-label");
        author.add_css_class("caption");
        text.append(&title);
        text.append(&author);
        row.append(&text);
        row.set_tooltip_text(Some(&format!("{} — {}", book.title, book.author)));
        list.append(&row);
        covers.push(cover);
    }
    let list_scroll = gtk::ScrolledWindow::builder()
        .child(&list)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .min_content_width(180)
        .vexpand(true)
        .build();
    // Detalle (derecha): portada y datos a la izquierda, tabla de partes a la derecha.
    let detail = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    detail.set_margin_top(12);
    detail.set_margin_bottom(12);
    detail.set_margin_start(12);
    detail.set_margin_end(12);
    let paned = gtk::Paned::new(gtk::Orientation::Horizontal);
    paned.set_start_child(Some(&list_scroll));
    paned.set_end_child(Some(&detail));
    paned.set_resize_start_child(false);
    paned.set_shrink_start_child(false);
    paned.set_shrink_end_child(false);
    paned.set_position(200);
    paned.set_vexpand(true);

    let count = books.len();
    let ctx = Rc::new(Ctx {
        runtime: runtime.clone(),
        changed: changed.clone(),
        books,
        state: RefCell::new(State {
            textures: vec![None; count],
            ..State::default()
        }),
        covers,
        detail,
        rate: Cell::new(runtime.borrow().audiobook_rate()),
        signature: Cell::new((usize::MAX, 0, false)),
    });
    list.connect_row_activated({
        let ctx = ctx.clone();
        move |_, row| {
            if let Ok(index) = usize::try_from(row.index()) {
                select(&ctx, index);
            }
        }
    });
    if let Some(first) = list.row_at_index(0) {
        list.select_row(Some(&first));
    }
    select(&ctx, 0);
    spawn_loader(&ctx);
    // Refresca progreso y capítulo actual mientras se escucha.
    let weak = ctx.detail.downgrade();
    glib::timeout_add_local(Duration::from_secs(2), {
        let ctx = ctx.clone();
        move || {
            let Some(detail) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let selected = ctx.state.borrow().selected;
            if detail.is_mapped()
                && let Some(index) = selected
                && signature(&ctx, index) != ctx.signature.get()
            {
                render_detail(&ctx, index);
            }
            glib::ControlFlow::Continue
        }
    });
    paned.upcast()
}

fn select(ctx: &Rc<Ctx>, index: usize) {
    ctx.state.borrow_mut().selected = Some(index);
    render_detail(ctx, index);
}

/// Lectura diferida: ni ffprobe ni etiquetas bloquean GTK.
fn spawn_loader(ctx: &Rc<Ctx>) {
    let mut jobs = Vec::new();
    for (book_index, book) in ctx.books.iter().enumerate() {
        for (index, track) in book.tracks.iter().enumerate() {
            let Some(root) = ctx.runtime.borrow().settings().library.path.clone() else {
                continue;
            };
            jobs.push((
                book_index,
                track.id,
                root.join(track.location.path()),
                index == 0,
            ));
        }
    }
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for (book, id, path, first) in jobs {
            let cover = if first {
                LoftyMetadataService.read_artwork(&path).ok().flatten()
            } else {
                None
            };
            let result =
                sustain_app_runtime::audiobooks::read_audiobook_chapters(&path).map(|items| {
                    items
                        .into_iter()
                        .map(|chapter| (chapter.title, chapter.start))
                        .collect::<Vec<_>>()
                });
            if send.send((book, id, cover, result)).is_err() {
                break;
            }
        }
    });
    let weak = ctx.detail.downgrade();
    let ctx = ctx.clone();
    glib::timeout_add_local(Duration::from_millis(100), move || {
        if weak.upgrade().is_none() {
            return glib::ControlFlow::Break;
        }
        loop {
            match receive.try_recv() {
                Ok((book, id, cover, result)) => {
                    if let Some(bytes) = cover
                        && let Ok(texture) =
                            gtk::gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes))
                    {
                        ctx.covers[book].set_texture(&texture);
                        ctx.state.borrow_mut().textures[book] = Some(texture);
                    }
                    let items = result.unwrap_or_else(|_| {
                        error(&ctx.runtime, gettext("Could not read audiobook chapters."));
                        Vec::new()
                    });
                    ctx.state.borrow_mut().chapters.insert(id, items);
                    let selected = ctx.state.borrow().selected;
                    if selected == Some(book) {
                        render_detail(&ctx, book);
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return glib::ControlFlow::Break;
                }
            }
        }
    });
}

fn progress(runtime: &SharedRuntime, book: &Book) -> Progress {
    let runtime = runtime.borrow();
    let state = runtime.playback_state();
    let mut offset = Duration::ZERO;
    let mut bookmarked = None;
    for track in &book.tracks {
        let length = track.metadata.duration.unwrap_or_default();
        if let Some(PlayableId::Library(id)) = state.playable()
            && id == track.id
        {
            let (position, playing) = match state {
                PlaybackState::Playing { position, .. } => (position, true),
                PlaybackState::Paused { position, .. } => (position, false),
                _ => (Duration::ZERO, true),
            };
            return Progress {
                position: offset + position,
                resume: track.id,
                playing,
                started: true,
            };
        }
        let mark = runtime.song_options(track.id).map_or(0, |o| o.bookmark_ms);
        if mark > 0 {
            bookmarked = Some((track.id, offset + Duration::from_millis(u64::from(mark))));
        }
        offset += length;
    }
    match bookmarked {
        Some((resume, position)) => Progress {
            position,
            resume,
            playing: false,
            started: true,
        },
        None => Progress {
            position: Duration::ZERO,
            resume: book.tracks[0].id,
            playing: false,
            started: false,
        },
    }
}

fn entries(
    book: &Book,
    chapters: &HashMap<TrackId, Vec<(String, Duration)>>,
) -> (Vec<Entry>, bool) {
    let mut list = Vec::new();
    let mut loading = false;
    let mut offset = Duration::ZERO;
    for track in &book.tracks {
        match chapters.get(&track.id) {
            None => loading = true,
            Some(items) if !items.is_empty() => {
                for (index, (title, start)) in items.iter().enumerate() {
                    list.push(Entry {
                        track: track.id,
                        local_start: *start,
                        abs_start: offset + *start,
                        title: if title.is_empty() {
                            tr_format!(gettext("Chapter {number}"), number = index + 1)
                        } else {
                            title.clone()
                        },
                    });
                }
            }
            Some(_) => list.push(Entry {
                track: track.id,
                local_start: Duration::ZERO,
                abs_start: offset,
                title: track
                    .metadata
                    .title
                    .clone()
                    .unwrap_or_else(|| book.title.clone()),
            }),
        }
        offset += track.metadata.duration.unwrap_or_default();
    }
    (list, loading)
}

fn current_chapter(list: &[Entry], progress: &Progress) -> Option<usize> {
    if !progress.started {
        return None;
    }
    list.iter().rposition(|e| e.abs_start <= progress.position)
}

fn signature(ctx: &Ctx, index: usize) -> (usize, u64, bool) {
    let book = &ctx.books[index];
    let progress = progress(&ctx.runtime, book);
    let state = ctx.state.borrow();
    let (list, _) = entries(book, &state.chapters);
    (
        current_chapter(&list, &progress).unwrap_or(usize::MAX),
        progress.position.as_secs() / 30,
        progress.playing,
    )
}

fn format_left(remaining: Duration) -> String {
    let minutes = remaining.as_secs().div_ceil(60);
    let time = if minutes >= 60 {
        tr_format!(
            gettext("{hours} h {minutes} min"),
            hours = minutes / 60,
            minutes = minutes % 60
        )
    } else {
        tr_format!(gettext("{minutes} min"), minutes = minutes)
    };
    tr_format!(gettext("{time} left"), time = time)
}

fn column_label(text: &str, width: i32, xalign: f32) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(xalign);
    label.set_tooltip_text(Some(text));
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    if width > 0 {
        // Sustain300e: limita el ancho natural de las columnas secundarias.
        label.set_width_chars(1);
        label.set_max_width_chars(1);
        label.set_size_request(width, -1);
    } else {
        label.set_hexpand(true);
    }
    label
}

fn format_clock(duration: Duration) -> String {
    let seconds = duration.as_secs();
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

fn render_detail(ctx: &Rc<Ctx>, index: usize) {
    while let Some(child) = ctx.detail.first_child() {
        ctx.detail.remove(&child);
    }
    let book = &ctx.books[index];
    let progress = progress(&ctx.runtime, book);
    let (list, loading, texture) = {
        let state = ctx.state.borrow();
        let (list, loading) = entries(book, &state.chapters);
        (list, loading, state.textures[index].clone())
    };
    ctx.signature.set((
        current_chapter(&list, &progress).unwrap_or(usize::MAX),
        progress.position.as_secs() / 30,
        progress.playing,
    ));
    let ids: Rc<Vec<TrackId>> = Rc::new(book.tracks.iter().map(|t| t.id).collect());

    // Columna izquierda: portada grande, título, autor, estrellas, progreso y controles.
    let info = gtk::Box::new(gtk::Orientation::Vertical, 6);
    info.set_size_request(DETAIL_COVER + 8, -1);
    info.set_valign(gtk::Align::Start);
    let cover = Cover::new(DETAIL_COVER, &book.title, &book.author, texture.as_ref());
    info.append(&cover.stack);
    let title = gtk::Label::new(Some(&book.title));
    title.add_css_class("title-4");
    title.set_wrap(true);
    title.set_lines(3);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    title.set_justify(gtk::Justification::Center);
    title.set_margin_top(8);
    let author = gtk::Label::new(Some(&book.author));
    author.add_css_class("dim-label");
    author.set_ellipsize(gtk::pango::EllipsizeMode::End);
    info.append(&title);
    info.append(&author);
    let stars = sustain_domain::AlbumRating::calculated(book.tracks.iter().map(|t| t.rating));
    let stars_text: String = (0..5)
        .map(|n| {
            if n < stars.half_stars / 2 {
                '★'
            } else {
                '☆'
            }
        })
        .collect();
    let stars_label = gtk::Label::new(Some(&stars_text));
    stars_label.add_css_class("audiobook-stars");
    info.append(&stars_label);
    if book.total > Duration::ZERO {
        let bar = gtk::ProgressBar::new();
        bar.set_margin_top(6);
        bar.set_fraction((progress.position.as_secs_f64() / book.total.as_secs_f64()).min(1.0));
        let left = format_left(book.total.saturating_sub(progress.position));
        let percent = (progress.position.as_secs_f64() / book.total.as_secs_f64() * 100.0) as u32;
        let text = gtk::Label::new(Some(&format!("{percent}% · {left}")));
        text.add_css_class("dim-label");
        text.add_css_class("caption");
        info.append(&bar);
        info.append(&text);
    }
    let resume = gtk::Button::with_label(&if progress.started {
        gettext("Continue")
    } else {
        gettext("Play")
    });
    resume.add_css_class("suggested-action");
    resume.add_css_class("pill");
    resume.set_height_request(48);
    resume.set_margin_top(6);
    resume.connect_clicked({
        let ctx = ctx.clone();
        let ids = ids.clone();
        let track = progress.resume;
        move |_| {
            play(
                &ctx.runtime,
                &ctx.changed,
                track,
                &ids,
                None,
                ctx.rate.get(),
            );
            render_detail(&ctx, index);
        }
    });
    info.append(&resume);
    let speed_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    speed_row.set_halign(gtk::Align::Center);
    speed_row.append(&gtk::Label::new(Some(&gettext("Playback speed"))));
    let speed = gtk::DropDown::from_strings(&["0.75×", "1×", "1.25×", "1.5×", "2×"]);
    speed.set_height_request(44);
    speed.set_selected(
        RATES
            .iter()
            .position(|r| (*r - ctx.rate.get()).abs() < 1e-6)
            .unwrap_or(1) as u32,
    );
    speed.connect_selected_notify({
        let ctx = ctx.clone();
        let ids = ids.clone();
        move |speed| {
            let rate = RATES[speed.selected() as usize];
            ctx.rate.set(rate);
            let current = ctx.runtime.borrow().playback_state().playable();
            if !ids
                .iter()
                .any(|id| current == Some(PlayableId::Library(*id)))
            {
                return;
            }
            if ctx.runtime.borrow_mut().set_audiobook_rate(rate).is_err() {
                error(&ctx.runtime, gettext("Could not change audiobook speed."));
            }
            (ctx.changed)();
        }
    });
    speed_row.append(&speed);
    info.append(&speed_row);
    ctx.detail.append(&info);

    // Derecha: tabla de partes "1 of 30 | ✓ | Name | Time | Author".
    let table = gtk::Box::new(gtk::Orientation::Vertical, 0);
    table.set_hexpand(true);
    table.set_vexpand(true);
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    header.add_css_class("audiobook-table-header");
    header.append(&column_label(&gettext("Track"), 56, 0.0));
    header.append(&column_label("✓", 20, 0.5));
    header.append(&column_label(&gettext("Name"), 0, 0.0));
    header.append(&column_label(&gettext("Time"), 54, 1.0));
    header.append(&column_label(&gettext("Author"), 72, 0.0));
    table.append(&header);
    let rows = gtk::ListBox::new();
    rows.set_selection_mode(gtk::SelectionMode::None);
    rows.set_activate_on_single_click(true);
    rows.add_css_class("audiobook-table");
    let current = current_chapter(&list, &progress);
    let total = list.len();
    let mut current_row = None;
    for (position, entry) in list.iter().enumerate() {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.set_height_request(44);
        row.set_margin_start(6);
        row.set_margin_end(6);
        let done = current.is_some_and(|c| position < c);
        let end = list
            .get(position + 1)
            .map_or(book.total, |next| next.abs_start);
        row.append(&column_label(
            &tr_format!(gettext("{n} of {total}"), n = position + 1, total = total),
            56,
            0.0,
        ));
        row.append(&column_label(if done { "✓" } else { "" }, 20, 0.5));
        row.append(&column_label(&entry.title, 0, 0.0));
        row.append(&column_label(
            &format_clock(end.saturating_sub(entry.abs_start)),
            54,
            1.0,
        ));
        row.append(&column_label(&book.author, 72, 0.0));
        let item = gtk::ListBoxRow::new();
        item.set_child(Some(&row));
        if Some(position) == current {
            item.add_css_class("audiobook-chapter-current");
            current_row = Some(item.clone());
        } else if done {
            item.add_css_class("audiobook-chapter-done");
        }
        rows.append(&item);
    }
    rows.connect_row_activated({
        let ctx = ctx.clone();
        let ids = ids.clone();
        let list = Rc::new(list);
        move |_, row| {
            let Some(entry) = usize::try_from(row.index()).ok().and_then(|i| list.get(i)) else {
                return;
            };
            play(
                &ctx.runtime,
                &ctx.changed,
                entry.track,
                &ids,
                Some(entry.local_start),
                ctx.rate.get(),
            );
            render_detail(&ctx, index);
        }
    });
    if loading {
        let label = gtk::Label::new(Some(&gettext("Loading chapters…")));
        label.add_css_class("dim-label");
        rows.append(&label);
    }
    let scroll = gtk::ScrolledWindow::builder()
        .child(&rows)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();
    table.append(&scroll);
    ctx.detail.append(&table);
    if let Some(row) = current_row {
        let scroll = scroll.clone();
        glib::idle_add_local_once(move || {
            if let Some(point) = row.compute_point(&scroll, &gtk::graphene::Point::new(0.0, 0.0)) {
                let adjustment = scroll.vadjustment();
                adjustment.set_value(adjustment.value() + f64::from(point.y()) - 80.0);
            }
        });
    }
}

fn play(
    runtime: &SharedRuntime,
    changed: &PlaybackChangedCallback,
    id: TrackId,
    ids: &[TrackId],
    start: Option<Duration>,
    rate: f64,
) {
    let result = (|| {
        let mut runtime = runtime.borrow_mut();
        runtime.handle_command(ApplicationCommand::Playback(
            PlaybackCommand::SetShuffleMode(sustain_domain::ShuffleMode::Off),
        ))?;
        if start.is_none() || runtime.playback_state().playable() != Some(PlayableId::Library(id)) {
            runtime.handle_command(ApplicationCommand::Playback(PlaybackCommand::PlayTrack {
                track_id: id,
                queue: PlaybackQueueRequest {
                    source: PlaybackQueueSource::Album,
                    ordered_track_ids: ids.to_vec(),
                },
            }))?;
        }
        runtime.set_audiobook_rate(rate)?;
        if let Some(start) = start {
            runtime.handle_command(ApplicationCommand::Playback(PlaybackCommand::Seek(start)))?;
        }
        Ok::<_, sustain_app_runtime::ApplicationRuntimeError>(())
    })();
    if result.is_err() {
        error(runtime, gettext("Could not play audiobook."));
    }
    changed();
}

fn error(runtime: &SharedRuntime, message: String) {
    runtime.borrow_mut().push_ephemeral_notification(
        NotificationCategory::Command,
        NotificationSeverity::Error,
        message,
    );
}

// Sustain300e: este constructor solo se utiliza en la prueba de etiquetas largas.
#[cfg(test)]
fn book_button(text: &str) -> gtk::Button {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_max_width_chars(60);
    let button = gtk::Button::builder()
        .child(&label)
        .height_request(44)
        .build();
    button.set_tooltip_text(Some(text));
    button
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chapter_name_gets_the_remaining_width_in_both_themes() {
        crate::test_support::with_gtk(|| {
            let settings = gtk::Settings::default().expect("ajustes GTK");
            let previous = settings.is_gtk_application_prefer_dark_theme();
            for dark in [false, true] {
                settings.set_gtk_application_prefer_dark_theme(dark);
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                row.append(&column_label("30 of 30", 56, 0.0));
                row.append(&column_label("\u{2713}", 20, 0.5));
                let name = column_label("Chapter with a long and important title", 0, 0.0);
                row.append(&name);
                row.append(&column_label("1:25:30", 54, 1.0));
                let author = column_label("Author with a very long name", 72, 0.0);
                row.append(&author);
                let window = gtk::Window::new();
                window.set_default_size(440, 100);
                window.set_child(Some(&row));
                window.present();
                crate::test_support::wait_until("tabla asignada", || name.width() > 0);
                assert!(window.width() <= 440);
                assert!(name.width() >= 190, "Nombre: {}", name.width());
                assert_eq!(author.width(), 72);
                window.destroy();
            }
            settings.set_gtk_application_prefer_dark_theme(previous);
        });
    }

    #[test]
    fn chapter_playback_resumes_seeks_and_keeps_labels_bounded() {
        crate::test_support::with_gtk(|| {
            let root = std::env::temp_dir().join(format!("sustain-book-ui-{}", std::process::id()));
            let track = crate::test_support::track(1, "Libro");
            let id = track.id;
            let runtime = crate::test_support::playable_runtime_with_tracks(&root, vec![track]);
            runtime
                .borrow_mut()
                .save_song_options(
                    id,
                    sustain_domain::SongOptions {
                        audiobook: true,
                        ..Default::default()
                    },
                )
                .expect("tipo de medio");
            let changed: PlaybackChangedCallback = Rc::new(|| {});
            play(
                &runtime,
                &changed,
                id,
                &[id],
                Some(Duration::from_secs(12)),
                1.5,
            );
            assert!(
                matches!(runtime.borrow().playback_state(), sustain_domain::PlaybackState::Playing { position, .. } if position == Duration::from_secs(12))
            );
            assert_eq!(runtime.borrow().audiobook_rate(), 1.5);
            runtime
                .borrow_mut()
                .handle_command(ApplicationCommand::Playback(PlaybackCommand::Stop))
                .expect("guardar marcador");
            play(&runtime, &changed, id, &[id], None, 0.75);
            assert!(
                matches!(runtime.borrow().playback_state(), sustain_domain::PlaybackState::Playing { position, .. } if position == Duration::from_secs(12))
            );
            let button = book_button(&"Capítulo de un audiolibro con título muy largo ".repeat(20));
            let (minimum, natural, _, _) = button.measure(gtk::Orientation::Horizontal, -1);
            assert!(
                minimum < 800 && natural < 800,
                "la fila debe caber junto a la barra lateral"
            );
            assert!(button.measure(gtk::Orientation::Vertical, 800).0 >= 44);
            runtime
                .borrow_mut()
                .handle_command(ApplicationCommand::Playback(PlaybackCommand::Stop))
                .expect("parar");
            drop(runtime);
            std::fs::remove_dir_all(root).expect("limpiar biblioteca sintética");
        });
    }

    #[test]
    fn generated_cover_color_is_stable_and_remaining_time_formats() {
        assert_eq!(hue_index("Dune"), hue_index("dune"));
        assert!(hue_index("Dune") < HUES);
        assert!(format_left(Duration::from_secs(23 * 60)).contains("23"));
    }
}
