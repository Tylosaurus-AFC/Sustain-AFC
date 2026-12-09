// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Integración discreta de la actualización automática de Genius en segundo plano.
//!
//! Observa las solicitudes emitidas por el runtime cuando se agregan canciones nuevas,
//! respeta el retardo de agrupación (`debounce`), la prioridad mínima y las pausas por
//! sincronización de iPod o carga alta de CPU, y muestra un aviso discreto en la barra de estado.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::glib;
use gtk::prelude::*;
use sustain_app_runtime::genius_updater::{
    BusyState, GeniusUpdateConfig, GeniusUpdateEvent, GeniusUpdateScheduler, read_cpu_load_ratio,
};
use sustain_app_runtime::{NotificationCategory, NotificationId, NotificationSeverity};
use sustain_i18n::gettext;

use crate::SharedRuntime;

const POLL_INTERVAL: Duration = Duration::from_secs(5);

/// Instala el observador en segundo plano que actualiza Genius al agregar música.
pub(crate) fn install(
    runtime: &SharedRuntime,
    window: &gtk::ApplicationWindow,
    database: &std::path::Path,
) {
    let mut config = GeniusUpdateConfig::from_env().with_database(database);
    if let Some(service) = runtime.borrow().lastfm() {
        config.extra_env.push((
            "SUSTAIN_GENIUS_CREDENTIALS_FILE".into(),
            service.credentials_path().to_string_lossy().into_owned(),
        ));
    }
    let scheduler = Rc::new(RefCell::new(GeniusUpdateScheduler::new(config)));
    scheduler.borrow().cleanup_pause_file();

    let alive = Rc::new(Cell::new(true));
    let notification: Rc<Cell<Option<NotificationId>>> = Rc::new(Cell::new(None));

    {
        let alive = alive.clone();
        let scheduler = scheduler.clone();
        window.connect_destroy(move |_| {
            alive.set(false);
            scheduler.borrow().cleanup_pause_file();
        });
    }

    let runtime = runtime.clone();
    glib::timeout_add_local_full(POLL_INTERVAL, glib::Priority::LOW, move || {
        if !alive.get() {
            return glib::ControlFlow::Break;
        }
        let now = Instant::now();
        let (requested, busy) = {
            let mut rt = runtime.borrow_mut();
            let requested = rt.take_genius_update_request();
            let busy = BusyState {
                device_sync: rt.device_sync_in_progress(),
                background_task: rt.background_task_status().is_running(),
                analysis_running: rt.is_analysis_running(),
                cpu_load_ratio: read_cpu_load_ratio(),
            };
            (requested, busy)
        };

        let events = {
            let mut sched = scheduler.borrow_mut();
            if requested {
                sched.schedule(now);
            }
            sched.tick(now, busy)
        };

        if !events.is_empty() {
            let mut rt = runtime.borrow_mut();
            for event in events {
                match event {
                    GeniusUpdateEvent::Started => {
                        if let Some(old) = notification.take() {
                            rt.dismiss_notification(old);
                        }
                        let id = rt.push_persistent_notification(
                            NotificationCategory::GeniusBackground,
                            NotificationSeverity::Info,
                            gettext("Updating Genius…"),
                            false,
                        );
                        notification.set(Some(id));
                    }
                    GeniusUpdateEvent::Paused(_) => {
                        if let Some(id) = notification.get() {
                            rt.update_notification_body(id, gettext("Updating Genius (paused)…"));
                        }
                    }
                    GeniusUpdateEvent::Resumed => {
                        if let Some(id) = notification.get() {
                            rt.update_notification_body(id, gettext("Updating Genius…"));
                        }
                    }
                    GeniusUpdateEvent::Finished { ok, .. } => {
                        if let Some(id) = notification.take() {
                            rt.dismiss_notification(id);
                        }
                        if ok {
                            crate::genius_dialog::invalidate_cache();
                            crate::genius_mixes_dialog::invalidate_cache();
                        }
                    }
                }
            }
        }

        glib::ControlFlow::Continue
    });
}
