// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

// Sustain300e: proceso separado para no alterar el modo global de otras pruebas.
use sustain_metadata::{
    FieldChange, LoftyMetadataService, MetadataChange, MetadataError, MetadataService,
};

#[test]
fn lyrics_export_respects_read_only_library_and_existing_destinations() {
    let directory = tempfile::tempdir().expect("directorio sintético");
    let source = directory.path().join("original.mp3");
    let copy = directory.path().join("ipod.mp3");
    assert!(
        std::process::Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=duration=0.1"
            ])
            .arg(&source)
            .status()
            .expect("ffmpeg")
            .success()
    );
    let before = std::fs::read(&source).expect("original");
    sustain_metadata::set_files_read_only(true);
    assert_eq!(
        LoftyMetadataService.write_metadata(
            &source,
            MetadataChange {
                lyrics: FieldChange::Set("No escribir".into()),
                ..MetadataChange::default()
            }
        ),
        Err(MetadataError::FilesReadOnly)
    );
    sustain_metadata::copy_with_ipod_lyrics(&source, &copy, "Canción\nLínea")
        .expect("copia permitida");
    assert_eq!(
        LoftyMetadataService
            .read_initial_tags(&copy)
            .expect("etiqueta")
            .metadata
            .lyrics
            .as_deref(),
        Some("Canción\nLínea")
    );
    let bytes = std::fs::read(&copy).expect("copia");
    assert_eq!(&bytes[..4], b"ID3\x03", "ID3v2.3 para el firmware");
    assert!(bytes.windows(4).any(|bytes| bytes == b"USLT"));
    assert!(sustain_metadata::copy_with_ipod_lyrics(&source, &source, "Prohibido").is_err());
    let link = directory.path().join("enlace.mp3");
    std::fs::hard_link(&source, &link).expect("enlace sintético");
    assert!(sustain_metadata::copy_with_ipod_lyrics(&source, &link, "Prohibido").is_err());
    assert_eq!(std::fs::read(source).expect("original intacto"), before);
}
