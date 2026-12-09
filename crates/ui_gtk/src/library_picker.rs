// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: selector previo a abrir la base; cancelar no abre otra biblioteca.

use gtk::{gdk, gio, glib, prelude::*};
use std::{cell::RefCell, path::PathBuf, rc::Rc};
use sustain_i18n::gettext;

/// `None`: arranque habitual; error vacío: el usuario canceló el selector.
pub fn choose_library_at_startup(requested: bool) -> Result<Option<PathBuf>, String> {
    crate::initialize_gio_vfs();
    gtk::init().map_err(|e| e.to_string())?;
    let shift = gdk::Display::default()
        .and_then(|d| d.default_seat())
        .and_then(|s| s.keyboard())
        .is_some_and(|k| k.modifier_state().contains(gdk::ModifierType::SHIFT_MASK));
    if !requested && !shift {
        return Ok(None);
    }
    let window = gtk::Window::builder()
        .title(gettext("Choose Library"))
        .modal(true)
        .default_width(480)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 16);
    content.set_margin_top(20);
    content.set_margin_bottom(20);
    content.set_margin_start(20);
    content.set_margin_end(20);
    let label = gtk::Label::new(Some(&gettext(
        "Choose an existing SQLite library or create a new one.",
    )));
    label.set_wrap(true);
    content.append(&label);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::End);
    let cancel = gtk::Button::with_label(&gettext("Cancel"));
    buttons.append(&cancel);
    content.append(&buttons);
    window.set_child(Some(&content));
    let loop_ = glib::MainLoop::new(None, false);
    let selected = Rc::new(RefCell::new(None));
    let loop_for_close = loop_.clone();
    window.connect_close_request(move |_| {
        loop_for_close.quit();
        glib::Propagation::Proceed
    });
    let weak = window.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(window) = weak.upgrade() {
            window.close();
        }
    });
    for (creating, title) in [
        (true, gettext("Create Library\u{2026}")),
        (false, gettext("Choose Library\u{2026}")),
    ] {
        let button = gtk::Button::with_label(&title);
        let selected = selected.clone();
        let weak = window.downgrade();
        let loop_ = loop_.clone();
        let label = label.clone();
        button.connect_clicked(move |_| {
            let Some(parent) = weak.upgrade() else { return; };
            let picker = gtk::FileDialog::builder().title(if creating { gettext("Create Library") } else { gettext("Choose Library") }).modal(true).build();
            let selected = selected.clone(); let loop_ = loop_.clone(); let label = label.clone();
            let parent_for_callback = parent.downgrade();
            let callback = move |result: Result<gio::File, glib::Error>| {
                let Some(path) = result.ok().and_then(|file| file.path()) else { return; };
                if creating && path.exists() {
                    label.set_text(&gettext("That file already exists. Choose another name or open it with Choose Library.")); return;
                }
                selected.replace(Some(path));
                if let Some(parent) = parent_for_callback.upgrade() { parent.close(); }
                loop_.quit();
            };
            if creating { picker.set_initial_name(Some("library.sqlite")); picker.save(Some(&parent), None::<&gio::Cancellable>, callback); }
            else { picker.open(Some(&parent), None::<&gio::Cancellable>, callback); }
        });
        buttons.append(&button);
    }
    window.present();
    loop_.run();
    let result = selected.borrow_mut().take();
    result.map(Some).ok_or_else(String::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelling_startup_picker_does_not_fall_back_to_the_default_library() {
        crate::test_support::with_gtk(|| {
            glib::idle_add_local_once(|| {
                for window in gtk::Window::list_toplevels() {
                    if let Ok(window) = window.downcast::<gtk::Window>()
                        && window.title().as_deref() == Some(gettext("Choose Library").as_str())
                    {
                        window.close();
                    }
                }
            });
            assert_eq!(choose_library_at_startup(true), Err(String::new()));
        });
    }
}
