//! Diagnóstico de autorización de juegos, sin descifrar nada.
//!
//! Lo que Sustain puede saber sin tocar material criptográfico:
//! - **Identidad del iPod** (SysInfo / SysInfoExtended): `FamilyID`, `UpdaterFamilyID`, firmware y modelo. Si
//!   la familia no se reconoce, el iPod es **desconocido**: no se supone que sea un Classic.
//! - **Cuentas que exige cada juego instalado**: el id opaco `user` de sus `.sinf`.
//! - **Si `IC-Info.sidb` existe**, su tamaño y versión de sobre (4 bytes en claro). **Qué cuentas contiene no se
//!   puede saber sin descifrarlo** con el GUID del iPod; eso lo hace iOpenPod (docs/IPOD-GAMES.md §14). La
//!   presencia del archivo no implica que el iPod esté autorizado para un juego concreto.
//! - **Si un juego es exactamente el de la colección `version16`** para la que iOpenPod trae autorización:
//!   misma huella de contenido que su `game-downloads.json` (leído de la instalación de iOpenPod, no copiado).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest as _, Sha256};

use crate::compat::Familia;
use crate::dispositivo::{self, hijo};
use crate::paquete::{hex, leer_sinf, sha256_archivo};
use crate::{GAMES_RO, IC_INFO, Resultado};

#[derive(Debug, Clone, Default, Serialize)]
pub struct Identidad {
    pub family_id: Option<u32>,
    pub updater_family_id: Option<u32>,
    /// Versión visible del firmware, p. ej. "2.0.1".
    pub firmware: Option<String>,
    pub modelo: Option<String>,
    /// El GUID FireWire (8 bytes) que ata `IC-Info.sidb` al iPod. Solo se informa si está y sus 4 últimos dígitos.
    pub guid_final: Option<String>,
}

impl Identidad {
    /// Familia de juegos, o `None` si el iPod es desconocido (no se supone Classic).
    pub fn familia(&self) -> Option<Familia> {
        let ids = [self.updater_family_id, self.family_id];
        ids.iter()
            .flatten()
            .map(|id| Familia::desde_family_id(*id))
            .find(|f| *f != Familia::SinJuegos)
            .or_else(|| ids.iter().flatten().next().map(|_| Familia::SinJuegos))
    }
}

/// Firmware con el que iOpenPod 2.1.4 verificó la autorización por familia (`_TESTED_RELEASES`).
pub fn firmware_probado(updater_family: u32) -> Option<&'static str> {
    Some(match updater_family {
        13 | 20 | 25 => "1.3",
        24 => "1.1.2",
        33 => "2.0.1",
        35 => "2.0.4",
        38 => "2.0.5",
        26 => "1.1.3",
        31 => "1.0.4",
        34 => "1.0.2",
        _ => return None,
    })
}

fn version_de(texto: &str) -> Option<String> {
    // "visibleBuildID: 0x02018000 (2.0.1)" o "2.0.1" a secas.
    let t = texto
        .split_once('(')
        .map_or(texto, |(_, r)| r.trim_end_matches(')'));
    let t = t.trim();
    (t.split('.').count() >= 2
        && t.split('.')
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())))
    .then(|| t.to_owned())
}

pub fn identidad(raiz: &Path) -> Identidad {
    let dev = raiz.join("iPod_Control/Device");
    let mut id = Identidad::default();
    let mut guid = None;
    if let Some(t) = hijo(&dev, "SysInfo").and_then(|p| fs::read_to_string(p).ok()) {
        for l in t.lines() {
            let Some((k, v)) = l.split_once(':') else {
                continue;
            };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "FamilyID" => id.family_id = v.parse().ok(),
                "UpdaterFamilyID" => id.updater_family_id = v.parse().ok(),
                "ModelNumStr" => id.modelo = Some(v.to_owned()),
                "visibleBuildID" | "VisibleBuildID" => {
                    id.firmware = id.firmware.take().or_else(|| version_de(v))
                }
                "FirewireGuid" | "FireWireGUID" => {
                    guid = Some(v.trim_start_matches("0x").to_owned())
                }
                _ => {}
            }
        }
    }
    if let Some(x) = hijo(&dev, "SysInfoExtended").and_then(|p| fs::read(p).ok())
        && x.len() < 4 * 1024 * 1024
        && let Ok(v) = plist::Value::from_reader(std::io::Cursor::new(x))
        && let Some(d) = v.as_dictionary()
    {
        let n = |k: &str| {
            d.get(k)
                .and_then(plist::Value::as_unsigned_integer)
                .map(|n| n as u32)
        };
        let s = |k: &str| {
            d.get(k)
                .and_then(plist::Value::as_string)
                .map(str::to_owned)
        };
        id.family_id = id.family_id.or_else(|| n("FamilyID"));
        id.updater_family_id = id.updater_family_id.or_else(|| n("UpdaterFamilyID"));
        id.modelo = id.modelo.take().or_else(|| s("ModelNumStr"));
        id.firmware = id
            .firmware
            .take()
            .or_else(|| s("VisibleBuildID").and_then(|v| version_de(&v)));
        guid = guid.or_else(|| s("FireWireGUID"));
    }
    id.guid_final = guid
        .filter(|g| g.len() == 16 && g.chars().all(|c| c.is_ascii_hexdigit()))
        .map(|g| {
            let g = g.to_ascii_uppercase();
            format!("…{}", &g[12..])
        });
    id
}

#[derive(Debug, Clone, Serialize)]
pub struct EstadoIcInfo {
    pub tamano: u64,
    /// u32 BE en claro al inicio (0x00060002 o 0x00060003 en archivos válidos).
    pub version: Option<String>,
    /// `(tamaño − 20) % 16 == 0`, el único chequeo estructural posible sin descifrar.
    pub forma_valida: bool,
    /// Primeros 8 hex del SHA-256, para detectar cambios entre diagnósticos (no revela contenido).
    pub huella_corta: String,
}

pub fn estado_ic_info(raiz: &Path) -> Resultado<Option<EstadoIcInfo>> {
    let p = raiz.join(IC_INFO);
    if !p.is_file() {
        return Ok(None);
    }
    let tamano = fs::metadata(&p)?.len();
    let mut cabeza = [0u8; 4];
    let version = (tamano >= 4)
        .then(|| {
            use std::io::Read;
            fs::File::open(&p)
                .and_then(|mut f| f.read_exact(&mut cabeza))
                .ok()
                .map(|()| format!("0x{}", hex(&cabeza)))
        })
        .flatten();
    let forma_valida = tamano >= 36
        && (tamano - 20) % 16 == 0
        && tamano <= 0x80000
        && matches!(cabeza, [0, 6, 0, 2 | 3]);
    Ok(Some(EstadoIcInfo {
        tamano,
        version,
        forma_valida,
        huella_corta: sha256_archivo(&p)?[..8].to_owned(),
    }))
}

/// Cuentas (id opaco `user`) que exigen los `.sinf` de un juego ya preparado o instalado.
pub fn cuentas_de_carpeta(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = hijo(dir, "Executables")
        .and_then(|e| fs::read_dir(e).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("sinf"))
        })
        .filter(|e| e.metadata().is_ok_and(|m| m.len() < 64 * 1024))
        .filter_map(|e| {
            fs::read(e.path())
                .ok()
                .and_then(|b| leer_sinf(&b))
                .map(|(c, _)| c)
        })
        .collect();
    v.sort();
    v.dedup();
    v
}

/// Huella de contenido de una carpeta tal como la calcula iOpenPod (`game_content.inspect_contents`): SHA-256 del
/// JSON compacto `{"directories":[…],"files":[[ruta,tamaño,sha256],…]}` ordenado.
pub fn huella_iopenpod(dir: &Path) -> Resultado<String> {
    #[derive(Serialize)]
    struct Arbol {
        directories: Vec<String>,
        files: Vec<(String, u64, String)>,
    }
    let mut a = Arbol {
        directories: Vec::new(),
        files: Vec::new(),
    };
    let mut pila = vec![dir.to_owned()];
    while let Some(d) = pila.pop() {
        for e in fs::read_dir(&d)? {
            let p = e?.path();
            let meta = fs::symlink_metadata(&p)?;
            let rel = p
                .strip_prefix(dir)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");
            if meta.is_dir() {
                a.directories.push(rel);
                pila.push(p);
            } else if meta.is_file() {
                a.files.push((rel, meta.len(), sha256_archivo(&p)?));
            }
        }
    }
    a.directories.sort();
    a.files.sort();
    let json = serde_json::to_string(&a).map_err(|e| crate::Error::Respaldo(e.to_string()))?;
    Ok(hex(&Sha256::digest(json.as_bytes())))
}

/// `game-downloads.json` de la instalación de iOpenPod: GUID → huella de contenido.
pub fn catalogo_iopenpod(ruta: &Path) -> Option<BTreeMap<String, String>> {
    let v: serde_json::Value = serde_json::from_slice(&fs::read(ruta).ok()?).ok()?;
    Some(
        v.get("games")?
            .as_array()?
            .iter()
            .filter_map(|g| {
                Some((
                    g.get("identifier")?.as_str()?.to_ascii_uppercase(),
                    g.get("content_sha256")?.as_str()?.to_owned(),
                ))
            })
            .collect(),
    )
}

/// Localiza el catálogo opcional en la instalación elegida por el usuario.
pub fn ruta_catalogo_iopenpod(base: &Path) -> Option<PathBuf> {
    let actual: serde_json::Value =
        serde_json::from_slice(&fs::read(base.join("current.json")).ok()?).ok()?;
    let v = actual.get("version")?.as_str()?;
    if v.contains('/') || v.contains("..") {
        return None;
    }
    let p = base
        .join("versions")
        .join(v)
        .join("_internal/iOpenPod/assets/games/game-downloads.json");
    p.is_file().then_some(p)
}

#[derive(Debug, Clone, Serialize)]
pub struct JuegoRequisito {
    pub guid: String,
    pub nombre: Option<String>,
    pub cuentas: Vec<String>,
    /// `Some(true)`: idéntico a la colección `version16` de iOpenPod; `Some(false)`: distinto (sus llaves no
    /// sirven); `None`: sin catálogo o GUID no catalogado.
    pub en_coleccion_iopenpod: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Diagnostico {
    pub identidad: Identidad,
    pub familia: Option<Familia>,
    pub firmware_probado: Option<&'static str>,
    pub firmware_coincide: Option<bool>,
    pub ic_info: Option<EstadoIcInfo>,
    pub itunesdb_bytes: Option<u64>,
    pub itunesdb_cabecera_ok: bool,
    pub juegos: Vec<JuegoRequisito>,
    /// cuenta → juegos que la exigen.
    pub cuentas_requeridas: BTreeMap<String, Vec<String>>,
    pub conclusiones: Vec<String>,
}

pub fn diagnosticar(
    raiz: &Path,
    catalogo: Option<&BTreeMap<String, String>>,
) -> Resultado<Diagnostico> {
    let identidad = identidad(raiz);
    let familia = identidad.familia();
    let fam_upd = identidad.updater_family_id.or(identidad.family_id);
    let firmware_probado = fam_upd.and_then(firmware_probado);
    let firmware_coincide = match (firmware_probado, identidad.firmware.as_deref()) {
        (Some(p), Some(f)) => Some(p == f || f.strip_suffix(".0") == Some(p)),
        _ => None,
    };
    let ic_info = estado_ic_info(raiz)?;
    let db = raiz.join("iPod_Control/iTunes/iTunesDB");
    let itunesdb_bytes = fs::metadata(&db).ok().map(|m| m.len());
    let itunesdb_cabecera_ok = {
        use std::io::Read;
        let mut c = [0u8; 4];
        fs::File::open(&db)
            .and_then(|mut f| f.read_exact(&mut c))
            .is_ok()
            && &c == b"mhbd"
    };
    let estado = dispositivo::escanear(raiz)?;
    let mut juegos = Vec::new();
    let mut cuentas_requeridas: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for j in &estado.juegos {
        let dir = raiz.join(GAMES_RO).join(&j.carpeta);
        let guid = j.guid.clone().unwrap_or_else(|| j.carpeta.clone());
        let cuentas = cuentas_de_carpeta(&dir);
        for c in &cuentas {
            cuentas_requeridas
                .entry(c.clone())
                .or_default()
                .push(guid.clone());
        }
        let en_coleccion_iopenpod = match catalogo.and_then(|c| c.get(&guid.to_ascii_uppercase())) {
            Some(esperada) => Some(&huella_iopenpod(&dir)? == esperada),
            None => None,
        };
        juegos.push(JuegoRequisito {
            guid,
            nombre: j.nombre.clone(),
            cuentas,
            en_coleccion_iopenpod,
        });
    }
    let mut conclusiones = Vec::new();
    match familia {
        None => {
            conclusiones.push("iPod desconocido: sin FamilyID legible; no se instala nada".into())
        }
        Some(Familia::SinJuegos) => {
            conclusiones.push("este iPod no ejecuta juegos Click Wheel".into())
        }
        Some(f) => conclusiones.push(format!("familia {}", f.nombre())),
    }
    if firmware_coincide == Some(false) {
        conclusiones.push(format!(
            "firmware {} distinto del verificado por iOpenPod ({}): su autorización pedirá confirmación expresa",
            identidad.firmware.clone().unwrap_or_default(),
            firmware_probado.unwrap_or("?")
        ));
    }
    match &ic_info {
        None => conclusiones.push("sin IC-Info.sidb: ningún juego puede arrancar".into()),
        Some(i) if !i.forma_valida => {
            conclusiones.push("IC-Info.sidb con forma inválida: no tocar; respaldar".into())
        }
        Some(_) => conclusiones.push(
            "IC-Info.sidb presente; qué cuentas contiene solo se sabe descifrándolo (iOpenPod)"
                .into(),
        ),
    }
    if !estado.juegos.is_empty() && !cuentas_requeridas.is_empty() {
        conclusiones.push(format!(
            "{} cuentas distintas exigidas por los juegos instalados",
            cuentas_requeridas.len()
        ));
    }
    let fuera: Vec<&str> = juegos
        .iter()
        .filter(|j| j.en_coleccion_iopenpod == Some(false))
        .map(|j| j.guid.as_str())
        .collect();
    if !fuera.is_empty() {
        conclusiones.push(format!(
            "no idénticos a la colección de iOpenPod (sus llaves no aplican): {}",
            fuera.join(", ")
        ));
    }
    Ok(Diagnostico {
        identidad,
        familia,
        firmware_probado,
        firmware_coincide,
        ic_info,
        itunesdb_bytes,
        itunesdb_cabecera_ok,
        juegos,
        cuentas_requeridas,
        conclusiones,
    })
}

/// Línea de registro técnico sin datos personales ni material criptográfico: sin ids de cuenta (solo cuántas),
/// sin GUID completo, sin contenido de `IC-Info.sidb` (solo tamaño, versión y huella corta).
pub fn registrar(archivo: &Path, evento: &str, d: &Diagnostico, detalle: &str) -> Resultado<()> {
    use std::io::Write as _;
    let linea = serde_json::json!({
        "momento": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|t| t.as_secs()).unwrap_or(0),
        "evento": evento,
        "familia": d.familia.map(Familia::nombre),
        "family_id": d.identidad.family_id,
        "updater_family_id": d.identidad.updater_family_id,
        "firmware": d.identidad.firmware,
        "firmware_coincide": d.firmware_coincide,
        "modelo": d.identidad.modelo,
        "guid_final": d.identidad.guid_final,
        "ic_info": d.ic_info.as_ref().map(|i| serde_json::json!({"tamano": i.tamano, "version": i.version, "forma_valida": i.forma_valida, "huella_corta": i.huella_corta})),
        "itunesdb_bytes": d.itunesdb_bytes,
        "itunesdb_cabecera_ok": d.itunesdb_cabecera_ok,
        "juegos": d.juegos.len(),
        "juegos_en_coleccion_iopenpod": d.juegos.iter().filter(|j| j.en_coleccion_iopenpod == Some(true)).count(),
        "cuentas_requeridas": d.cuentas_requeridas.len(),
        "detalle": detalle,
    });
    if let Some(p) = archivo.parent() {
        fs::create_dir_all(p)?;
    }
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(archivo)?;
    writeln!(f, "{linea}")?;
    Ok(())
}
