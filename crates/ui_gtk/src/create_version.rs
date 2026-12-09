// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

use crate::{SharedRuntime, track_context::TrackActionCallback};
use gtk::glib;
use std::rc::Rc;
use sustain_app_runtime::{
    NotificationCategory, NotificationSeverity, VersionFormat, run_create_version_task,
    runtime_error_text,
};

// Sustain300e: cola fuera del hilo GTK; resultados y progreso por el runtime.
pub(crate) fn callback(runtime: &SharedRuntime, format: VersionFormat) -> TrackActionCallback {
    let runtime = runtime.clone();
    Rc::new(move |invocation| {
        let prepared = runtime
            .borrow_mut()
            .prepare_create_version(&invocation.selected_track_ids, format);
        let task = match prepared {
            Ok(task) => task,
            Err(error) => {
                runtime.borrow_mut().push_ephemeral_notification(
                    NotificationCategory::LibraryScan,
                    NotificationSeverity::Error,
                    runtime_error_text(&error),
                );
                return;
            }
        };
        let (tx, rx) = async_channel::unbounded();
        std::thread::spawn(move || {
            let result = run_create_version_task(task, |done, total| {
                let _ = tx.send_blocking(Err((done, total)));
            });
            let _ = tx.send_blocking(Ok(result));
        });
        let runtime = runtime.clone();
        glib::MainContext::default().spawn_local(async move {
            while let Ok(message) = rx.recv().await {
                match message {
                    Err((done, total)) => runtime
                        .borrow_mut()
                        .update_create_version_progress(done, total, format),
                    Ok(result) => {
                        runtime.borrow_mut().apply_create_version_result(result);
                        return;
                    }
                }
            }
            runtime
                .borrow_mut()
                .fail_library_scan(sustain_app_runtime::ApplicationRuntimeError::LibraryScanFailed);
        });
    })
}
