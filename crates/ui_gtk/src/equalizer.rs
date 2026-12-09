// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

use crate::{SharedRuntime, command_controller::SharedCommandController};
use gtk::{glib, prelude::*};
use std::{cell::Cell, rc::Rc};
use sustain_domain::equalizer::{EqualizerSettings, builtin_eq_presets};
use sustain_i18n::gettext;

fn update(
    runtime: &SharedRuntime,
    commands: &SharedCommandController,
    settings: EqualizerSettings,
    persist: bool,
) -> bool {
    let result = if persist {
        runtime.borrow_mut().set_equalizer(settings)
    } else {
        runtime.borrow_mut().preview_equalizer(settings)
    };
    if result.is_err() {
        commands.report_command_warning(gettext("Could not update the equalizer."));
    }
    result.is_ok()
}

pub(crate) fn preset_name(name: &str) -> String {
    match name {
        "Acoustic" => gettext("Acoustic"),
        "Bass Booster" => gettext("Bass Booster"),
        "Bass Reducer" => gettext("Bass Reducer"),
        "Classical" => gettext("Classical"),
        "Dance" => gettext("Dance"),
        "Deep" => gettext("Deep"),
        "Electronic" => gettext("Electronic"),
        "Flat" => gettext("Flat"),
        "Hip-Hop" => gettext("Hip-Hop"),
        "Jazz" => gettext("Jazz"),
        "Latin" => gettext("Latin"),
        "Loudness" => gettext("Loudness"),
        "Lounge" => gettext("Lounge"),
        "Piano" => gettext("Piano"),
        "Pop" => gettext("Pop"),
        "R&B" => gettext("R&B"),
        "Rock" => gettext("Rock"),
        "Small Speakers" => gettext("Small Speakers"),
        "Spoken Word" => gettext("Spoken Word"),
        "Treble Booster" => gettext("Treble Booster"),
        "Treble Reducer" => gettext("Treble Reducer"),
        "Vocal Booster" => gettext("Vocal Booster"),
        _ => name.to_owned(),
    }
}

pub(crate) fn new_selector(empty_label: &str) -> gtk::DropDown {
    let selector = gtk::DropDown::new(Some(gtk::StringList::new(&[])), None::<gtk::Expression>);
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("list item");
        let label = gtk::Label::new(None);
        label.set_height_request(40);
        label.set_xalign(0.0);
        item.set_child(Some(&label));
    });
    let empty_label = empty_label.to_owned();
    factory.connect_bind(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("list item");
        let value = item
            .item()
            .and_downcast::<gtk::StringObject>()
            .expect("preset name")
            .string();
        let label = item.child().and_downcast::<gtk::Label>().expect("label");
        label.set_label(&if value.is_empty() {
            empty_label.clone()
        } else {
            preset_name(&value)
        });
    });
    selector.set_size_request(40, 40);
    selector.set_factory(Some(&factory));
    selector.set_list_factory(Some(&factory));
    selector
}

pub(crate) fn append(combo: &gtk::DropDown, name: &str) {
    combo
        .model()
        .and_downcast::<gtk::StringList>()
        .expect("preset model")
        .append(name);
}
pub(crate) fn clear(combo: &gtk::DropDown) {
    let model = combo
        .model()
        .and_downcast::<gtk::StringList>()
        .expect("preset model");
    model.splice(0, model.n_items(), &[]);
}
pub(crate) fn active_id(combo: &gtk::DropDown) -> Option<String> {
    combo
        .selected_item()
        .and_downcast::<gtk::StringObject>()
        .map(|item| item.string().to_string())
}
pub(crate) fn select(combo: &gtk::DropDown, name: &str) {
    let model = combo
        .model()
        .and_downcast::<gtk::StringList>()
        .expect("preset model");
    if let Some(index) =
        (0..model.n_items()).find(|&index| model.string(index).as_deref() == Some(name))
    {
        combo.set_selected(index);
    }
}
pub(crate) fn fill_presets(combo: &gtk::DropDown, settings: &EqualizerSettings) {
    for (name, _) in builtin_eq_presets() {
        append(combo, name);
    }
    for name in settings.custom.keys() {
        append(combo, name);
    }
}

// Sustain300e: ventana compacta estilo iTunes (Preamp | escala dB | 10 bandas),
// adaptada al tema claro/oscuro y a la pantalla táctil de la 300e.
fn draw_eq_grid(area: &gtk::DrawingArea, cr: &gtk::cairo::Context, width: i32, height: i32) {
    let w = f64::from(width);
    let h = f64::from(height);
    if w <= 1.0 || h <= 1.0 {
        return;
    }
    // Margen superior/inferior para alinear con el recorrido real de los deslizadores
    // (dejando espacio abajo para las etiquetas de frecuencia 32..16K).
    let top_pad = 14.0;
    let bottom_pad = 36.0;
    let track_h = (h - top_pad - bottom_pad).max(1.0);
    let y_for_db = |db: f64| -> f64 {
        let norm = (12.0 - db.clamp(-12.0, 12.0)) / 24.0;
        top_pad + norm * track_h
    };

    #[allow(deprecated)]
    let ctx = area.style_context();
    #[allow(deprecated)]
    let fg = ctx
        .lookup_color("theme_fg_color")
        .or_else(|| ctx.lookup_color("window_fg_color"))
        .unwrap_or(gtk::gdk::RGBA::new(0.5, 0.5, 0.5, 1.0));
    for db in [12.0, 6.0, 0.0, -6.0, -12.0] {
        let y = y_for_db(db).round() + 0.5;
        let alpha = if db == 0.0 { 0.28 } else { 0.12 };
        cr.set_source_rgba(
            f64::from(fg.red()),
            f64::from(fg.green()),
            f64::from(fg.blue()),
            alpha,
        );
        cr.set_line_width(if db == 0.0 { 1.25 } else { 1.0 });
        cr.move_to(4.0, y);
        cr.line_to(w - 4.0, y);
        let _ = cr.stroke();
    }
}

pub(crate) fn open(
    parent: &gtk::Window,
    runtime: &SharedRuntime,
    commands: &SharedCommandController,
) -> gtk::Window {
    let window = gtk::Window::builder()
        .title(gettext("Equalizer"))
        .transient_for(parent)
        .default_width(680)
        .resizable(false)
        .build();
    window.add_css_class("equalizer-window");
    let content = gtk::Box::new(gtk::Orientation::Vertical, 10);
    content.set_margin_top(14);
    content.set_margin_bottom(14);
    content.set_margin_start(16);
    content.set_margin_end(16);
    let settings = runtime.borrow().settings().equalizer.clone();

    // Fila superior compacta como en iTunes: [x] On  [ Preset v ]  [ Guardar… ] [ Borrar ]
    let top_bar = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    top_bar.set_valign(gtk::Align::Center);
    let enabled = gtk::CheckButton::with_label(&gettext("On"));
    enabled.set_tooltip_text(Some(&gettext("Enable equalizer")));
    enabled.set_active(settings.enabled);
    enabled.set_size_request(40, 40);
    top_bar.append(&enabled);

    let selector = new_selector(&gettext("Custom"));
    selector.set_hexpand(true);
    append(&selector, "");
    fill_presets(&selector, &settings);
    select(&selector, settings.preset.as_deref().unwrap_or(""));
    top_bar.append(&selector);

    let save = gtk::Button::with_label(&gettext("Save preset…"));
    let delete = gtk::Button::with_label(&gettext("Delete preset"));
    save.set_size_request(40, 40);
    delete.set_size_request(40, 40);
    delete.set_sensitive(
        settings
            .preset
            .as_ref()
            .is_some_and(|name| settings.custom.contains_key(name)),
    );
    top_bar.append(&save);
    top_bar.append(&delete);
    content.append(&top_bar);

    // Zona principal: Preamp | escala (+12 / 0 / -12 dB) | 10 bandas sobre rejilla.
    let bands_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    bands_row.add_css_class("equalizer-bands");
    let mut scales = Vec::with_capacity(11);

    let make_slider_column = |label_text: &str, value_tenths: i16| -> (gtk::Box, gtk::Scale) {
        let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
        column.set_hexpand(true);
        let scale = gtk::Scale::with_range(gtk::Orientation::Vertical, -12., 12., 0.5);
        scale.set_inverted(true);
        scale.set_draw_value(false);
        scale.set_size_request(44, 196);
        scale.set_tooltip_text(Some(&format!("{label_text} (dB)")));
        scale.set_value(f64::from(value_tenths) / 10.);
        scale.add_mark(0., gtk::PositionType::Right, None);
        column.append(&scale);
        let caption = gtk::Label::new(Some(label_text));
        caption.add_css_class("eq-band-label");
        column.append(&caption);
        (column, scale)
    };

    let (preamp_col, preamp_scale) = make_slider_column(&gettext("Preamp"), settings.curve.preamp);
    preamp_col.set_hexpand(false);
    bands_row.append(&preamp_col);
    scales.push(preamp_scale);

    // Escala de referencia en dB entre Preamp y las 10 bandas, igual que en iTunes.
    let db_scale = gtk::Box::new(gtk::Orientation::Vertical, 0);
    db_scale.add_css_class("eq-db-scale");
    db_scale.set_margin_top(6);
    db_scale.set_margin_bottom(26);
    for (idx, text) in ["+12 dB", "0 dB", "−12 dB"].iter().enumerate() {
        let lbl = gtk::Label::new(Some(text));
        lbl.add_css_class("eq-db-label");
        lbl.set_xalign(1.0);
        if idx == 1 {
            lbl.set_vexpand(true);
            lbl.set_valign(gtk::Align::Center);
        }
        db_scale.append(&lbl);
    }
    bands_row.append(&db_scale);

    let overlay = gtk::Overlay::new();
    overlay.set_hexpand(true);
    let curve_area = gtk::DrawingArea::new();
    curve_area.set_can_target(false);
    curve_area.set_hexpand(true);
    curve_area.set_vexpand(true);
    curve_area.set_draw_func(move |area, cr, width, height| {
        draw_eq_grid(area, cr, width, height);
    });
    overlay.set_child(Some(&curve_area));

    let ten_bands = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    ten_bands.set_homogeneous(true);
    ten_bands.set_hexpand(true);
    for (i, label) in [
        "32", "64", "125", "250", "500", "1K", "2K", "4K", "8K", "16K",
    ]
    .iter()
    .enumerate()
    {
        let (col, scale) = make_slider_column(label, settings.curve.bands[i]);
        ten_bands.append(&col);
        scales.push(scale);
    }
    overlay.add_overlay(&ten_bands);
    bands_row.append(&overlay);
    content.append(&bands_row);

    let note = gtk::Label::new(Some(&gettext(
        "A song's preset overrides these global settings. Range: ±12 dB.",
    )));
    note.add_css_class("dim-label");
    note.add_css_class("eq-note");
    note.set_xalign(0.0);
    note.set_wrap(true);
    content.append(&note);
    window.set_child(Some(&content));
    let updating = Rc::new(Cell::new(false));
    for (index, scale) in scales.iter().enumerate() {
        let runtime = runtime.clone();
        let commands = commands.clone();
        let updating = updating.clone();
        let selector = selector.downgrade();
        let delete = delete.downgrade();
        let curve = curve_area.downgrade();
        scale.connect_value_changed(move |scale| {
            if updating.get() {
                return;
            }
            let mut settings = runtime.borrow().settings().equalizer.clone();
            let value = (scale.value() * 10.).round() as i16;
            if index == 0 {
                settings.curve.preamp = value;
            } else {
                settings.curve.bands[index - 1] = value;
            }
            settings.preset = None;
            if let Some(delete) = delete.upgrade() {
                delete.set_sensitive(false);
            }
            update(&runtime, &commands, settings, false);
            updating.set(true);
            if let Some(selector) = selector.upgrade() {
                select(&selector, "");
            }
            updating.set(false);
            if let Some(curve) = curve.upgrade() {
                curve.queue_draw();
            }
        });
    }
    let rt = runtime.clone();
    let cc = commands.clone();
    let curve = curve_area.downgrade();
    enabled.connect_toggled(move |button| {
        let mut settings = rt.borrow().settings().equalizer.clone();
        settings.enabled = button.is_active();
        update(&rt, &cc, settings, false);
        if let Some(curve) = curve.upgrade() {
            curve.queue_draw();
        }
    });
    let rt = runtime.clone();
    let cc = commands.clone();
    let guard = updating.clone();
    let delete_weak = delete.downgrade();
    let curve = curve_area.downgrade();
    selector.connect_selected_notify(move |combo| {
        if guard.get() {
            return;
        }
        let mut settings = rt.borrow().settings().equalizer.clone();
        let name = active_id(combo).filter(|s| !s.is_empty());
        if let Some(curve_val) = name.as_deref().and_then(|name| settings.preset_curve(name)) {
            guard.set(true);
            for (index, scale) in scales.iter().enumerate() {
                scale.set_value(
                    f64::from(if index == 0 {
                        curve_val.preamp
                    } else {
                        curve_val.bands[index - 1]
                    }) / 10.,
                );
            }
            guard.set(false);
            settings.curve = curve_val;
        }
        if let Some(delete) = delete_weak.upgrade() {
            delete.set_sensitive(
                name.as_ref()
                    .is_some_and(|n| settings.custom.contains_key(n)),
            );
        }
        settings.preset = name;
        update(&rt, &cc, settings, false);
        if let Some(curve) = curve.upgrade() {
            curve.queue_draw();
        }
    });
    let rt = runtime.clone();
    let cc = commands.clone();
    let combo = selector.downgrade();
    let guard = updating.clone();
    delete.connect_clicked(move |delete| {
        delete.set_sensitive(false);
        let Some(combo) = combo.upgrade() else {
            return;
        };
        let mut settings = rt.borrow().settings().equalizer.clone();
        if let Some(name) = settings.preset.take() {
            settings.custom.remove(&name);
        }
        guard.set(true);
        clear(&combo);
        append(&combo, "");
        fill_presets(&combo, &settings);
        select(&combo, "");
        guard.set(false);
        update(&rt, &cc, settings, false);
    });
    let rt = runtime.clone();
    let cc = commands.clone();
    let combo = selector.downgrade();
    let parent = window.downgrade();
    let save_guard = updating.clone();
    save.connect_clicked(move |_| {
        let Some(parent) = parent.upgrade() else {
            return;
        };
        let dialog = gtk::Window::builder()
            .title(gettext("Save preset…"))
            .transient_for(&parent)
            .modal(true)
            .build();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
        content.set_margin_start(16);
        content.set_margin_end(16);
        content.set_margin_bottom(16);
        let accept = gtk::Button::with_label(&gettext("Save"));
        let cancel = gtk::Button::with_label(&gettext("Cancel"));
        accept.set_size_request(40, 40);
        cancel.set_size_request(40, 40);
        let weak = dialog.downgrade();
        cancel.connect_clicked(move |_| {
            if let Some(dialog) = weak.upgrade() {
                dialog.close();
            }
        });
        let entry = gtk::Entry::new();
        entry.set_height_request(40);
        entry.set_activates_default(true);
        dialog.set_default_widget(Some(&accept));
        entry.set_placeholder_text(Some(&gettext("Preset name")));
        entry.set_margin_top(12);
        entry.set_margin_bottom(12);
        content.append(&entry);
        content.append(&accept);
        content.append(&cancel);
        dialog.set_child(Some(&content));
        let rt = rt.clone();
        let cc = cc.clone();
        let combo = combo.clone();
        let weak = dialog.downgrade();
        let guard = save_guard.clone();
        accept.connect_clicked(move |_| {
            if let Some(dialog) = weak.upgrade() {
                let mut settings = rt.borrow().settings().equalizer.clone();
                if !settings.save_preset(entry.text().as_str()) {
                    cc.report_command_warning(gettext(
                        "Choose a name different from the built-in presets.",
                    ));
                    return;
                }
                let name = settings.preset.clone().unwrap_or_default();
                if !update(&rt, &cc, settings.clone(), false) {
                    return;
                }
                if let Some(combo) = combo.upgrade() {
                    guard.set(true);
                    clear(&combo);
                    append(&combo, "");
                    fill_presets(&combo, &settings);
                    select(&combo, &name);
                    guard.set(false);
                    combo.notify("selected");
                }
                dialog.close();
            }
        });
        dialog.present();
    });
    let key = gtk::EventControllerKey::new();
    key.connect_key_pressed(|controller, key, _, _| {
        if key == gtk::gdk::Key::Escape {
            if let Some(window) = controller.widget().and_downcast::<gtk::Window>() {
                window.close();
            }
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    window.add_controller(key);
    // Sustain300e: audio inmediato; TOML agrupado para no escribir por cada píxel.
    let last_saved = Rc::new(std::cell::RefCell::new(settings));
    let rt = runtime.clone();
    let cc = commands.clone();
    let weak = window.downgrade();
    let saved = last_saved.clone();
    glib::timeout_add_local(std::time::Duration::from_millis(300), move || {
        let Some(window) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        if !window.is_visible() {
            return glib::ControlFlow::Break;
        }
        let settings = rt.borrow().settings().equalizer.clone();
        let changed = *saved.borrow() != settings;
        if changed && update(&rt, &cc, settings.clone(), true) {
            saved.replace(settings);
        }
        glib::ControlFlow::Continue
    });
    let rt = runtime.clone();
    let cc = commands.clone();
    window.connect_close_request(move |_| {
        let settings = rt.borrow().settings().equalizer.clone();
        if *last_saved.borrow() != settings {
            update(&rt, &cc, settings, true);
        }
        glib::Propagation::Proceed
    });
    window.present();
    window
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command_controller::UiCommandController;

    #[test]
    fn equalizer_presets_sliders_and_window_fit_touch_screen() {
        crate::test_support::with_gtk(|| {
            let runtime = crate::test_support::runtime_with_tracks(Vec::new());
            let commands = Rc::new(UiCommandController::new(runtime.clone()));
            let parent = gtk::Window::new();
            let window = open(&parent, &runtime, &commands);
            let content = window.child().expect("dato de prueba válido");
            let top_bar = content.first_child().expect("barra superior");
            let enabled = top_bar
                .first_child()
                .expect("activar")
                .downcast::<gtk::CheckButton>()
                .expect("casilla");
            let selector = top_bar
                .first_child()
                .expect("casilla activar")
                .next_sibling()
                .expect("selector de preajustes")
                .downcast::<gtk::DropDown>()
                .expect("dato de prueba válido");
            let save = selector
                .next_sibling()
                .expect("guardar")
                .downcast::<gtk::Button>()
                .expect("botón");
            let delete = save
                .next_sibling()
                .expect("borrar")
                .downcast::<gtk::Button>()
                .expect("botón");
            let bands = top_bar.next_sibling().expect("fila de bandas");
            let first_scale = bands
                .first_child()
                .expect("columna preamp")
                .first_child()
                .expect("deslizador preamp")
                .downcast::<gtk::Scale>()
                .expect("dato de prueba válido");
            select(&selector, "Rock");
            let curve = runtime.borrow().settings().equalizer.curve.clone();
            enabled.set_active(true);
            assert!(runtime.borrow().settings().equalizer.enabled);
            enabled.set_active(false);
            assert!(!runtime.borrow().settings().equalizer.enabled);
            assert_eq!(runtime.borrow().settings().equalizer.curve, curve);
            enabled.set_active(true);
            assert_eq!(runtime.borrow().settings().equalizer.curve, curve);
            assert_eq!(enabled.height_request(), 40);
            assert_eq!(selector.height_request(), 40);
            assert_eq!(save.height_request(), 40);
            assert_eq!(delete.height_request(), 40);
            // Sustain300e: los nombres visibles se traducen; los 22 identificadores se conservan.
            for (name, _) in builtin_eq_presets() {
                select(&selector, name);
                assert_eq!(active_id(&selector).as_deref(), Some(name));
                assert_eq!(
                    runtime.borrow().settings().equalizer.preset.as_deref(),
                    Some(name)
                );
                assert!(!preset_name(name).is_empty());
            }
            select(&selector, "Rock");
            assert_eq!(
                runtime.borrow().settings().equalizer.preset.as_deref(),
                Some("Rock")
            );
            first_scale.set_value(-3.5);
            assert_eq!(runtime.borrow().settings().equalizer.curve.preamp, -35);
            assert_eq!(runtime.borrow().settings().equalizer.preset, None);
            assert_eq!(active_id(&selector).as_deref(), Some(""));
            select(&selector, "Flat");
            assert_eq!(first_scale.value(), 0.);
            assert_eq!(runtime.borrow().settings().equalizer.curve.bands, [0; 10]);
            // Sustain300e: guardar y borrar por los mismos botones que usa la persona.
            save.emit_clicked();
            let dialog = gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|widget| widget.downcast::<gtk::Window>().ok())
                .find(|window| window.title().as_deref() == Some(gettext("Save preset…").as_str()))
                .expect("ventana de nombre");
            let form = dialog.child().expect("formulario");
            let entry = form
                .first_child()
                .expect("nombre")
                .downcast::<gtk::Entry>()
                .expect("entrada");
            entry.set_text("Prueba UI");
            entry
                .next_sibling()
                .expect("guardar")
                .downcast::<gtk::Button>()
                .expect("botón")
                .emit_clicked();
            assert!(
                runtime
                    .borrow()
                    .settings()
                    .equalizer
                    .custom
                    .contains_key("Prueba UI")
            );
            assert_eq!(active_id(&selector).as_deref(), Some("Prueba UI"));
            assert!(delete.is_sensitive());
            delete.emit_clicked();
            assert!(
                !runtime
                    .borrow()
                    .settings()
                    .equalizer
                    .custom
                    .contains_key("Prueba UI")
            );
            assert!(!delete.is_sensitive());
            for dark in [false, true] {
                let settings = gtk::Settings::default().expect("dato de prueba válido");
                let previous = settings.is_gtk_application_prefer_dark_theme();
                settings.set_gtk_application_prefer_dark_theme(dark);
                let (_, width, _, _) = content.measure(gtk::Orientation::Horizontal, -1);
                let (_, height, _, _) = content.measure(gtk::Orientation::Vertical, width);
                assert!(width <= 1100, "ancho {width}");
                assert!(height <= 650, "alto {height}");
                settings.set_gtk_application_prefer_dark_theme(previous);
            }
            let weak = window.downgrade();
            window.close();
            drop(window);
            assert!(
                weak.upgrade().is_none(),
                "la ventana cerrada debe liberarse"
            );
        });
    }
}
