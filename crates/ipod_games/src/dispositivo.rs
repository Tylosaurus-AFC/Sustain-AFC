//! Lo que el iPod ya tiene: juegos en `Games_RO`, partidas y la autorización.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::paquete::{leer_manifest, sha256_archivo};
use crate::{GAMEDATA_RW, GAMES_RO, GAMESTATS_WO, IC_INFO, Resultado};

/// Carpeta temporal de instalación (misma unidad que `Games_RO`, para poder renombrar).
pub const PREPARACION: &str = "iPod_Control/.sustain300e-juegos";

#[derive(Debug, Clone, Serialize)]
pub struct JuegoInstalado {
    pub carpeta: String,
    pub guid: Option<String>,
    pub nombre: Option<String>,
    pub version: Option<String>,
    pub plataformas: Vec<u32>,
    pub bytes: u64,
    pub archivos: usize,
    /// Tiene `GameData_RW/<GUID>` o `GameStats_WO/<GUID>`.
    pub tiene_partidas: bool,
    /// `None` si la carpeta no tiene `Manifest.plist` legible (instalación a medias o ajena).
    pub problema: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Autorizacion {
    pub tamano: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Estado {
    pub juegos: Vec<JuegoInstalado>,
    pub autorizacion: Option<Autorizacion>,
    pub carpetas_partidas: Vec<String>,
    pub restos_preparacion: bool,
}

impl Estado {
    pub fn buscar(&self, guid: &str) -> Option<&JuegoInstalado> {
        self.juegos.iter().find(|j| {
            j.guid
                .as_deref()
                .is_some_and(|g| g.eq_ignore_ascii_case(guid))
                || j.carpeta.eq_ignore_ascii_case(guid)
        })
    }
}

pub(crate) fn medir(dir: &Path) -> (u64, usize) {
    let mut bytes = 0;
    let mut n = 0;
    let mut pila = vec![dir.to_owned()];
    while let Some(d) = pila.pop() {
        let Ok(it) = fs::read_dir(&d) else { continue };
        for e in it.flatten() {
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                pila.push(e.path());
            } else if t.is_file() {
                bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
                n += 1;
            }
        }
    }
    (bytes, n)
}

/// Busca un hijo de `dir` sin distinguir mayúsculas (FAT32 no distingue; un ext4 de prueba sí).
pub fn hijo(dir: &Path, nombre: &str) -> Option<PathBuf> {
    let directo = dir.join(nombre);
    if directo.exists() {
        return Some(directo);
    }
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(nombre))
        .map(|e| e.path())
}

fn listar(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with('.'))
        .collect();
    v.sort();
    v
}

pub fn escanear(raiz: &Path) -> Resultado<Estado> {
    let partidas: Vec<String> = [GAMEDATA_RW, GAMESTATS_WO]
        .iter()
        .flat_map(|d| listar(&raiz.join(d)))
        .collect();
    let mut juegos = Vec::new();
    let ro = raiz.join(GAMES_RO);
    for carpeta in listar(&ro) {
        let dir = ro.join(&carpeta);
        let (bytes, archivos) = medir(&dir);
        let mut j = JuegoInstalado {
            carpeta: carpeta.clone(),
            guid: None,
            nombre: None,
            version: None,
            plataformas: Vec::new(),
            bytes,
            archivos,
            tiene_partidas: false,
            problema: None,
        };
        match hijo(&dir, "Manifest.plist").map(fs::read) {
            None => {
                j.problema = Some("sin Manifest.plist (incompleto: el iPod no lo muestra)".into())
            }
            Some(Err(e)) => j.problema = Some(format!("Manifest.plist ilegible: {e}")),
            Some(Ok(b)) if b.len() > 1024 * 1024 => {
                j.problema = Some("Manifest.plist demasiado grande".into())
            }
            Some(Ok(b)) => match leer_manifest(&b) {
                Ok(m) => {
                    if !m.guid.eq_ignore_ascii_case(&carpeta) {
                        j.problema = Some(format!("la carpeta no coincide con el GUID {}", m.guid));
                    }
                    let mut p: Vec<u32> = m.plataformas.iter().map(|p| p.id).collect();
                    p.sort_unstable();
                    p.dedup();
                    j.plataformas = p;
                    j.guid = Some(m.guid);
                    j.nombre = Some(m.nombre);
                    j.version = Some(m.version);
                }
                Err(e) => j.problema = Some(e.to_string()),
            },
        }
        let clave = j.guid.clone().unwrap_or_else(|| carpeta.clone());
        j.tiene_partidas = partidas.iter().any(|p| p.eq_ignore_ascii_case(&clave));
        juegos.push(j);
    }
    let ic = raiz.join(IC_INFO);
    let autorizacion = if ic.is_file() {
        Some(Autorizacion {
            tamano: fs::metadata(&ic)?.len(),
            sha256: sha256_archivo(&ic)?,
        })
    } else {
        None
    };
    Ok(Estado {
        juegos,
        autorizacion,
        carpetas_partidas: partidas,
        restos_preparacion: raiz.join(PREPARACION).exists(),
    })
}

/// Lee `FamilyID` de `iPod_Control/Device/SysInfo` (texto `Clave: valor`) o de SysInfoExtended (plist XML).
pub fn family_id(raiz: &Path) -> Option<u32> {
    let dev = raiz.join("iPod_Control/Device");
    if let Some(t) = hijo(&dev, "SysInfo").and_then(|p| fs::read_to_string(p).ok()) {
        for l in t.lines() {
            if let Some((k, v)) = l.split_once(':')
                && k.trim() == "FamilyID"
                && let Ok(n) = v.trim().parse()
            {
                return Some(n);
            }
        }
    }
    let x = hijo(&dev, "SysInfoExtended").and_then(|p| fs::read(p).ok())?;
    let v = plist::Value::from_reader(std::io::Cursor::new(x)).ok()?;
    let d = v.as_dictionary()?;
    ["FamilyID", "UpdaterFamilyID"]
        .iter()
        .find_map(|k| d.get(k).and_then(plist::Value::as_unsigned_integer))
        .map(|n| n as u32)
}
