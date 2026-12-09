// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

use gtk::prelude::*;
use std::cell::RefCell;

// Sustain300e: la ventana principal sobrevive a la X; el foco de las auxiliares no la sustituye.
#[derive(Default)]
pub(crate) struct PrimaryWindow(RefCell<Option<gtk::ApplicationWindow>>);

impl PrimaryWindow {
    pub(crate) fn set(&self, window: &gtk::ApplicationWindow) {
        window.set_hide_on_close(true);
        self.0.replace(Some(window.clone()));
    }

    pub(crate) fn present(&self) {
        if let Some(window) = self.0.borrow().as_ref() {
            window.present();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activation_recovers_hidden_primary_with_secondary_windows() {
        crate::test_support::with_gtk(|| {
            let app = gtk::Application::builder()
                .application_id("io.github.open_sustain.PrimaryWindowTest")
                .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
                .build();
            app.register(None::<&gtk::gio::Cancellable>)
                .expect("registrar prueba");
            let main = gtk::ApplicationWindow::builder().application(&app).build();
            let primary = PrimaryWindow::default();
            primary.set(&main);
            app.connect_activate(move |_| primary.present());
            let shortcuts = gtk::Window::builder().application(&app).build();
            let mini = gtk::ApplicationWindow::builder().application(&app).build();
            for secondary in [shortcuts, mini.upcast::<gtk::Window>()] {
                main.present();
                secondary.present();
                main.close();
                assert!(!main.is_visible());
                app.activate();
                assert!(main.is_visible());
                assert_eq!(app.windows().len(), 3, "recupera la misma ventana");
            }
            for window in app.windows() {
                window.destroy();
            }
        });
    }
}
