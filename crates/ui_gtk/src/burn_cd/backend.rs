// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: preparación y grabación sin modificar los originales.
use std::{
    path::PathBuf,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use sustain_i18n::gettext;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Format {
    Audio,
    Mp3,
    Data,
}
#[derive(Clone)]
pub(super) struct Song {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
}
pub(super) struct Options {
    pub format: Format,
    pub gap: u32,
    pub sound: bool,
    pub text: bool,
    pub dummy: bool,
    pub device: String,
}

fn run(command: &mut Command, cancel: &AtomicBool) -> Result<(), String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(gettext("Cancelled"));
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return if status.success() {
                Ok(())
            } else {
                Err(format!(
                    "{}: {status}",
                    command.get_program().to_string_lossy()
                ))
            };
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
fn tool(names: &[&str]) -> Option<PathBuf> {
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .flat_map(|p| names.iter().map(move |n| p.join(n)))
        .find(|p| p.is_file())
}
struct Temporary(PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn quote(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_control() || c == '"' || c == '\\' {
                ' '
            } else {
                c
            }
        })
        .collect()
}

pub(super) fn split(
    sizes: &[u64],
    capacity: u64,
    max_tracks: usize,
) -> Result<Vec<std::ops::Range<usize>>, String> {
    if sizes.is_empty() {
        return Err(gettext("The playlist is empty."));
    }
    let mut result = Vec::new();
    let mut start = 0;
    let mut total = 0;
    for (i, &size) in sizes.iter().enumerate() {
        if size > capacity {
            return Err(gettext("A track is too large for one disc."));
        }
        if total + size > capacity || i - start == max_tracks {
            result.push(start..i);
            start = i;
            total = 0;
        }
        total += size;
    }
    result.push(start..sizes.len());
    Ok(result)
}

// La preparación completa mide los archivos convertidos antes de ofrecer varios discos.
pub(super) fn prepare(
    songs: &[Song],
    options: &Options,
    cancel: &AtomicBool,
    progress: impl Fn(String),
) -> Result<Prepared, String> {
    let writer = tool(&["wodim", "cdrskin", "cdrdao"])
        .ok_or_else(|| gettext("Install wodim or cdrskin (or cdrdao for audio CDs)."))?;
    if options.format != Format::Audio && writer.file_name().is_some_and(|n| n == "cdrdao") {
        return Err(gettext("Install wodim or cdrskin for MP3 and data CDs."));
    }
    prepare_with_writer(songs, options, cancel, progress, writer)
}

fn prepare_with_writer(
    songs: &[Song],
    options: &Options,
    cancel: &AtomicBool,
    progress: impl Fn(String),
    writer: PathBuf,
) -> Result<Prepared, String> {
    if options.format != Format::Data && tool(&["ffmpeg"]).is_none() {
        return Err(gettext("Install ffmpeg to convert audio tracks."));
    }
    let dir = loop {
        let path = std::env::temp_dir().join(format!(
            "sustain-cd-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_nanos()
        ));
        match std::fs::create_dir(&path) {
            Ok(()) => break Temporary(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    };
    let mut files = Vec::new();
    let mut sizes = Vec::new();
    for (i, song) in songs.iter().enumerate() {
        progress(format!("{}/{}", i + 1, songs.len()));
        if cancel.load(Ordering::Relaxed) {
            return Err(gettext("Cancelled"));
        }
        let ext = match options.format {
            Format::Audio => "wav",
            Format::Mp3 => "mp3",
            Format::Data => song
                .path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("bin"),
        };
        let path = dir.0.join(format!("track-{:04}.{ext}", i + 1));
        if options.format == Format::Data {
            std::fs::copy(&song.path, &path).map_err(|e| e.to_string())?;
        } else {
            let mut cmd = Command::new("ffmpeg");
            cmd.args(["-nostdin", "-v", "error", "-i"])
                .arg(&song.path)
                .args(["-map", "0:a:0", "-vn", "-ar", "44100", "-ac", "2"]);
            if options.sound {
                cmd.args(["-af", "loudnorm=I=-16:TP=-1.5:LRA=11"]);
            }
            if options.format == Format::Audio {
                cmd.args(["-c:a", "pcm_s16le"]);
            } else {
                cmd.args(["-c:a", "libmp3lame", "-b:a", "192k"]);
            }
            run(cmd.arg(&path), cancel)?;
        }
        let bytes = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
        sizes.push(if options.format == Format::Audio {
            bytes.div_ceil(2352) + u64::from(options.gap) * 75
        } else {
            bytes.div_ceil(2048) * 2048
        });
        files.push(path);
    }
    let ranges = split(
        &sizes,
        if options.format == Format::Audio {
            80 * 60 * 75
        } else {
            700 * 1024 * 1024 - 2 * 1024 * 1024
        },
        if options.format == Format::Audio {
            99
        } else {
            usize::MAX
        },
    )?;
    Ok(Prepared {
        dir,
        writer,
        files,
        ranges,
    })
}
pub(super) struct Prepared {
    dir: Temporary,
    writer: PathBuf,
    files: Vec<PathBuf>,
    pub ranges: Vec<std::ops::Range<usize>>,
}
impl Prepared {
    pub fn burn(
        &self,
        index: usize,
        songs: &[Song],
        options: &Options,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let range = self.ranges[index].clone();
        if options.format == Format::Audio {
            let toc = self.dir.0.join("disc.toc");
            let mut text = String::from("CD_DA\n");
            if options.text {
                text.push_str(
                    "CD_TEXT { LANGUAGE_MAP { 0 : EN } LANGUAGE 0 { TITLE \"Sustain\" } }\n",
                );
            }
            for i in range.clone() {
                text.push_str("TRACK AUDIO\n");
                if options.text {
                    text.push_str(&format!(
                        "CD_TEXT {{ LANGUAGE 0 {{ TITLE \"{}\" PERFORMER \"{}\" }} }}\n",
                        quote(&songs[i].title),
                        quote(&songs[i].artist)
                    ));
                }
                if i != range.start && options.gap > 0 {
                    text.push_str(&format!("PREGAP 00:{:02}:00\n", options.gap));
                }
                text.push_str(&format!("FILE \"{}\" 0\n", self.files[i].display()));
            }
            if self.writer.file_name().is_some_and(|name| name == "cdrdao") {
                std::fs::write(&toc, text).map_err(|e| e.to_string())?;
                let mut cmd = Command::new(&self.writer);
                cmd.args(["write", "--device", &options.device]);
                if options.dummy {
                    cmd.arg("--simulate");
                }
                return run(cmd.arg(toc), cancel);
            }
            // CUE permite pausas y CD-Text también con wodim/cdrskin.
            let cue = self.dir.0.join("disc.cue");
            let mut text = String::new();
            for (n, i) in range.enumerate() {
                text.push_str(&format!(
                    "FILE \"{}\" WAVE\n TRACK {:02} AUDIO\n",
                    self.files[i].display(),
                    n + 1
                ));
                if options.text {
                    text.push_str(&format!(
                        " TITLE \"{}\"\n PERFORMER \"{}\"\n",
                        quote(&songs[i].title),
                        quote(&songs[i].artist)
                    ));
                }
                if n > 0 && options.gap > 0 {
                    text.push_str(&format!(" PREGAP 00:{:02}:00\n", options.gap));
                }
                text.push_str(" INDEX 01 00:00:00\n");
            }
            std::fs::write(&cue, text).map_err(|e| e.to_string())?;
            let mut cmd = Command::new(&self.writer);
            cmd.arg(format!("dev={}", options.device)).arg("-dao");
            if options.dummy {
                cmd.arg("-dummy");
            }
            if options.text {
                cmd.arg("-text");
            }
            run(cmd.arg(format!("cuefile={}", cue.display())), cancel)
        } else {
            let image_tool = tool(&["genisoimage", "mkisofs"])
                .ok_or_else(|| gettext("Install genisoimage to create data CDs."))?;
            let iso = self.dir.0.join("disc.iso");
            let mut cmd = Command::new(image_tool);
            cmd.args(["-J", "-R", "-o"])
                .arg(&iso)
                .args(&self.files[range]);
            run(&mut cmd, cancel)?;
            if std::fs::metadata(&iso).map_err(|e| e.to_string())?.len() > 700 * 1024 * 1024 {
                return Err(gettext("A track is too large for one disc."));
            }
            let mut cmd = Command::new(&self.writer);
            cmd.arg(format!("dev={}", options.device))
                .args(["-dao", "-data"]);
            if options.dummy {
                cmd.arg("-dummy");
            }
            run(cmd.arg(iso), cancel)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capacity_and_order() {
        assert_eq!(
            split(&[4, 6, 1, 9], 10, 99).expect("operación de prueba"),
            vec![0..2, 2..4]
        );
        assert!(split(&[11], 10, 99).is_err());
        assert!(split(&[], 10, 99).is_err());
        assert_eq!(
            split(&[1, 1, 1], 10, 2).expect("operación de prueba"),
            vec![0..2, 2..3]
        );
    }
    #[test]
    fn cancelled_child() {
        let cancel = AtomicBool::new(true);
        assert!(run(Command::new("sleep").arg("30"), &cancel).is_err());
    }
    #[test]
    fn simulated_writer_and_cleanup() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("sustain-dummy-test-{}", std::process::id()));
        std::fs::create_dir(&path).expect("operación de prueba");
        let dir = Temporary(path.clone());
        let writer = path.join("writer");
        std::fs::write(
            &writer,
            "#!/bin/sh\ncase \" $* \" in *' -dummy '*) exit 0;; *) exit 7;; esac\n",
        )
        .expect("operación de prueba");
        std::fs::set_permissions(&writer, std::fs::Permissions::from_mode(0o700))
            .expect("operación de prueba");
        let file = path.join("track.wav");
        std::fs::write(&file, b"test").expect("operación de prueba");
        let prepared = Prepared {
            dir,
            writer,
            files: vec![file.clone()],
            ranges: std::iter::once(0..1).collect(),
        };
        let songs = vec![Song {
            path: file,
            title: "Title".into(),
            artist: "Artist".into(),
        }];
        let mut options = Options {
            format: Format::Audio,
            gap: 2,
            sound: false,
            text: true,
            dummy: true,
            device: "simulated".into(),
        };
        let cancel = AtomicBool::new(false);
        prepared
            .burn(0, &songs, &options, &cancel)
            .expect("operación de prueba");
        let cue = std::fs::read_to_string(path.join("disc.cue")).expect("operación de prueba");
        assert!(cue.contains("TITLE \"Title\""));
        options.dummy = false;
        assert!(prepared.burn(0, &songs, &options, &cancel).is_err());
        drop(prepared);
        assert!(!path.exists());
    }
    #[test]
    fn conversion_preserves_source_and_cleans_copies() {
        // ffmpeg es opcional en ejecución; la prueba se activa donde está instalado.
        if tool(&["ffmpeg"]).is_none() {
            return;
        }
        let root = Temporary(
            std::env::temp_dir().join(format!("sustain-convert-test-{}", std::process::id())),
        );
        std::fs::create_dir(&root.0).expect("directorio de prueba");
        let source = root.0.join("original.wav");
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&16036u32.to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&8000u32.to_le_bytes());
        wav.extend_from_slice(&16000u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&16000u32.to_le_bytes());
        wav.resize(16044, 0);
        std::fs::write(&source, &wav).expect("audio de prueba");
        let songs = vec![Song {
            path: source.clone(),
            title: String::new(),
            artist: String::new(),
        }];
        let options = Options {
            format: Format::Audio,
            gap: 0,
            sound: false,
            text: false,
            dummy: true,
            device: "simulated".into(),
        };
        let prepared = prepare_with_writer(
            &songs,
            &options,
            &AtomicBool::new(false),
            |_| {},
            root.0.join("simulated-writer"),
        )
        .expect("conversión WAV");
        let result = std::fs::read(&prepared.files[0]).expect("WAV convertido");
        assert_eq!(&result[22..24], &2u16.to_le_bytes());
        assert_eq!(&result[24..28], &44100u32.to_le_bytes());
        assert_eq!(&result[34..36], &16u16.to_le_bytes());
        let converted = prepared.dir.0.clone();
        drop(prepared);
        assert!(!converted.exists());
        assert_eq!(std::fs::read(source).expect("original intacto"), wav);
    }
    #[test]
    fn text_cannot_inject_cue() {
        assert_eq!(quote("a\"\n\\b"), "a   b");
    }
}
