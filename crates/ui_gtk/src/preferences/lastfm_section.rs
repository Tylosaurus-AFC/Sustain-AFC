// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e: cuenta Last.fm y opciones; todas las llamadas HTTP son asíncronas.
use super::super::{ApplicationCommand, command_controller::SharedCommandController};
use super::{HELPER_MAX_WIDTH_CHARS, HELPER_MIN_WIDTH_CHARS};
use gtk::{gio, glib, prelude::*};
use sustain_i18n::{gettext, tr_format};

pub(super) fn build(controller: SharedCommandController) -> gtk::Widget {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.set_margin_start(24);
    content.set_margin_end(24);
    content.set_margin_top(20);
    content.set_margin_bottom(24);
    content.append(&super::section_heading(&gettext("Last.fm")));
    let status = gtk::Label::new(None);
    status.set_xalign(0.0);
    status.set_wrap(true);
    status.set_width_chars(HELPER_MIN_WIDTH_CHARS);
    status.set_max_width_chars(HELPER_MAX_WIDTH_CHARS);
    content.append(&status);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let connect = gtk::Button::with_label(&gettext("Connect"));
    let authorized = gtk::Button::with_label(&gettext("I have authorized"));
    let disconnect = gtk::Button::with_label(&gettext("Disconnect"));
    for button in [&connect, &authorized, &disconnect] {
        buttons.append(button);
    }
    content.append(&buttons);
    let options = controller.runtime().borrow().settings().lastfm;
    for (label, active, field) in [
        (gettext("Enable scrobbling"), options.enabled, 0),
        (gettext("Send now playing"), options.now_playing, 1),
        (gettext("Do not scrobble when muted"), options.skip_muted, 2),
    ] {
        let check = gtk::CheckButton::with_label(&label);
        check.set_active(active);
        let controller = controller.clone();
        check.connect_toggled(move |check| {
            let mut settings = controller.runtime().borrow().settings().clone();
            match field {
                0 => settings.lastfm.enabled = check.is_active(),
                1 => settings.lastfm.now_playing = check.is_active(),
                _ => settings.lastfm.skip_muted = check.is_active(),
            }
            let _ = controller.dispatch(ApplicationCommand::UpdateSettings(settings));
        });
        content.append(&check);
    }
    let controller_connect = controller.clone();
    connect.connect_clicked(move |_| {
        if let Some(service) = controller_connect.runtime().borrow().lastfm() {
            service.connect();
        }
    });
    let controller_authorized = controller.clone();
    authorized.connect_clicked(move |_| {
        if let Some(service) = controller_authorized.runtime().borrow().lastfm() {
            service.authorized();
        }
    });
    let controller_disconnect = controller.clone();
    disconnect.connect_clicked(move |_| {
        if let Some(service) = controller_disconnect.runtime().borrow().lastfm() {
            service.disconnect();
        }
    });

    let weak_content = content.downgrade();
    let weak_status = status.downgrade();
    let weak_connect = connect.downgrade();
    let weak_authorized = authorized.downgrade();
    let weak_disconnect = disconnect.downgrade();
    let mut previous_error = None;
    let refresh = move || {
        let (Some(_content), Some(status), Some(connect), Some(authorized), Some(disconnect)) = (
            weak_content.upgrade(),
            weak_status.upgrade(),
            weak_connect.upgrade(),
            weak_authorized.upgrade(),
            weak_disconnect.upgrade(),
        ) else {
            return glib::ControlFlow::Break;
        };
        let runtime = controller.runtime();
        let (snapshot, url) = {
            let runtime = runtime.borrow();
            let Some(service) = runtime.lastfm() else {
                status.set_text(&gettext("Last.fm is unavailable."));
                connect.set_sensitive(false);
                authorized.set_visible(false);
                disconnect.set_sensitive(false);
                return glib::ControlFlow::Continue;
            };
            (service.status(), service.take_authorization_url())
        };
        if let Some(url) = url
            && gio::AppInfo::launch_default_for_uri(&url, None::<&gio::AppLaunchContext>).is_err()
        {
            controller.report_command_warning(gettext(
                "Could not open the Last.fm authorization page. Try connecting again.",
            ));
        }
        let account = if snapshot.reconnect {
            gettext("Reconnect your account")
        } else if snapshot.connected {
            tr_format!(
                gettext("Connected: {user}"),
                user = snapshot.user.as_deref().unwrap_or("Last.fm")
            )
        } else {
            gettext("Not connected")
        };
        let last_sent = snapshot
            .queue
            .last_sent
            .and_then(|time| glib::DateTime::from_unix_local(time).ok())
            .and_then(|time| time.format("%x %X").ok())
            .map_or_else(|| gettext("Never"), |s| s.to_string());
        let mut text = tr_format!(
            gettext("{account}\nPending scrobbles: {pending}\nLast sent: {last_sent}"),
            account = account,
            pending = snapshot.queue.pending,
            last_sent = last_sent
        );
        if snapshot.error == Some(sustain_app_runtime::lastfm::Error::Credentials) {
            text.push_str(&gettext("\nAdd api_key and shared_secret to lastfm.json, then connect. Existing ipod300e credentials are imported automatically."));
        } else if snapshot.error != previous_error
            && let Some(error) = snapshot.error
        {
            let message = match error {
                sustain_app_runtime::lastfm::Error::Api(9) => {
                    gettext("Last.fm: reconnect your account. Pending scrobbles are retained.")
                }
                sustain_app_runtime::lastfm::Error::Api(14) => {
                    gettext("Authorize Sustain on Last.fm, then click I have authorized.")
                }
                sustain_app_runtime::lastfm::Error::Storage => {
                    gettext("Last.fm: could not save account or queue data.")
                }
                _ => gettext("Last.fm request failed. Pending scrobbles will retry automatically."),
            };
            controller.report_command_warning(message);
        }
        previous_error = snapshot.error;
        status.set_text(&text);
        connect.set_label(&if snapshot.connected {
            gettext("Reconnect")
        } else {
            gettext("Connect")
        });
        connect.set_sensitive(!snapshot.busy);
        authorized.set_visible(snapshot.authorizing);
        authorized.set_sensitive(!snapshot.busy);
        disconnect.set_sensitive((snapshot.connected || snapshot.authorizing) && !snapshot.busy);
        glib::ControlFlow::Continue
    };
    let mut refresh = refresh;
    refresh();
    glib::timeout_add_local(std::time::Duration::from_millis(500), refresh);
    content.upcast()
}
