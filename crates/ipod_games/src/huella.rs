//! Huella SHA-256 de las zonas protegidas del iPod (`Games_RO`, partidas, `IC-Info.sidb`).
//!
//! Se toma antes y después de cualquier operación que no deba tocarlas (la sincronización musical) y se
//! comparan: cualquier diferencia es un fallo.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::paquete::sha256_archivo;
use crate::{Resultado, ZONAS_PROTEGIDAS};

/// ruta relativa (con `/`) → (tamaño, SHA-256). Las carpetas vacías cuentan como entrada con tamaño `u64::MAX`.
pub type Huella = BTreeMap<String, (u64, String)>;

pub fn tomar(raiz: &Path) -> Resultado<Huella> {
    tomar_zonas(raiz, &ZONAS_PROTEGIDAS)
}

pub fn tomar_zonas(raiz: &Path, zonas: &[&str]) -> Resultado<Huella> {
    let mut h = Huella::new();
    for zona in zonas {
        let mut pila = vec![raiz.join(zona)];
        while let Some(p) = pila.pop() {
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            let rel = p
                .strip_prefix(raiz)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");
            if meta.is_dir() {
                let hijos: Vec<_> = fs::read_dir(&p)?.flatten().map(|e| e.path()).collect();
                if hijos.is_empty() {
                    h.insert(rel, (u64::MAX, String::new()));
                }
                pila.extend(hijos);
            } else if meta.is_file() {
                h.insert(rel, (meta.len(), sha256_archivo(&p)?));
            }
        }
    }
    Ok(h)
}

/// Diferencias legibles entre dos huellas.
pub fn diferencias(antes: &Huella, despues: &Huella) -> Vec<String> {
    let mut v = Vec::new();
    for (k, a) in antes {
        match despues.get(k) {
            None => v.push(format!("desapareció {k}")),
            Some(d) if d != a => v.push(format!("cambió {k}")),
            _ => {}
        }
    }
    v.extend(
        despues
            .keys()
            .filter(|k| !antes.contains_key(*k))
            .map(|k| format!("apareció {k}")),
    );
    v
}
