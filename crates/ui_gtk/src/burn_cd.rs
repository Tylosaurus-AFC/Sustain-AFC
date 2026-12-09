// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: grabación de listas estilo Ajustes de grabación de iTunes,
//! con preparación temporal y confirmación por disco.
mod backend;
use crate::SharedRuntime;
use backend::{Format, Options, Song};
use gtk::{gdk, glib, prelude::*};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use sustain_app_runtime::PlaylistItem;
use sustain_i18n::{gettext, tr_format};

type Callback = Rc<dyn Fn(PlaylistItem)>;
thread_local! { pub(crate) static BURN_PLAYLIST: RefCell<Option<Callback>> = const { RefCell::new(None) }; }

const LABEL_WIDTH: i32 = 160;

/// Sustain300e: resumen de la lista a grabar para mostrar en la cabecera estilo iTunes.
struct BurnSummary {
    playlist_name: String,
    total_seconds: u64,
}

pub(crate) fn install(parent: &gtk::ApplicationWindow, runtime: &SharedRuntime) {
    let weak = parent.downgrade();
    let runtime = runtime.clone();
    BURN_PLAYLIST.with(|slot| {
        slot.replace(Some(Rc::new(move |item| {
            let Some(parent) = weak.upgrade() else {
                return;
            };
            let r = runtime.borrow();
            let Some(root) = r.settings().library_path() else {
                return;
            };
            let Some(ids) = r.playlist_item_track_ids(item) else {
                return;
            };
            let playlist_name = match item {
                PlaylistItem::Playlist(id) => r
                    .playlists()
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.name.clone()),
                PlaylistItem::SmartPlaylist(id) => r
                    .smart_playlists()
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.name.clone()),
                PlaylistItem::Folder(_) => None,
            }
            .unwrap_or_else(|| gettext("Playlist"));
            let mut total_seconds = 0u64;
            let songs = ids
                .iter()
                .filter_map(|id| r.library_tracks().iter().find(|t| t.id == *id))
                .map(|t| {
                    if let Some(d) = t.metadata.duration {
                        total_seconds += d.as_secs();
                    }
                    Song {
                        path: t.location.absolute_path(root),
                        title: t.metadata.title.clone().unwrap_or_default(),
                        artist: t.metadata.artist.clone().unwrap_or_default(),
                    }
                })
                .collect::<Vec<_>>();
            show(
                &parent,
                songs,
                BurnSummary {
                    playlist_name,
                    total_seconds,
                },
            );
        })))
    });
}

fn form_row(label_text: &str, control: &impl IsA<gtk::Widget>) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    let label = gtk::Label::new(Some(label_text));
    label.set_xalign(1.0);
    label.set_valign(gtk::Align::Start);
    label.set_margin_top(8);
    label.set_size_request(LABEL_WIDTH, -1);
    label.set_wrap(true);
    label.set_width_chars(16);
    label.set_max_width_chars(18);
    row.append(&label);
    row.append(control);
    row
}

fn format_summary_text(song_count: usize, total_seconds: u64) -> String {
    if song_count == 0 {
        return gettext("The playlist is empty.");
    }
    let minutes = total_seconds.div_ceil(60);
    if minutes == 0 {
        tr_format!(gettext("{count} songs"), count = song_count)
    } else {
        tr_format!(
            gettext("{count} songs, {minutes} min"),
            count = song_count,
            minutes = minutes
        )
    }
}

struct BurnDialogWidgets {
    root: gtk::Box,
    device: gtk::Entry,
    audio_radio: gtk::CheckButton,
    mp3_radio: gtk::CheckButton,
    data_radio: gtk::CheckButton,
    audio_options: gtk::Box,
    gap: gtk::DropDown,
    sound: gtk::CheckButton,
    text: gtk::CheckButton,
    dummy: gtk::CheckButton,
    lcd_title: gtk::Label,
    status: gtk::Label,
    progress: gtk::ProgressBar,
    cancel_button: gtk::Button,
    burn_button: gtk::Button,
}

fn build_content(song_count: usize, summary: &BurnSummary) -> BurnDialogWidgets {
    let area = gtk::Box::new(gtk::Orientation::Vertical, 14);
    area.add_css_class("burn-dialog-content");
    area.set_margin_start(20);
    area.set_margin_end(20);
    area.set_margin_top(18);
    area.set_margin_bottom(18);

    // Sustain300e: cabecera con icono de disco, nombre de la lista y resumen.
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    header.add_css_class("burn-dialog-header");
    let disc_icon = gtk::Image::from_icon_name("media-optical-cd-audio-symbolic");
    disc_icon.set_pixel_size(36);
    disc_icon.add_css_class("burn-dialog-icon");
    header.append(&disc_icon);

    let header_text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    header_text.set_valign(gtk::Align::Center);
    let title_label = gtk::Label::new(Some(&summary.playlist_name));
    title_label.set_xalign(0.0);
    title_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    title_label.set_max_width_chars(38);
    title_label.add_css_class("burn-dialog-title");
    let subtitle_label = gtk::Label::new(Some(&format_summary_text(
        song_count,
        summary.total_seconds,
    )));
    subtitle_label.set_xalign(0.0);
    subtitle_label.add_css_class("preference-helper");
    header_text.append(&title_label);
    header_text.append(&subtitle_label);
    header.append(&header_text);
    area.append(&header);

    let top_sep = gtk::Separator::new(gtk::Orientation::Horizontal);
    top_sep.add_css_class("preferences-section-separator");
    area.append(&top_sep);

    // Grabadora de discos
    let device = gtk::Entry::builder().text("/dev/sr0").hexpand(true).build();
    area.append(&form_row(&gettext("Disc Burner:"), &device));

    // Formato de disco con botones de radio estilo iTunes Burn Settings
    let format_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
    format_box.set_hexpand(true);

    let audio_radio = gtk::CheckButton::with_label(&gettext("Audio CD"));
    audio_radio.set_active(true);
    format_box.append(&audio_radio);

    // Opciones exclusivas de Audio CD indentadas debajo
    let audio_options = gtk::Box::new(gtk::Orientation::Vertical, 6);
    audio_options.set_margin_start(28);
    audio_options.set_margin_bottom(4);

    let gap_row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let gap_label = gtk::Label::new(Some(&gettext("Gap Between Songs:")));
    gap_label.set_xalign(0.0);
    gap_label.set_valign(gtk::Align::Center);
    let gap = gtk::DropDown::from_strings(&[
        &gettext("None"),
        &gettext("1 second"),
        &gettext("2 seconds"),
        &gettext("3 seconds"),
        &gettext("4 seconds"),
        &gettext("5 seconds"),
    ]);
    gap.set_selected(2);
    gap_row.append(&gap_label);
    gap_row.append(&gap);
    audio_options.append(&gap_row);

    let sound = gtk::CheckButton::with_label(&gettext("Use Sound Check"));
    audio_options.append(&sound);

    let text = gtk::CheckButton::with_label(&gettext("Include CD Text"));
    text.set_active(true);
    audio_options.append(&text);
    format_box.append(&audio_options);

    let mp3_radio = gtk::CheckButton::with_label(&gettext("MP3 CD"));
    mp3_radio.set_group(Some(&audio_radio));
    format_box.append(&mp3_radio);

    let data_radio = gtk::CheckButton::with_label(&gettext("Data CD"));
    data_radio.set_group(Some(&audio_radio));
    format_box.append(&data_radio);

    area.append(&form_row(&gettext("Disc Format:"), &format_box));

    let audio_options_for_toggle = audio_options.clone();
    audio_radio.connect_toggled(move |btn| {
        audio_options_for_toggle.set_sensitive(btn.is_active());
    });

    let mid_sep = gtk::Separator::new(gtk::Orientation::Horizontal);
    mid_sep.add_css_class("preferences-section-separator");
    area.append(&mid_sep);

    // Simulación (dummy)
    let sim_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
    sim_box.set_hexpand(true);
    let dummy = gtk::CheckButton::with_label(&gettext("Simulate burning (dummy)"));
    dummy.set_active(true);
    let dummy_hint = gtk::Label::new(Some(&gettext(
        "Tests the process without writing to the physical disc.",
    )));
    dummy_hint.add_css_class("preference-helper");
    dummy_hint.set_xalign(0.0);
    dummy_hint.set_wrap(true);
    dummy_hint.set_width_chars(10);
    dummy_hint.set_max_width_chars(38);
    sim_box.append(&dummy);
    sim_box.append(&dummy_hint);
    area.append(&form_row(&gettext("Options:"), &sim_box));

    // Sustain300e: franja de estado/progreso tipo LCD de grabación de iTunes.
    let lcd = gtk::Box::new(gtk::Orientation::Vertical, 6);
    lcd.add_css_class("burn-lcd-strip");
    let lcd_title = gtk::Label::new(Some(&gettext("Ready to Burn")));
    lcd_title.set_xalign(0.5);
    lcd_title.add_css_class("burn-lcd-title");
    let status = gtk::Label::new(Some(&gettext(
        "80 minutes / 700 MB per disc. Large playlists can be split.",
    )));
    status.set_xalign(0.5);
    status.set_justify(gtk::Justification::Center);
    status.set_wrap(true);
    status.set_width_chars(10);
    status.set_max_width_chars(52);
    status.add_css_class("burn-lcd-status");
    let progress = gtk::ProgressBar::new();
    progress.add_css_class("burn-progress");
    progress.set_visible(false);
    lcd.append(&lcd_title);
    lcd.append(&status);
    lcd.append(&progress);
    area.append(&lcd);

    // Barra inferior de botones alineada a la derecha como en iTunes
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    buttons.set_halign(gtk::Align::End);
    let cancel_button = gtk::Button::with_label(&gettext("Cancel"));
    let burn_button = gtk::Button::with_label(&gettext("Burn"));
    burn_button.add_css_class("suggested-action");
    burn_button.set_sensitive(song_count > 0);
    buttons.append(&cancel_button);
    buttons.append(&burn_button);
    area.append(&buttons);

    BurnDialogWidgets {
        root: area,
        device,
        audio_radio,
        mp3_radio,
        data_radio,
        audio_options,
        gap,
        sound,
        text,
        dummy,
        lcd_title,
        status,
        progress,
        cancel_button,
        burn_button,
    }
}

fn show(parent: &gtk::ApplicationWindow, songs: Vec<Song>, summary: BurnSummary) {
    let dialog = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(gettext("Burn Settings"))
        .default_width(520)
        .resizable(false)
        .build();
    dialog.add_css_class("burn-dialog");

    let w = build_content(songs.len(), &summary);
    dialog.set_child(Some(&w.root));

    let cancel = Arc::new(AtomicBool::new(false));
    let busy = Rc::new(std::cell::Cell::new(false));

    // Cerrar o cancelar con Escape
    let esc_cancel = cancel.clone();
    let esc_busy = busy.clone();
    let key_controller = gtk::EventControllerKey::new();
    key_controller.connect_key_pressed(move |controller, key, _keycode, _state| {
        if key != gdk::Key::Escape {
            return glib::Propagation::Proceed;
        }
        esc_cancel.store(true, Ordering::Relaxed);
        if !esc_busy.get()
            && let Some(window) = controller.widget().and_downcast::<gtk::Window>()
        {
            window.close();
        }
        glib::Propagation::Stop
    });
    dialog.add_controller(key_controller);

    let button_cancel = cancel.clone();
    let button_busy = busy.clone();
    let weak = dialog.downgrade();
    w.cancel_button.connect_clicked(move |_| {
        button_cancel.store(true, Ordering::Relaxed);
        if !button_busy.get()
            && let Some(window) = weak.upgrade()
        {
            window.close();
        }
    });

    let close_cancel = cancel.clone();
    dialog.connect_close_request(move |_| {
        close_cancel.store(true, Ordering::Relaxed);
        glib::Propagation::Proceed
    });

    let weak = dialog.downgrade();
    let audio_radio = w.audio_radio;
    let mp3_radio = w.mp3_radio;
    let data_radio = w.data_radio;
    let audio_options = w.audio_options;
    let gap = w.gap;
    let sound = w.sound;
    let text = w.text;
    let device = w.device;
    let dummy = w.dummy;
    let lcd_title = w.lcd_title;
    let status = w.status;
    let progress = w.progress;

    w.burn_button.connect_clicked(move |button| {
        let Some(d) = weak.upgrade() else {
            return;
        };
        if busy.replace(true) {
            return;
        }
        button.set_sensitive(false);
        progress.set_visible(true);
        lcd_title.set_text(&gettext("Preparing Disc…"));

        let pulse = progress.downgrade();
        let running = busy.clone();
        glib::timeout_add_local(std::time::Duration::from_millis(200), move || {
            if !running.get() {
                return glib::ControlFlow::Break;
            }
            if let Some(pulse) = pulse.upgrade() {
                pulse.pulse();
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            }
        });

        let selected_format = if audio_radio.is_active() {
            Format::Audio
        } else if mp3_radio.is_active() {
            Format::Mp3
        } else {
            Format::Data
        };
        let options = Options {
            format: selected_format,
            gap: gap.selected(),
            sound: sound.is_active(),
            text: text.is_active(),
            dummy: dummy.is_active(),
            device: device.text().to_string(),
        };
        audio_radio.set_sensitive(false);
        mp3_radio.set_sensitive(false);
        data_radio.set_sensitive(false);
        audio_options.set_sensitive(false);
        device.set_sensitive(false);
        dummy.set_sensitive(false);

        let (tx, rx) = async_channel::unbounded();
        let (answer_tx, answer_rx) = async_channel::bounded(1);
        let songs = songs.clone();
        let cancellation = cancel.clone();
        std::thread::spawn(move || {
            let result = backend::prepare(&songs, &options, &cancellation, |s| {
                let _ = tx.send_blocking(Event::Progress(s));
            })
            .and_then(|prepared| {
                for i in 0..prepared.ranges.len() {
                    let _ = tx.send_blocking(Event::Disc(i + 1, prepared.ranges.len()));
                    if answer_rx.recv_blocking() != Ok(true) || cancellation.load(Ordering::Relaxed)
                    {
                        return Err(gettext("Cancelled"));
                    }
                    prepared.burn(i, &songs, &options, &cancellation)?;
                }
                Ok(())
            });
            let _ = tx.send_blocking(Event::Done(result));
        });

        let lcd_title = lcd_title.clone();
        let status = status.clone();
        let progress = progress.clone();
        let cancellation = cancel.clone();
        let busy = busy.clone();
        glib::spawn_future_local(async move {
            while let Ok(event) = rx.recv().await {
                match event {
                    Event::Progress(s) => {
                        lcd_title.set_text(&gettext("Preparing Disc…"));
                        status.set_text(&tr_format!(gettext("Preparing tracks: {count}"), count = s));
                        progress.pulse();
                    }
                    Event::Disc(n, total) => {
                        progress.set_fraction((n - 1) as f64 / total as f64);
                        let alert = gtk::AlertDialog::builder()
                            .modal(true)
                            .message(tr_format!(
                                gettext("Insert blank disc {number} of {total}. Continue?"),
                                number = n,
                                total = total
                            ))
                            .detail(gettext("Continuing starts writing unless simulation is enabled. Multiple discs preserve playlist order."))
                            .buttons([gettext("Cancel"), gettext("Burn Disc")])
                            .cancel_button(0)
                            .build();
                        let answer = alert.choose_future(Some(&d)).await == Ok(1);
                        let _ = answer_tx.send(answer).await;
                        lcd_title.set_text(&gettext("Burning disc…"));
                        status.set_text(&tr_format!(
                            gettext("Disc {number} of {total}"),
                            number = n,
                            total = total
                        ));
                    }
                    Event::Done(result) => {
                        busy.set(false);
                        progress.set_fraction(1.0);
                        match result {
                            Ok(()) => {
                                lcd_title.set_text(&gettext("Disc burning completed."));
                                status.set_text(&gettext("You can close this window."));
                            }
                            Err(e) => {
                                lcd_title.set_text(&gettext("Disc burning failed"));
                                status.set_text(&tr_format!(
                                    gettext("Disc burning failed: {error}"),
                                    error = e
                                ));
                            }
                        }
                        if cancellation.load(Ordering::Relaxed) {
                            d.close();
                        }
                        break;
                    }
                }
            }
        });
    });
    dialog.present();
}

enum Event {
    Progress(String),
    Disc(usize, usize),
    Done(Result<(), String>),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn burn_dialog_fits_touchscreen_and_toggles_audio_options() {
        crate::test_support::with_gtk(|| {
            let summary = BurnSummary {
                playlist_name: "Indie loveliness".into(),
                total_seconds: 34 * 60,
            };
            let w = build_content(9, &summary);
            let (_, width, _, _) = w.root.measure(gtk::Orientation::Horizontal, -1);
            let (_, height, _, _) = w.root.measure(gtk::Orientation::Vertical, 520);
            assert!(width <= 700, "ancho: {width}");
            assert!(height <= 640, "alto: {height}");

            assert!(w.audio_radio.is_active());
            assert!(w.audio_options.is_sensitive());
            assert!(w.burn_button.is_sensitive());

            w.mp3_radio.set_active(true);
            assert!(!w.audio_options.is_sensitive());

            w.data_radio.set_active(true);
            assert!(!w.audio_options.is_sensitive());

            w.audio_radio.set_active(true);
            assert!(w.audio_options.is_sensitive());
        });
    }

    #[test]
    fn burn_dialog_disables_burn_on_empty_playlist() {
        crate::test_support::with_gtk(|| {
            let summary = BurnSummary {
                playlist_name: "Empty".into(),
                total_seconds: 0,
            };
            let w = build_content(0, &summary);
            assert!(!w.burn_button.is_sensitive());
        });
    }
}
