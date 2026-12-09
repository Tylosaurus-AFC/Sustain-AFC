// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e: selector de salida de audio (equipo local o dispositivos Google Cast) en la barra superior.

use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;
use sustain_app_runtime::{CastDevice, OutputTarget, discover_cast_devices};
use sustain_i18n::gettext;

use crate::{PlaybackChangedCallback, SharedRuntime};

const CAST_ACTIVE_CLASS: &str = "cast-output-active";
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(3);

/// Crea el botón de menú de selección de salida de audio (local / Google Cast).
pub(crate) fn build_cast_button() -> gtk::MenuButton {
    let button = gtk::MenuButton::new();
    button.set_icon_name("audio-speakers-symbolic");
    button.set_tooltip_text(Some(&gettext("Audio output (Google Cast)")));
    button.add_css_class("flat");
    button.set_valign(gtk::Align::Center);
    button
}

/// Conecta el popover de dispositivos Google Cast al botón de salida.
pub(crate) fn connect_cast_button(
    button: &gtk::MenuButton,
    runtime: &SharedRuntime,
    playback_changed: PlaybackChangedCallback,
) {
    let popover = gtk::Popover::new();
    popover.set_has_arrow(true);

    let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
    root.set_margin_top(8);
    root.set_margin_bottom(8);
    root.set_margin_start(8);
    root.set_margin_end(8);
    root.set_width_request(240);

    let header_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let title = gtk::Label::new(Some(&gettext("Audio Output")));
    title.add_css_class("heading");
    title.set_halign(gtk::Align::Start);
    title.set_hexpand(true);

    let spinner = gtk::Spinner::new();
    let refresh_btn = gtk::Button::from_icon_name("view-refresh-symbolic");
    refresh_btn.add_css_class("flat");
    refresh_btn.set_tooltip_text(Some(&gettext("Search for Google Cast devices")));

    header_row.append(&title);
    header_row.append(&spinner);
    header_row.append(&refresh_btn);
    root.append(&header_row);

    let devices_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
    root.append(&devices_box);

    popover.set_child(Some(&root));
    button.set_popover(Some(&popover));

    let populate = {
        let button = button.clone();
        let popover = popover.clone();
        let devices_box = devices_box.clone();
        let runtime = runtime.clone();
        let playback_changed = playback_changed.clone();
        move |discovered: Option<Vec<CastDevice>>| {
            while let Some(child) = devices_box.first_child() {
                devices_box.remove(&child);
            }

            let active = runtime
                .try_borrow()
                .map(|rt| rt.active_output())
                .unwrap_or(OutputTarget::Local);

            sync_button_style(&button, &active);

            // Opción 1: salida local.
            let local_btn = output_row_button(
                &gettext("This computer"),
                None,
                matches!(active, OutputTarget::Local),
            );
            {
                let rt = runtime.clone();
                let pop = popover.clone();
                let btn = button.clone();
                let cb = playback_changed.clone();
                local_btn.connect_clicked(move |_| {
                    if let Ok(mut guard) = rt.try_borrow_mut() {
                        let _ = guard.select_local_output();
                        sync_button_style(&btn, &guard.active_output());
                    }
                    pop.popdown();
                    cb();
                });
            }
            devices_box.append(&local_btn);
            devices_box.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

            match discovered {
                None => {
                    let searching =
                        gtk::Label::new(Some(&gettext("Searching for devices\u{2026}")));
                    searching.add_css_class("dim-label");
                    searching.set_halign(gtk::Align::Start);
                    devices_box.append(&searching);
                }
                Some(list) if list.is_empty() => {
                    let empty = gtk::Label::new(Some(&gettext("No Google Cast devices found")));
                    empty.add_css_class("dim-label");
                    empty.set_halign(gtk::Align::Start);
                    devices_box.append(&empty);
                }
                Some(list) => {
                    for device in list {
                        let is_active =
                            matches!(&active, OutputTarget::Cast(d) if d.id == device.id);
                        let row = output_row_button(&device.name, Some(&device.model), is_active);
                        let rt = runtime.clone();
                        let pop = popover.clone();
                        let btn = button.clone();
                        let cb = playback_changed.clone();
                        row.connect_clicked(move |_| {
                            if let Ok(mut guard) = rt.try_borrow_mut() {
                                let _ = guard.select_cast_output(device.clone());
                                sync_button_style(&btn, &guard.active_output());
                            }
                            pop.popdown();
                            cb();
                        });
                        devices_box.append(&row);
                    }
                }
            }
        }
    };

    let trigger_scan = {
        let spinner = spinner.clone();
        let populate = populate.clone();
        move || {
            spinner.start();
            populate(None);
            let (tx, rx) = async_channel::bounded::<Vec<CastDevice>>(1);
            std::thread::spawn(move || {
                let found = discover_cast_devices(DISCOVERY_TIMEOUT).unwrap_or_default();
                let _ = tx.send_blocking(found);
            });
            let spinner = spinner.clone();
            let populate = populate.clone();
            glib::MainContext::default().spawn_local(async move {
                if let Ok(found) = rx.recv().await {
                    spinner.stop();
                    populate(Some(found));
                } else {
                    spinner.stop();
                }
            });
        }
    };

    {
        let scan = trigger_scan.clone();
        popover.connect_show(move |_| scan());
    }
    {
        let scan = trigger_scan;
        refresh_btn.connect_clicked(move |_| scan());
    }
}

fn output_row_button(name: &str, subtitle: Option<&str>, active: bool) -> gtk::Button {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let text_box = gtk::Box::new(gtk::Orientation::Vertical, 1);
    text_box.set_hexpand(true);

    let title = gtk::Label::new(Some(name));
    title.set_halign(gtk::Align::Start);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    text_box.append(&title);

    if let Some(sub) = subtitle
        && !sub.is_empty()
    {
        let sub_label = gtk::Label::new(Some(sub));
        sub_label.add_css_class("dim-label");
        sub_label.add_css_class("caption");
        sub_label.set_halign(gtk::Align::Start);
        sub_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        text_box.append(&sub_label);
    }

    row.append(&text_box);
    if active {
        let check = gtk::Image::from_icon_name("object-select-symbolic");
        row.append(&check);
    }

    let button = gtk::Button::new();
    button.add_css_class("flat");
    button.set_child(Some(&row));
    button
}

pub(crate) fn sync_button_style(button: &gtk::MenuButton, active: &OutputTarget) {
    match active {
        OutputTarget::Local => {
            button.remove_css_class(CAST_ACTIVE_CLASS);
            button.set_tooltip_text(Some(&gettext("Audio output (Google Cast)")));
        }
        OutputTarget::Cast(device) => {
            button.add_css_class(CAST_ACTIVE_CLASS);
            button.set_tooltip_text(Some(&device.name));
        }
    }
}
