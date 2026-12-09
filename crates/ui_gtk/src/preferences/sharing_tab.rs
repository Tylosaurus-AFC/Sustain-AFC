// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

// Sustain300e: compartir por DAAP estilo Preferencias → Compartir de iTunes;
// los cambios se aplican al pulsar el botón de aplicar.
use super::super::{ApplicationCommand, command_controller::SharedCommandController};
use super::{HELPER_MAX_WIDTH_CHARS, HELPER_MIN_WIDTH_CHARS, form_row, section_separator};
use gtk::prelude::*;
use sustain_i18n::gettext;

#[cfg_attr(not(test), allow(dead_code))]
struct SharingWidgets {
    root: gtk::Box,
    enabled: gtk::CheckButton,
    options_box: gtk::Box,
    entire_radio: gtk::CheckButton,
    selected_radio: gtk::CheckButton,
    playlists_frame: gtk::Box,
    protected: gtk::CheckButton,
    password: gtk::PasswordEntry,
}

fn build_widgets(controller: SharedCommandController) -> SharingWidgets {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.add_css_class("sharing-preferences-page");
    content.set_margin_top(20);
    content.set_margin_bottom(20);
    content.set_margin_start(24);
    content.set_margin_end(24);

    // Sustain300e: cabecera estilo Compartir en Casa de iTunes.
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    header.add_css_class("sharing-header");
    let icon = gtk::Image::from_icon_name("go-home-symbolic");
    icon.set_pixel_size(32);
    icon.add_css_class("sharing-header-icon");
    header.append(&icon);

    let header_text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    header_text.set_valign(gtk::Align::Center);
    let title = gtk::Label::new(Some(&gettext("Local Network Sharing")));
    title.set_xalign(0.0);
    title.add_css_class("sharing-header-title");
    let subtitle = gtk::Label::new(Some(&gettext(
        "Share your library with other computers on your local network over DAAP.",
    )));
    subtitle.set_xalign(0.0);
    subtitle.set_wrap(true);
    subtitle.set_width_chars(HELPER_MIN_WIDTH_CHARS);
    subtitle.set_max_width_chars(HELPER_MAX_WIDTH_CHARS);
    subtitle.add_css_class("preference-helper");
    header_text.append(&title);
    header_text.append(&subtitle);
    header.append(&header_text);
    content.append(&header);

    let initial = controller.runtime().borrow().settings().sharing.clone();

    let enabled = gtk::CheckButton::with_label(&gettext("Share my library on the local network"));
    enabled.set_active(initial.enabled);
    content.append(&enabled);

    // Contenedor de opciones dependientes del interruptor maestro
    let options_box = gtk::Box::new(gtk::Orientation::Vertical, 12);
    options_box.set_sensitive(initial.enabled);

    // Ámbito de biblioteca (toda la biblioteca vs listas seleccionadas, como iTunes)
    let scope_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
    scope_box.set_hexpand(true);

    let entire_radio = gtk::CheckButton::with_label(&gettext("Share entire library"));
    let selected_radio = gtk::CheckButton::with_label(&gettext("Share selected playlists"));
    selected_radio.set_group(Some(&entire_radio));
    entire_radio.set_active(!initial.selected_only);
    selected_radio.set_active(initial.selected_only);

    scope_box.append(&entire_radio);
    scope_box.append(&selected_radio);

    let lists = gtk::Box::new(gtk::Orientation::Vertical, 2);
    lists.set_margin_top(4);
    lists.set_margin_bottom(4);
    lists.set_margin_start(6);
    lists.set_margin_end(6);
    let mut choices = Vec::new();
    let sharing_lists = controller.runtime().borrow().sharing_lists();
    if sharing_lists.is_empty() {
        let empty = gtk::Label::new(Some(&gettext("No playlists available")));
        empty.set_xalign(0.0);
        empty.set_margin_top(8);
        empty.set_margin_bottom(8);
        empty.set_margin_start(6);
        empty.add_css_class("preference-helper");
        lists.append(&empty);
    } else {
        for list in sharing_lists {
            let check = gtk::CheckButton::with_label(&list.name);
            check.set_active(initial.playlists.contains(&list.id));
            if let Some(label) = check.child().and_downcast::<gtk::Label>() {
                label.set_ellipsize(gtk::pango::EllipsizeMode::End);
                label.set_max_width_chars(34);
            }
            lists.append(&check);
            choices.push((list.id, check));
        }
    }

    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .min_content_height(78)
        .max_content_height(126)
        .child(&lists)
        .build();
    let playlists_frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
    playlists_frame.add_css_class("sharing-playlists-frame");
    playlists_frame.set_margin_start(28);
    playlists_frame.append(&scroll);
    playlists_frame.set_sensitive(initial.selected_only);
    scope_box.append(&playlists_frame);

    options_box.append(&form_row(&gettext("Share:"), &scope_box));

    options_box.append(&section_separator());

    // Nombre compartido y contraseña alineados en dos columnas como iTunes
    let name = gtk::Entry::new();
    name.set_text(&initial.name);
    name.set_max_length(63);
    name.set_hexpand(true);
    options_box.append(&form_row(&gettext("Shared name:"), &name));

    let password_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
    password_box.set_hexpand(true);
    let protected = gtk::CheckButton::with_label(&gettext("Require a password"));
    protected.set_active(initial.password_required);
    let password = gtk::PasswordEntry::builder()
        .show_peek_icon(true)
        .hexpand(true)
        .build();
    password.set_tooltip_text(Some(&gettext(
        "Leave blank to keep the password stored in the system keyring",
    )));
    password.set_sensitive(initial.password_required);
    password_box.append(&protected);
    password_box.append(&password);
    options_box.append(&form_row(&gettext("Password:"), &password_box));

    content.append(&options_box);

    // Sincronización de sensibilidad entre controles
    let options_for_master = options_box.clone();
    enabled.connect_toggled(move |b| {
        options_for_master.set_sensitive(b.is_active());
    });

    let frame_for_scope = playlists_frame.clone();
    selected_radio.connect_toggled(move |b| {
        frame_for_scope.set_sensitive(b.is_active());
    });

    let password_for_toggle = password.clone();
    protected.connect_toggled(move |b| {
        password_for_toggle.set_sensitive(b.is_active());
    });

    content.append(&section_separator());

    // Pie de página con nota DAAP a la izquierda y botón Aplicar a la derecha
    let footer = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    let hint = gtk::Label::new(Some(&gettext(
        "DAAP on port 3689. Changes take effect after applying; reconnect clients to refresh the library.",
    )));
    hint.add_css_class("preference-helper");
    hint.set_xalign(0.0);
    hint.set_hexpand(true);
    hint.set_wrap(true);
    hint.set_width_chars(HELPER_MIN_WIDTH_CHARS);
    hint.set_max_width_chars(40);
    footer.append(&hint);

    let apply = gtk::Button::with_label(&gettext("Apply sharing settings"));
    apply.add_css_class("suggested-action");
    apply.set_valign(gtk::Align::Center);
    footer.append(&apply);
    content.append(&footer);

    let enabled_for_apply = enabled.clone();
    let selected_for_apply = selected_radio.clone();
    let protected_for_apply = protected.clone();
    let password_for_apply = password.clone();
    apply.connect_clicked(move |button| {
        let mut settings = controller.runtime().borrow().settings().clone();
        settings.sharing.enabled = enabled_for_apply.is_active();
        settings.sharing.name = name.text().to_string();
        settings.sharing.selected_only = selected_for_apply.is_active();
        settings.sharing.password_required = protected_for_apply.is_active();
        settings.sharing.playlists = choices
            .iter()
            .filter(|(_, b)| b.is_active())
            .map(|(id, _)| *id)
            .collect();
        let sharing = settings.sharing;
        let secret = password_for_apply.text().to_string();
        password_for_apply.set_text("");
        button.set_sensitive(false);
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let result = if secret.is_empty() {
                Ok(())
            } else {
                sustain_app_runtime::sharing::store_password(&secret)
            };
            let _ = tx.send_blocking(result);
        });
        let controller = controller.clone();
        let button = button.clone();
        gtk::glib::spawn_future_local(async move {
            if matches!(rx.recv().await, Ok(Ok(()))) {
                let mut settings = controller.runtime().borrow().settings().clone();
                let unchanged = settings.sharing == sharing;
                settings.sharing = sharing;
                let _ = controller.dispatch(ApplicationCommand::UpdateSettings(settings));
                // También permite reintentar tras desbloquear el llavero o liberar el puerto.
                if unchanged {
                    controller.runtime().borrow_mut().restart_sharing();
                }
            } else {
                controller
                    .runtime()
                    .borrow_mut()
                    .push_persistent_notification(
                        sustain_app_runtime::NotificationCategory::Command,
                        sustain_app_runtime::NotificationSeverity::Error,
                        gettext("The sharing password could not be saved in the system keyring."),
                        false,
                    );
            }
            button.set_sensitive(true);
        });
    });

    SharingWidgets {
        root: content,
        enabled,
        options_box,
        entire_radio,
        selected_radio,
        playlists_frame,
        protected,
        password,
    }
}

pub(super) fn build(controller: SharedCommandController) -> gtk::Widget {
    build_widgets(controller).root.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sharing_page_fits_touchscreen() {
        crate::test_support::with_gtk(|| {
            let runtime = std::rc::Rc::new(std::cell::RefCell::new(
                sustain_app_runtime::ApplicationRuntime::new(),
            ));
            let controller =
                std::rc::Rc::new(crate::command_controller::UiCommandController::new(runtime));
            let page = build(controller);
            let (_, width, _, _) = page.measure(gtk::Orientation::Horizontal, -1);
            let (_, height, _, _) = page.measure(gtk::Orientation::Vertical, 560);
            assert!(width <= 1200, "ancho: {width}");
            assert!(height <= 640, "alto sin cabecera: {height}");
        });
    }

    #[test]
    fn sharing_controls_follow_master_and_scope_toggles() {
        crate::test_support::with_gtk(|| {
            let runtime = std::rc::Rc::new(std::cell::RefCell::new(
                sustain_app_runtime::ApplicationRuntime::new(),
            ));
            let controller =
                std::rc::Rc::new(crate::command_controller::UiCommandController::new(runtime));
            let w = build_widgets(controller);

            w.enabled.set_active(false);
            assert!(!w.options_box.is_sensitive());

            w.enabled.set_active(true);
            assert!(w.options_box.is_sensitive());

            w.entire_radio.set_active(true);
            assert!(!w.playlists_frame.is_sensitive());

            w.selected_radio.set_active(true);
            assert!(w.playlists_frame.is_sensitive());

            w.protected.set_active(false);
            assert!(!w.password.is_sensitive());

            w.protected.set_active(true);
            assert!(w.password.is_sensitive());
        });
    }
}
