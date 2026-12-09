// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: lectura de capítulos MP4/QuickTime mediante ffprobe, fuera del hilo GTK.
use std::{path::Path, process::Command, time::Duration};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudiobookChapter {
    pub title: String,
    pub start: Duration,
}

pub fn read_audiobook_chapters(path: &Path) -> Result<Vec<AudiobookChapter>, String> {
    let output = Command::new("ffprobe")
        .args(["-v", "error", "-show_chapters", "-of", "json", "-i"])
        .arg(path)
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    parse_chapters(&output.stdout)
}

fn parse_chapters(bytes: &[u8]) -> Result<Vec<AudiobookChapter>, String> {
    let json: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let mut chapters: Vec<_> = json["chapters"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|chapter| {
            let seconds = chapter["start_time"].as_str()?.parse::<f64>().ok()?;
            let start = Duration::try_from_secs_f64(seconds).ok()?;
            Some(AudiobookChapter {
                title: chapter["tags"]["title"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                start,
            })
        })
        .collect();
    chapters.sort_by_key(|chapter| chapter.start);
    Ok(chapters)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_chapters_from_synthetic_m4b() {
        let directory = tempfile::tempdir().expect("directorio sintético");
        let metadata = directory.path().join("chapters.txt");
        let audio = directory.path().join("book.m4b");
        std::fs::write(&metadata, ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1250\ntitle=Primero\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=1250\nEND=2500\ntitle=Segundo\n").expect("capítulos sintéticos");
        let output = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=2.5",
                "-f",
                "ffmetadata",
                "-i",
            ])
            .arg(metadata)
            .args(["-map_metadata", "1", "-map_chapters", "1", "-c:a", "aac"])
            .arg(&audio)
            .output()
            .expect("ffmpeg de pruebas");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let chapters = read_audiobook_chapters(&audio).expect("leer archivo sintético");
        assert_eq!(chapters.len(), 2);
        assert_eq!(chapters[0].title, "Primero");
        assert_eq!(chapters[1].title, "Segundo");
        assert_eq!(chapters[1].start, Duration::from_millis(1250));
    }
    #[test]
    fn chapters_keep_titles_fractional_times_and_order() {
        let chapters = parse_chapters(br#"{"chapters":[{"start_time":"12.345","tags":{"title":"Segundo"}},{"start_time":"0"},{"start_time":"NaN"},{"start_time":"-1"}]}"#).expect("capítulos sintéticos válidos");
        assert_eq!(chapters.len(), 2);
        assert_eq!(chapters[0].start, Duration::ZERO);
        assert_eq!(chapters[1].title, "Segundo");
        assert_eq!(chapters[1].start, Duration::from_millis(12345));
        assert!(
            parse_chapters(b"{}")
                .expect("capítulos sintéticos válidos")
                .is_empty()
        );
        assert!(parse_chapters(b"invalid").is_err());
    }
}
