// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

use std::{
    collections::HashSet,
    path::{Component, Path, PathBuf},
};

// Sustain300e: una regla compartida para escaneo, importación y vigilancia.
#[derive(Clone, Debug, Default)]
pub struct ImportExclusions {
    folders: Vec<PathBuf>,
    files: HashSet<PathBuf>,
}

fn normalized(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            other => result.push(other.as_os_str()),
        }
    }
    result
}

impl ImportExclusions {
    pub fn new(folders: Vec<PathBuf>, files: Vec<PathBuf>) -> Self {
        let expand = |paths: Vec<PathBuf>| {
            paths
                .into_iter()
                .flat_map(|path| {
                    let canonical = std::fs::canonicalize(&path).ok();
                    std::iter::once(normalized(&path)).chain(canonical)
                })
                .collect::<Vec<_>>()
        };
        Self {
            folders: expand(folders),
            files: expand(files).into_iter().collect(),
        }
    }

    pub fn excludes(&self, path: &Path) -> bool {
        let matches = |path: &Path| {
            self.files.contains(path) || self.folders.iter().any(|folder| path.starts_with(folder))
        };
        matches(&normalized(path)) || std::fs::canonicalize(path).is_ok_and(|path| matches(&path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusions_match_components_and_canonical_aliases() {
        let root = crate::tests::unique_test_directory();
        let excluded = root.join("Downloads");
        std::fs::create_dir_all(&excluded).expect("datos de prueba");
        let episode = root.join("episode.mp3");
        std::fs::write(&episode, b"test").expect("datos de prueba");
        std::os::unix::fs::symlink(&excluded, root.join("alias")).expect("datos de prueba");
        std::os::unix::fs::symlink(&episode, root.join("alias.mp3")).expect("datos de prueba");
        let exclusions = ImportExclusions::new(vec![excluded.clone()], vec![episode]);
        assert!(exclusions.excludes(&excluded.join("incomplete.tmp/download.mp3")));
        assert!(exclusions.excludes(&root.join("alias")));
        assert!(exclusions.excludes(&root.join("alias.mp3")));
        assert!(exclusions.excludes(&root.join("other/../Downloads/song.mp3")));
        assert!(!exclusions.excludes(&root.join("Downloads-other/song.mp3")));
        assert!(!exclusions.excludes(&root.join("song.mp3")));
        std::fs::remove_dir_all(root).expect("datos de prueba");
    }
}
