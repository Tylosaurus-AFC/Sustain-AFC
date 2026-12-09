// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: diálogo "Imprimir…" para listas y álbumes (portada de CD,
//! lista de canciones y folleto de álbum) con salida a impresora o PDF.

mod render;

use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    path::{Path, PathBuf},
    rc::Rc,
};

use gtk::{cairo, gdk_pixbuf, gio, glib, prelude::*};
use sustain_app_runtime::{
    MetadataService, NotificationCategory, NotificationSeverity, PlaylistItem, Track, TrackId,
};
use sustain_i18n::{gettext, tr_format};
use sustain_metadata::LoftyMetadataService;

use crate::SharedRuntime;

use self::render::{
    PrintDocument, PrintKind, PrintTheme, PrintTrack, page_count, render_page, summary_line,
};

const MAX_MOSAIC_COVERS: usize = 16;
const COVER_DECODE_SIDE: i32 = 300;
const PREVIEW_A4_WIDTH_PT: f64 = 595.28;
const PREVIEW_A4_HEIGHT_PT: f64 = 841.89;

#[derive(Clone, Debug)]
pub(crate) struct PrintAlbumRequest {
    pub(crate) title: String,
    pub(crate) artist: String,
    pub(crate) year: Option<i32>,
    pub(crate) track_ids: Vec<TrackId>,
}

type PrintPlaylistCallback = Rc<dyn Fn(PlaylistItem)>;
type PrintAlbumCallback = Rc<dyn Fn(PrintAlbumRequest)>;

thread_local! {
    pub(crate) static PRINT_PLAYLIST: RefCell<Option<PrintPlaylistCallback>> = RefCell::new(None);
    pub(crate) static PRINT_ALBUM: RefCell<Option<PrintAlbumCallback>> = RefCell::new(None);
}

pub(crate) fn install(parent: &gtk::ApplicationWindow, runtime: &SharedRuntime) {
    let parent_for_playlist = parent.downgrade();
    let runtime_for_playlist = runtime.clone();
    PRINT_PLAYLIST.with(|slot| {
        slot.replace(Some(Rc::new(move |item| {
            if let Some(parent) = parent_for_playlist.upgrade()
                && let Some(doc) = build_playlist_document(&runtime_for_playlist, item)
            {
                show_print_dialog(
                    parent.upcast_ref(),
                    &runtime_for_playlist,
                    Rc::new(doc),
                    PrintKind::CdJewelCase,
                );
            }
        })));
    });

    let parent_for_album = parent.downgrade();
    let runtime_for_album = runtime.clone();
    PRINT_ALBUM.with(|slot| {
        slot.replace(Some(Rc::new(move |request| {
            if let Some(parent) = parent_for_album.upgrade() {
                let doc = build_album_document(&runtime_for_album, &request);
                show_print_dialog(
                    parent.upcast_ref(),
                    &runtime_for_album,
                    Rc::new(doc),
                    PrintKind::AlbumBooklet,
                );
            }
        })));
    });
}

fn build_playlist_document(runtime: &SharedRuntime, item: PlaylistItem) -> Option<PrintDocument> {
    let (title, tracks, library_root) = {
        let r = runtime.borrow();
        let ids = r.playlist_item_track_ids(item)?;
        let title = match item {
            PlaylistItem::Playlist(id) => r
                .playlists()
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.name.clone()),
            PlaylistItem::SmartPlaylist(id) => r
                .smart_playlists()
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.name.clone()),
            PlaylistItem::Folder(_) => None,
        }
        .unwrap_or_else(|| gettext("Playlist"));
        let tracks = ids
            .iter()
            .filter_map(|id| r.library_tracks().iter().find(|t| t.id == *id).cloned())
            .collect::<Vec<_>>();
        let root = r.settings().library_path().map(Path::to_path_buf);
        (title, tracks, root)
    };

    let covers = load_unique_covers(&tracks, library_root.as_deref(), MAX_MOSAIC_COVERS);
    let print_tracks = tracks
        .iter()
        .enumerate()
        .map(|(idx, track)| track_to_print_track(idx + 1, track))
        .collect();

    Some(PrintDocument {
        title,
        subtitle: gettext("Playlist"),
        year: None,
        tracks: print_tracks,
        covers,
    })
}

fn build_album_document(runtime: &SharedRuntime, request: &PrintAlbumRequest) -> PrintDocument {
    let (tracks, library_root) = {
        let r = runtime.borrow();
        let tracks = request
            .track_ids
            .iter()
            .filter_map(|id| r.library_tracks().iter().find(|t| t.id == *id).cloned())
            .collect::<Vec<_>>();
        let root = r.settings().library_path().map(Path::to_path_buf);
        (tracks, root)
    };

    let covers = load_unique_covers(&tracks, library_root.as_deref(), 1);
    let print_tracks = tracks
        .iter()
        .enumerate()
        .map(|(idx, track)| track_to_print_track(idx + 1, track))
        .collect();

    PrintDocument {
        title: request.title.clone(),
        subtitle: request.artist.clone(),
        year: request.year,
        tracks: print_tracks,
        covers,
    }
}

fn track_to_print_track(index: usize, track: &Track) -> PrintTrack {
    let fallback_title = track
        .location
        .path()
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    PrintTrack {
        index,
        title: track
            .metadata
            .title
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(fallback_title)
            .to_owned(),
        artist: track.metadata.artist.clone().unwrap_or_default(),
        album: track.metadata.album.clone().unwrap_or_default(),
        duration_seconds: track
            .metadata
            .duration
            .map(|d| d.as_secs())
            .unwrap_or_default(),
        track_number: track.metadata.track_number,
    }
}

fn load_unique_covers(
    tracks: &[Track],
    library_root: Option<&Path>,
    limit: usize,
) -> Vec<cairo::ImageSurface> {
    let metadata = LoftyMetadataService;
    let mut seen_albums = HashSet::new();
    let mut covers = Vec::new();

    for track in tracks {
        if covers.len() >= limit {
            break;
        }
        let key = (
            track
                .metadata
                .album
                .as_deref()
                .unwrap_or_default()
                .to_lowercase(),
            track
                .metadata
                .artist
                .as_deref()
                .unwrap_or_default()
                .to_lowercase(),
        );
        if !seen_albums.insert(key) {
            continue;
        }
        let path = resolve_track_path(track.location.path(), library_root);
        let Ok(Some(bytes)) = metadata.read_artwork(&path) else {
            continue;
        };
        if let Some(surface) = decode_cover_surface(&bytes) {
            covers.push(surface);
        }
    }
    covers
}

fn resolve_track_path(path: &Path, library_root: Option<&Path>) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else if let Some(root) = library_root {
        root.join(path)
    } else {
        path.to_path_buf()
    }
}

fn decode_cover_surface(bytes: &[u8]) -> Option<cairo::ImageSurface> {
    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from(bytes));
    let pixbuf = gdk_pixbuf::Pixbuf::from_stream_at_scale(
        &stream,
        COVER_DECODE_SIDE,
        COVER_DECODE_SIDE,
        true,
        None::<&gio::Cancellable>,
    )
    .ok()?;
    pixbuf_to_cairo_surface(&pixbuf)
}

fn pixbuf_to_cairo_surface(pixbuf: &gdk_pixbuf::Pixbuf) -> Option<cairo::ImageSurface> {
    let width = pixbuf.width();
    let height = pixbuf.height();
    if width <= 0 || height <= 0 {
        return None;
    }
    let channels = pixbuf.n_channels() as usize;
    if channels < 3 {
        return None;
    }
    let src_stride = pixbuf.rowstride() as usize;
    let pixels = pixbuf.read_pixel_bytes();
    let src = pixels.as_ref();
    let dst_stride = (width as usize) * 4;
    let mut dst = vec![0u8; dst_stride * (height as usize)];

    for y in 0..(height as usize) {
        let src_row = &src[y * src_stride..];
        let dst_row = &mut dst[y * dst_stride..(y + 1) * dst_stride];
        for x in 0..(width as usize) {
            let si = x * channels;
            let di = x * 4;
            let r = src_row[si];
            let g = src_row[si + 1];
            let b = src_row[si + 2];
            let a = if channels >= 4 { src_row[si + 3] } else { 255 };
            let alpha = u16::from(a);
            let pr = ((u16::from(r) * alpha + 127) / 255) as u8;
            let pg = ((u16::from(g) * alpha + 127) / 255) as u8;
            let pb = ((u16::from(b) * alpha + 127) / 255) as u8;
            // Cairo Format::ARgb32 en arquitectura native-endian (little-endian: B, G, R, A).
            let word =
                (u32::from(a) << 24) | (u32::from(pr) << 16) | (u32::from(pg) << 8) | u32::from(pb);
            dst_row[di..di + 4].copy_from_slice(&word.to_ne_bytes());
        }
    }

    cairo::ImageSurface::create_for_data(
        dst,
        cairo::Format::ARgb32,
        width,
        height,
        dst_stride as i32,
    )
    .ok()
}

fn show_print_dialog(
    parent: &gtk::Window,
    runtime: &SharedRuntime,
    doc: Rc<PrintDocument>,
    initial_kind: PrintKind,
) {
    let window = gtk::Window::builder()
        .title(gettext("Print"))
        .transient_for(parent)
        .modal(true)
        .resizable(false)
        .default_width(640)
        .default_height(440)
        .build();
    window.add_css_class("print-dialog");

    let selected_kind = Rc::new(Cell::new(initial_kind));
    let selected_theme = Rc::new(Cell::new(PrintTheme::Classic));

    let root = gtk::Box::new(gtk::Orientation::Horizontal, 18);
    root.set_margin_top(18);
    root.set_margin_bottom(18);
    root.set_margin_start(18);
    root.set_margin_end(18);

    // Vista previa en vivo de la primera página.
    let preview = gtk::DrawingArea::new();
    preview.add_css_class("print-preview");
    preview.set_content_width(240);
    preview.set_content_height(340);
    preview.set_halign(gtk::Align::Center);
    preview.set_valign(gtk::Align::Center);
    {
        let doc = doc.clone();
        let kind_cell = selected_kind.clone();
        let theme_cell = selected_theme.clone();
        preview.set_draw_func(move |_area, cr, width, height| {
            let w = f64::from(width).max(1.0);
            let h = f64::from(height).max(1.0);
            let scale = (w / PREVIEW_A4_WIDTH_PT).min(h / PREVIEW_A4_HEIGHT_PT);
            let ox = (w - PREVIEW_A4_WIDTH_PT * scale) / 2.0;
            let oy = (h - PREVIEW_A4_HEIGHT_PT * scale) / 2.0;
            let _ = cr.save();
            cr.translate(ox, oy);
            cr.scale(scale, scale);
            render_page(
                cr,
                &doc,
                kind_cell.get(),
                theme_cell.get(),
                0,
                PREVIEW_A4_WIDTH_PT,
                PREVIEW_A4_HEIGHT_PT,
            );
            cr.set_source_rgb(0.75, 0.75, 0.78);
            cr.set_line_width(1.0 / scale.max(0.01));
            cr.rectangle(0.0, 0.0, PREVIEW_A4_WIDTH_PT, PREVIEW_A4_HEIGHT_PT);
            let _ = cr.stroke();
            let _ = cr.restore();
        });
    }
    root.append(&preview);

    // Panel derecho de opciones y botones.
    let controls = gtk::Box::new(gtk::Orientation::Vertical, 12);
    controls.set_hexpand(true);

    let title_label = gtk::Label::new(Some(&doc.title));
    title_label.set_xalign(0.0);
    title_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    title_label.add_css_class("title-3");
    controls.append(&title_label);

    let meta_label = gtk::Label::new(Some(&summary_line(&doc.tracks, doc.year)));
    meta_label.set_xalign(0.0);
    meta_label.add_css_class("dim-label");
    controls.append(&meta_label);

    let kind_label = gtk::Label::new(Some(&gettext("Print:")));
    kind_label.set_xalign(0.0);
    controls.append(&kind_label);

    let kind_names: Vec<String> = PrintKind::ALL.iter().map(|k| k.label()).collect();
    let kind_refs: Vec<&str> = kind_names.iter().map(String::as_str).collect();
    let kind_dropdown = gtk::DropDown::from_strings(&kind_refs);
    let initial_idx = PrintKind::ALL
        .iter()
        .position(|k| *k == initial_kind)
        .unwrap_or(0);
    kind_dropdown.set_selected(initial_idx as u32);
    {
        let kind_cell = selected_kind.clone();
        let preview = preview.clone();
        kind_dropdown.connect_selected_notify(move |dd| {
            if let Some(kind) = PrintKind::ALL.get(dd.selected() as usize).copied() {
                kind_cell.set(kind);
                preview.queue_draw();
            }
        });
    }
    controls.append(&kind_dropdown);

    let theme_label = gtk::Label::new(Some(&gettext("Theme:")));
    theme_label.set_xalign(0.0);
    controls.append(&theme_label);

    let theme_names: Vec<String> = PrintTheme::ALL.iter().map(|t| t.label()).collect();
    let theme_refs: Vec<&str> = theme_names.iter().map(String::as_str).collect();
    let theme_dropdown = gtk::DropDown::from_strings(&theme_refs);
    theme_dropdown.set_selected(0);
    {
        let theme_cell = selected_theme.clone();
        let preview = preview.clone();
        theme_dropdown.connect_selected_notify(move |dd| {
            if let Some(theme) = PrintTheme::ALL.get(dd.selected() as usize).copied() {
                theme_cell.set(theme);
                preview.queue_draw();
            }
        });
    }
    controls.append(&theme_dropdown);

    let spacer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    spacer.set_vexpand(true);
    controls.append(&spacer);

    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    actions.set_halign(gtk::Align::End);

    let cancel_btn = gtk::Button::with_label(&gettext("Cancel"));
    {
        let win = window.clone();
        cancel_btn.connect_clicked(move |_| win.close());
    }
    actions.append(&cancel_btn);

    let pdf_btn = gtk::Button::with_label(&gettext("Save as PDF\u{2026}"));
    {
        let win = window.clone();
        let runtime = runtime.clone();
        let doc = doc.clone();
        let kind_cell = selected_kind.clone();
        let theme_cell = selected_theme.clone();
        pdf_btn.connect_clicked(move |_| {
            choose_pdf_and_export(
                &win,
                &runtime,
                doc.clone(),
                kind_cell.get(),
                theme_cell.get(),
            );
        });
    }
    actions.append(&pdf_btn);

    let print_btn = gtk::Button::with_label(&gettext("Print\u{2026}"));
    print_btn.add_css_class("suggested-action");
    {
        let win = window.clone();
        let runtime = runtime.clone();
        let doc = doc.clone();
        let kind_cell = selected_kind.clone();
        let theme_cell = selected_theme.clone();
        print_btn.connect_clicked(move |_| {
            let result =
                run_print_operation(&win, doc.clone(), kind_cell.get(), theme_cell.get(), None);
            if let Err(err) = result {
                notify_error(&runtime, &err);
            } else {
                win.close();
            }
        });
    }
    actions.append(&print_btn);

    controls.append(&actions);
    root.append(&controls);
    window.set_child(Some(&root));
    window.present();
}

fn choose_pdf_and_export(
    parent: &gtk::Window,
    runtime: &SharedRuntime,
    doc: Rc<PrintDocument>,
    kind: PrintKind,
    theme: PrintTheme,
) {
    let default_name = format!("{}.pdf", sanitize_filename(&doc.title));
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Save as PDF"))
        .initial_name(default_name)
        .build();
    let parent_weak = parent.downgrade();
    let runtime = runtime.clone();
    dialog.save(Some(parent), None::<&gio::Cancellable>, move |result| {
        let Ok(file) = result else {
            return;
        };
        let Some(mut path) = file.path() else {
            return;
        };
        if path.extension().is_none() {
            path.set_extension("pdf");
        }
        let Some(parent) = parent_weak.upgrade() else {
            return;
        };
        match run_print_operation(&parent, doc.clone(), kind, theme, Some(path.clone())) {
            Ok(()) => {
                let filename = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("output.pdf");
                runtime.borrow_mut().push_ephemeral_notification(
                    NotificationCategory::Command,
                    NotificationSeverity::Info,
                    tr_format!(gettext("Saved PDF: {name}"), name = filename),
                );
                parent.close();
            }
            Err(err) => notify_error(&runtime, &err),
        }
    });
}

fn run_print_operation(
    parent: &gtk::Window,
    doc: Rc<PrintDocument>,
    kind: PrintKind,
    theme: PrintTheme,
    export_path: Option<PathBuf>,
) -> Result<(), String> {
    let op = gtk::PrintOperation::new();
    op.set_unit(gtk::Unit::Points);
    op.set_use_full_page(true);
    op.set_job_name(&doc.title);

    let doc_for_begin = doc.clone();
    op.connect_begin_print(move |operation, context| {
        let pages = page_count(&doc_for_begin, kind, context.height());
        operation.set_n_pages(pages.max(1) as i32);
    });

    op.connect_draw_page(move |_operation, context, page_nr| {
        let cr = context.cairo_context();
        render_page(
            &cr,
            &doc,
            kind,
            theme,
            page_nr as usize,
            context.width(),
            context.height(),
        );
    });

    let action = if let Some(path) = export_path {
        op.set_export_filename(path);
        gtk::PrintOperationAction::Export
    } else {
        gtk::PrintOperationAction::PrintDialog
    };

    op.run(action, Some(parent))
        .map(|_| ())
        .map_err(|err| err.to_string())
}

fn notify_error(runtime: &SharedRuntime, error: &str) {
    runtime.borrow_mut().push_ephemeral_notification(
        NotificationCategory::Command,
        NotificationSeverity::Error,
        tr_format!(gettext("Print failed: {error}"), error = error),
    );
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "print".to_owned()
    } else {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_filename_replaces_path_separators() {
        assert_eq!(sanitize_filename("Rock / 90s: Best?"), "Rock _ 90s_ Best_");
        assert_eq!(sanitize_filename("   "), "print");
    }
}
