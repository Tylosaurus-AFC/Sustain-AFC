// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Tylosaurus-AFC

//! Sustain300e: identidad de distribución fijada al compilar, sin compartir datos.

use std::path::PathBuf;
use std::sync::OnceLock;

static AUXILIARY_OVERRIDE: OnceLock<PathBuf> = OnceLock::new();

/// Sustain300e: aislar ayudantes antes de arrancar trabajadores en --local-scope.
pub fn set_auxiliary_data_dir(path: PathBuf) -> Result<(), PathBuf> {
    AUXILIARY_OVERRIDE.set(path)
}

pub const APP_ID: &str = match option_env!("SUSTAIN_APP_ID") {
    Some(value) => value,
    None => "io.github.tylosaurus_afc.Sustain300e",
};
pub const APP_NAME: &str = match option_env!("SUSTAIN_APP_NAME") {
    Some(value) => value,
    None => "Sustain300e",
};
pub const BINARY_NAME: &str = match option_env!("SUSTAIN_BINARY_NAME") {
    Some(value) => value,
    None => "sustain300e",
};
pub const XDG_NAME: &str = match option_env!("SUSTAIN_XDG_NAME") {
    Some(value) => value,
    None => "sustain300e",
};
pub const MPRIS_BUS_NAME: &str = match option_env!("SUSTAIN_MPRIS_BUS_NAME") {
    Some(value) => value,
    None => "org.mpris.MediaPlayer2.sustain",
};

fn xdg_dir(variable: &str, fallback: &str) -> Option<PathBuf> {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(fallback)))
        .map(|base| base.join(XDG_NAME))
}

pub fn data_dir() -> Option<PathBuf> {
    xdg_dir("XDG_DATA_HOME", ".local/share")
}

pub fn config_dir() -> Option<PathBuf> {
    if let Some(root) = AUXILIARY_OVERRIDE.get() {
        return Some(root.join("config"));
    }
    xdg_dir("XDG_CONFIG_HOME", ".config")
}

pub fn cache_dir() -> Option<PathBuf> {
    if let Some(root) = AUXILIARY_OVERRIDE.get() {
        return Some(root.join("cache"));
    }
    xdg_dir("XDG_CACHE_HOME", ".cache")
}

/// Los ayudantes privados pueden mantener una raíz elegida por el usuario.
pub fn auxiliary_data_dir() -> PathBuf {
    if let Some(path) = AUXILIARY_OVERRIDE.get() {
        return path.clone();
    }
    std::env::var_os("SUSTAIN300E_DIR")
        .map(PathBuf::from)
        .or_else(data_dir)
        .unwrap_or_else(|| std::env::temp_dir().join(XDG_NAME))
}

#[cfg(test)]
mod tests {
    #[test]
    fn distribution_paths_are_separate_from_upstream() {
        assert_ne!(super::XDG_NAME, "sustain");
        if let Some(path) = super::data_dir() {
            assert_eq!(
                path.file_name().and_then(|name| name.to_str()),
                Some(super::XDG_NAME)
            );
        }
    }
}
