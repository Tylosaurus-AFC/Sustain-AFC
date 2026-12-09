// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

pub(crate) fn install_app_css() {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(include_str!("app.css"));

    // Sustain300e: por encima de la prioridad USER, porque en la 300e el tema
    // (WhiteSur) está en ~/.config/gtk-4.0/gtk.css (prioridad USER) y, si no,
    // su relleno de celdas de 8 px partía las filas de la tabla en "píldoras".
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_USER,
        );
    }
}
