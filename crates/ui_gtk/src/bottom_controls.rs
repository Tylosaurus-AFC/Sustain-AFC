//! Sustain300e: botones de la barra inferior como iTunes: `+` (nueva lista),
//! aleatorio, repetir y mostrar/ocultar ilustración.

use gtk::glib;
use gtk::prelude::*;
use sustain_app_runtime::{ApplicationCommand, PlaybackCommand, RepeatMode, ShuffleMode};
use sustain_i18n::gettext;

use crate::SharedRuntime;
use crate::command_controller::SharedCommandController;
use crate::now_playing::NowPlayingView;
use crate::shortcuts::create_new_playlist;
use crate::sidebar::PlaylistSidebar;

const ACTIVE_CLASS: &str = "bottom-control-active";

fn flat_button(icon: &str, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("flat");
    button.add_css_class("bottom-control");
    button.set_tooltip_text(Some(tooltip));
    button.set_valign(gtk::Align::Center);
    button
}

/// Devuelve los cuatro botones, ya conectados, en el orden de iTunes.
pub(crate) fn build(
    command_controller: &SharedCommandController,
    runtime: &SharedRuntime,
    sidebar: &PlaylistSidebar,
    now_playing: &NowPlayingView,
) -> Vec<gtk::Widget> {
    let add = flat_button("list-add-symbolic", &gettext("New Playlist"));
    {
        let (cc, rt, sb) = (command_controller.clone(), runtime.clone(), sidebar.clone());
        add.connect_clicked(move |_| create_new_playlist(&cc, &rt, &sb));
    }

    let shuffle = flat_button("media-playlist-shuffle-symbolic", &gettext("Shuffle"));
    {
        let cc = command_controller.clone();
        shuffle.connect_clicked(move |_| {
            cc.dispatch_succeeded(ApplicationCommand::Playback(
                PlaybackCommand::CycleShuffleMode,
            ));
        });
    }
    let repeat = flat_button("media-playlist-repeat-symbolic", &gettext("Repeat"));
    {
        let cc = command_controller.clone();
        repeat.connect_clicked(move |_| {
            cc.dispatch_succeeded(ApplicationCommand::Playback(
                PlaybackCommand::CycleRepeatMode,
            ));
        });
    }

    let artwork = flat_button("image-x-generic-symbolic", &gettext("Show or hide artwork"));
    artwork.add_css_class(ACTIVE_CLASS);
    {
        let now_playing = now_playing.clone();
        artwork.connect_clicked(move |button| {
            let show = !button.has_css_class(ACTIVE_CLASS);
            if show {
                button.add_css_class(ACTIVE_CLASS);
            } else {
                button.remove_css_class(ACTIVE_CLASS);
            }
            now_playing.set_artwork_visible(show);
        });
    }

    // Refleja el estado de aleatorio/repetir (también cambia desde la LCD).
    {
        let (rt, shuffle, repeat) = (runtime.clone(), shuffle.clone(), repeat.clone());
        let sync = move || {
            let Ok(runtime) = rt.try_borrow() else { return };
            let options = runtime.now_playing().options;
            set_active(&shuffle, options.shuffle_mode != ShuffleMode::Off);
            set_active(&repeat, options.repeat_mode != RepeatMode::Off);
        };
        sync();
        glib::timeout_add_local(std::time::Duration::from_millis(500), move || {
            sync();
            glib::ControlFlow::Continue
        });
    }

    [add, shuffle, repeat, artwork]
        .into_iter()
        .map(|b| b.upcast())
        .collect()
}

fn set_active(button: &gtk::Button, active: bool) {
    if active {
        button.add_css_class(ACTIVE_CLASS);
    } else {
        button.remove_css_class(ACTIVE_CLASS);
    }
}
