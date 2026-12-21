// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: presentación de portadas, fechas y tiempos de podcasts.
use gtk::{glib, prelude::*};

type CoverKey = (std::path::PathBuf, i32, Option<std::time::SystemTime>);
thread_local! {
    static COVER_CACHE: std::cell::RefCell<std::collections::HashMap<CoverKey, gtk::gdk::Texture>> = std::cell::RefCell::new(std::collections::HashMap::new());
}
use sustain_i18n::gettext;

pub(super) fn cover(path: Option<&std::path::Path>, size: i32) -> gtk::Widget {
    // Sustain300e: decodificacion diferida fuera del hilo GTK, cache acotada por tamano.
    if let Some(path) = path {
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&cover(None, size)));
        let path = path.to_path_buf();
        let started = std::cell::Cell::new(false);
        overlay.connect_map(move |overlay| {
            if started.replace(true) {
                return;
            }
            let key = (
                path.clone(),
                size,
                std::fs::metadata(&path).and_then(|m| m.modified()).ok(),
            );
            if let Some(texture) = COVER_CACHE.with(|cache| cache.borrow().get(&key).cloned()) {
                overlay.set_child(Some(&gtk::Image::from_paintable(Some(&texture))));
                return;
            }
            let (tx, rx) = async_channel::bounded(1);
            let path = path.clone();
            std::thread::spawn(move || {
                let texture = gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(path, size, size, true)
                    .ok()
                    .map(|pixbuf| gtk::gdk::Texture::for_pixbuf(&pixbuf));
                let _ = tx.send_blocking(texture);
            });
            let weak = overlay.downgrade();
            glib::spawn_future_local(async move {
                if let Ok(Some(texture)) = rx.recv().await {
                    COVER_CACHE.with(|cache| {
                        let mut cache = cache.borrow_mut();
                        if cache.len() >= 64 {
                            cache.clear();
                        }
                        cache.insert(key, texture.clone());
                    });
                    if let Some(overlay) = weak.upgrade() {
                        let image = gtk::Image::from_paintable(Some(&texture));
                        image.set_size_request(size, size);
                        overlay.set_child(Some(&image));
                    }
                }
            });
        });
        overlay.set_size_request(size, size);
        return overlay.upcast();
    }
    let area = gtk::DrawingArea::new();
    area.set_content_width(size);
    area.set_content_height(size);
    area.set_size_request(size, size);
    area.add_css_class("podcast-artwork-placeholder");
    area.set_draw_func(|area, cr, width, height| {
        let color = area.color();
        let size = f64::from(width.min(height));
        cr.scale(size / 100.0, size / 100.0);
        cr.set_source_rgba(
            f64::from(color.red()),
            f64::from(color.green()),
            f64::from(color.blue()),
            0.12,
        );
        cr.rectangle(0.0, 0.0, 100.0, 100.0);
        let _ = cr.fill();
        cr.set_source_rgba(
            f64::from(color.red()),
            f64::from(color.green()),
            f64::from(color.blue()),
            0.85,
        );
        cr.set_line_width(4.0);
        cr.arc(50.0, 50.0, 30.0, 0.0, std::f64::consts::TAU);
        let _ = cr.stroke();
        cr.move_to(50.0, 34.0);
        cr.line_to(50.0, 57.0);
        cr.move_to(38.0, 52.0);
        cr.curve_to(38.0, 70.0, 62.0, 70.0, 62.0, 52.0);
        cr.move_to(50.0, 65.0);
        cr.line_to(50.0, 73.0);
        let _ = cr.stroke();
    });
    area.upcast()
}

pub(super) fn bounded_label(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_max_width_chars(40);
    // Sustain300e: un globo con una descripción entera tapaba lo de alrededor.
    label.set_tooltip_text((text.chars().count() <= 160).then_some(text));
    label
}

pub(super) fn format_duration(seconds: u64) -> String {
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

pub(super) fn format_date(
    value: &str,
    today: chrono::NaiveDate,
    zone: &impl chrono::TimeZone,
) -> String {
    use chrono::Datelike;
    let date = chrono::DateTime::parse_from_rfc2822(value)
        .or_else(|_| chrono::DateTime::parse_from_rfc3339(value))
        .map(|date| date.with_timezone(zone).date_naive())
        .ok()
        .or_else(|| chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").ok());
    let Some(date) = date else {
        return gettext("Unknown date");
    };
    if date == today {
        return gettext("Today");
    }
    if Some(date) == today.pred_opt() {
        return gettext("Yesterday");
    }
    let months = [
        gettext("Jan"),
        gettext("Feb"),
        gettext("Mar"),
        gettext("Apr"),
        gettext("May"),
        gettext("Jun"),
        gettext("Jul"),
        gettext("Aug"),
        gettext("Sep"),
        gettext("Oct"),
        gettext("Nov"),
        gettext("Dec"),
    ];
    format!(
        "{} {} {}",
        date.day(),
        months[date.month0() as usize],
        date.year()
    )
}
