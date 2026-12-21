// SPDX-License-Identifier: GPL-3.0-or-later
//! Sustain300e: respaldo verificado antes de cualquier sincronización. La música que ya
//! está en la biblioteca no se vuelve a copiar; solo se anota de dónde sale.

use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use sha2::{Digest, Sha256};
use sustain_domain::SyncDeviceId;
use sustain_library_store::LibraryStore;

/// Música del dispositivo (ruta relativa) que Sustain copió desde un archivo que
/// todavía existe en la biblioteca. Ante cualquier duda no entra, y se respalda.
pub(crate) fn music_in_library(
    store: &dyn LibraryStore,
    id: &SyncDeviceId,
    library: Option<&Path>,
) -> HashMap<PathBuf, PathBuf> {
    let mut known = HashMap::new();
    let (Some(library), Ok(manifest), Ok(tracks)) =
        (library, store.device_manifest(id), store.tracks())
    else {
        return known;
    };
    let tracks: HashMap<_, _> = tracks.into_iter().map(|t| (t.id, t)).collect();
    for entry in manifest {
        let relative = PathBuf::from(entry.on_device_path.as_str());
        let Some(track) = tracks.get(&entry.track_id) else {
            continue;
        };
        if !relative.starts_with("iPod_Control/Music") || track.location.is_missing() {
            continue;
        }
        let source = track.location.absolute_path(library);
        if source.is_file() {
            known.insert(relative, source);
        }
    }
    known
}

fn digest(path: &Path) -> io::Result<Vec<u8>> {
    use io::Read;
    let mut file = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0_u8; 65536];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(hash.finalize().to_vec())
}

fn inventory(root: &Path, relative: &Path, out: &mut Vec<(PathBuf, bool)>) -> io::Result<()> {
    let mut entries = fs::read_dir(root.join(relative))?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = relative.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            out.push((path.clone(), true));
            inventory(root, &path, out)?;
        } else if kind.is_file() {
            out.push((path, false));
        } else {
            return Err(io::Error::other(
                "el respaldo no admite enlaces ni archivos especiales",
            ));
        }
    }
    Ok(())
}

pub(crate) fn complete_backup(
    root: &Path,
    parent: &Path,
    in_library: &HashMap<PathBuf, PathBuf>,
    cancelled: &dyn Fn() -> bool,
) -> io::Result<PathBuf> {
    let root = root.canonicalize()?;
    // Sustain300e: validar antes de crear carpetas: una configuración inválida
    // tampoco debe crear nada dentro del dispositivo.
    let ancestor = parent
        .ancestors()
        .find(|path| path.exists())
        .ok_or_else(|| io::Error::other("carpeta de respaldo inválida"))?
        .canonicalize()?;
    if ancestor.starts_with(&root) {
        return Err(io::Error::other("el respaldo debe quedar fuera del iPod"));
    }
    fs::create_dir_all(parent)?;
    let parent = parent.canonicalize()?;
    if parent.starts_with(&root) || root.starts_with(&parent) {
        return Err(io::Error::other("el respaldo debe quedar fuera del iPod"));
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let destination = parent.join(format!("{stamp}-{}", std::process::id()));
    fs::create_dir(&destination)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&destination, fs::Permissions::from_mode(0o700))?;
    }
    let mut entries = Vec::new();
    inventory(&root, Path::new(""), &mut entries)?;
    let mut hashes = Vec::new();
    let mut skipped = String::new();
    for (relative, directory) in &entries {
        if cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "respaldo cancelado; iPod conservado",
            ));
        }
        let source = root.join(relative);
        let target = destination.join(relative);
        if *directory {
            fs::create_dir(&target)?;
        } else if let Some(origin) = in_library.get(relative) {
            skipped.push_str(&format!("{}\t{}\n", relative.display(), origin.display()));
        } else {
            if !fs::symlink_metadata(&source)?.file_type().is_file() {
                return Err(io::Error::other("el archivo cambió durante el respaldo"));
            }
            let mut input = fs::File::open(&source)?;
            let mut output = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)?;
            io::copy(&mut input, &mut output)?;
            output.sync_all()?;
            let hash = digest(&source)?;
            if digest(&target)? != hash {
                return Err(io::Error::other("la copia del respaldo no coincide"));
            }
            hashes.push((relative, hash));
        }
    }
    // Sustain300e: no autorizar la escritura si desapareció, apareció o cambió algo
    // mientras se copiaban los demás archivos (incluye juegos y autorizaciones).
    let mut after = Vec::new();
    inventory(&root, Path::new(""), &mut after)?;
    if entries != after {
        return Err(io::Error::other(
            "el contenido del iPod cambió durante el respaldo",
        ));
    }
    for (relative, hash) in hashes {
        if digest(&root.join(relative))? != hash {
            return Err(io::Error::other(
                "el archivo del iPod cambió durante el respaldo",
            ));
        }
    }
    {
        use io::Write;
        let mut list = fs::File::create(parent.join(format!(
            "{stamp}-{}.musica-en-biblioteca.tsv",
            std::process::id()
        )))?;
        list.write_all(skipped.as_bytes())?;
        list.sync_all()?;
    }
    // Sustain300e: hacer duraderas también las entradas de directorio antes
    // de publicar el indicador de respaldo completo.
    #[cfg(unix)]
    {
        for (relative, directory) in entries.iter().rev() {
            if *directory {
                fs::File::open(destination.join(relative))?.sync_all()?;
            }
        }
        fs::File::open(&destination)?.sync_all()?;
    }
    let marker = parent.join(format!("{stamp}-{}.complete", std::process::id()));
    let mut complete = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(marker)?;
    use io::Write;
    complete
        .write_all(b"SHA-256 verified; music already in the library is listed, not copied\n")?;
    complete.sync_all()?;
    #[cfg(unix)]
    fs::File::open(&parent)?.sync_all()?;
    Ok(destination)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_preserves_music_games_and_authorization_and_is_complete() {
        let temp = tempfile::tempdir().expect("datos de prueba");
        let root = temp.path().join("device");
        for (path, bytes) in [
            ("iPod_Control/Music/F00/audio.m4a", b"audio".as_slice()),
            ("iPod_Control/Games_RO/A/Manifest.plist", b"game"),
            ("iPod_Control/GameData_RW/A/save", b"save"),
            ("iPod_Control/GameStats_WO/A/stats", b"stats"),
            ("iPod_Control/iTunes/IC-Info.sidb", b"authorization"),
            ("iPod_Control/iTunes/Play Counts", b"plays"),
        ] {
            fs::create_dir_all(root.join(path).parent().expect("parent")).expect("mkdir");
            fs::write(root.join(path), bytes).expect("fixture");
        }
        let backup = complete_backup(
            &root,
            &temp.path().join("backups"),
            &HashMap::new(),
            &|| false,
        )
        .expect("backup");
        let mut paths = Vec::new();
        inventory(&root, Path::new(""), &mut paths).expect("inventory");
        for (path, directory) in paths {
            if !directory {
                assert_eq!(
                    digest(&root.join(&path)).expect("source"),
                    digest(&backup.join(path)).expect("copy")
                );
            }
        }
        assert!(complete_backup(&root, &root.join("backup"), &HashMap::new(), &|| false).is_err());
        assert!(!root.join("backup").exists());
        assert!(
            complete_backup(
                &root,
                &temp.path().join("cancelled"),
                &HashMap::new(),
                &|| true
            )
            .is_err()
        );
    }

    #[test]
    #[cfg(unix)]
    fn backup_refuses_symlinks_and_leaves_device_untouched() {
        let temp = tempfile::tempdir().expect("datos de prueba");
        let root = temp.path().join("device");
        fs::create_dir(&root).expect("mkdir");
        fs::write(temp.path().join("outside"), b"private").expect("fixture");
        std::os::unix::fs::symlink(temp.path().join("outside"), root.join("link")).expect("link");
        assert!(
            complete_backup(&root, &temp.path().join("backup"), &HashMap::new(), &|| {
                false
            })
            .is_err()
        );
        assert_eq!(
            fs::read(temp.path().join("outside")).expect("source"),
            b"private"
        );
    }

    #[test]
    fn changed_source_does_not_publish_a_complete_backup() {
        let temp = tempfile::tempdir().expect("datos de prueba");
        let root = temp.path().join("device");
        let backups = temp.path().join("backups");
        fs::create_dir(&root).expect("mkdir");
        fs::write(root.join("a"), b"before").expect("fixture");
        fs::write(root.join("b"), b"other").expect("fixture");
        let calls = std::cell::Cell::new(0);
        let changed = || {
            let next = calls.get() + 1;
            calls.set(next);
            if next == 2 {
                fs::write(root.join("a"), b"after").expect("concurrent change");
            }
            false
        };
        assert!(complete_backup(&root, &backups, &HashMap::new(), &changed).is_err());
        assert!(
            fs::read_dir(backups).expect("backups").all(|entry| entry
                .expect("entry")
                .file_type()
                .expect("type")
                .is_dir())
        );
        assert_eq!(fs::read(root.join("a")).expect("source"), b"after");
    }

    #[test]
    fn backup_lists_library_music_instead_of_copying_it() {
        let temp = tempfile::tempdir().expect("datos de prueba");
        let root = temp.path().join("device");
        let music = root.join("iPod_Control/Music/F00");
        fs::create_dir_all(&music).expect("mkdir");
        fs::write(music.join("known.m4a"), b"known").expect("fixture");
        fs::write(music.join("unknown.m4a"), b"unknown").expect("fixture");
        let known = HashMap::from([(
            PathBuf::from("iPod_Control/Music/F00/known.m4a"),
            PathBuf::from("/biblioteca/known.m4a"),
        )]);
        let backups = temp.path().join("backups");
        let backup = complete_backup(&root, &backups, &known, &|| false).expect("backup");
        assert!(!backup.join("iPod_Control/Music/F00/known.m4a").exists());
        assert!(backup.join("iPod_Control/Music/F00/unknown.m4a").exists());
        let list = backup.with_file_name(format!(
            "{}.musica-en-biblioteca.tsv",
            backup.file_name().expect("name").to_string_lossy()
        ));
        assert!(
            fs::read_to_string(list)
                .expect("list")
                .contains("known.m4a")
        );
    }
}
