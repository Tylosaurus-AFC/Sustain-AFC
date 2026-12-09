// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: maquetación y dibujo con Cairo para imprimir portadas de CD,
//! listas de canciones y folletos de álbum.

use gtk::cairo;
use sustain_i18n::{gettext, tr_format};

pub(crate) const PT_PER_MM: f64 = 72.0 / 25.4;
pub(crate) const CD_SIZE_MM: f64 = 120.0;
pub(crate) const CD_SIZE_PT: f64 = CD_SIZE_MM * PT_PER_MM;
const CROP_MARK_OFFSET_PT: f64 = 3.0 * PT_PER_MM;
const CROP_MARK_LENGTH_PT: f64 = 6.0 * PT_PER_MM;
const PAGE_MARGIN_PT: f64 = 15.0 * PT_PER_MM;
const SONG_ROW_HEIGHT_PT: f64 = 16.5;
const BOOKLET_ROW_HEIGHT_PT: f64 = 17.5;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PrintKind {
    CdJewelCase,
    SongListing,
    AlbumBooklet,
}

impl PrintKind {
    pub(crate) const ALL: [Self; 3] = [Self::CdJewelCase, Self::SongListing, Self::AlbumBooklet];

    pub(crate) fn label(self) -> String {
        match self {
            Self::CdJewelCase => gettext("CD Jewel Case (120×120 mm)"),
            Self::SongListing => gettext("Song Listing"),
            Self::AlbumBooklet => gettext("Album Booklet"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PrintTheme {
    Classic,
    Dark,
    Minimal,
}

impl PrintTheme {
    pub(crate) const ALL: [Self; 3] = [Self::Classic, Self::Dark, Self::Minimal];

    pub(crate) fn label(self) -> String {
        match self {
            Self::Classic => gettext("Classic"),
            Self::Dark => gettext("Dark"),
            Self::Minimal => gettext("Minimal"),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PrintTrack {
    pub(crate) index: usize,
    pub(crate) title: String,
    pub(crate) artist: String,
    pub(crate) album: String,
    pub(crate) duration_seconds: u64,
    pub(crate) track_number: Option<u32>,
}

pub(crate) struct PrintDocument {
    pub(crate) title: String,
    pub(crate) subtitle: String,
    pub(crate) year: Option<i32>,
    pub(crate) tracks: Vec<PrintTrack>,
    pub(crate) covers: Vec<cairo::ImageSurface>,
}

#[derive(Clone, Copy)]
struct ThemeColors {
    page_bg: (f64, f64, f64),
    card_bg: (f64, f64, f64),
    text_primary: (f64, f64, f64),
    text_secondary: (f64, f64, f64),
    rule: (f64, f64, f64),
    row_alt: Option<(f64, f64, f64)>,
    accent: (f64, f64, f64),
    crop_mark: (f64, f64, f64),
}

fn theme_colors(theme: PrintTheme) -> ThemeColors {
    match theme {
        PrintTheme::Classic => ThemeColors {
            page_bg: (1.0, 1.0, 1.0),
            card_bg: (0.97, 0.97, 0.98),
            text_primary: (0.10, 0.10, 0.12),
            text_secondary: (0.40, 0.42, 0.46),
            rule: (0.82, 0.84, 0.88),
            row_alt: Some((0.95, 0.96, 0.98)),
            accent: (0.18, 0.44, 0.78),
            crop_mark: (0.25, 0.25, 0.25),
        },
        PrintTheme::Dark => ThemeColors {
            page_bg: (1.0, 1.0, 1.0),
            card_bg: (0.11, 0.12, 0.15),
            text_primary: (0.95, 0.96, 0.98),
            text_secondary: (0.68, 0.72, 0.78),
            rule: (0.28, 0.30, 0.36),
            row_alt: Some((0.16, 0.17, 0.21)),
            accent: (0.45, 0.70, 0.98),
            crop_mark: (0.25, 0.25, 0.25),
        },
        PrintTheme::Minimal => ThemeColors {
            page_bg: (1.0, 1.0, 1.0),
            card_bg: (1.0, 1.0, 1.0),
            text_primary: (0.08, 0.08, 0.08),
            text_secondary: (0.45, 0.45, 0.45),
            rule: (0.85, 0.85, 0.85),
            row_alt: None,
            accent: (0.15, 0.15, 0.15),
            crop_mark: (0.35, 0.35, 0.35),
        },
    }
}

pub(crate) fn mm_to_pt(mm: f64) -> f64 {
    mm * PT_PER_MM
}

pub(crate) fn mosaic_grid_side(cover_count: usize) -> usize {
    match cover_count {
        0 => 0,
        1 => 1,
        2..=4 => 2,
        5..=9 => 3,
        _ => 4,
    }
}

pub(crate) fn format_duration(seconds: u64) -> String {
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    let secs = seconds % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes}:{secs:02}")
    }
}

pub(crate) fn total_duration(tracks: &[PrintTrack]) -> u64 {
    tracks.iter().map(|track| track.duration_seconds).sum()
}

pub(crate) fn summary_line(tracks: &[PrintTrack], year: Option<i32>) -> String {
    let duration = format_duration(total_duration(tracks));
    let count = tracks.len();
    let base = tr_format!(
        gettext("{count} songs · {duration}"),
        count = count,
        duration = duration
    );
    match year {
        Some(y) if y > 0 => format!("{y} · {base}"),
        _ => base,
    }
}

fn song_listing_rows_per_page(page_height_pt: f64, first_page: bool) -> usize {
    let header = if first_page { 74.0 } else { 32.0 };
    let footer = 24.0;
    let usable = (page_height_pt - 2.0 * PAGE_MARGIN_PT - header - footer).max(SONG_ROW_HEIGHT_PT);
    (usable / SONG_ROW_HEIGHT_PT).floor() as usize
}

fn booklet_rows_per_page(page_height_pt: f64, first_page: bool) -> usize {
    let header = if first_page { 188.0 } else { 34.0 };
    let footer = 24.0;
    let usable =
        (page_height_pt - 2.0 * PAGE_MARGIN_PT - header - footer).max(BOOKLET_ROW_HEIGHT_PT);
    (usable / BOOKLET_ROW_HEIGHT_PT).floor() as usize
}

pub(crate) fn page_count(doc: &PrintDocument, kind: PrintKind, page_height_pt: f64) -> usize {
    match kind {
        PrintKind::CdJewelCase => 2,
        PrintKind::SongListing => {
            if doc.tracks.is_empty() {
                return 1;
            }
            let first = song_listing_rows_per_page(page_height_pt, true).max(1);
            if doc.tracks.len() <= first {
                1
            } else {
                let per_next = song_listing_rows_per_page(page_height_pt, false).max(1);
                1 + (doc.tracks.len() - first).div_ceil(per_next)
            }
        }
        PrintKind::AlbumBooklet => {
            if doc.tracks.is_empty() {
                return 1;
            }
            let first = booklet_rows_per_page(page_height_pt, true).max(1);
            if doc.tracks.len() <= first {
                1
            } else {
                let per_next = booklet_rows_per_page(page_height_pt, false).max(1);
                1 + (doc.tracks.len() - first).div_ceil(per_next)
            }
        }
    }
}

pub(crate) fn render_page(
    cr: &cairo::Context,
    doc: &PrintDocument,
    kind: PrintKind,
    theme: PrintTheme,
    page_index: usize,
    page_width_pt: f64,
    page_height_pt: f64,
) {
    let colors = theme_colors(theme);
    let _ = cr.save();
    set_rgb(cr, colors.page_bg);
    cr.rectangle(0.0, 0.0, page_width_pt, page_height_pt);
    let _ = cr.fill();

    match kind {
        PrintKind::CdJewelCase => {
            render_cd_jewel_case(cr, doc, colors, page_index, page_width_pt, page_height_pt);
        }
        PrintKind::SongListing => {
            render_song_listing(
                cr,
                doc,
                theme,
                colors,
                page_index,
                page_width_pt,
                page_height_pt,
            );
        }
        PrintKind::AlbumBooklet => {
            render_album_booklet(
                cr,
                doc,
                theme,
                colors,
                page_index,
                page_width_pt,
                page_height_pt,
            );
        }
    }
    let _ = cr.restore();
}

fn render_cd_jewel_case(
    cr: &cairo::Context,
    doc: &PrintDocument,
    colors: ThemeColors,
    page_index: usize,
    page_width_pt: f64,
    page_height_pt: f64,
) {
    let x0 = (page_width_pt - CD_SIZE_PT) / 2.0;
    let y0 = (page_height_pt - CD_SIZE_PT) / 2.0;

    draw_crop_marks(cr, x0, y0, CD_SIZE_PT, CD_SIZE_PT, colors.crop_mark);

    let _ = cr.save();
    cr.rectangle(x0, y0, CD_SIZE_PT, CD_SIZE_PT);
    cr.clip();

    set_rgb(cr, colors.card_bg);
    cr.rectangle(x0, y0, CD_SIZE_PT, CD_SIZE_PT);
    let _ = cr.fill();

    if page_index == 0 {
        // Portada frontal: mosaico de carátulas arriba + título y subtítulo abajo.
        let art_margin = mm_to_pt(6.0);
        let art_size = CD_SIZE_PT - 2.0 * art_margin;
        let art_height = mm_to_pt(84.0);
        let art_side = art_size.min(art_height);
        let art_x = x0 + (CD_SIZE_PT - art_side) / 2.0;
        let art_y = y0 + art_margin;
        draw_cover_mosaic(cr, &doc.covers, art_x, art_y, art_side, colors);

        let text_x = x0 + mm_to_pt(7.0);
        let text_w = CD_SIZE_PT - mm_to_pt(14.0);
        let title_y = art_y + art_side + mm_to_pt(8.5);
        set_rgb(cr, colors.text_primary);
        draw_text_ellipsized(
            cr,
            &doc.title,
            text_x,
            title_y,
            text_w,
            13.0,
            cairo::FontWeight::Bold,
        );

        let sub_y = title_y + 14.0;
        set_rgb(cr, colors.text_secondary);
        if !doc.subtitle.is_empty() {
            draw_text_ellipsized(
                cr,
                &doc.subtitle,
                text_x,
                sub_y,
                text_w,
                9.5,
                cairo::FontWeight::Normal,
            );
        }
        let info_y = sub_y + 12.5;
        draw_text_ellipsized(
            cr,
            &summary_line(&doc.tracks, doc.year),
            text_x,
            info_y,
            text_w,
            8.0,
            cairo::FontWeight::Normal,
        );
    } else {
        // Contraportada 120×120 mm: listado de canciones en 1 o 2 columnas.
        let pad = mm_to_pt(7.0);
        let inner_x = x0 + pad;
        let inner_w = CD_SIZE_PT - 2.0 * pad;
        let mut cursor_y = y0 + pad + 11.0;

        set_rgb(cr, colors.text_primary);
        draw_text_ellipsized(
            cr,
            &doc.title,
            inner_x,
            cursor_y,
            inner_w,
            11.0,
            cairo::FontWeight::Bold,
        );
        cursor_y += 12.0;

        set_rgb(cr, colors.text_secondary);
        draw_text_ellipsized(
            cr,
            &summary_line(&doc.tracks, doc.year),
            inner_x,
            cursor_y,
            inner_w,
            7.8,
            cairo::FontWeight::Normal,
        );
        cursor_y += 6.0;

        set_rgb(cr, colors.rule);
        cr.set_line_width(0.6);
        cr.move_to(inner_x, cursor_y);
        cr.line_to(inner_x + inner_w, cursor_y);
        let _ = cr.stroke();
        cursor_y += 10.0;

        let list_bottom = y0 + CD_SIZE_PT - pad - 8.0;
        let row_h = 11.5;
        let rows_per_col = ((list_bottom - cursor_y) / row_h).floor().max(1.0) as usize;
        let two_cols = doc.tracks.len() > rows_per_col;
        let col_gap = 10.0;
        let col_w = if two_cols {
            (inner_w - col_gap) / 2.0
        } else {
            inner_w
        };
        let max_shown = if two_cols {
            rows_per_col * 2
        } else {
            rows_per_col
        };

        for (i, track) in doc.tracks.iter().take(max_shown).enumerate() {
            let col = if two_cols && i >= rows_per_col { 1 } else { 0 };
            let row = if col == 1 { i - rows_per_col } else { i };
            let cx = inner_x + col as f64 * (col_w + col_gap);
            let cy = cursor_y + row as f64 * row_h;

            let num = format!("{}.", track.track_number.unwrap_or(track.index as u32));
            let dur = format_duration(track.duration_seconds);

            set_rgb(cr, colors.text_secondary);
            draw_text_ellipsized(cr, &num, cx, cy, 18.0, 7.5, cairo::FontWeight::Normal);

            set_rgb(cr, colors.text_primary);
            draw_text_ellipsized(
                cr,
                &track.title,
                cx + 18.0,
                cy,
                (col_w - 46.0).max(20.0),
                7.5,
                cairo::FontWeight::Normal,
            );

            set_rgb(cr, colors.text_secondary);
            draw_text_right(cr, &dur, cx + col_w, cy, 7.2, cairo::FontWeight::Normal);
        }

        if doc.tracks.len() > max_shown {
            let remaining = doc.tracks.len() - max_shown;
            let more = tr_format!(gettext("+{count} more"), count = remaining);
            set_rgb(cr, colors.text_secondary);
            draw_text_ellipsized(
                cr,
                &more,
                inner_x,
                y0 + CD_SIZE_PT - pad,
                inner_w,
                7.2,
                cairo::FontWeight::Normal,
            );
        }
    }

    // Borde sutil de la tarjeta 120×120 mm.
    set_rgb(cr, colors.rule);
    cr.set_line_width(0.5);
    cr.rectangle(x0 + 0.25, y0 + 0.25, CD_SIZE_PT - 0.5, CD_SIZE_PT - 0.5);
    let _ = cr.stroke();
    let _ = cr.restore();
}

fn render_song_listing(
    cr: &cairo::Context,
    doc: &PrintDocument,
    theme: PrintTheme,
    colors: ThemeColors,
    page_index: usize,
    page_width_pt: f64,
    page_height_pt: f64,
) {
    let x0 = PAGE_MARGIN_PT;
    let y0 = PAGE_MARGIN_PT;
    let width = (page_width_pt - 2.0 * PAGE_MARGIN_PT).max(100.0);
    let total_pages = page_count(doc, PrintKind::SongListing, page_height_pt);

    if theme == PrintTheme::Dark {
        set_rgb(cr, colors.card_bg);
        cr.rectangle(
            x0 - 8.0,
            y0 - 8.0,
            width + 16.0,
            page_height_pt - 2.0 * PAGE_MARGIN_PT + 16.0,
        );
        let _ = cr.fill();
    }

    let mut cursor_y = y0 + 16.0;
    if page_index == 0 {
        set_rgb(cr, colors.text_primary);
        draw_text_ellipsized(
            cr,
            &doc.title,
            x0,
            cursor_y,
            width,
            18.0,
            cairo::FontWeight::Bold,
        );
        cursor_y += 16.0;

        set_rgb(cr, colors.text_secondary);
        let meta = if doc.subtitle.is_empty() {
            summary_line(&doc.tracks, doc.year)
        } else {
            format!("{} · {}", doc.subtitle, summary_line(&doc.tracks, doc.year))
        };
        draw_text_ellipsized(
            cr,
            &meta,
            x0,
            cursor_y,
            width,
            9.5,
            cairo::FontWeight::Normal,
        );
        cursor_y += 14.0;
    } else {
        set_rgb(cr, colors.text_secondary);
        draw_text_ellipsized(
            cr,
            &doc.title,
            x0,
            cursor_y,
            width,
            9.5,
            cairo::FontWeight::Bold,
        );
        cursor_y += 10.0;
    }

    // Cabecera de columnas.
    let col_num = 24.0;
    let col_time = 42.0;
    let rem = (width - col_num - col_time).max(90.0);
    let col_title = rem * 0.42;
    let col_artist = rem * 0.30;
    let col_album = rem * 0.28;

    set_rgb(cr, colors.text_secondary);
    let head_y = cursor_y + 10.0;
    draw_text_ellipsized(
        cr,
        "#",
        x0 + 2.0,
        head_y,
        col_num,
        8.0,
        cairo::FontWeight::Bold,
    );
    draw_text_ellipsized(
        cr,
        &gettext("Title"),
        x0 + col_num,
        head_y,
        col_title - 6.0,
        8.0,
        cairo::FontWeight::Bold,
    );
    draw_text_ellipsized(
        cr,
        &gettext("Artist"),
        x0 + col_num + col_title,
        head_y,
        col_artist - 6.0,
        8.0,
        cairo::FontWeight::Bold,
    );
    draw_text_ellipsized(
        cr,
        &gettext("Album"),
        x0 + col_num + col_title + col_artist,
        head_y,
        col_album - 6.0,
        8.0,
        cairo::FontWeight::Bold,
    );
    draw_text_right(
        cr,
        &gettext("Time"),
        x0 + width - 2.0,
        head_y,
        8.0,
        cairo::FontWeight::Bold,
    );

    cursor_y = head_y + 6.0;
    set_rgb(cr, colors.accent);
    cr.set_line_width(0.9);
    cr.move_to(x0, cursor_y);
    cr.line_to(x0 + width, cursor_y);
    let _ = cr.stroke();
    cursor_y += 4.0;

    let (start, end) = page_slice(
        doc.tracks.len(),
        page_index,
        song_listing_rows_per_page(page_height_pt, true),
        song_listing_rows_per_page(page_height_pt, false),
    );

    for (offset, track) in doc.tracks[start..end].iter().enumerate() {
        let row_top = cursor_y + offset as f64 * SONG_ROW_HEIGHT_PT;
        if offset % 2 == 1
            && let Some(alt) = colors.row_alt
        {
            set_rgb(cr, alt);
            cr.rectangle(x0, row_top, width, SONG_ROW_HEIGHT_PT);
            let _ = cr.fill();
        }
        let baseline = row_top + 11.5;

        set_rgb(cr, colors.text_secondary);
        draw_text_ellipsized(
            cr,
            &track.index.to_string(),
            x0 + 2.0,
            baseline,
            col_num - 4.0,
            8.5,
            cairo::FontWeight::Normal,
        );

        set_rgb(cr, colors.text_primary);
        draw_text_ellipsized(
            cr,
            &track.title,
            x0 + col_num,
            baseline,
            col_title - 6.0,
            8.5,
            cairo::FontWeight::Normal,
        );

        set_rgb(cr, colors.text_secondary);
        draw_text_ellipsized(
            cr,
            &track.artist,
            x0 + col_num + col_title,
            baseline,
            col_artist - 6.0,
            8.5,
            cairo::FontWeight::Normal,
        );
        draw_text_ellipsized(
            cr,
            &track.album,
            x0 + col_num + col_title + col_artist,
            baseline,
            col_album - 6.0,
            8.5,
            cairo::FontWeight::Normal,
        );
        draw_text_right(
            cr,
            &format_duration(track.duration_seconds),
            x0 + width - 2.0,
            baseline,
            8.5,
            cairo::FontWeight::Normal,
        );
    }

    draw_page_footer(
        cr,
        colors,
        x0,
        width,
        page_height_pt - PAGE_MARGIN_PT,
        page_index + 1,
        total_pages,
    );
}

fn render_album_booklet(
    cr: &cairo::Context,
    doc: &PrintDocument,
    theme: PrintTheme,
    colors: ThemeColors,
    page_index: usize,
    page_width_pt: f64,
    page_height_pt: f64,
) {
    let x0 = PAGE_MARGIN_PT;
    let y0 = PAGE_MARGIN_PT;
    let width = (page_width_pt - 2.0 * PAGE_MARGIN_PT).max(100.0);
    let total_pages = page_count(doc, PrintKind::AlbumBooklet, page_height_pt);

    if theme == PrintTheme::Dark {
        set_rgb(cr, colors.card_bg);
        cr.rectangle(
            x0 - 8.0,
            y0 - 8.0,
            width + 16.0,
            page_height_pt - 2.0 * PAGE_MARGIN_PT + 16.0,
        );
        let _ = cr.fill();
    }

    let mut cursor_y = y0;
    if page_index == 0 {
        let cover_size = mm_to_pt(55.0);
        draw_cover_mosaic(cr, &doc.covers, x0, y0, cover_size, colors);

        let info_x = x0 + cover_size + mm_to_pt(7.0);
        let info_w = (width - cover_size - mm_to_pt(7.0)).max(60.0);

        set_rgb(cr, colors.text_primary);
        draw_text_ellipsized(
            cr,
            &doc.title,
            info_x,
            y0 + 26.0,
            info_w,
            19.0,
            cairo::FontWeight::Bold,
        );

        if !doc.subtitle.is_empty() {
            set_rgb(cr, colors.accent);
            draw_text_ellipsized(
                cr,
                &doc.subtitle,
                info_x,
                y0 + 46.0,
                info_w,
                12.5,
                cairo::FontWeight::Normal,
            );
        }

        set_rgb(cr, colors.text_secondary);
        draw_text_ellipsized(
            cr,
            &summary_line(&doc.tracks, doc.year),
            info_x,
            y0 + 66.0,
            info_w,
            9.5,
            cairo::FontWeight::Normal,
        );

        cursor_y = y0 + cover_size + mm_to_pt(7.0);
        set_rgb(cr, colors.rule);
        cr.set_line_width(0.8);
        cr.move_to(x0, cursor_y);
        cr.line_to(x0 + width, cursor_y);
        let _ = cr.stroke();
        cursor_y += 10.0;
    } else {
        cursor_y += 14.0;
        set_rgb(cr, colors.text_secondary);
        draw_text_ellipsized(
            cr,
            &doc.title,
            x0,
            cursor_y,
            width,
            9.5,
            cairo::FontWeight::Bold,
        );
        cursor_y += 8.0;
        set_rgb(cr, colors.rule);
        cr.set_line_width(0.6);
        cr.move_to(x0, cursor_y);
        cr.line_to(x0 + width, cursor_y);
        let _ = cr.stroke();
        cursor_y += 10.0;
    }

    let (start, end) = page_slice(
        doc.tracks.len(),
        page_index,
        booklet_rows_per_page(page_height_pt, true),
        booklet_rows_per_page(page_height_pt, false),
    );

    for (offset, track) in doc.tracks[start..end].iter().enumerate() {
        let row_top = cursor_y + offset as f64 * BOOKLET_ROW_HEIGHT_PT;
        if offset % 2 == 1
            && let Some(alt) = colors.row_alt
        {
            set_rgb(cr, alt);
            cr.rectangle(x0, row_top, width, BOOKLET_ROW_HEIGHT_PT);
            let _ = cr.fill();
        }
        let baseline = row_top + 12.0;

        let num = format!("{:02}", track.track_number.unwrap_or(track.index as u32));
        set_rgb(cr, colors.text_secondary);
        draw_text_ellipsized(
            cr,
            &num,
            x0 + 4.0,
            baseline,
            24.0,
            9.0,
            cairo::FontWeight::Normal,
        );

        set_rgb(cr, colors.text_primary);
        let title_w = (width - 80.0).max(60.0);
        draw_text_ellipsized(
            cr,
            &track.title,
            x0 + 30.0,
            baseline,
            title_w,
            9.5,
            cairo::FontWeight::Normal,
        );

        set_rgb(cr, colors.text_secondary);
        draw_text_right(
            cr,
            &format_duration(track.duration_seconds),
            x0 + width - 4.0,
            baseline,
            9.0,
            cairo::FontWeight::Normal,
        );
    }

    draw_page_footer(
        cr,
        colors,
        x0,
        width,
        page_height_pt - PAGE_MARGIN_PT,
        page_index + 1,
        total_pages,
    );
}

fn page_slice(
    total: usize,
    page_index: usize,
    first_cap: usize,
    next_cap: usize,
) -> (usize, usize) {
    let first_cap = first_cap.max(1);
    let next_cap = next_cap.max(1);
    if page_index == 0 {
        (0, total.min(first_cap))
    } else {
        let start = first_cap + (page_index - 1) * next_cap;
        let end = (start + next_cap).min(total);
        (start.min(total), end)
    }
}

fn draw_crop_marks(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, color: (f64, f64, f64)) {
    let _ = cr.save();
    set_rgb(cr, color);
    cr.set_line_width(0.5);
    let off = CROP_MARK_OFFSET_PT;
    let len = CROP_MARK_LENGTH_PT;

    // Esquina superior izquierda
    cr.move_to(x - off - len, y);
    cr.line_to(x - off, y);
    cr.move_to(x, y - off - len);
    cr.line_to(x, y - off);

    // Esquina superior derecha
    cr.move_to(x + w + off, y);
    cr.line_to(x + w + off + len, y);
    cr.move_to(x + w, y - off - len);
    cr.line_to(x + w, y - off);

    // Esquina inferior izquierda
    cr.move_to(x - off - len, y + h);
    cr.line_to(x - off, y + h);
    cr.move_to(x, y + h + off);
    cr.line_to(x, y + h + off + len);

    // Esquina inferior derecha
    cr.move_to(x + w + off, y + h);
    cr.line_to(x + w + off + len, y + h);
    cr.move_to(x + w, y + h + off);
    cr.line_to(x + w, y + h + off + len);

    let _ = cr.stroke();
    let _ = cr.restore();
}

fn draw_cover_mosaic(
    cr: &cairo::Context,
    covers: &[cairo::ImageSurface],
    x: f64,
    y: f64,
    size: f64,
    colors: ThemeColors,
) {
    let side = mosaic_grid_side(covers.len());
    if side == 0 {
        let _ = cr.save();
        set_rgb(cr, colors.rule);
        cr.rectangle(x, y, size, size);
        let _ = cr.fill();
        set_rgb(cr, colors.accent);
        cr.arc(
            x + size / 2.0,
            y + size / 2.0,
            size * 0.24,
            0.0,
            std::f64::consts::TAU,
        );
        let _ = cr.fill();
        set_rgb(cr, colors.card_bg);
        cr.arc(
            x + size / 2.0,
            y + size / 2.0,
            size * 0.08,
            0.0,
            std::f64::consts::TAU,
        );
        let _ = cr.fill();
        let _ = cr.restore();
        return;
    }

    let cell = size / side as f64;
    let total_cells = side * side;
    for idx in 0..total_cells {
        let row = idx / side;
        let col = idx % side;
        let cx = x + col as f64 * cell;
        let cy = y + row as f64 * cell;
        let surface = &covers[idx % covers.len()];
        draw_surface_cover_fit(cr, surface, cx, cy, cell, cell);
    }

    let _ = cr.save();
    set_rgb(cr, colors.rule);
    cr.set_line_width(0.5);
    cr.rectangle(x, y, size, size);
    let _ = cr.stroke();
    let _ = cr.restore();
}

fn draw_surface_cover_fit(
    cr: &cairo::Context,
    surface: &cairo::ImageSurface,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) {
    let sw = f64::from(surface.width());
    let sh = f64::from(surface.height());
    if sw <= 0.0 || sh <= 0.0 {
        return;
    }
    let scale = (w / sw).max(h / sh);
    let draw_w = sw * scale;
    let draw_h = sh * scale;
    let dx = x + (w - draw_w) / 2.0;
    let dy = y + (h - draw_h) / 2.0;

    let _ = cr.save();
    cr.rectangle(x, y, w, h);
    cr.clip();
    cr.translate(dx, dy);
    cr.scale(scale, scale);
    let _ = cr.set_source_surface(surface, 0.0, 0.0);
    let _ = cr.paint();
    let _ = cr.restore();
}

fn draw_page_footer(
    cr: &cairo::Context,
    colors: ThemeColors,
    x: f64,
    width: f64,
    y: f64,
    page: usize,
    total: usize,
) {
    set_rgb(cr, colors.text_secondary);
    let label = tr_format!(
        gettext("Page {page} of {total}"),
        page = page,
        total = total
    );
    draw_text_right(cr, &label, x + width, y, 7.8, cairo::FontWeight::Normal);
}

fn draw_text_ellipsized(
    cr: &cairo::Context,
    text: &str,
    x: f64,
    y: f64,
    max_width: f64,
    font_size: f64,
    weight: cairo::FontWeight,
) {
    cr.select_font_face("Sans", cairo::FontSlant::Normal, weight);
    cr.set_font_size(font_size);

    let fit = ellipsize_text(cr, text, max_width);
    cr.move_to(x, y);
    let _ = cr.show_text(&fit);
}

fn draw_text_right(
    cr: &cairo::Context,
    text: &str,
    right_x: f64,
    y: f64,
    font_size: f64,
    weight: cairo::FontWeight,
) {
    cr.select_font_face("Sans", cairo::FontSlant::Normal, weight);
    cr.set_font_size(font_size);
    let width = cr.text_extents(text).map_or(0.0, |ext| ext.width());
    cr.move_to(right_x - width, y);
    let _ = cr.show_text(text);
}

fn ellipsize_text(cr: &cairo::Context, text: &str, max_width: f64) -> String {
    if max_width <= 0.0 {
        return String::new();
    }
    if cr
        .text_extents(text)
        .is_ok_and(|ext| ext.width() <= max_width)
    {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let mut candidate: String = chars[..mid].iter().collect();
        candidate.push('…');
        if cr
            .text_extents(&candidate)
            .is_ok_and(|ext| ext.width() <= max_width)
        {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let mut result: String = chars[..lo].iter().collect();
    if lo < chars.len() {
        result.push('…');
    }
    result
}

fn set_rgb(cr: &cairo::Context, (r, g, b): (f64, f64, f64)) {
    cr.set_source_rgb(r, g, b);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_doc(track_count: usize, cover_count: usize) -> PrintDocument {
        let tracks = (1..=track_count)
            .map(|i| PrintTrack {
                index: i,
                title: format!("Canción de prueba número {i}"),
                artist: "Artista de prueba".to_owned(),
                album: "Álbum de prueba".to_owned(),
                duration_seconds: 185 + (i as u64 % 60),
                track_number: Some(i as u32),
            })
            .collect();
        let covers = (0..cover_count)
            .map(|_| {
                cairo::ImageSurface::create(cairo::Format::ARgb32, 32, 32).expect("image surface")
            })
            .collect();
        PrintDocument {
            title: "Lista de prueba".to_owned(),
            subtitle: "Artista de prueba".to_owned(),
            year: Some(2026),
            tracks,
            covers,
        }
    }

    #[test]
    fn cd_dimensions_are_120mm_in_points() {
        assert!((CD_SIZE_PT - 340.157_480_314_960_65).abs() < 0.01);
    }

    #[test]
    fn mosaic_grid_side_scales_with_cover_count() {
        assert_eq!(mosaic_grid_side(0), 0);
        assert_eq!(mosaic_grid_side(1), 1);
        assert_eq!(mosaic_grid_side(2), 2);
        assert_eq!(mosaic_grid_side(4), 2);
        assert_eq!(mosaic_grid_side(5), 3);
        assert_eq!(mosaic_grid_side(9), 3);
        assert_eq!(mosaic_grid_side(10), 4);
    }

    #[test]
    fn format_duration_handles_minutes_and_hours() {
        assert_eq!(format_duration(0), "0:00");
        assert_eq!(format_duration(65), "1:05");
        assert_eq!(format_duration(3661), "1:01:01");
    }

    #[test]
    fn page_count_matches_each_print_kind() {
        let doc = sample_doc(60, 4);
        assert_eq!(page_count(&doc, PrintKind::CdJewelCase, 842.0), 2);
        assert!(page_count(&doc, PrintKind::SongListing, 842.0) >= 2);
        assert!(page_count(&doc, PrintKind::AlbumBooklet, 842.0) >= 2);
    }

    #[test]
    fn render_all_kinds_and_themes_on_image_surface_succeeds() {
        let doc = sample_doc(24, 4);
        let surface =
            cairo::ImageSurface::create(cairo::Format::ARgb32, 595, 842).expect("surface");
        let cr = cairo::Context::new(&surface).expect("context");
        for kind in PrintKind::ALL {
            for theme in PrintTheme::ALL {
                let pages = page_count(&doc, kind, 842.0);
                for page in 0..pages {
                    render_page(&cr, &doc, kind, theme, page, 595.0, 842.0);
                }
            }
        }
        assert_eq!(cr.status(), Ok(()));
    }
}
