// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

// Sustain300e: logind concede un plazo delay; ninguna llamada D-Bus espera en GTK.
use crate::SharedRuntime;
use gtk::{gio, glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Default)]
struct SleepCycle {
    sleeping: bool,
    generation: u64,
}

impl SleepCycle {
    fn change(&mut self, sleeping: bool) -> Option<u64> {
        if self.sleeping == sleeping {
            return None;
        }
        self.sleeping = sleeping;
        self.generation += 1;
        Some(self.generation)
    }
}

struct Monitor {
    cycle: RefCell<SleepCycle>,
    inhibitor: RefCell<Option<gio::UnixFDList>>,
    runtime: SharedRuntime,
    playback_changed: crate::PlaybackChangedCallback,
    stopped: Cell<bool>,
}

impl Monitor {
    #[allow(
        clippy::future_not_send,
        reason = "GIO y el runtime Rc se usan solo mediante spawn_local en GTK"
    )]
    async fn inhibit(&self, proxy: &gio::DBusProxy) {
        let result = proxy
            .call_with_unix_fd_list_future(
                "Inhibit",
                Some(
                    &(
                        "sleep",
                        sustain_domain::identity::APP_NAME,
                        "Release audio before sleep",
                        "delay",
                    )
                        .to_variant(),
                ),
                gio::DBusCallFlags::NONE,
                2000,
                None::<&gio::UnixFDList>,
            )
            .await;
        match result {
            Ok((_, Some(fds))) if fds.length() > 0 => {
                if !self.cycle.borrow().sleeping && !self.stopped.get() {
                    self.inhibitor.replace(Some(fds));
                    eprintln!("Sustain300e: logind: inhibidor sleep/delay adquirido");
                }
            }
            Ok(_) => eprintln!("Sustain300e: logind: Inhibit no devolvió descriptor"),
            Err(error) => eprintln!("Sustain300e: logind: no se pudo inhibir: {error}"),
        }
    }

    fn current(&self, generation: u64) -> bool {
        !self.stopped.get() && self.cycle.borrow().generation == generation
    }

    fn changed(self: &Rc<Self>, proxy: &gio::DBusProxy, sleeping: bool) {
        let Some(generation) = self.cycle.borrow_mut().change(sleeping) else {
            return;
        };
        eprintln!("Sustain300e: logind: PrepareForSleep({sleeping}), ciclo={generation}");
        let monitor = self.clone();
        let proxy = proxy.clone();
        if sleeping {
            if let Err(error) = self.runtime.borrow_mut().prepare_for_sleep() {
                eprintln!("Sustain300e: suspensión: no se pudo preparar audio: {error:?}");
            }
            (self.playback_changed)();
            glib::MainContext::default().spawn_local(async move {
                let deadline = Instant::now() + Duration::from_secs(2);
                while monitor.current(generation)
                    && !monitor.runtime.borrow().sleep_ready()
                    && Instant::now() < deadline
                {
                    glib::timeout_future(Duration::from_millis(20)).await;
                }
                if monitor.current(generation) {
                    eprintln!(
                        "Sustain300e: suspensión: libera delay, audio listo={}",
                        monitor.runtime.borrow().sleep_ready()
                    );
                    monitor.inhibitor.borrow_mut().take();
                }
            });
        } else {
            self.inhibitor.borrow_mut().take();
            glib::MainContext::default().spawn_local(async move {
                monitor.inhibit(&proxy).await;
                let deadline = Instant::now() + Duration::from_secs(5);
                let mut warned = false;
                while monitor.current(generation) {
                    if monitor.runtime.borrow().sleep_ready() {
                        let result = monitor.runtime.borrow().resume_after_sleep();
                        match result {
                            Ok(true) => { (monitor.playback_changed)(); eprintln!("Sustain300e: reanudación: recuperación terminada"); break; }
                            Ok(false) => {}
                            Err(error) => { (monitor.playback_changed)(); eprintln!("Sustain300e: reanudación: error de audio: {error:?}"); break; }
                        }
                    }
                    if !warned && Instant::now() >= deadline {
                        warned = true;
                        eprintln!("Sustain300e: reanudación: trabajador de audio no termina; GTK sigue disponible");
                    }
                    glib::timeout_future(Duration::from_millis(50)).await;
                }
            });
        }
    }
}

pub(crate) fn install(
    app: &gtk::Application,
    runtime: SharedRuntime,
    playback_changed: crate::PlaybackChangedCallback,
) {
    let app = app.downgrade();
    glib::MainContext::default().spawn_local(async move {
        let proxy = match gio::DBusProxy::for_bus_future(
            gio::BusType::System,
            gio::DBusProxyFlags::DO_NOT_LOAD_PROPERTIES,
            None,
            "org.freedesktop.login1",
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
        )
        .await
        {
            Ok(proxy) => proxy,
            Err(error) => {
                eprintln!("Sustain300e: logind: monitor no disponible: {error}");
                return;
            }
        };
        let Some(app) = app.upgrade() else {
            return;
        };
        let monitor = Rc::new(Monitor {
            cycle: RefCell::new(SleepCycle::default()),
            inhibitor: RefCell::new(None),
            runtime,
            playback_changed,
            stopped: Cell::new(false),
        });
        let listener = monitor.clone();
        // connect_local permite usar Rc; GDBus entrega la señal en este contexto GLib.
        let handler = proxy.connect_local("g-signal", false, move |values| {
            if values[2].get::<String>().ok().as_deref() == Some("PrepareForSleep")
                && let Ok(parameters) = values[3].get::<glib::Variant>()
                && let Some((sleeping,)) = parameters.get::<(bool,)>()
                && let Ok(proxy) = values[0].get::<gio::DBusProxy>()
            {
                listener.changed(&proxy, sleeping);
            }
            None
        });
        let shutdown_monitor = monitor.clone();
        let shutdown_proxy = proxy.clone();
        let handler = RefCell::new(Some(handler));
        app.connect_shutdown(move |_| {
            shutdown_monitor.stopped.set(true);
            shutdown_monitor.inhibitor.borrow_mut().take();
            if let Some(handler) = handler.borrow_mut().take() {
                shutdown_proxy.disconnect(handler);
            }
        });
        monitor.inhibit(&proxy).await;
    });
}

#[cfg(test)]
mod tests {
    use super::SleepCycle;

    #[test]
    fn duplicate_signals_and_fast_sleep_cycles() {
        let mut cycle = SleepCycle::default();
        assert_eq!(cycle.change(false), None);
        assert_eq!(cycle.change(true), Some(1));
        assert_eq!(cycle.change(true), None);
        assert_eq!(cycle.change(false), Some(2));
        assert_eq!(cycle.change(false), None);
        assert_eq!(cycle.change(true), Some(3));
        // Una tarea del despertar anterior no puede restaurar audio durante el nuevo sueño.
        assert_ne!(cycle.generation, 2);
    }
}
