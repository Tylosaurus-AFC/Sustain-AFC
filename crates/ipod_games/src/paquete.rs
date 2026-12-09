//! Análisis de un paquete `.ipg`.
//!
//! Un `.ipg` es un ZIP. Hay dos disposiciones (comprobado con los 54 paquetes locales):
//! - **plana** (2007 en adelante): `Manifest.plist` en la raíz;
//! - **con carpeta** (2006): todo bajo `<Nombre>/`, con `.DS_Store` de macOS.
//!
//! Lo que el iPod necesita es esa carpeta tal cual en `Games_RO/<GUID>/`: la copia que hizo iTunes en un iPod
//! real coincide byte a byte con el paquete salvo `iTunesMetaData` y los `.sinf`, que iTunes reescribe con la
//! cuenta que compró el juego. Por eso el paquete **no** es instalable sin más: su `.sinf` exige que la
//! `IC-Info.sidb` del iPod tenga la llave de esa cuenta (ver `docs/IPOD-GAMES.md` §3–4).

use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha1::{Digest as _, Sha1};
use sha2::Sha256;

use crate::zip::{self, Entrada, Zip};
use crate::{Error, Resultado, guid_valido};

const TOPE_MANIFEST: u64 = 1024 * 1024;
const TOPE_PEQUENO: u64 = 64 * 1024;
pub const TOPE_CARATULA: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct Plataforma {
    pub id: u32,
    pub version: u32,
    pub build: u64,
    pub ejecutable: String,
    pub caratula_lanzamiento: Option<String>,
    pub tamano: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Sinf {
    pub ejecutable: String,
    /// Identificador opaco de la cuenta (átomo `user`). No identifica a nadie por sí solo; el nombre y el correo
    /// que también trae el `.sinf`/`iTunesMetaData` no se leen ni se guardan.
    pub cuenta: String,
    pub esquema: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Metadatos {
    pub titulo: Option<String>,
    pub editor: Option<String>,
    pub genero: Option<String>,
    pub fecha: Option<String>,
    pub id_catalogo: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Paquete {
    pub archivo: PathBuf,
    pub tamano_archivo: u64,
    pub sha256: String,
    /// Carpeta raíz dentro del ZIP (`None` = disposición plana).
    pub prefijo: Option<String>,
    pub guid: String,
    pub nombre: String,
    pub version: String,
    pub build_identifier: Option<String>,
    pub plataformas: Vec<Plataforma>,
    pub metadatos: Metadatos,
    pub sinf: Vec<Sinf>,
    pub caratula: Option<String>,
    pub idiomas: Vec<String>,
    pub archivos: usize,
    /// Bytes que ocupará en el iPod.
    pub tamano_instalado: u64,
    pub avisos: Vec<String>,
}

impl Paquete {
    pub fn ids_plataforma(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.plataformas.iter().map(|p| p.id).collect();
        v.sort_unstable();
        v.dedup();
        v
    }
}

/// Entradas de la carpeta del juego, con la ruta relativa a ella. Excluye carpetas y basura de macOS.
pub(crate) fn entradas_del_juego(z: &Zip, prefijo: Option<&str>) -> Vec<(String, Entrada)> {
    z.entradas
        .iter()
        .filter(|e| !e.es_carpeta && !zip::es_basura(&e.componentes))
        .filter_map(|e| match prefijo {
            None => Some((e.ruta(), e.clone())),
            Some(p) if e.componentes.len() > 1 && e.componentes[0] == p => {
                Some((e.componentes[1..].join("/"), e.clone()))
            }
            Some(_) => None,
        })
        .collect()
}

/// Localiza `Manifest.plist`: en la raíz, o bajo una única carpeta de primer nivel.
pub(crate) fn localizar(z: &Zip) -> Resultado<(Option<String>, Entrada)> {
    if let Some(e) = z.buscar("Manifest.plist") {
        return Ok((None, e));
    }
    let raices: BTreeSet<&str> = z
        .entradas
        .iter()
        .filter(|e| !zip::es_basura(&e.componentes))
        .map(|e| e.componentes[0].as_str())
        .collect();
    if raices.len() == 1 {
        let raiz = raices.into_iter().next().unwrap_or_default().to_owned();
        if let Some(e) = z.buscar(&format!("{raiz}/Manifest.plist")) {
            return Ok((Some(raiz), e));
        }
    }
    Err(Error::Manifest(
        "no hay Manifest.plist en la raíz ni en una carpeta única".into(),
    ))
}

fn cadena(d: &plist::Dictionary, k: &str) -> Option<String> {
    d.get(k)
        .and_then(plist::Value::as_string)
        .map(|s| s.trim().to_owned())
}
fn entero(d: &plist::Dictionary, k: &str) -> Option<u64> {
    d.get(k).and_then(|v| {
        v.as_unsigned_integer()
            .or_else(|| v.as_string().and_then(|s| s.trim().parse().ok()))
    })
}

pub struct Manifest {
    pub guid: String,
    pub nombre: String,
    pub version: String,
    pub build_identifier: Option<String>,
    pub plataformas: Vec<Plataforma>,
    /// `Files[]`: ruta → (SHA-1 en hexadecimal mayúsculas, tamaño).
    pub archivos: Vec<(String, String, u64)>,
}

pub fn leer_manifest(datos: &[u8]) -> Resultado<Manifest> {
    let v = plist::Value::from_reader(std::io::Cursor::new(datos))
        .map_err(|e| Error::Manifest(e.to_string()))?;
    let d = v
        .as_dictionary()
        .ok_or_else(|| Error::Manifest("no es un diccionario".into()))?;
    let guid = cadena(d, "GUID").ok_or_else(|| Error::Manifest("falta GUID".into()))?;
    let guid =
        guid_valido(&guid).ok_or_else(|| Error::Manifest(format!("GUID no válido: {guid:?}")))?;
    let mut plataformas = Vec::new();
    for p in d
        .get("Platforms")
        .and_then(plist::Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(p) = p.as_dictionary() else { continue };
        let (Some(id), Some(ejecutable)) = (entero(p, "PlatformID"), cadena(p, "ExecutablePath"))
        else {
            continue;
        };
        if zip::ruta_segura(&ejecutable).is_none() {
            return Err(Error::RutaInsegura(ejecutable));
        }
        plataformas.push(Plataforma {
            id: id as u32,
            version: entero(p, "PlatformVersion").unwrap_or(0) as u32,
            build: entero(p, "BuildID").unwrap_or(0),
            ejecutable,
            caratula_lanzamiento: cadena(p, "LaunchingArtwork"),
            tamano: entero(p, "Size").unwrap_or(0),
        });
    }
    if plataformas.is_empty() {
        return Err(Error::Manifest("sin Platforms".into()));
    }
    let mut archivos = Vec::new();
    for f in d
        .get("Files")
        .and_then(plist::Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(f) = f.as_dictionary()
            && let (Some(r), Some(h)) = (cadena(f, "Path"), cadena(f, "Digest"))
        {
            archivos.push((r, h.to_ascii_uppercase(), entero(f, "Size").unwrap_or(0)));
        }
    }
    Ok(Manifest {
        nombre: cadena(d, "Name").unwrap_or_else(|| guid.clone()),
        guid,
        version: cadena(d, "Version").unwrap_or_default(),
        build_identifier: cadena(d, "BuildIdentifier"),
        plataformas,
        archivos,
    })
}

/// Átomos de texto/enteros de `iTunesMetaData` (un `meta` de MP4). Ignora `apID` (correo de la cuenta).
pub fn leer_metadatos(b: &[u8]) -> Metadatos {
    let mut m = Metadatos::default();
    let Some(i) = b.windows(4).position(|w| w == b"ilst") else {
        return m;
    };
    let mut p = i + 4;
    while p + 8 <= b.len() {
        let tam = u32::from_be_bytes([b[p], b[p + 1], b[p + 2], b[p + 3]]) as usize;
        if tam < 8 || p + tam > b.len() {
            break;
        }
        let nombre = &b[p + 4..p + 8];
        let cuerpo = &b[p + 8..p + tam];
        if cuerpo.len() >= 16 && &cuerpo[4..8] == b"data" {
            let dt = (u32::from_be_bytes([cuerpo[0], cuerpo[1], cuerpo[2], cuerpo[3]]) as usize)
                .min(cuerpo.len());
            let tipo = u32::from_be_bytes([cuerpo[8], cuerpo[9], cuerpo[10], cuerpo[11]]);
            let valor = &cuerpo[16..dt.max(16)];
            let texto = || (tipo == 1).then(|| String::from_utf8_lossy(valor).trim().to_owned());
            match nombre {
                b"\xa9nam" => m.titulo = texto(),
                b"aART" => m.editor = texto(),
                b"\xa9gen" => m.genero = texto(),
                b"\xa9day" => m.fecha = texto(),
                b"cnID" if valor.len() <= 8 && !valor.is_empty() => {
                    m.id_catalogo = Some(valor.iter().fold(0u64, |a, &x| (a << 8) | u64::from(x)));
                }
                _ => {}
            }
        }
        p += tam;
    }
    m
}

/// Átomo `user` y esquema de un `.sinf` (`sinf` › `schm` / `schi` › `user`).
pub fn leer_sinf(b: &[u8]) -> Option<(String, String)> {
    let mut esquema = String::new();
    let mut cuenta = None;
    let mut pila = vec![(8usize, b.len())];
    if b.len() < 8 || &b[4..8] != b"sinf" {
        return None;
    }
    while let Some((mut o, fin)) = pila.pop() {
        while o + 8 <= fin {
            let tam = u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as usize;
            if tam < 8 || o + tam > fin {
                break;
            }
            match &b[o + 4..o + 8] {
                b"schm" if tam >= 16 => {
                    esquema = String::from_utf8_lossy(&b[o + 12..o + 16]).into_owned()
                }
                b"schi" => pila.push((o + 8, o + tam)),
                b"user" if tam >= 12 => cuenta = Some(hex(&b[o + 8..o + 12])),
                _ => {}
            }
            o += tam;
        }
    }
    cuenta.map(|c| (c, esquema))
}

pub fn hex(b: &[u8]) -> String {
    use std::fmt::Write as _;
    b.iter()
        .fold(String::with_capacity(b.len() * 2), |mut s, x| {
            let _ = write!(s, "{x:02x}");
            s
        })
}

pub fn sha256_archivo(ruta: &Path) -> Resultado<String> {
    let mut f = File::open(ruta)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

/// De dónde sale un juego: un `.ipg` o una carpeta ya preparada (`Games_RO/<GUID>` de otro iPod, del proyecto de
/// preservación o de un respaldo). Las dos se tratan como datos no confiables.
pub enum Origen {
    Zip {
        zip: Zip,
        prefijo: Option<String>,
    },
    Carpeta {
        dir: PathBuf,
        archivos: Vec<(String, u64)>,
    },
}

impl Origen {
    pub fn abrir(ruta: &Path) -> Resultado<Self> {
        if ruta.is_dir() {
            let archivos = listar_carpeta(ruta)?;
            if !archivos
                .iter()
                .any(|(r, _)| r.eq_ignore_ascii_case("Manifest.plist"))
            {
                return Err(Error::Manifest("la carpeta no tiene Manifest.plist".into()));
            }
            return Ok(Self::Carpeta {
                dir: ruta.to_owned(),
                archivos,
            });
        }
        let zip = Zip::abrir(ruta)?;
        let (prefijo, _) = localizar(&zip)?;
        Ok(Self::Zip { zip, prefijo })
    }

    /// (ruta relativa a la carpeta del juego, tamaño), sin basura de macOS.
    pub fn archivos(&self) -> Vec<(String, u64)> {
        match self {
            Self::Zip { zip, prefijo } => entradas_del_juego(zip, prefijo.as_deref())
                .into_iter()
                .map(|(r, e)| (r, e.tamano))
                .collect(),
            Self::Carpeta { archivos, .. } => archivos.clone(),
        }
    }

    fn real(&self, rel: &str) -> Option<String> {
        self.archivos()
            .into_iter()
            .map(|(r, _)| r)
            .find(|r| r.eq_ignore_ascii_case(rel))
    }

    /// Copia `rel` a `destino` (con comprobación de CRC en ZIP y de tamaño en carpeta). Devuelve los bytes.
    pub fn copiar(&mut self, rel: &str, destino: &mut dyn std::io::Write) -> Resultado<u64> {
        match self {
            Self::Zip { zip, prefijo } => {
                let e = entradas_del_juego(zip, prefijo.as_deref())
                    .into_iter()
                    .find(|(r, _)| r == rel)
                    .map(|(_, e)| e)
                    .ok_or_else(|| Error::Paquete(format!("no está en el paquete: {rel}")))?;
                zip.copiar(&e, destino)
            }
            Self::Carpeta { dir, archivos } => {
                let tam = archivos
                    .iter()
                    .find(|(r, _)| r == rel)
                    .map(|(_, t)| *t)
                    .ok_or_else(|| Error::Paquete(format!("no está en la carpeta: {rel}")))?;
                let mut f = File::open(dir.join(rel))?.take(tam + 1);
                let n = std::io::copy(&mut f, destino)?;
                if n != tam {
                    return Err(Error::Paquete(format!(
                        "{rel} cambió de tamaño durante la copia"
                    )));
                }
                Ok(n)
            }
        }
    }

    pub fn leer(&mut self, rel: &str, tope: u64) -> Resultado<Option<Vec<u8>>> {
        let Some(real) = self.real(rel) else {
            return Ok(None);
        };
        let tam = self
            .archivos()
            .iter()
            .find(|(r, _)| *r == real)
            .map_or(0, |(_, t)| *t);
        if tam > tope {
            return Err(Error::Paquete(format!("{real} excede {tope} bytes")));
        }
        let mut v = Vec::with_capacity(tam as usize);
        self.copiar(&real, &mut v)?;
        Ok(Some(v))
    }

    pub fn prefijo(&self) -> Option<String> {
        match self {
            Self::Zip { prefijo, .. } => prefijo.clone(),
            Self::Carpeta { .. } => None,
        }
    }
}

/// Recorre una carpeta preparada: sin enlaces simbólicos, rutas válidas en FAT32, con los mismos topes que un ZIP.
pub fn listar_carpeta(dir: &Path) -> Resultado<Vec<(String, u64)>> {
    let mut v = Vec::new();
    let mut total = 0u64;
    let mut pila = vec![dir.to_owned()];
    while let Some(d) = pila.pop() {
        for e in std::fs::read_dir(&d)? {
            let e = e?;
            let meta = std::fs::symlink_metadata(e.path())?;
            let ruta = e.path();
            let rel = ruta
                .strip_prefix(dir)
                .unwrap_or(&ruta)
                .to_string_lossy()
                .replace('\\', "/");
            let (comp, _) =
                zip::ruta_segura(&rel).ok_or_else(|| Error::RutaInsegura(rel.clone()))?;
            if zip::es_basura(&comp) {
                continue;
            }
            if meta.file_type().is_symlink() {
                return Err(Error::RutaInsegura(format!("{rel} (enlace simbólico)")));
            }
            if meta.is_dir() {
                pila.push(ruta);
            } else if meta.is_file() {
                total += meta.len();
                v.push((rel, meta.len()));
                if v.len() > zip::MAX_ENTRADAS
                    || total > zip::MAX_TOTAL
                    || meta.len() > zip::MAX_ENTRADA
                {
                    return Err(Error::Paquete(
                        "la carpeta excede los topes de un juego".into(),
                    ));
                }
            }
        }
    }
    v.sort();
    Ok(v)
}

/// Identidad de una carpeta: SHA-256 de la lista ordenada de (ruta, SHA-256) de sus archivos.
pub fn sha256_carpeta(dir: &Path, archivos: &[(String, u64)]) -> Resultado<String> {
    let mut h = Sha256::new();
    for (r, _) in archivos {
        h.update(r.as_bytes());
        h.update([0]);
        h.update(sha256_archivo(&dir.join(r))?.as_bytes());
        h.update([0]);
    }
    Ok(hex(&h.finalize()))
}

/// Analiza un `.ipg` o una carpeta preparada sin escribir nada.
pub fn analizar(ruta: &Path) -> Resultado<Paquete> {
    let mut o = Origen::abrir(ruta)?;
    let man = leer_manifest(
        &o.leer("Manifest.plist", TOPE_MANIFEST)?
            .ok_or_else(|| Error::Manifest("falta Manifest.plist".into()))?,
    )?;
    let archivos = o.archivos();
    let tam_de = |r: &str| {
        archivos
            .iter()
            .find(|(p, _)| p.eq_ignore_ascii_case(r))
            .map(|(_, t)| *t)
    };
    let mut avisos = Vec::new();

    let metadatos = match o.leer("iTunesMetaData", TOPE_PEQUENO)? {
        Some(b) => leer_metadatos(&b),
        None => {
            avisos.push("sin iTunesMetaData".into());
            Metadatos::default()
        }
    };
    let mut sinf = Vec::new();
    let ejecutables: BTreeSet<&str> = man
        .plataformas
        .iter()
        .map(|p| p.ejecutable.as_str())
        .collect();
    for ej in &ejecutables {
        match tam_de(ej) {
            None => avisos.push(format!("falta el ejecutable {ej}")),
            Some(t) => {
                if let Some(p) = man.plataformas.iter().find(|p| p.ejecutable == *ej)
                    && p.tamano != 0
                    && p.tamano != t
                {
                    avisos.push(format!("{ej}: tamaño {t} ≠ manifiesto {}", p.tamano));
                }
            }
        }
        match o.leer(&format!("{ej}.sinf"), TOPE_PEQUENO)? {
            None => avisos.push(format!(
                "falta {ej}.sinf (sin autorización: no correrá en el iPod)"
            )),
            Some(b) => match leer_sinf(&b) {
                Some((cuenta, esquema)) => sinf.push(Sinf {
                    ejecutable: (*ej).to_owned(),
                    cuenta,
                    esquema,
                }),
                None => avisos.push(format!("{ej}.sinf ilegible")),
            },
        }
    }
    if tam_de("Manifest.plist.p7b").is_none() {
        avisos.push("sin Manifest.plist.p7b (firma del manifiesto)".into());
    }
    let caratula = tam_de("iTunesArtwork").map(|_| "iTunesArtwork".to_owned());
    let idiomas: BTreeSet<String> = archivos
        .iter()
        .filter_map(|(p, _)| {
            let mut c = p.split('/');
            (c.next() == Some("Resources"))
                .then(|| c.next().map(str::to_owned))
                .flatten()
        })
        .filter(|l| !l.contains('.'))
        .collect();
    let tamano_instalado = archivos.iter().map(|(_, t)| *t).sum();
    let (tamano_archivo, sha256) = match &o {
        Origen::Carpeta { dir, archivos } => (tamano_instalado, sha256_carpeta(dir, archivos)?),
        Origen::Zip { .. } => (std::fs::metadata(ruta)?.len(), sha256_archivo(ruta)?),
    };
    Ok(Paquete {
        archivo: ruta.to_owned(),
        tamano_archivo,
        sha256,
        prefijo: o.prefijo(),
        guid: man.guid,
        nombre: man.nombre,
        version: man.version,
        build_identifier: man.build_identifier,
        plataformas: man.plataformas,
        metadatos,
        sinf,
        caratula,
        idiomas: idiomas.into_iter().collect(),
        archivos: archivos.len(),
        tamano_instalado,
        avisos,
    })
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Integridad {
    /// Archivos cuyo SHA-1 en claro coincide con `Files[].Digest`.
    pub coinciden: usize,
    /// Listados con otro SHA-1: en los paquetes de 2007+ son los ejecutables (DRM) y las carátulas de
    /// lanzamiento; en los de 2006, todos (el `Digest` no es un SHA-1 en claro). No indica daño.
    pub distintos: Vec<String>,
    /// Listados en el manifiesto y ausentes del paquete: esto sí es un paquete incompleto.
    pub faltan: Vec<String>,
}

/// Compara cada archivo con `Manifest.plist` (`Files[]`). El CRC de cada entrada del ZIP se comprueba siempre
/// al leerla; un error de CRC aborta con `Err`. No extrae nada.
pub fn verificar_integridad(ruta: &Path) -> Resultado<Integridad> {
    let mut z = Zip::abrir(ruta)?;
    let (prefijo, e_manifest) = localizar(&z)?;
    let man = leer_manifest(&z.leer(&e_manifest, TOPE_MANIFEST)?)?;
    let entradas = entradas_del_juego(&z, prefijo.as_deref());
    let mut r = Integridad::default();
    let mut vistos = BTreeSet::new();
    for (ruta_rel, digest, tam) in &man.archivos {
        if !vistos.insert(ruta_rel.to_lowercase()) {
            continue;
        }
        let Some((_, e)) = entradas
            .iter()
            .find(|(p, _)| p.eq_ignore_ascii_case(ruta_rel))
        else {
            r.faltan.push(ruta_rel.clone());
            continue;
        };
        let mut h = Sha1::new();
        let mut f = |b: &[u8]| h.update(b);
        z.copiar(e, &mut zip::Sumidero(&mut f))?;
        let real = hex(&h.finalize()).to_ascii_uppercase();
        if &real == digest && (*tam == 0 || *tam == e.tamano) {
            r.coinciden += 1;
        } else {
            r.distintos.push(ruta_rel.clone());
        }
    }
    Ok(r)
}

/// Lee la carátula (`iTunesArtwork`, JPEG/PNG sin extensión) con tope.
pub fn leer_caratula(ruta: &Path) -> Resultado<Option<Vec<u8>>> {
    Origen::abrir(ruta)?.leer("iTunesArtwork", TOPE_CARATULA)
}
