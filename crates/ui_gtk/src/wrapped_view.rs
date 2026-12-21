// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Sustain300e: vista «Wrapped» integrada, como la Store dentro de iTunes. Un servidor local
//! (127.0.0.1, puerto efímero) sirve la web con el historial de `play_events`; con la
//! característica `webview` se muestra en un WebKitGTK dentro de la ventana, y sin ella la
//! vista ofrece abrirla en el navegador (versión pública sin dependencia de WebKit).

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    thread,
};

use gtk::{glib, prelude::*};
use sustain_app_runtime::wrapped::{Idioma, ServidorWrapped, iniciar_servidor};
use sustain_i18n::gettext;
#[cfg(feature = "webview")]
use webkit6::prelude::WebViewExt;

use crate::{SharedRuntime, content_stack::ContentStack, sidebar::PlaylistSidebar};

pub(crate) const WRAPPED_VIEW: &str = "wrapped";

pub(crate) fn install(
    stack: &ContentStack,
    sidebar: &PlaylistSidebar,
    runtime: SharedRuntime,
    database_path: PathBuf,
) {
    let library_root = runtime.borrow().settings().library.path.clone();
    let page = WrappedPage::new(database_path, library_root);
    stack.widget().add_named(&page.root, Some(WRAPPED_VIEW));
    sidebar.add_wrapped_navigation(Rc::new({
        let stack = stack.clone();
        let page = Rc::clone(&page);
        move || {
            stack.set_visible_child_name(WRAPPED_VIEW);
            page.reload();
        }
    }));
}

struct WrappedPage {
    root: gtk::Stack,
    status: gtk::Label,
    #[cfg(feature = "webview")]
    web: webkit6::WebView,
    #[cfg(not(feature = "webview"))]
    open_button: gtk::Button,
    server: RefCell<Option<ServidorWrapped>>,
    generation: Cell<u64>,
    database_path: PathBuf,
    library_root: Option<PathBuf>,
}

impl WrappedPage {
    fn new(database_path: PathBuf, library_root: Option<PathBuf>) -> Rc<Self> {
        let root = gtk::Stack::new();
        root.set_hexpand(true);
        root.set_vexpand(true);

        let waiting = gtk::Box::new(gtk::Orientation::Vertical, 12);
        waiting.set_valign(gtk::Align::Center);
        waiting.set_halign(gtk::Align::Center);
        let spinner = gtk::Spinner::new();
        spinner.set_spinning(true);
        spinner.set_size_request(32, 32);
        waiting.append(&spinner);
        let status = gtk::Label::new(Some(&gettext("Preparing your Wrapped…")));
        status.add_css_class("dim-label");
        status.set_wrap(true);
        waiting.append(&status);
        root.add_named(&waiting, Some("waiting"));

        #[cfg(feature = "webview")]
        let web = {
            let web = webkit6::WebView::new();
            web.set_hexpand(true);
            web.set_vexpand(true);
            // Fondo igual al de la web para que no destelle en blanco al cargar.
            web.set_background_color(&gtk::gdk::RGBA::new(0.043, 0.047, 0.055, 1.0));
            root.add_named(&web, Some("web"));
            web
        };
        #[cfg(not(feature = "webview"))]
        let open_button = {
            let box_ = gtk::Box::new(gtk::Orientation::Vertical, 12);
            box_.set_valign(gtk::Align::Center);
            box_.set_halign(gtk::Align::Center);
            let label = gtk::Label::new(Some(&gettext(
                "Your Wrapped is ready. It opens in your web browser, served only on this computer.",
            )));
            label.set_wrap(true);
            box_.append(&label);
            let button = gtk::Button::with_label(&gettext("Open in browser"));
            button.add_css_class("suggested-action");
            box_.append(&button);
            root.add_named(&box_, Some("web"));
            button
        };

        let page = Rc::new(Self {
            root,
            status,
            #[cfg(feature = "webview")]
            web,
            #[cfg(not(feature = "webview"))]
            open_button,
            server: RefCell::new(None),
            generation: Cell::new(0),
            database_path,
            library_root,
        });
        #[cfg(not(feature = "webview"))]
        {
            let weak = Rc::downgrade(&page);
            page.open_button.connect_clicked(move |_| {
                if let Some(page) = weak.upgrade()
                    && let Some(server) = page.server.borrow().as_ref()
                {
                    let _ = std::process::Command::new("xdg-open")
                        .arg(&server.url)
                        .spawn();
                }
            });
        }
        page
    }

    /// Regenera los datos desde `play_events` (hilo aparte) y muestra el resultado.
    fn reload(self: &Rc<Self>) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        self.status.set_text(&gettext("Preparing your Wrapped…"));
        self.root.set_visible_child_name("waiting");
        let (sender, receiver) = async_channel::bounded::<Result<ServidorWrapped, String>>(1);
        let database = self.database_path.clone();
        let root = self.library_root.clone();
        thread::spawn(move || {
            let _ = sender.send_blocking(iniciar_servidor(
                &database,
                root.as_deref(),
                Idioma::del_entorno(),
            ));
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Ok(result) = receiver.recv().await else {
                return;
            };
            let Some(page) = weak.upgrade() else { return };
            if page.generation.get() != generation {
                return; // llegó otra carga después; este servidor se suelta solo.
            }
            match result {
                Ok(server) => {
                    #[cfg(feature = "webview")]
                    page.web.load_uri(&server.url);
                    *page.server.borrow_mut() = Some(server);
                    page.root.set_visible_child_name("web");
                }
                Err(error) => {
                    eprintln!("sustain: Wrapped: {error}");
                    page.status.set_text(&format!(
                        "{} {error}",
                        gettext("Could not prepare your Wrapped:")
                    ));
                }
            }
        });
    }
}
