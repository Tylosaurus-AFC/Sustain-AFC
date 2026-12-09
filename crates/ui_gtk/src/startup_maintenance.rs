// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: una sola alarma para el mantenimiento no urgente del arranque.

use gtk::glib;
use std::cell::RefCell;

type Job = (&'static str, Box<dyn FnOnce()>);
thread_local! {
    static PENDING: RefCell<Vec<Job>> = const { RefCell::new(Vec::new()) };
}

/// Agrupa trabajos automáticos; los controles explícitos siguen disponibles.
pub(crate) fn defer(name: &'static str, job: impl FnOnce() + 'static) {
    let first = PENDING.with_borrow_mut(|jobs| {
        jobs.push((name, Box::new(job)));
        jobs.len() == 1
    });
    sustain_app_runtime::startup_trace::event("mantenimiento aplazado 120 s");
    if first {
        glib::timeout_add_local_full(
            std::time::Duration::from_secs(120),
            glib::Priority::LOW,
            || {
                let jobs = PENDING.with_borrow_mut(std::mem::take);
                for (name, job) in jobs {
                    let _trace = sustain_app_runtime::startup_trace::task(name);
                    job();
                }
                glib::ControlFlow::Break
            },
        );
    }
}
