// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: versiones nuevas junto al original, sin modificarlo.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use crate::{
    ApplicationRuntime, ApplicationRuntimeError, ApplicationRuntimeResult, LibraryScanResult,
    LibraryScanTask, NotificationCategory, NotificationSeverity, TrackId,
    library_task::LibraryTaskKind, run_library_scan_task,
};
use sustain_i18n::{gettext, tr_format};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VersionFormat {
    Aac,
    Mp3,
}

impl VersionFormat {
    fn label(self) -> &'static str {
        match self {
            Self::Aac => "AAC",
            Self::Mp3 => "MP3",
        }
    }
    fn extension(self) -> &'static str {
        match self {
            Self::Aac => "m4a",
            Self::Mp3 => "mp3",
        }
    }
}

pub struct CreateVersionTask {
    scan: LibraryScanTask,
    sources: Vec<PathBuf>,
    format: VersionFormat,
}

pub struct CreateVersionResult {
    scan: ApplicationRuntimeResult<LibraryScanResult>,
    created: usize,
    failures: usize,
    cancelled: bool,
}

impl ApplicationRuntime {
    pub fn prepare_create_version(
        &mut self,
        ids: &[TrackId],
        format: VersionFormat,
    ) -> ApplicationRuntimeResult<CreateVersionTask> {
        self.ensure_no_conflicting_library_mutation()?;
        let root = self
            .settings
            .library_path()
            .ok_or(ApplicationRuntimeError::LibraryPathUnavailable)?;
        let root = root
            .canonicalize()
            .map_err(|_| ApplicationRuntimeError::LibraryPathUnavailable)?;
        let mut seen = BTreeSet::new();
        let sources = ids
            .iter()
            .filter(|id| seen.insert(**id))
            .map(|id| {
                let track = self
                    .library_track(*id)
                    .ok_or(ApplicationRuntimeError::TrackUnavailable)?;
                checked_source(&root, &track.location.absolute_path(&root))
                    .map_err(|_| ApplicationRuntimeError::VersionSourceOutsideLibrary)
            })
            .collect::<ApplicationRuntimeResult<Vec<_>>>()?;
        if sources.is_empty() {
            return Err(ApplicationRuntimeError::TrackUnavailable);
        }
        let mut scan = self.prepare_library_scan(root)?;
        // Nunca reparar etiquetas de originales, tampoco en bibliotecas administradas.
        scan.repair_malformed_tags = false;
        self.update_create_version_progress(0, sources.len(), format);
        Ok(CreateVersionTask {
            scan,
            sources,
            format,
        })
    }

    pub fn update_create_version_progress(
        &mut self,
        completed: usize,
        total: usize,
        format: VersionFormat,
    ) {
        self.update_library_task_progress(
            LibraryTaskKind::Scan,
            tr_format!(
                gettext("Creating {format} versions: {completed}/{total}"),
                format = format.label(),
                completed = completed,
                total = total
            ),
        );
    }

    pub fn apply_create_version_result(&mut self, result: CreateVersionResult) {
        match result.scan {
            Ok(scan) => self.apply_library_scan_result(scan),
            Err(error) => self.fail_library_scan(error),
        }
        self.push_ephemeral_notification(
            NotificationCategory::LibraryScan,
            if result.failures == 0 {
                NotificationSeverity::Info
            } else {
                NotificationSeverity::Warning
            },
            tr_format!(
                gettext("Created versions: {created}; failed: {failed}; cancelled: {cancelled}"),
                created = result.created,
                failed = result.failures,
                cancelled = if result.cancelled {
                    gettext("Yes")
                } else {
                    gettext("No")
                }
            ),
        );
    }
}

pub fn run_create_version_task(
    mut task: CreateVersionTask,
    mut progress: impl FnMut(usize, usize),
) -> CreateVersionResult {
    let mut created = 0;
    let mut failures = 0;
    for (index, source) in task.sources.iter().enumerate() {
        if task.scan.cancellation_requested.load(Ordering::SeqCst) {
            break;
        }
        match convert_one(
            &task.scan.library_path,
            source,
            task.format,
            &task.scan.cancellation_requested,
        ) {
            Ok(Some(_)) => created += 1,
            Ok(None) => break,
            Err(error) => {
                eprintln!("Sustain300e: crear versión: {error}");
                failures += 1;
            }
        }
        progress(index + 1, task.sources.len());
    }
    let cancelled = task.scan.cancellation_requested.load(Ordering::SeqCst);
    // Indexar las versiones terminadas incluso si el usuario canceló la cola.
    task.scan.cancellation_requested = Arc::new(AtomicBool::new(false));
    let scan = run_library_scan_task(task.scan);
    CreateVersionResult {
        scan,
        created,
        failures,
        cancelled,
    }
}

fn checked_source(root: &Path, source: &Path) -> Result<PathBuf, String> {
    let source = source.canonicalize().map_err(|error| error.to_string())?;
    if !source.starts_with(root) || !source.is_file() {
        return Err("el origen debe estar dentro de la biblioteca".into());
    }
    Ok(source)
}

fn convert_one(
    root: &Path,
    source: &Path,
    format: VersionFormat,
    cancel: &AtomicBool,
) -> Result<Option<PathBuf>, String> {
    let source = checked_source(root, source)?;
    let parent = source.parent().ok_or("origen sin carpeta")?;
    let partial = tempfile::Builder::new()
        .prefix(".sustain-version-")
        .suffix(&format!(".{}", format.extension()))
        .tempfile_in(parent)
        .map_err(|error| error.to_string())?;
    // Mismo ejecutable y convención de invocación que ipod_transcode.
    // Solo imágenes attached_pic: nunca convertir un vídeo musical en carátula.
    let mut command = Command::new("ffmpeg");
    command
        .args(["-nostdin", "-v", "error", "-y", "-i"])
        .arg(&source)
        .args([
            "-map",
            "0:a:0",
            "-map",
            "0:v:disp:attached_pic?",
            "-map_metadata",
            "0",
            "-c:v",
            "copy",
            "-disposition:v",
            "attached_pic",
            "-c:a",
        ])
        .arg(match format {
            VersionFormat::Aac => "aac",
            VersionFormat::Mp3 => "libmp3lame",
        })
        .args([
            "-b:a",
            match format {
                VersionFormat::Aac => "256k",
                VersionFormat::Mp3 => "320k",
            },
        ]);
    if format == VersionFormat::Aac {
        command.args(["-movflags", "+faststart"]);
    }
    let mut stderr = tempfile::tempfile_in(parent).map_err(|error| error.to_string())?;
    let stderr_writer = stderr.try_clone().map_err(|error| error.to_string())?;
    let mut child = command
        .arg(partial.path())
        .stdout(Stdio::null())
        .stderr(stderr_writer)
        .spawn()
        .map_err(|error| error.to_string())?;
    loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(status)) => {
                use std::io::{Read, Seek};
                let mut message = String::new();
                let _ = stderr.rewind();
                let _ = stderr.take(8192).read_to_string(&mut message);
                return Err(format!("ffmpeg: {status}: {message}"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error.to_string());
            }
        }
    }
    if cancel.load(Ordering::SeqCst) {
        return Ok(None);
    }
    // No publicar una salida vacía o ilegible aunque ffmpeg termine con éxito.
    use sustain_metadata::MetadataService;
    let tags = sustain_metadata::LoftyMetadataService
        .read_initial_tags(partial.path())
        .map_err(|error| format!("la versión no se puede importar: {error:?}"))?;
    if tags
        .metadata
        .duration
        .is_none_or(|duration| duration.is_zero())
    {
        return Err("la versión no contiene audio".into());
    }
    // Volver a comprobar la carpeta antes de publicar; persist_noclobber
    // resuelve también colisiones con archivos creados por otro proceso.
    if !parent
        .canonicalize()
        .map_err(|error| error.to_string())?
        .starts_with(root)
    {
        return Err("el destino salió de la biblioteca".into());
    }
    let stem = source
        .file_stem()
        .ok_or("origen sin nombre")?
        .to_string_lossy();
    let mut partial = partial;
    for number in 1.. {
        let suffix = if number == 1 {
            String::new()
        } else {
            format!(" {number}")
        };
        let target = parent.join(format!(
            "{stem} ({}){suffix}.{}",
            format.label(),
            format.extension()
        ));
        match partial.persist_noclobber(&target) {
            Ok(_) => return Ok(Some(target)),
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                partial = error.file
            }
            Err(error) => return Err(error.error.to_string()),
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests;
