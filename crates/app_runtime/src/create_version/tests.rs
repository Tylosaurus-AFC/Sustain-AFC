// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

use super::*;
use sustain_library_store::{LibraryStore, SqliteLibraryStore};
use sustain_metadata::{LoftyMetadataService, MetadataService};

fn fixture(root: &Path, name: &str, artwork: bool) -> PathBuf {
    let path = root.join(name);
    let mut command = Command::new("ffmpeg");
    command.args([
        "-nostdin",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=0.3",
    ]);
    if artwork {
        command.args([
            "-f",
            "lavfi",
            "-i",
            "color=c=red:s=32x32:d=0.04",
            "-map",
            "0:a",
            "-map",
            "1:v",
            "-c:v",
            "mjpeg",
            "-disposition:v",
            "attached_pic",
        ]);
    }
    let output = command
        .args([
            "-c:a",
            "flac",
            "-metadata",
            "title=Prueba",
            "-metadata",
            "artist=Artista",
        ])
        .arg(&path)
        .output()
        .expect("ejecutar ffmpeg");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    path
}

#[test]
fn formats_keep_tags_artwork_original_and_existing_destinations() {
    let dir = tempfile::tempdir().expect("carpeta de prueba");
    let source = fixture(dir.path(), "canción.flac", true);
    let original = std::fs::read(&source).expect("original");
    for format in [VersionFormat::Aac, VersionFormat::Mp3] {
        let occupied = dir.path().join(format!(
            "canción ({}).{}",
            format.label(),
            format.extension()
        ));
        std::fs::write(&occupied, b"conservar").expect("destino existente");
        let target = convert_one(dir.path(), &source, format, &AtomicBool::new(false))
            .expect("convertir")
            .expect("versión creada");
        assert_eq!(
            target.file_name().expect("nombre").to_string_lossy(),
            format!("canción ({}) 2.{}", format.label(), format.extension())
        );
        assert_eq!(std::fs::read(&occupied).expect("destino"), b"conservar");
        let tags = LoftyMetadataService.read_initial_tags(&target);
        assert!(tags.is_ok(), "leer etiquetas {format:?}: {tags:?}");
        let tags = tags.expect("etiquetas válidas");
        assert_eq!(tags.metadata.title.as_deref(), Some("Prueba"));
        assert!(
            LoftyMetadataService
                .read_artwork(&target)
                .expect("leer carátula")
                .is_some()
        );
        let output = Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-i"])
            .arg(&target)
            .args(["-map", "0:a:0", "-f", "null", "-"])
            .output()
            .expect("decodificar");
        assert!(output.status.success());
    }
    assert_eq!(
        std::fs::read(source).expect("original conservado"),
        original
    );
}

#[test]
fn cancellation_and_invalid_input_remove_partials() {
    let dir = tempfile::tempdir().expect("carpeta de prueba");
    let source = fixture(dir.path(), "prueba.flac", false);
    assert!(
        convert_one(
            dir.path(),
            &source,
            VersionFormat::Aac,
            &AtomicBool::new(true)
        )
        .expect("cancelar")
        .is_none()
    );
    std::fs::write(&source, b"no es audio").expect("archivo inválido");
    assert!(
        convert_one(
            dir.path(),
            &source,
            VersionFormat::Mp3,
            &AtomicBool::new(false)
        )
        .is_err()
    );
    assert_eq!(std::fs::read_dir(dir.path()).expect("contenido").count(), 1);
}

#[test]
fn rejects_sources_and_symlinks_outside_root() {
    let root = tempfile::tempdir().expect("biblioteca");
    let outside = tempfile::tempdir().expect("exterior");
    let source = fixture(outside.path(), "exterior.flac", false);
    assert!(
        convert_one(
            root.path(),
            &source,
            VersionFormat::Aac,
            &AtomicBool::new(false)
        )
        .is_err()
    );
    let link = root.path().join("enlace.flac");
    std::os::unix::fs::symlink(&source, &link).expect("enlace");
    assert!(
        convert_one(
            root.path(),
            &link,
            VersionFormat::Aac,
            &AtomicBool::new(false)
        )
        .is_err()
    );
    assert_eq!(
        std::fs::read_dir(outside.path()).expect("exterior").count(),
        1
    );
}

#[test]
fn queue_imports_completed_versions_after_cancellation_without_tag_repairs() {
    let dir = tempfile::tempdir().expect("biblioteca");
    fixture(dir.path(), "uno.flac", false);
    fixture(dir.path(), "dos.flac", false);
    let store = Arc::new(SqliteLibraryStore::open_in_memory().expect("base de prueba"));
    let mut runtime = ApplicationRuntime::new()
        .with_library_services(store.clone(), Arc::new(LoftyMetadataService))
        .expect("servicios");
    runtime.settings.library.path = Some(dir.path().to_path_buf());
    let scan = runtime
        .prepare_library_scan(dir.path().to_path_buf())
        .expect("escanear");
    runtime.apply_library_scan_result(run_library_scan_task(scan).expect("escaneo inicial"));
    let ids: Vec<_> = store
        .tracks()
        .expect("pistas")
        .iter()
        .map(|track| track.id)
        .collect();
    let task = runtime
        .prepare_create_version(&ids, VersionFormat::Aac)
        .expect("preparar");
    assert!(!task.scan.repair_malformed_tags);
    assert!(
        runtime
            .prepare_create_version(&ids, VersionFormat::Mp3)
            .is_err()
    );
    let cancel = task.scan.cancellation_requested.clone();
    let result = run_create_version_task(task, |_, _| cancel.store(true, Ordering::SeqCst));
    assert_eq!(result.created, 1);
    assert!(result.cancelled);
    runtime.apply_create_version_result(result);
    assert_eq!(store.tracks().expect("versiones importadas").len(), 3);
    assert_eq!(
        runtime.background_task_status(),
        crate::BackgroundTaskStatus::Idle
    );
}
