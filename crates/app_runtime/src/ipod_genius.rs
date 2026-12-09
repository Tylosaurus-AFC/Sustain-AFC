// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Genius del iPod (tools/genius/README.md): el grafo que prepara
//! `tools/genius/genius_exportar.py` en `<datos>/genius-sustain/`, o una migración
//! histórica configurada como origen, se publica al sincronizar si está activado.
//!
//! - `Extras.itdb`: el SQLite que el firmware consulta (`genius_config`,
//!   `genius_metadata`, `genius_similarities`).
//! - `ids.tsv`: `track_id<TAB>genius_id` por pista de la biblioteca.
//! - `cuid.txt`: el `genius_cuid` de 32 caracteres hexadecimales.
//!
//! - `activo`: archivo vacío que enciende la publicación (seguro para la
//!   primera prueba física: sin él no se publica nada).
//! - `mixes-activo`: además publica las Mezclas Genius elegidas en
//!   `<datos>/genius-mixes-seleccion.json` (docs/GENIUS-MIXES.md).
//!
//! Si falta algo (o `SUSTAIN300E_GENIUS=0`), la sincronización sigue como
//! antes: sin Genius y sin tocar el `Extras.itdb` del iPod.

use std::collections::HashMap;
use std::path::PathBuf;

use sustain_device_sync::IpodGenius;
use sustain_domain::{DeviceLayout, SyncDevice, TrackId};

/// Largo y mínimo de las listas, como iTunes.
const TARGET: u16 = 25;
const MINIMUM: u16 = 10;

fn genius_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("SUSTAIN300E_GENIUS_DIR") {
        return PathBuf::from(dir);
    }
    sustain_domain::identity::auxiliary_data_dir().join("genius-sustain") // Sustain300e: la que actualiza genius_actualizar.sh (v2 final mejorado)
}

/// El Genius preparado para `device`, si es un iPod y está listo.
pub(crate) fn load(device: &SyncDevice) -> Option<IpodGenius> {
    if device.layout != DeviceLayout::Ipod
        || std::env::var("SUSTAIN300E_GENIUS").is_ok_and(|value| value == "0")
    {
        return None;
    }
    load_from(&genius_dir())
}

fn load_from(dir: &std::path::Path) -> Option<IpodGenius> {
    if !dir.join("activo").is_file() {
        return None;
    }
    let extras_itdb = std::fs::read(dir.join("Extras.itdb")).ok()?;
    if !extras_itdb.starts_with(b"SQLite format 3\0") {
        eprintln!("Sustain300e: Genius: Extras.itdb no es SQLite; se omite");
        return None;
    }
    let cuid_text = std::fs::read_to_string(dir.join("cuid.txt")).ok()?;
    let cuid: [u8; 32] = cuid_text.trim().as_bytes().try_into().ok()?;
    if !cuid.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let ids = std::fs::read_to_string(dir.join("ids.tsv")).ok()?;
    let track_genius_ids: HashMap<TrackId, u64> = ids
        .lines()
        .filter_map(|line| {
            let (track, genius) = line.split_once('\t')?;
            let track = TrackId::new(track.trim().parse().ok()?)?;
            let genius: u64 = genius.trim().parse().ok()?;
            (genius != 0).then_some((track, genius))
        })
        .collect();
    if track_genius_ids.is_empty() {
        return None;
    }
    Some(IpodGenius {
        header: sustain_ipod::GeniusHeader {
            target: TARGET,
            minimum: MINIMUM,
            cuid,
        },
        mixes: if dir.join("mixes-activo").is_file() {
            load_mixes(dir)
        } else {
            Vec::new()
        },
        track_genius_ids,
        extras_itdb,
    })
}

/// Las mezclas elegidas por Sustain (ventana Mezclas Genius): `genius-mixes-seleccion.json` junto a la carpeta
/// de Genius (o dentro de ella).
fn load_mixes(dir: &std::path::Path) -> Vec<sustain_device_sync::GeniusMixInput> {
    let candidates = [
        dir.join("genius-mixes-seleccion.json"),
        dir.with_file_name("genius-mixes-seleccion.json"),
    ];
    let Some(json) = candidates
        .iter()
        .find_map(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
    else {
        return Vec::new();
    };
    json["mixes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|mix| {
            let id = u64::from_str_radix(mix["id"].as_str()?, 16).ok()?;
            let members = mix
                .get("miembros")
                .or_else(|| mix.get("semillas"))?
                .as_array()?;
            Some(sustain_device_sync::GeniusMixInput {
                id,
                name: mix["nombre"].as_str()?.to_owned(),
                description: mix["descripcion"].as_str().unwrap_or_default().to_owned(),
                track_ids: members
                    .iter()
                    .filter_map(|v| TrackId::new(v.as_i64()?))
                    .collect(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::load_from;

    #[test]
    fn sin_archivos_no_hay_genius() {
        let dir = tempfile::tempdir().expect("tmp");
        assert!(load_from(dir.path()).is_none());
    }

    #[test]
    fn lee_ids_cuid_y_extras() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut sqlite = b"SQLite format 3\0".to_vec();
        sqlite.resize(64, 0);
        std::fs::write(dir.path().join("Extras.itdb"), &sqlite).expect("extras");
        std::fs::write(
            dir.path().join("cuid.txt"),
            "0123456789abcdef0123456789abcdef\n",
        )
        .expect("cuid");
        std::fs::write(
            dir.path().join("ids.tsv"),
            "5\t42245\n6\t0\nbasura\n7\t43580\n",
        )
        .expect("ids");
        assert!(
            load_from(dir.path()).is_none(),
            "sin `activo` no se publica"
        );
        std::fs::write(dir.path().join("activo"), "").expect("activo");
        let genius = load_from(dir.path()).expect("genius");
        assert_eq!(genius.track_genius_ids.len(), 2);
        assert_eq!(&genius.header.cuid, b"0123456789abcdef0123456789abcdef");
        assert_eq!((genius.header.target, genius.header.minimum), (25, 10));
    }
}
