// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

// Sustain300e: ventana compacta, sin sondeo adicional ni otro reproductor.
use std::{cell::Cell, rc::Rc, time::Duration};

use gtk::{glib, prelude::*};
use sustain_app_runtime::{ApplicationCommand, NowPlaying, PlaybackCommand, PlaybackState};
use sustain_i18n::gettext;

use super::{SharedRuntime, marquee::MarqueeLabel, model};
use crate::command_controller::SharedCommandController;

#[derive(Clone)]
pub(crate) struct MiniPlayer {
    window: gtk::ApplicationWindow,
    title: MarqueeLabel,
    artist: MarqueeLabel,
    elapsed: gtk::Label,
    remaining: gtk::Label,
    progress: gtk::Scale,
    updating: Rc<Cell<bool>>,
    play: gtk::Button,
}

fn format_mm_ss(total_secs: u64) -> String {
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins}:{secs:02}")
    }
}

impl MiniPlayer {
    pub(crate) fn new(
        app: &gtk::Application,
        parent: &gtk::ApplicationWindow,
        runtime: SharedRuntime,
        volume: &gtk::Scale,
        artwork: &gtk::Image,
        commands: &SharedCommandController,
    ) -> Self {
        let height = runtime
            .borrow()
            .settings()
            .ui
            .mini_player_height
            .unwrap_or(152)
            .clamp(152, 650);
        let width = runtime
            .borrow()
            .settings()
            .ui
            .mini_player_width
            .unwrap_or(420)
            .clamp(360, 1366);
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title(gettext("Mini Player"))
            .default_width(width as i32)
            .default_height(height as i32)
            .hide_on_close(true)
            .build();
        window.set_titlebar(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
        window.add_css_class("mini-player");

        // Sustain300e: modo carátula expandida estilo iTunes 12 (alternable con un toque).
        let artwork_overlay = gtk::Overlay::new();
        artwork_overlay.add_css_class("mini-player-artwork-box");
        artwork_overlay.set_visible(false);
        let big_handle = gtk::WindowHandle::new();
        // Sustain300e: portada cuadrada que sigue el ancho, sin deformar la imagen.
        let big_cover = gtk::Picture::new();
        big_cover.set_can_shrink(true);
        big_cover.set_content_fit(gtk::ContentFit::Contain);
        artwork
            .bind_property("paintable", &big_cover, "paintable")
            .sync_create()
            .build();
        let square = gtk::AspectFrame::new(0.5, 0.5, 1.0, false);
        square.set_size_request(280, 280);
        square.set_child(Some(&big_cover));
        big_handle.set_child(Some(&square));
        artwork_overlay.set_child(Some(&big_handle));
        let overlay_restore = gtk::Button::from_icon_name("window-close-symbolic");
        overlay_restore.add_css_class("mini-player-overlay-close");
        overlay_restore.set_halign(gtk::Align::End);
        overlay_restore.set_valign(gtk::Align::Start);
        overlay_restore.set_margin_top(8);
        overlay_restore.set_margin_end(8);
        overlay_restore.set_tooltip_text(Some(&gettext("Return to Library")));
        overlay_restore.set_size_request(40, 40);
        let weak_win = window.downgrade();
        overlay_restore.connect_clicked(move |_| {
            if let Some(w) = weak_win.upgrade() {
                w.close();
            }
        });
        artwork_overlay.add_overlay(&overlay_restore);

        // Barra compacta horizontal estilo iTunes 11: carátula, título/artista apilados y controles.
        let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
        root.add_css_class("mini-player-bar");
        // Sustain300e: separar metadatos y transporte evita una fila de más de 420 px.
        let metadata = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        root.append(&metadata);
        let handle = gtk::WindowHandle::new();
        let cover = gtk::Image::from_icon_name("audio-x-generic-symbolic");
        cover.add_css_class("mini-player-cover");
        cover.set_pixel_size(52);
        cover.set_size_request(52, 52);
        artwork
            .bind_property("paintable", &cover, "paintable")
            .sync_create()
            .build();
        handle.set_child(Some(&cover));
        metadata.append(&handle);

        let details = gtk::Box::new(gtk::Orientation::Vertical, 1);
        details.set_hexpand(true);
        details.set_valign(gtk::Align::Center);
        let title = MarqueeLabel::new("now-playing-title", 0.75, 160);
        let artist = MarqueeLabel::new("now-playing-artist", 0.55, 160);
        details.append(title.widget());
        details.append(artist.widget());
        metadata.append(&details);

        let play = gtk::Button::new();
        play.add_css_class("mini-player-play");
        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        controls.set_valign(gtk::Align::Center);
        controls.set_halign(gtk::Align::Center);
        let sound = gtk::ScaleButton::new(
            0.,
            1.,
            0.01,
            &["audio-volume-muted-symbolic", "audio-volume-high-symbolic"],
        );
        sound.set_adjustment(&volume.adjustment());
        sound.set_tooltip_text(Some(&gettext("Volume")));
        sound.set_size_request(40, 40);
        controls.append(&sound);
        for (icon, label, action) in [
            (
                "media-skip-backward-symbolic",
                gettext("Previous track"),
                "app.previous-track",
            ),
            (
                "media-playback-start-symbolic",
                gettext("Play / pause"),
                "app.play-pause",
            ),
            (
                "media-skip-forward-symbolic",
                gettext("Next track"),
                "app.next-track",
            ),
        ] {
            let button = if action == "app.play-pause" {
                play.clone()
            } else {
                gtk::Button::new()
            };
            button.add_css_class("flat");
            button.set_icon_name(icon);
            button.set_tooltip_text(Some(&label));
            button.set_size_request(40, 40);
            button.set_action_name(Some(action));
            controls.append(&button);
        }
        root.append(&controls);

        let artwork_toggle = gtk::ToggleButton::new();
        artwork_toggle.add_css_class("flat");
        artwork_toggle.set_icon_name("image-x-generic-symbolic");
        artwork_toggle.set_tooltip_text(Some(&gettext("Show artwork")));
        artwork_toggle.set_size_request(40, 40);
        artwork_toggle.set_valign(gtk::Align::Center);
        let overlay_ref = artwork_overlay.clone();
        let metadata_ref = metadata.clone();
        let win_weak = window.downgrade();
        // Sustain300e: conservar la geometría compacta al alternar la portada.
        let compact_size = Rc::new(Cell::new((width as i32, height as i32)));
        let compact_ref = compact_size.clone();
        artwork_toggle.connect_toggled(move |btn| {
            let expanded = btn.is_active();
            overlay_ref.set_visible(expanded);
            metadata_ref.set_visible(!expanded);
            if let Some(w) = win_weak.upgrade() {
                if expanded {
                    compact_ref.set((w.width().max(360), w.height().max(152)));
                    w.set_default_size(360, 390);
                } else {
                    let (width, height) = compact_ref.get();
                    w.set_default_size(width, height);
                }
            }
        });
        controls.append(&artwork_toggle);

        let restore = gtk::Button::from_icon_name("view-restore-symbolic");
        restore.add_css_class("flat");
        restore.set_tooltip_text(Some(&gettext("Return to Library")));
        restore.set_size_request(40, 40);
        restore.set_valign(gtk::Align::Center);
        let weak = window.downgrade();
        restore.connect_clicked(move |_| {
            if let Some(w) = weak.upgrade() {
                w.close();
            }
        });
        controls.append(&restore);

        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&artwork_overlay);

        // Barra de tiempo con transcurrido y restante como en iTunes 12 (debajo de la carátula y encima de los controles).
        let progress_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        progress_row.add_css_class("mini-player-progress");
        let elapsed = gtk::Label::new(Some("0:00"));
        elapsed.add_css_class("mini-player-time");
        elapsed.add_css_class("numeric");
        let progress = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0., 1., 1.);
        progress.set_hexpand(true);
        progress.set_draw_value(false);
        progress.set_size_request(40, 40);
        progress.set_tooltip_text(Some(&gettext("Playback position")));
        let remaining = gtk::Label::new(Some("-0:00"));
        remaining.add_css_class("mini-player-time");
        remaining.add_css_class("numeric");
        progress_row.append(&elapsed);
        progress_row.append(&progress);
        progress_row.append(&remaining);
        content.append(&progress_row);
        content.append(&root);
        window.set_child(Some(&content));
        let updating = Rc::new(Cell::new(false));
        let guard = updating.clone();
        let cc = commands.clone();
        progress.connect_value_changed(move |scale| {
            if !guard.get() {
                let _ = cc.dispatch(ApplicationCommand::Playback(PlaybackCommand::Seek(
                    Duration::from_secs_f64(scale.value()),
                )));
            }
        });
        let title_hide = title.clone();
        let artist_hide = artist.clone();
        window.connect_unmap(move |_| {
            title_hide.set_paused(true);
            artist_hide.set_paused(true);
        });
        let closing = Rc::new(Cell::new(false));
        let closing_parent = closing.clone();
        let parent_weak = parent.downgrade();
        let rt = runtime.clone();
        let expanded = artwork_toggle.downgrade();
        window.connect_close_request(move |w| {
            let mut ui = rt.borrow().settings().ui.clone();
            let (width, height) = if expanded.upgrade().is_some_and(|b| b.is_active()) {
                compact_size.get()
            } else {
                (w.width().max(360), w.height().max(152))
            };
            ui.mini_player_height = Some(height as u32);
            ui.mini_player_width = Some(width as u32);
            if let Err(error) = rt.borrow_mut().save_ui_settings(ui) {
                eprintln!("sustain: no se pudo guardar el minirreproductor: {error:?}");
            }
            if !closing_parent.get()
                && let Some(parent) = parent_weak.upgrade()
            {
                parent.present();
            }
            glib::Propagation::Proceed
        });
        let weak = window.downgrade();
        parent.connect_close_request(move |parent| {
            closing.set(true);
            if let Some(window) = weak.upgrade() {
                window.close();
                if !parent.hides_on_close() {
                    window.destroy();
                }
            }
            closing.set(false);
            glib::Propagation::Proceed
        });
        let mini = Self {
            window,
            title,
            artist,
            elapsed,
            remaining,
            progress,
            updating,
            play,
        };
        let action = gtk::gio::SimpleAction::new("mini-player", None);
        let target = mini.clone();
        let parent = parent.downgrade();
        action.connect_activate(move |_, _| {
            if target.window.is_visible() {
                target.window.close();
            } else {
                target.window.present();
                target.refresh(&runtime.borrow().now_playing());
                if let Some(parent) = parent.upgrade() {
                    parent.set_visible(false);
                }
            }
        });
        app.add_action(&action);
        app.set_accels_for_action("app.mini-player", &["<Primary><Shift>m"]);
        mini
    }

    pub(crate) fn refresh(&self, now: &NowPlaying) {
        if !self.window.is_visible() {
            return;
        }
        let paused = !matches!(now.state, PlaybackState::Playing { .. });
        self.title.set_paused(paused);
        self.artist.set_paused(paused);
        self.play
            .set_icon_name(if matches!(now.state, PlaybackState::Playing { .. }) {
                "media-playback-pause-symbolic"
            } else {
                "media-playback-start-symbolic"
            });
        self.title.set_text(
            &now.item
                .as_ref()
                .map(model::item_title)
                .unwrap_or_else(|| gettext("Not Playing")),
        );
        self.artist.set_text(
            &now.item
                .as_ref()
                .map(|item| model::artist_album_text(item.metadata()))
                .unwrap_or_default(),
        );
        let duration = now
            .item
            .as_ref()
            .and_then(|item| item.metadata().duration)
            .unwrap_or_default();
        let position = model::playback_position(&now.state).unwrap_or_default();
        let pos_secs = position.as_secs().min(duration.as_secs());
        let rem_secs = duration.as_secs().saturating_sub(pos_secs);
        self.elapsed.set_label(&format_mm_ss(pos_secs));
        self.remaining
            .set_label(&format!("-{}", format_mm_ss(rem_secs)));
        self.updating.set(true);
        self.progress.set_range(0., duration.as_secs_f64().max(1.));
        self.progress.set_value(position.as_secs_f64());
        self.progress.set_sensitive(!duration.is_zero());
        self.updating.set(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command_controller::UiCommandController;

    #[test]
    fn mini_player_toggle_geometry_volume_and_parent_lifetime() {
        crate::test_support::with_gtk(|| {
            let app = gtk::Application::builder()
                .application_id("io.github.open_sustain.MiniPlayerTest")
                .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
                .build();
            app.register(None::<&gtk::gio::Cancellable>)
                .expect("aplicación de prueba");
            let parent = gtk::ApplicationWindow::builder().application(&app).build();
            let runtime = crate::test_support::runtime_with_tracks(Vec::new());
            let commands = Rc::new(UiCommandController::new(runtime.clone()));
            let volume = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0., 1., 0.01);
            let mini = MiniPlayer::new(
                &app,
                &parent,
                runtime.clone(),
                &volume,
                &gtk::Image::new(),
                &commands,
            );
            parent.present();
            app.activate_action("mini-player", None);
            assert!(mini.window.is_visible());
            assert!(!parent.is_visible());
            assert!(!mini.progress.is_sensitive());
            let content = mini.window.child().expect("contenido compacto");
            let (minimum, _, _, _) = content.measure(gtk::Orientation::Horizontal, -1);
            assert!(minimum <= 420, "ancho mínimo: {minimum}");
            let artwork_overlay = content.first_child().expect("carátula expandida");
            assert!(!artwork_overlay.is_visible());
            let progress_row = artwork_overlay.next_sibling().expect("barra de progreso");
            let root = progress_row.next_sibling().expect("fila");
            let metadata = root.first_child().expect("metadatos");
            let controls = metadata.next_sibling().expect("controles");
            let sound = controls
                .first_child()
                .expect("volumen")
                .downcast::<gtk::ScaleButton>()
                .expect("control de volumen");
            sound.set_value(0.35);
            assert!((volume.value() - 0.35).abs() < 0.001);
            let artwork_toggle = sound
                .next_sibling()
                .expect("anterior")
                .next_sibling()
                .expect("reproducir")
                .next_sibling()
                .expect("siguiente")
                .next_sibling()
                .expect("alternar carátula")
                .downcast::<gtk::ToggleButton>()
                .expect("botón carátula");
            artwork_toggle.set_active(true);
            assert!(artwork_overlay.is_visible());
            assert!(!metadata.is_visible());
            let (minimum, _, _, _) = content.measure(gtk::Orientation::Horizontal, -1);
            assert!(minimum <= 360, "ancho ampliado: {minimum}");
            let (_, height, _, _) = content.measure(gtk::Orientation::Vertical, 360);
            assert!(height <= 650, "alto ampliado: {height}");
            assert_eq!(mini.progress.height_request(), 40);
            artwork_toggle.set_active(false);
            assert!(!artwork_overlay.is_visible());
            assert!(metadata.is_visible());
            assert_eq!(format_mm_ss(66), "1:06");
            assert_eq!(format_mm_ss(3661), "1:01:01");
            app.activate_action("mini-player", None);
            assert!(!mini.window.is_visible());
            assert!(parent.is_visible());
            assert!(runtime.borrow().settings().ui.mini_player_width.is_some());
            app.activate_action("mini-player", None);
            assert!(mini.window.is_visible());
            // Sustain300e: la X de la principal conserva también el mini para otro uso.
            parent.set_hide_on_close(true);
            parent.close();
            assert!(!mini.window.is_visible());
            assert_eq!(app.windows().len(), 2);
            parent.present();
            app.activate_action("mini-player", None);
            assert!(mini.window.is_visible());
            app.activate_action("mini-player", None);
            assert!(
                parent.is_visible(),
                "cerrar mini sigue devolviendo a la biblioteca"
            );
            parent.set_hide_on_close(false);
            parent.close();
            assert!(!mini.window.is_visible());
            assert!(app.windows().is_empty());
        });
    }
}
