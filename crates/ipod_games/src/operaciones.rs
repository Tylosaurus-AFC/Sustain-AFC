//! Instalar, desinstalar, respaldar y restaurar juegos.
//!
//! Garantías:
//! - **Instalar** escribe en `iPod_Control/.sustain300e-juegos/<GUID>/`, verifica cada archivo (tamaño + CRC del
//!   ZIP), escribe `Manifest.plist` el último y solo entonces renombra la carpeta a `Games_RO/<GUID>`. Un corte
//!   (desconexión, disco lleno, cancelación) deja a lo sumo la carpeta de preparación, que el firmware no lee y que
//!   [`limpiar_preparacion`] borra (es lo único que se borra sin respaldo, y es nuestro).
//! - **Desinstalar** respalda antes en el PC (con verificación SHA-256), quita `Manifest.plist` primero para que el
//!   iPod deje de listarlo, y **no toca las partidas** (`GameData_RW`, `GameStats_WO`).
//! - **Restaurar** nunca borra nada del iPod: solo copia lo que falta (y, si se pide, reemplaza lo distinto).
//! - `IC-Info.sidb` solo se respalda y se restaura byte a byte; nunca se genera ni se modifica.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::compat::{Familia, Veredicto, veredicto};
use crate::dispositivo::{self, PREPARACION, hijo};
use crate::paquete::{self, sha256_archivo};
use crate::{Error, GAMEDATA_RW, GAMES_RO, GAMESTATS_WO, IC_INFO, Resultado, ZONAS_PROTEGIDAS};

/// Margen que se deja libre en el iPod además del tamaño del juego.
pub const MARGEN: u64 = 16 * 1024 * 1024;

#[derive(Default)]
pub struct Opciones<'a> {
    pub familia: Option<Familia>,
    /// Espacio libre del iPod; `None` = no comprobar (lo mide quien llama).
    pub espacio_libre: Option<u64>,
    /// Instalar aunque la compatibilidad sea dudosa (nunca si es incompatible).
    pub aceptar_dudoso: bool,
    pub cancelar: Option<&'a dyn Fn() -> bool>,
    /// Solo pruebas: simula un corte tras escribir N archivos.
    pub fallar_tras: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Instalado {
    pub guid: String,
    pub nombre: String,
    pub archivos: usize,
    pub bytes: u64,
}

fn escribir_atomico(destino: &Path, datos: &[u8]) -> Resultado<()> {
    let tmp = destino.with_extension("s300e-tmp");
    {
        let mut f = File::create(&tmp)?;
        f.write_all(datos)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, destino)?;
    Ok(())
}

/// Borra la carpeta de preparación (restos de una instalación cortada). Solo contiene lo que Sustain escribió.
pub fn limpiar_preparacion(raiz: &Path) -> Resultado<bool> {
    let p = raiz.join(PREPARACION);
    if p.exists() {
        fs::remove_dir_all(&p)?;
        return Ok(true);
    }
    Ok(false)
}

pub fn instalar(raiz: &Path, ipg: &Path, op: &Opciones) -> Resultado<Instalado> {
    let paq = paquete::analizar(ipg)?;
    if let Some(f) = op.familia {
        match veredicto(f, &paq.ids_plataforma()) {
            Veredicto::Compatible => {}
            Veredicto::Dudoso if op.aceptar_dudoso => {}
            v => {
                return Err(Error::Incompatible(format!(
                    "{} (plataformas {:?}) en {}: {v:?}",
                    paq.nombre,
                    paq.ids_plataforma(),
                    f.nombre()
                )));
            }
        }
    }
    if paq.sinf.is_empty() {
        return Err(Error::Paquete(format!(
            "{}: sin .sinf, el firmware no lo ejecutaría",
            paq.nombre
        )));
    }
    let estado = dispositivo::escanear(raiz)?;
    if let Some(j) = estado.buscar(&paq.guid) {
        return Err(Error::YaInstalado(format!(
            "{} ({}) ya está en Games_RO/{}",
            paq.nombre, paq.guid, j.carpeta
        )));
    }
    if let Some(libre) = op.espacio_libre {
        let necesita = paq.tamano_instalado + MARGEN;
        if libre < necesita {
            return Err(Error::SinEspacio {
                faltan: necesita - libre,
            });
        }
    }
    let ro = raiz.join(GAMES_RO);
    fs::create_dir_all(&ro)?;
    let prep = raiz.join(PREPARACION).join(&paq.guid);
    if prep.exists() {
        fs::remove_dir_all(&prep)?;
    }
    fs::create_dir_all(&prep)?;
    let r = copiar_paquete(ipg, &prep, op);
    let bytes = match r {
        Ok(b) => b,
        Err(e) => {
            let _ = fs::remove_dir_all(&prep);
            let _ = fs::remove_dir(raiz.join(PREPARACION));
            return Err(e);
        }
    };
    let destino = ro.join(&paq.guid);
    if let Err(e) = fs::rename(&prep, &destino) {
        let _ = fs::remove_dir_all(&prep);
        return Err(e.into());
    }
    let _ = fs::remove_dir(raiz.join(PREPARACION));
    // Lo que crea iTunes/iOpenPod para que el firmware guarde partidas y estadísticas.
    fs::create_dir_all(raiz.join(GAMEDATA_RW))?;
    fs::create_dir_all(raiz.join(GAMESTATS_WO))?;
    Ok(Instalado {
        guid: paq.guid,
        nombre: paq.nombre,
        archivos: paq.archivos,
        bytes,
    })
}

fn copiar_paquete(origen: &Path, prep: &Path, op: &Opciones) -> Resultado<u64> {
    let mut o = paquete::Origen::abrir(origen)?;
    let mut archivos = o.archivos();
    // Manifest.plist al final: sin él el firmware no muestra el juego.
    archivos.sort_by_key(|(r, _)| r.eq_ignore_ascii_case("Manifest.plist"));
    let mut bytes = 0;
    for (i, (rel, _)) in archivos.iter().enumerate() {
        if op.cancelar.is_some_and(|c| c()) {
            return Err(Error::Cancelado);
        }
        if op.fallar_tras == Some(i) {
            return Err(Error::Io(std::io::Error::new(
                std::io::ErrorKind::NotConnected,
                "corte simulado",
            )));
        }
        let destino = prep.join(rel);
        // `rel` viene de componentes ya validados; aun así se comprueba que quede dentro.
        if !destino.starts_with(prep) || crate::zip::ruta_segura(rel).is_none() {
            return Err(Error::RutaInsegura(rel.clone()));
        }
        if let Some(p) = destino.parent() {
            fs::create_dir_all(p)?;
        }
        let mut f = BufWriter::new(File::create(&destino)?);
        bytes += o.copiar(rel, &mut f)?;
        f.into_inner()
            .map_err(|e| Error::Io(e.into_error()))?
            .sync_all()?;
    }
    Ok(bytes)
}

// ---------------------------------------------------------------- respaldo

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifiestoRespaldo {
    pub creado: u64,
    /// ruta relativa a la raíz del iPod → (tamaño, SHA-256)
    pub archivos: BTreeMap<String, (u64, String)>,
}

pub const NOMBRE_MANIFIESTO: &str = "respaldo-juegos.json";

fn copiar_verificado(origen: &Path, destino: &Path) -> Resultado<(u64, String)> {
    if let Some(p) = destino.parent() {
        fs::create_dir_all(p)?;
    }
    let tmp = destino.with_extension("s300e-tmp");
    fs::copy(origen, &tmp)?;
    fs::OpenOptions::new().write(true).open(&tmp)?.sync_all()?;
    let (a, b) = (sha256_archivo(origen)?, sha256_archivo(&tmp)?);
    if a != b {
        let _ = fs::remove_file(&tmp);
        return Err(Error::Respaldo(format!(
            "la copia de {} no coincide",
            origen.display()
        )));
    }
    fs::rename(&tmp, destino)?;
    Ok((fs::metadata(destino)?.len(), b))
}

fn archivos_bajo(raiz: &Path, rel: &str) -> Vec<PathBuf> {
    let mut v = Vec::new();
    let mut pila = vec![raiz.join(rel)];
    while let Some(p) = pila.pop() {
        if p.is_dir() {
            pila.extend(
                fs::read_dir(&p)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| e.path()),
            );
        } else if p.is_file() {
            v.push(p);
        }
    }
    v.sort();
    v
}

fn rel_de(raiz: &Path, p: &Path) -> String {
    p.strip_prefix(raiz)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Respalda las zonas indicadas (por defecto todas las protegidas) en `destino`, verificando cada copia.
pub fn respaldar(
    raiz: &Path,
    destino: &Path,
    zonas: Option<&[&str]>,
) -> Resultado<ManifiestoRespaldo> {
    let zonas = zonas.unwrap_or(&ZONAS_PROTEGIDAS);
    let mut m = ManifiestoRespaldo {
        creado: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        archivos: BTreeMap::new(),
    };
    for z in zonas {
        for p in archivos_bajo(raiz, z) {
            let rel = rel_de(raiz, &p);
            let r = copiar_verificado(&p, &destino.join(&rel))?;
            m.archivos.insert(rel, r);
        }
    }
    let json = serde_json::to_vec_pretty(&m).map_err(|e| Error::Respaldo(e.to_string()))?;
    escribir_atomico(&destino.join(NOMBRE_MANIFIESTO), &json)?;
    Ok(m)
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct Restauracion {
    pub copiados: Vec<String>,
    pub iguales: usize,
    /// Distintos en el iPod y no reemplazados (sin `reemplazar`).
    pub conflictos: Vec<String>,
}

/// Comprueba el respaldo completo y copia al iPod lo que falta. Con `reemplazar`, también lo distinto.
/// Con `filtro`, solo rutas que empiezan por alguno de esos prefijos. Nunca borra nada del iPod.
pub fn restaurar(
    raiz: &Path,
    respaldo: &Path,
    reemplazar: bool,
    filtro: Option<&[String]>,
) -> Resultado<Restauracion> {
    let m: ManifiestoRespaldo =
        serde_json::from_slice(&fs::read(respaldo.join(NOMBRE_MANIFIESTO))?)
            .map_err(|e| Error::Respaldo(e.to_string()))?;
    // Primero se verifica todo el respaldo: no se empieza a restaurar uno dañado.
    for (rel, (tam, sha)) in &m.archivos {
        if crate::zip::ruta_segura(rel).is_none()
            || !ZONAS_PROTEGIDAS.iter().any(|z| rel.starts_with(z))
        {
            return Err(Error::RutaInsegura(rel.clone()));
        }
        let p = respaldo.join(rel);
        if fs::metadata(&p).map(|x| x.len()).ok() != Some(*tam) || &sha256_archivo(&p)? != sha {
            return Err(Error::Respaldo(format!(
                "{rel} no coincide con el manifiesto del respaldo"
            )));
        }
    }
    let mut r = Restauracion::default();
    for (rel, (_, sha)) in &m.archivos {
        if let Some(f) = filtro
            && !f.iter().any(|p| rel.starts_with(p.as_str()))
        {
            continue;
        }
        let d = raiz.join(rel);
        if d.is_file() {
            if &sha256_archivo(&d)? == sha {
                r.iguales += 1;
                continue;
            }
            if !reemplazar {
                r.conflictos.push(rel.clone());
                continue;
            }
        }
        copiar_verificado(&respaldo.join(rel), &d)?;
        r.copiados.push(rel.clone());
    }
    Ok(r)
}

// ---------------------------------------------------------------- desinstalar

#[derive(Debug, Clone, Serialize)]
pub struct Desinstalado {
    pub guid: String,
    pub respaldo: PathBuf,
    pub archivos: usize,
    /// Las partidas se conservan siempre.
    pub partidas_conservadas: bool,
}

/// Desinstala `guid`: respalda `Games_RO/<GUID>` y sus partidas en `respaldo_dir`, y quita solo `Games_RO/<GUID>`.
pub fn desinstalar(raiz: &Path, guid: &str, respaldo_dir: &Path) -> Resultado<Desinstalado> {
    desinstalar_interno(raiz, guid, respaldo_dir, false)
}

/// Solo pruebas: como [`desinstalar`], pero simula un corte justo después de quitar `Manifest.plist`.
#[doc(hidden)]
pub fn desinstalar_con_corte(
    raiz: &Path,
    guid: &str,
    respaldo_dir: &Path,
) -> Resultado<Desinstalado> {
    desinstalar_interno(raiz, guid, respaldo_dir, true)
}

fn desinstalar_interno(
    raiz: &Path,
    guid: &str,
    respaldo_dir: &Path,
    corte: bool,
) -> Resultado<Desinstalado> {
    let estado = dispositivo::escanear(raiz)?;
    let j = estado
        .buscar(guid)
        .ok_or_else(|| Error::NoInstalado(guid.to_owned()))?
        .clone();
    let carpeta = format!("{GAMES_RO}/{}", j.carpeta);
    let mut zonas = vec![carpeta.clone()];
    for base in [GAMEDATA_RW, GAMESTATS_WO] {
        if let Some(p) = hijo(&raiz.join(base), guid) {
            zonas.push(rel_de(raiz, &p));
        }
    }
    let zonas_ref: Vec<&str> = zonas.iter().map(String::as_str).collect();
    let m = respaldar(raiz, respaldo_dir, Some(&zonas_ref))?;
    let dir = raiz.join(&carpeta);
    let n = archivos_bajo(raiz, &carpeta).len();
    if m.archivos
        .keys()
        .filter(|k| k.starts_with(&carpeta))
        .count()
        != n
    {
        return Err(Error::Respaldo(
            "el respaldo no cubre todos los archivos del juego".into(),
        ));
    }
    // Diario en el iPod: si se corta aquí, `pendientes` lo encuentra y `recuperar` completa o revierte.
    let diario = Pendiente {
        guid: guid.to_owned(),
        carpeta: j.carpeta.clone(),
        respaldo: respaldo_dir.to_owned(),
    };
    let ruta_diario = raiz
        .join(DIARIO)
        .join(format!("desinstalar-{}.json", j.carpeta));
    fs::create_dir_all(raiz.join(DIARIO))?;
    escribir_atomico(
        &ruta_diario,
        &serde_json::to_vec(&diario).map_err(|e| Error::Respaldo(e.to_string()))?,
    )?;
    if let Some(man) = hijo(&dir, "Manifest.plist") {
        fs::remove_file(man)?;
    }
    if corte {
        return Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::NotConnected,
            "corte simulado",
        )));
    }
    fs::remove_dir_all(&dir)?;
    fs::remove_file(&ruta_diario)?;
    let _ = fs::remove_dir(raiz.join(DIARIO));
    Ok(Desinstalado {
        guid: guid.to_owned(),
        respaldo: respaldo_dir.to_owned(),
        archivos: n,
        partidas_conservadas: true,
    })
}

/// Respaldo de la autorización sola (antes de cualquier escritura del iPod).
pub fn respaldar_autorizacion(
    raiz: &Path,
    destino: &Path,
) -> Resultado<Option<ManifiestoRespaldo>> {
    if raiz.join(IC_INFO).is_file() {
        return respaldar(raiz, destino, Some(&[IC_INFO])).map(Some);
    }
    Ok(None)
}

// ---------------------------------------------------------------- desinstalaciones incompletas

/// Diario de operaciones a medias en el iPod (el firmware no lo lee).
pub const DIARIO: &str = "iPod_Control/.sustain300e-diario";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Pendiente {
    pub guid: String,
    pub carpeta: String,
    pub respaldo: PathBuf,
}

/// Desinstalaciones que empezaron y no terminaron (corte, desconexión, cierre).
pub fn pendientes(raiz: &Path) -> Vec<Pendiente> {
    let mut v: Vec<Pendiente> = fs::read_dir(raiz.join(DIARIO))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("desinstalar-"))
        .filter_map(|e| fs::read(e.path()).ok())
        .filter_map(|b| serde_json::from_slice::<Pendiente>(&b).ok())
        .filter(|p| crate::guid_valido(&p.carpeta).is_some())
        .collect();
    v.sort_by(|a, b| a.carpeta.cmp(&b.carpeta));
    v
}

/// Termina (`revertir = false`: quita lo que quedó, ya respaldado) o deshace (`true`: devuelve desde el respaldo
/// lo que falte, `Manifest.plist` incluido) una desinstalación incompleta. En los dos casos se verifica antes el
/// respaldo completo; si falta o está dañado, no se toca nada.
pub fn recuperar(raiz: &Path, p: &Pendiente, revertir: bool) -> Resultado<Restauracion> {
    let carpeta = format!("{GAMES_RO}/{}", p.carpeta);
    let m: ManifiestoRespaldo =
        serde_json::from_slice(&fs::read(p.respaldo.join(NOMBRE_MANIFIESTO))?)
            .map_err(|e| Error::Respaldo(e.to_string()))?;
    let prefijo = format!("{carpeta}/");
    if !m.archivos.keys().any(|k| k.starts_with(&prefijo)) {
        return Err(Error::Respaldo(format!(
            "el respaldo no contiene {carpeta}"
        )));
    }
    // Con un filtro que no coincide con nada, `restaurar` solo verifica el respaldo entero.
    let r = restaurar(
        raiz,
        &p.respaldo,
        false,
        Some(&[if revertir { prefijo } else { "\0".to_owned() }]),
    )?;
    if !revertir {
        let dir = raiz.join(&carpeta);
        if dir.exists() {
            if let Some(man) = hijo(&dir, "Manifest.plist") {
                fs::remove_file(man)?;
            }
            fs::remove_dir_all(&dir)?;
        }
    }
    let _ = fs::remove_file(
        raiz.join(DIARIO)
            .join(format!("desinstalar-{}.json", p.carpeta)),
    );
    let _ = fs::remove_dir(raiz.join(DIARIO));
    Ok(r)
}
