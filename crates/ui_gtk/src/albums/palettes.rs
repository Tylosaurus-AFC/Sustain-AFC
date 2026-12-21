// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: portado de upstream 4640094b (`crates/ui_gtk/src/artists/palettes.rs`).
//! Proveedor CSS único para teñir los bloques de álbum en la vista de Artistas
//! con la paleta derivada de cada carátula.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt::Write;
use std::rc::Rc;

use gtk::{gdk, glib};

use crate::albums::detail::palette_css;
use crate::artwork_color::ArtworkPalette;

#[derive(Clone, Default)]
pub(super) struct SectionPalettes {
    inner: Rc<Inner>,
}

#[derive(Default)]
struct Inner {
    provider: gtk::CssProvider,
    display: RefCell<Option<gdk::Display>>,
    shown: RefCell<HashMap<ArtworkPalette, usize>>,
    sync_queued: Cell<bool>,
}

impl SectionPalettes {
    /// Registra una paleta en uso y devuelve la clase CSS que tiñe el bloque.
    pub(super) fn acquire(&self, palette: ArtworkPalette) -> String {
        let mut shown = self.inner.shown.borrow_mut();
        let count = shown.entry(palette).or_default();
        *count += 1;
        if *count == 1 {
            self.queue_sync();
        }
        palette_class(palette)
    }

    /// Libera todas las paletas activas (al cambiar de artista/género/compositor).
    pub(super) fn clear(&self) {
        let mut shown = self.inner.shown.borrow_mut();
        if !shown.is_empty() {
            shown.clear();
            drop(shown);
            self.queue_sync();
        }
    }

    fn queue_sync(&self) {
        if self.inner.sync_queued.replace(true) {
            return;
        }
        let inner = Rc::downgrade(&self.inner);
        glib::idle_add_local_full(glib::Priority::HIGH_IDLE, move || {
            if let Some(inner) = inner.upgrade() {
                inner.sync_queued.set(false);
                inner.sync();
            }
            glib::ControlFlow::Break
        });
    }

    #[cfg(test)]
    fn css(&self) -> String {
        self.inner.css()
    }
}

impl Inner {
    fn sync(&self) {
        self.provider.load_from_string(&self.css());
        if self.display.borrow().is_none()
            && let Some(display) = gdk::Display::default()
        {
            gtk::style_context_add_provider_for_display(
                &display,
                &self.provider,
                gtk::STYLE_PROVIDER_PRIORITY_USER + 2,
            );
            self.display.replace(Some(display));
        }
    }

    fn css(&self) -> String {
        let mut css = String::new();
        for &palette in self.shown.borrow().keys() {
            let scope = format!(".{}", palette_class(palette));
            let _infallible = write!(css, "{}", palette_css(&scope, &scope, palette));
        }
        css
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(display) = self.display.take() {
            gtk::style_context_remove_provider_for_display(&display, &self.provider);
        }
    }
}

fn palette_class(palette: ArtworkPalette) -> String {
    let hex = |css: String| css.trim_start_matches('#').to_owned();
    format!(
        "artist-album-palette-{}-{}-{}",
        hex(palette.background_css()),
        hex(palette.foreground_css()),
        hex(palette.secondary_css()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artwork_color::{ArtworkPaletteComponents, RgbColorComponents};

    fn palette(red: u8) -> ArtworkPalette {
        let color = |red| RgbColorComponents {
            red,
            green: 0x20,
            blue: 0x30,
        };
        ArtworkPalette::from_components(ArtworkPaletteComponents {
            background: color(red),
            foreground: color(0xff),
            secondary: color(0xcc),
            accent: color(0x80),
        })
    }

    #[test]
    fn a_palette_is_styled_while_shown_and_cleared_on_group_change() {
        crate::test_support::with_gtk(|| {
            let palettes = SectionPalettes::default();
            let class = palettes.acquire(palette(0x10));
            assert_eq!(class, "artist-album-palette-102030-ff2030-cc2030");
            assert!(palettes.css().contains(&format!(".{class} {{")));
            palettes.clear();
            assert!(palettes.css().is_empty());
        });
    }
}
