// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

use std::{fs, path::Path};

use gtk::prelude::*;
use sustain_app_runtime::Track;
use sustain_i18n::gettext;

use super::{
    form::attach_readonly_field,
    format::{
        format_channels, format_duration_label, format_kind, format_modified, format_optional_unit,
        format_sample_rate, format_size_label,
    },
};

pub(super) struct FilePage {
    pub(super) widget: gtk::Box,
}

impl FilePage {
    pub(super) fn new(track: &Track, absolute_path: Option<&Path>) -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 6);
        widget.add_css_class("track-info-file");
        widget.set_margin_top(10);
        let page = Self { widget };
        page.reload(track, absolute_path);
        page
    }

    pub(super) fn reload(&self, track: &Track, absolute_path: Option<&Path>) {
        while let Some(child) = self.widget.first_child() {
            self.widget.remove(&child);
        }
        self.widget.append(&build_grid(track, absolute_path));
    }
}

fn build_grid(track: &Track, absolute_path: Option<&Path>) -> gtk::Grid {
    let grid = gtk::Grid::new();
    grid.set_row_spacing(4);
    grid.set_column_spacing(12);
    grid.set_hexpand(true);

    let file_metadata = absolute_path.and_then(|path| fs::metadata(path).ok());

    let mut row: i32 = 0;
    // Sustain300e: un M4A de más de 500 kbps es Apple Lossless, como lo
    // llamaba iTunes (antes salía "Archivo de audio MPEG-4").
    let kind = if absolute_path
        .and_then(|path| path.extension())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("m4a"))
        && track.metadata.bitrate_kbps.is_some_and(|kbps| kbps > 500)
    {
        gettext("Apple Lossless audio file")
    } else {
        format_kind(absolute_path)
    };
    attach_summary_field(&grid, row, &gettext("Kind"), &kind);
    row += 1;
    attach_summary_field(
        &grid,
        row,
        &gettext("Duration"),
        &format_duration_label(track.metadata.duration),
    );
    row += 1;
    attach_summary_field(
        &grid,
        row,
        &gettext("Size"),
        &format_size_label(
            file_metadata
                .as_ref()
                .map(|metadata| metadata.len())
                .or(track.file_size_bytes),
        ),
    );
    row += 1;
    attach_summary_field(
        &grid,
        row,
        &gettext("Bit rate"),
        &format_optional_unit(track.metadata.bitrate_kbps, "kbps"),
    );
    row += 1;
    attach_summary_field(
        &grid,
        row,
        &gettext("Sample rate"),
        &format_sample_rate(track.metadata.sample_rate_hz),
    );
    row += 1;
    attach_summary_field(
        &grid,
        row,
        &gettext("Channels"),
        &format_channels(track.metadata.channels),
    );
    row += 1;
    attach_summary_field(
        &grid,
        row,
        &gettext("Date modified"),
        &format_modified(
            file_metadata
                .as_ref()
                .and_then(|metadata| metadata.modified().ok())
                .or(track.file_modified_at),
        ),
    );
    row += 1;
    attach_summary_field(
        &grid,
        row,
        &gettext("Play count"),
        &crate::status_bar::grouped(track.statistics.play_count),
    );
    row += 1;
    let location_text = absolute_path
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| String::from("\u{2014}"));
    attach_summary_field(&grid, row, &gettext("Location"), &location_text);

    grid
}

// Sustain300e: dos columnas de propiedades, con la ubicacion a todo el ancho.
fn attach_summary_field(grid: &gtk::Grid, row: i32, label: &str, value: &str) {
    let field = gtk::Grid::new();
    field.set_column_spacing(8);
    field.set_hexpand(true);
    field.add_css_class("track-info-summary-field");
    attach_readonly_field(&field, 0, label, value);
    grid.attach(
        &field,
        if row == 8 { 0 } else { row % 2 },
        row / 2,
        if row == 8 { 2 } else { 1 },
        1,
    );
}
