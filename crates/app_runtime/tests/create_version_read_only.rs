// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

// Sustain300e: proceso de pruebas separado porque el modo es global.
use std::{process::Command, sync::Arc};
use sustain_app_runtime::{
    ApplicationRuntime, VersionFormat, run_create_version_task, run_library_scan_task,
};
use sustain_domain::{ApplicationCommand, UserSettings};
use sustain_library_store::{LibraryStore, SqliteLibraryStore};
use sustain_metadata::LoftyMetadataService;

#[test]
fn create_version_works_with_files_read_only() {
    sustain_metadata::set_files_read_only(true);
    let dir = tempfile::tempdir().expect("biblioteca de prueba");
    let source = dir.path().join("prueba.flac");
    let output = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=0.3",
            "-metadata",
            "title=Prueba",
        ])
        .arg(&source)
        .output()
        .expect("generar audio");
    assert!(output.status.success());
    let original = std::fs::read(&source).expect("original");
    let store = Arc::new(SqliteLibraryStore::open_in_memory().expect("base de prueba"));
    let mut runtime = ApplicationRuntime::new()
        .with_library_services(store.clone(), Arc::new(LoftyMetadataService))
        .expect("servicios");
    runtime
        .handle_command(ApplicationCommand::UpdateSettings(
            UserSettings::with_library_path(Some(dir.path().to_path_buf())),
        ))
        .expect("configurar biblioteca");
    let task = runtime
        .prepare_library_scan(dir.path().to_path_buf())
        .expect("preparar escaneo");
    runtime.apply_library_scan_result(run_library_scan_task(task).expect("escanear"));
    let ids = store
        .tracks()
        .expect("pistas")
        .iter()
        .map(|track| track.id)
        .collect::<Vec<_>>();
    let task = runtime
        .prepare_create_version(&ids, VersionFormat::Mp3)
        .expect("permitir versión nueva");
    runtime.apply_create_version_result(run_create_version_task(task, |_, _| {}));
    assert_eq!(store.tracks().expect("importación inmediata").len(), 2);
    assert_eq!(std::fs::read(&source).expect("original intacto"), original);
    assert!(sustain_metadata::files_read_only());
}
