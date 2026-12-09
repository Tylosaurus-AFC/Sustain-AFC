//! Biblioteca local de juegos en el PC: `<dir>/paquetes/<GUID>-<versión>-<sha8>.ipg`, carátulas en
//! `<dir>/caratulas/<sha256>.img` e índice `<dir>/juegos.json`. Los originales importados nunca se mueven ni se
//! modifican: se copian y se verifica la copia.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::compat::{Familia, Veredicto, veredicto};
use crate::paquete::{self, Paquete, sha256_archivo};
use crate::{Error, Resultado};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ficha {
    pub guid: String,
    pub nombre: String,
    pub version: String,
    pub editor: Option<String>,
    pub genero: Option<String>,
    pub fecha: Option<String>,
    pub plataformas: Vec<u32>,
    pub cuentas: Vec<String>,
    pub sha256: String,
    pub tamano_archivo: u64,
    pub tamano_instalado: u64,
    /// Nombre del archivo dentro de `paquetes/`.
    pub archivo: String,
    pub caratula: Option<String>,
    pub origen: String,
    pub avisos: Vec<String>,
    /// `true` = carpeta ya preparada en `preparados/`; `false` = `.ipg` en `paquetes/`.
    #[serde(default)]
    pub carpeta: bool,
}

impl Ficha {
    fn desde(p: &Paquete, archivo: String, caratula: Option<String>) -> Self {
        let mut cuentas: Vec<String> = p.sinf.iter().map(|s| s.cuenta.clone()).collect();
        cuentas.sort();
        cuentas.dedup();
        Self {
            guid: p.guid.clone(),
            nombre: p.nombre.clone(),
            version: p.version.clone(),
            editor: p.metadatos.editor.clone(),
            genero: p.metadatos.genero.clone(),
            fecha: p.metadatos.fecha.clone(),
            plataformas: p.ids_plataforma(),
            cuentas,
            sha256: p.sha256.clone(),
            tamano_archivo: p.tamano_archivo,
            tamano_instalado: p.tamano_instalado,
            archivo,
            caratula,
            origen: p
                .archivo
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            avisos: p.avisos.clone(),
            carpeta: p.archivo.is_dir(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Importacion {
    Nuevo,
    /// Mismo archivo (SHA-256) ya en la biblioteca.
    Duplicado,
    /// Mismo GUID con otra versión o compilación: se guarda también.
    OtraVersion,
}

#[derive(Debug, Clone, Serialize)]
pub struct Resultado1 {
    pub origen: PathBuf,
    pub resultado: Result<(Importacion, String), String>,
}

pub struct Biblioteca {
    dir: PathBuf,
    pub fichas: Vec<Ficha>,
}

#[derive(Default)]
pub struct Filtro<'a> {
    pub texto: Option<&'a str>,
    pub familia: Option<Familia>,
    pub solo_compatibles: bool,
}

impl Biblioteca {
    pub fn abrir(dir: &Path) -> Resultado<Self> {
        fs::create_dir_all(dir.join("paquetes"))?;
        fs::create_dir_all(dir.join("caratulas"))?;
        let indice = dir.join("juegos.json");
        let fichas = if indice.is_file() {
            serde_json::from_slice(&fs::read(&indice)?)
                .map_err(|e| Error::Respaldo(format!("juegos.json: {e}")))?
        } else {
            Vec::new()
        };
        Ok(Self {
            dir: dir.to_owned(),
            fichas,
        })
    }

    pub fn ruta_paquete(&self, f: &Ficha) -> PathBuf {
        self.dir
            .join(if f.carpeta { "preparados" } else { "paquetes" })
            .join(&f.archivo)
    }

    pub fn ruta_caratula(&self, f: &Ficha) -> Option<PathBuf> {
        f.caratula
            .as_ref()
            .map(|c| self.dir.join("caratulas").join(c))
    }

    fn guardar(&self) -> Resultado<()> {
        let json =
            serde_json::to_vec_pretty(&self.fichas).map_err(|e| Error::Respaldo(e.to_string()))?;
        let tmp = self.dir.join("juegos.json.tmp");
        fs::write(&tmp, json)?;
        fs::rename(tmp, self.dir.join("juegos.json"))?;
        Ok(())
    }

    pub fn importar(&mut self, ipg: &Path) -> Resultado<(Importacion, String)> {
        let p = paquete::analizar(ipg)?;
        if let Some(f) = self.fichas.iter().find(|f| f.sha256 == p.sha256) {
            return Ok((Importacion::Duplicado, f.guid.clone()));
        }
        let tipo = if self.fichas.iter().any(|f| f.guid == p.guid) {
            Importacion::OtraVersion
        } else {
            Importacion::Nuevo
        };
        let version: String = p
            .version
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let es_carpeta = ipg.is_dir();
        let archivo = if es_carpeta {
            format!("{}-{}-{}", p.guid, version, &p.sha256[..8])
        } else {
            format!("{}-{}-{}.ipg", p.guid, version, &p.sha256[..8])
        };
        let destino = self
            .dir
            .join(if es_carpeta { "preparados" } else { "paquetes" })
            .join(&archivo);
        let tmp = destino.with_extension("tmp");
        if es_carpeta {
            if tmp.exists() {
                fs::remove_dir_all(&tmp)?;
            }
            let lista = paquete::listar_carpeta(ipg)?;
            for (rel, _) in &lista {
                let d = tmp.join(rel);
                if let Some(padre) = d.parent() {
                    fs::create_dir_all(padre)?;
                }
                fs::copy(ipg.join(rel), &d)?;
            }
            if paquete::sha256_carpeta(&tmp, &lista)? != p.sha256 {
                let _ = fs::remove_dir_all(&tmp);
                return Err(Error::Paquete("la copia importada no coincide".into()));
            }
        } else {
            fs::copy(ipg, &tmp)?;
            if sha256_archivo(&tmp)? != p.sha256 {
                let _ = fs::remove_file(&tmp);
                return Err(Error::Paquete("la copia importada no coincide".into()));
            }
        }
        fs::create_dir_all(destino.parent().unwrap_or(&self.dir))?;
        fs::rename(&tmp, &destino)?;
        let caratula = match paquete::leer_caratula(&destino) {
            Ok(Some(img)) => {
                let n = format!("{}.img", &p.sha256[..16]);
                fs::write(self.dir.join("caratulas").join(&n), img)?;
                Some(n)
            }
            _ => None,
        };
        self.fichas.push(Ficha::desde(&p, archivo, caratula));
        self.fichas.sort_by(|a, b| {
            a.nombre
                .to_lowercase()
                .cmp(&b.nombre.to_lowercase())
                .then(a.version.cmp(&b.version))
        });
        self.guardar()?;
        Ok((tipo, p.guid))
    }

    /// Importa lo que haya en `dir`: sus `.ipg`, la carpeta misma si es un juego preparado, sus subcarpetas que
    /// lo sean, y las de `iPod_Control/Games_RO` si `dir` es la raíz de un iPod o de un árbol como el del proyecto
    /// de preservación. Un paquete dañado no detiene a los demás.
    pub fn importar_carpeta(&mut self, dir: &Path) -> Resultado<Vec<Resultado1>> {
        let rutas = expandir(dir)?;
        Ok(rutas
            .into_iter()
            .map(|r| Resultado1 {
                resultado: self.importar(&r).map_err(|e| e.to_string()),
                origen: r,
            })
            .collect())
    }

    pub fn buscar(&self, f: &Filtro) -> Vec<&Ficha> {
        let t = f.texto.map(str::to_lowercase);
        self.fichas
            .iter()
            .filter(|x| {
                t.as_ref().is_none_or(|t| {
                    x.nombre.to_lowercase().contains(t)
                        || x.editor.as_deref().unwrap_or("").to_lowercase().contains(t)
                        || x.guid.to_lowercase() == *t
                })
            })
            .filter(|x| {
                !f.solo_compatibles
                    || f.familia
                        .is_none_or(|fam| veredicto(fam, &x.plataformas) == Veredicto::Compatible)
            })
            .collect()
    }

    /// La mejor versión de cada GUID para una familia: compatible, y la de versión mayor.
    pub fn mejor_para(&self, guid: &str, familia: Familia) -> Option<&Ficha> {
        self.fichas
            .iter()
            .filter(|f| {
                f.guid.eq_ignore_ascii_case(guid)
                    && veredicto(familia, &f.plataformas) == Veredicto::Compatible
            })
            .max_by(|a, b| comparar_version(&a.version, &b.version))
    }
}

pub fn comparar_version(a: &str, b: &str) -> std::cmp::Ordering {
    let n = |s: &str| {
        s.split('.')
            .map(|p| p.trim().parse::<u32>().unwrap_or(0))
            .collect::<Vec<_>>()
    };
    n(a).cmp(&n(b))
}

/// Lo importable dentro de `dir` (ver [`Biblioteca::importar_carpeta`]).
pub fn expandir(dir: &Path) -> Resultado<Vec<PathBuf>> {
    let es_juego = |p: &Path| p.is_dir() && crate::dispositivo::hijo(p, "Manifest.plist").is_some();
    if es_juego(dir) {
        return Ok(vec![dir.to_owned()]);
    }
    let mut rutas = Vec::new();
    let mut bases = vec![dir.to_owned()];
    let ro = dir.join(crate::GAMES_RO);
    if ro.is_dir() {
        bases.push(ro);
    }
    for base in bases {
        for e in fs::read_dir(&base)?.flatten() {
            let p = e.path();
            if (p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ipg")))
                || es_juego(&p)
            {
                rutas.push(p);
            }
        }
    }
    rutas.sort();
    Ok(rutas)
}
