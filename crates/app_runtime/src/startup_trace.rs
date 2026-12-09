// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: actividad de arranque optativa, sin rutas ni datos de canciones.

use std::{sync::OnceLock, time::Instant};

fn origin() -> Option<Instant> {
    static ORIGIN: OnceLock<Option<Instant>> = OnceLock::new();
    *ORIGIN.get_or_init(|| {
        std::env::var_os("SUSTAIN300E_TRACE_STARTUP")
            .filter(|value| value == "1")
            .map(|_| Instant::now())
    })
}

/// Registra tiempo monotónico e hilo únicamente con SUSTAIN300E_TRACE_STARTUP=1.
pub fn event(name: &'static str) {
    if let Some(origin) = origin() {
        eprintln!(
            "[ARRANQUE +{:.3}s {:?}] {name}",
            origin.elapsed().as_secs_f64(),
            std::thread::current().id()
        );
    }
}

/// Tramo que registra comienzo y final, incluso al salir por error.
pub struct Task(&'static str);

/// Comienza un tramo de actividad.
pub fn task(name: &'static str) -> Task {
    event(name);
    Task(name)
}

impl Drop for Task {
    fn drop(&mut self) {
        if let Some(origin) = origin() {
            eprintln!(
                "[ARRANQUE +{:.3}s {:?}] fin: {}",
                origin.elapsed().as_secs_f64(),
                std::thread::current().id(),
                self.0
            );
        }
    }
}
