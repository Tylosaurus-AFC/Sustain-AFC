// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e: detección de formatos admitidos por Cast (MP3/AAC/FLAC) y conversión temporal de ALAC.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::NamedTempFile;

use crate::error::{CastError, CastResult};

/// Archivo listo para servirse por HTTP al receptor Google Cast.
/// Si se transcodificó desde ALAC, conserva el `NamedTempFile` para que se borre al soltarse.
pub struct PreparedMedia {
    path: PathBuf,
    content_type: &'static str,
    _temp_file: Option<NamedTempFile>,
}

impl PreparedMedia {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn content_type(&self) -> &'static str {
        self.content_type
    }

    pub fn is_transcoded(&self) -> bool {
        self._temp_file.is_some()
    }
}

/// Prepara un archivo local para emitirse por Google Cast.
///
/// Formatos directos: MP3, AAC (M4A/MP4/AAC), FLAC, OGG, WAV.
/// ALAC (en contenedor M4A/MP4) se convierte a un FLAC temporal que se elimina automáticamente.
pub fn prepare_media(path: &Path) -> CastResult<PreparedMedia> {
    if !path.is_file() {
        return Err(CastError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("media file not found: {}", path.display()),
        )));
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();

    match ext.as_str() {
        "mp3" => Ok(PreparedMedia {
            path: path.to_path_buf(),
            content_type: "audio/mpeg",
            _temp_file: None,
        }),
        "flac" => Ok(PreparedMedia {
            path: path.to_path_buf(),
            content_type: "audio/flac",
            _temp_file: None,
        }),
        "aac" => Ok(PreparedMedia {
            path: path.to_path_buf(),
            content_type: "audio/aac",
            _temp_file: None,
        }),
        "ogg" | "oga" | "opus" => Ok(PreparedMedia {
            path: path.to_path_buf(),
            content_type: "audio/ogg",
            _temp_file: None,
        }),
        "wav" => Ok(PreparedMedia {
            path: path.to_path_buf(),
            content_type: "audio/wav",
            _temp_file: None,
        }),
        "m4a" | "mp4" => {
            if is_alac_mp4(path)? {
                transcode_alac_to_flac(path)
            } else {
                Ok(PreparedMedia {
                    path: path.to_path_buf(),
                    content_type: "audio/mp4",
                    _temp_file: None,
                })
            }
        }
        other => Err(CastError::UnsupportedFormat(format!(
            "extension '.{other}' is not supported by Default Media Receiver"
        ))),
    }
}

/// Detecta si un contenedor MP4/M4A contiene una pista ALAC buscando el átomo `alac`
/// en los primeros o últimos 512 KiB (donde suele ubicarse el átomo `moov`/`stsd`).
pub fn is_alac_mp4(path: &Path) -> CastResult<bool> {
    const WINDOW: usize = 512 * 1024;
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();

    let head_len = usize::try_from(len.min(WINDOW as u64)).unwrap_or(WINDOW);
    let mut buf = vec![0u8; head_len];
    file.read_exact(&mut buf)?;
    if contains_subslice(&buf, b"alac") {
        return Ok(true);
    }

    if len > WINDOW as u64 {
        let tail_start = len.saturating_sub(WINDOW as u64);
        file.seek(SeekFrom::Start(tail_start))?;
        let mut tail = Vec::with_capacity(WINDOW);
        file.read_to_end(&mut tail)?;
        if contains_subslice(&tail, b"alac") {
            return Ok(true);
        }
    }

    Ok(false)
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

fn transcode_alac_to_flac(source: &Path) -> CastResult<PreparedMedia> {
    let temp = tempfile::Builder::new()
        .prefix("sustain300e-cast-")
        .suffix(".flac")
        .tempfile()?;
    let dest = temp.path().to_path_buf();

    // Primero intentamos con GStreamer (siempre presente en Debian 13 con Sustain300e).
    if run_gst_alac_to_flac(source, &dest).is_ok() {
        return Ok(PreparedMedia {
            path: dest,
            content_type: "audio/flac",
            _temp_file: Some(temp),
        });
    }

    // Respaldo con ffmpeg si está instalado.
    if run_ffmpeg_alac_to_flac(source, &dest).is_ok() {
        return Ok(PreparedMedia {
            path: dest,
            content_type: "audio/flac",
            _temp_file: Some(temp),
        });
    }

    Err(CastError::Transcode(
        "could not transcode ALAC to FLAC with gst-launch-1.0 or ffmpeg".to_owned(),
    ))
}

fn run_gst_alac_to_flac(source: &Path, dest: &Path) -> CastResult<()> {
    let src_arg = format!("location={}", source.display());
    let dst_arg = format!("location={}", dest.display());
    let status = Command::new("gst-launch-1.0")
        .args([
            "-q",
            "filesrc",
            &src_arg,
            "!",
            "qtdemux",
            "!",
            "avdec_alac",
            "!",
            "audioconvert",
            "!",
            "flacenc",
            "!",
            "filesink",
            &dst_arg,
        ])
        .status()?;

    if status.success() && dest.metadata().is_ok_and(|m| m.len() > 0) {
        Ok(())
    } else {
        Err(CastError::Transcode(format!(
            "gst-launch-1.0 exited with {status}"
        )))
    }
}

fn run_ffmpeg_alac_to_flac(source: &Path, dest: &Path) -> CastResult<()> {
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-i"])
        .arg(source)
        .args(["-vn", "-c:a", "flac"])
        .arg(dest)
        .status()?;

    if status.success() && dest.metadata().is_ok_and(|m| m.len() > 0) {
        Ok(())
    } else {
        Err(CastError::Transcode(format!("ffmpeg exited with {status}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn detects_mp3_and_flac_directly() {
        let mut mp3 = tempfile::Builder::new()
            .suffix(".mp3")
            .tempfile()
            .expect("tmp");
        mp3.write_all(b"ID3test").expect("write");
        let prepared = prepare_media(mp3.path()).expect("prepare mp3");
        assert_eq!(prepared.content_type(), "audio/mpeg");
        assert!(!prepared.is_transcoded());

        let mut flac = tempfile::Builder::new()
            .suffix(".flac")
            .tempfile()
            .expect("tmp");
        flac.write_all(b"fLaCtest").expect("write");
        let prepared = prepare_media(flac.path()).expect("prepare flac");
        assert_eq!(prepared.content_type(), "audio/flac");
        assert!(!prepared.is_transcoded());
    }

    #[test]
    fn detects_alac_atom_in_m4a() {
        let mut aac = tempfile::Builder::new()
            .suffix(".m4a")
            .tempfile()
            .expect("tmp");
        aac.write_all(b"\x00\x00\x00\x18ftypM4A mp4a")
            .expect("write");
        assert!(!is_alac_mp4(aac.path()).expect("check aac"));

        let mut alac = tempfile::Builder::new()
            .suffix(".m4a")
            .tempfile()
            .expect("tmp");
        alac.write_all(b"\x00\x00\x00\x18ftypM4A \x00\x00\x00\x24alac")
            .expect("write");
        assert!(is_alac_mp4(alac.path()).expect("check alac"));
    }
}
