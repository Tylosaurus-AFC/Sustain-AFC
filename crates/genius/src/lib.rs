//! Sustain Genius: el motor que arma listas "parecidas a esta canción" sin Internet.
//!
//! Es la traducción exacta de `tools/genius/genius_motor2.py` (tools/genius/README.md): por omisión ejecuta la
//! configuración "v2 final mejorado" (v2 final + limpieza Paso A + penalización moderada de saltos) y conserva
//! la variante "v2.1" anterior para comparar. Python prepara los datos de cada canción (`genius_datos.py` →
//! `genius-datos.json`: identidad verificada en Last.fm, tags por artista y canción, idioma, versión, obra,
//! saltos, sonido normalizado); aquí solo se decide. La prueba `equivalencia_con_python` compara con listas de
//! referencia producidas por Python y deben salir idénticas.

mod azar;
pub mod mixes;
// Sustain300e: prototipo opt-in de Genius v3 (no altera el comportamiento por omisión de v2).
pub mod v3;

use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde::Deserialize;

pub use azar::PyRandom;

#[derive(Debug, Clone, Deserialize)]
pub struct Pesos {
    pub acustica: f64,
    pub lf_cancion: f64,
    pub lf_artista: f64,
    pub escena: f64,
    pub genero: f64,
    pub epoca: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    pub nombre: String,
    pub pesos: Pesos,
    pub dinamico: bool,
    pub k: usize,
    pub tope: usize,
    /// Sustain300e: cupo del artista de la semilla, solo dentro de su familia de género.
    #[serde(default = "cupo_propio")]
    pub tope_propio: usize,
    pub compat: f64,
    pub idioma: String,
    #[serde(default)]
    pub obra: bool,
    #[serde(default)]
    pub version_asim: bool,
    /// Sustain300e: evalúa la escena mínima entre todos los colaboradores de la candidata ("v2 final").
    #[serde(default)]
    pub colab: bool,
    /// Sustain300e: descarta colaboraciones con un artista incompatible salvo relación directa por canción.
    #[serde(default)]
    pub colab_estricta: bool,
    /// Sustain300e: penalización moderada para pistas muy saltadas (`skips > plays && skips >= 2`).
    #[serde(default)]
    pub castigo_skips: f64,
}

fn cupo_propio() -> usize {
    5
}

#[derive(Debug, Clone, Deserialize)]
struct PistaJson {
    id: i64,
    arts: Vec<String>,
    nt: String,
    pa: String,
    n_artist: String,
    alb: Option<String>,
    obra: i64,
    vtipo: String,
    idioma: Option<String>,
    genre: Option<String>,
    year: Option<i64>,
    #[serde(default)]
    plays: i64,
    #[serde(default)]
    skips: i64,
    z: Option<Vec<Option<f64>>>,
    tagv: Option<Vec<(String, f64)>>,
    #[serde(default)]
    simart: HashMap<String, f64>,
    #[serde(default)]
    lf_can: HashMap<String, f64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Referencia {
    pub semilla: i64,
    pub candidatas: Vec<i64>,
    pub lista: Vec<i64>,
}

#[derive(Debug, Clone, Deserialize)]
struct DatosJson {
    config: Config,
    familias: Vec<Vec<String>>,
    #[serde(default)]
    art_tags: HashMap<String, Vec<(String, f64)>>,
    pistas: Vec<PistaJson>,
    #[serde(default)]
    referencias: Vec<Referencia>,
}

/// Vector de escena: la lista ordenada (para sumar como Python) y el mapa (para buscar).
type Escena = (Vec<(u32, f64)>, HashMap<u32, f64>);

/// Una canción tal como la ve el motor (índices internos en vez de textos donde importa la velocidad).
#[derive(Debug, Clone)]
pub(crate) struct Pista {
    pub(crate) id: i64,
    pub(crate) arts: Vec<u32>,
    pub(crate) nt: String,
    pub(crate) pa: String,
    pub(crate) n_artist: String,
    pub(crate) alb: Option<String>,
    pub(crate) obra: i64,
    pub(crate) vtipo: String,
    pub(crate) idioma: Option<String>,
    pub(crate) genre: Option<String>,
    pub(crate) year: Option<i64>,
    pub(crate) plays: i64,
    pub(crate) skips: i64,
    pub(crate) z: Option<Vec<Option<f64>>>,
    /// Vector de escena en el orden de Python (las sumas dan exactamente igual) y como mapa para buscar.
    pub(crate) tagv: Option<Escena>,
    pub(crate) simart: HashMap<String, f64>,
    pub(crate) lf_can: HashMap<String, f64>,
}

/// Una candidata con el desglose de su puntuación (para explicar por qué salió).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Senales {
    pub acustica: Option<f64>,
    pub lf_cancion: Option<f64>,
    pub lf_artista: Option<f64>,
    pub escena: Option<f64>,
    pub genero: Option<f64>,
    pub epoca: Option<f64>,
}

pub struct Motor {
    pub(crate) config: Config,
    pub(crate) familias: Vec<HashSet<String>>,
    pub(crate) pistas: Vec<Pista>,
    pub(crate) indice: HashMap<i64, usize>,
    art_tags: HashMap<u32, Escena>,
    referencias: Vec<Referencia>,
    /// Textos internados (artistas y tags), por índice.
    #[allow(dead_code)]
    pub(crate) nombres: Vec<String>,
}

#[derive(Debug)]
pub enum Error {
    Leer(std::io::Error),
    Formato(serde_json::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Leer(e) => write!(f, "no se pudieron leer los datos de Genius: {e}"),
            Error::Formato(e) => write!(f, "datos de Genius con formato inesperado: {e}"),
        }
    }
}

impl std::error::Error for Error {}

fn vacio(s: &Option<String>) -> bool {
    s.as_deref().is_none_or(str::is_empty)
}

impl Motor {
    pub fn cargar(ruta: &Path) -> Result<Self, Error> {
        let texto = std::fs::read(ruta).map_err(Error::Leer)?;
        Self::desde_json(&texto)
    }

    pub fn desde_json(texto: &[u8]) -> Result<Self, Error> {
        let datos: DatosJson = serde_json::from_slice(texto).map_err(Error::Formato)?;
        let mut nombres: HashMap<String, u32> = HashMap::new();
        let interna = |s: String, nombres: &mut HashMap<String, u32>| {
            let n = nombres.len() as u32;
            *nombres.entry(s).or_insert(n)
        };
        let mut pistas = Vec::with_capacity(datos.pistas.len());
        for p in datos.pistas {
            let arts = p
                .arts
                .into_iter()
                .map(|a| interna(a, &mut nombres))
                .collect();
            let tagv = p.tagv.map(|v| {
                let lista: Vec<(u32, f64)> = v
                    .into_iter()
                    .map(|(t, x)| (interna(t, &mut nombres), x))
                    .collect();
                let mapa = lista.iter().copied().collect();
                (lista, mapa)
            });
            pistas.push(Pista {
                id: p.id,
                arts,
                nt: p.nt,
                pa: p.pa,
                n_artist: p.n_artist,
                alb: p.alb,
                obra: p.obra,
                vtipo: p.vtipo,
                idioma: p.idioma,
                genre: p.genre,
                year: p.year,
                plays: p.plays,
                skips: p.skips,
                z: p.z,
                tagv,
                simart: p.simart,
                lf_can: p.lf_can,
            });
        }
        let mut art_tags: HashMap<u32, Escena> = HashMap::new();
        if !datos.art_tags.is_empty() {
            let mut claves: Vec<String> = datos.art_tags.keys().cloned().collect();
            claves.sort();
            for art in claves {
                if let Some(v) = datos.art_tags.get(&art) {
                    let aid = interna(art, &mut nombres);
                    let lista: Vec<(u32, f64)> = v
                        .iter()
                        .map(|(t, x)| (interna(t.clone(), &mut nombres), *x))
                        .collect();
                    let mapa = lista.iter().copied().collect();
                    art_tags.insert(aid, (lista, mapa));
                }
            }
        } else {
            for p in &pistas {
                if p.arts.len() == 1
                    && let Some(tv) = &p.tagv
                {
                    art_tags.entry(p.arts[0]).or_insert_with(|| tv.clone());
                }
            }
        }
        let indice = pistas.iter().enumerate().map(|(i, p)| (p.id, i)).collect();
        let mut tabla = vec![String::new(); nombres.len()];
        for (t, i) in nombres {
            tabla[i as usize] = t;
        }
        Ok(Self {
            nombres: tabla,
            config: datos.config,
            familias: datos
                .familias
                .into_iter()
                .map(|f| f.into_iter().collect())
                .collect(),
            pistas,
            indice,
            art_tags,
            referencias: datos.referencias,
        })
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn referencias(&self) -> &[Referencia] {
        &self.referencias
    }

    pub fn contiene(&self, id: i64) -> bool {
        self.indice.contains_key(&id)
    }

    pub fn len(&self) -> usize {
        self.pistas.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pistas.is_empty()
    }

    pub(crate) fn comparten(a: &Pista, b: &Pista) -> bool {
        a.arts.iter().any(|x| b.arts.contains(x))
    }

    pub(crate) fn familia(&self, g1: &str, g2: &str) -> f64 {
        if g1 == g2 {
            1.0
        } else if self
            .familias
            .iter()
            .any(|f| f.contains(g1) && f.contains(g2))
        {
            0.5
        } else {
            0.0
        }
    }

    pub(crate) fn acustica(a: &Pista, b: &Pista) -> Option<f64> {
        let (za, zb) = (a.z.as_ref()?, b.z.as_ref()?);
        if za.is_empty() || zb.is_empty() {
            return None;
        }
        let mut suma = 0.0;
        let mut n = 0usize;
        for (x, y) in za.iter().zip(zb) {
            if let (Some(x), Some(y)) = (x, y) {
                let d = x - y;
                suma += d * d;
                n += 1;
            }
        }
        if n == 0 {
            return None;
        }
        Some((-(suma / n as f64).sqrt()).exp())
    }

    fn coseno_escena<'a>(mut a: &'a Escena, mut b: &'a Escena) -> Option<f64> {
        if a.0.is_empty() || b.0.is_empty() {
            return None;
        }
        if a.0.len() > b.0.len() {
            std::mem::swap(&mut a, &mut b);
        }
        let mut suma = 0.0;
        for (t, x) in &a.0 {
            suma += x * b.1.get(t).copied().unwrap_or(0.0);
        }
        Some(suma)
    }

    fn coseno(a: &Pista, b: &Pista) -> Option<f64> {
        Self::coseno_escena(a.tagv.as_ref()?, b.tagv.as_ref()?)
    }

    /// Escena de una canción con varios artistas: la del colaborador menos compatible con la semilla.
    fn escena_colaboracion(&self, s: &Pista, c: &Pista) -> Option<f64> {
        let mut semillas: Vec<&Escena> =
            s.arts.iter().filter_map(|a| self.art_tags.get(a)).collect();
        if semillas.is_empty()
            && let Some(tv) = s.tagv.as_ref()
        {
            semillas.push(tv);
        }
        let suyos: Vec<&Escena> = c.arts.iter().filter_map(|a| self.art_tags.get(a)).collect();
        if semillas.is_empty() || suyos.is_empty() {
            return None;
        }
        suyos
            .iter()
            .map(|y| {
                semillas
                    .iter()
                    .map(|x| Self::coseno_escena(x, y).unwrap_or(0.0))
                    .fold(f64::NEG_INFINITY, f64::max)
            })
            .reduce(f64::min)
    }

    fn senales(&self, s: &Pista, c: &Pista) -> Senales {
        let mut sen = Senales {
            acustica: Self::acustica(s, c),
            ..Senales::default()
        };
        if !s.lf_can.is_empty() {
            let clave = format!("{}\u{1f}{}", c.pa, c.nt);
            sen.lf_cancion = Some(s.lf_can.get(&clave).copied().unwrap_or(0.0));
        }
        if Self::comparten(s, c) {
            sen.lf_artista = Some(0.8);
        } else if !s.simart.is_empty() {
            let a = s.simart.get(&c.n_artist).copied().unwrap_or(0.0);
            let b = s.simart.get(&c.pa).copied().unwrap_or(0.0);
            sen.lf_artista = Some(if b > a { b } else { a });
        }
        sen.escena = Self::coseno(s, c);
        if let (Some(g1), Some(g2)) = (s.genre.as_deref(), c.genre.as_deref())
            && !g1.is_empty()
            && !g2.is_empty()
        {
            sen.genero = Some(self.familia(g1, g2));
        }
        if let (Some(y1), Some(y2)) = (s.year, c.year)
            && y1 != 0
            && y2 != 0
        {
            let r = (y1 - y2) as f64 / 8.0;
            sen.epoca = Some((-(r * r)).exp());
        }
        sen
    }

    fn puntuar_con(&self, s: &Pista, c: &Pista, cfg: &Config) -> (f64, Senales) {
        let sen = self.senales(s, c);
        let p = &cfg.pesos;
        let pares = [
            (p.acustica, sen.acustica),
            (p.lf_cancion, sen.lf_cancion),
            (p.lf_artista, sen.lf_artista),
            (p.escena, sen.escena),
            (p.genero, sen.genero),
            (p.epoca, sen.epoca),
        ];
        let mut total = if cfg.dinamico {
            let mut tot = 0.0;
            for (w, v) in pares {
                if v.is_some() && w > 0.0 {
                    tot += w;
                }
            }
            if tot == 0.0 {
                tot = 1.0;
            }
            let mut suma = 0.0;
            for (w, v) in pares {
                if let Some(v) = v
                    && w > 0.0
                {
                    suma += w * v;
                }
            }
            suma / tot
        } else {
            let mut suma = 0.0;
            for (i, (w, v)) in pares.into_iter().enumerate() {
                suma += w * v.unwrap_or(if i == 0 { 0.4 } else { 0.0 });
            }
            suma
        };
        if cfg.version_asim {
            if c.vtipo != "estudio" && c.vtipo != s.vtipo {
                total -= 0.15;
            }
        } else if c.vtipo != s.vtipo {
            total -= 0.15;
        }
        if !vacio(&s.idioma) && !vacio(&c.idioma) && s.idioma != c.idioma && cfg.idioma == "castigo"
        {
            total -= 0.10;
        }
        // Sustain300e: penalización moderada a canciones muy saltadas (skips > plays y skips >= 2).
        if cfg.castigo_skips > 0.0 && c.skips > c.plays && c.skips >= 2 {
            total -= cfg.castigo_skips;
        }
        (total, sen)
    }

    fn directa(sen: &Senales) -> bool {
        sen.lf_cancion.unwrap_or(0.0) > 0.0 || sen.lf_artista.unwrap_or(0.0) > 0.05
    }

    fn puntajes_internos(
        &self,
        semilla: i64,
        cfg: &Config,
    ) -> Vec<(f64, i64, Option<f64>, Senales)> {
        let Some(&si) = self.indice.get(&semilla) else {
            return Vec::new();
        };
        let s = &self.pistas[si];
        let colab_on = cfg.colab || cfg.colab_estricta;
        let mut puntos = Vec::with_capacity(self.pistas.len());
        for c in &self.pistas {
            if c.id == semilla || (c.nt == s.nt && Self::comparten(s, c)) {
                continue;
            }
            if cfg.obra && c.obra == s.obra {
                continue;
            }
            let (total, sen) = self.puntuar_con(s, c, cfg);
            let mut esc = sen.escena;
            if colab_on
                && c.arts.len() > 1
                && let Some(colab) = self.escena_colaboracion(s, c)
            {
                esc = Some(esc.map_or(colab, |e| e.min(colab)));
                if cfg.colab_estricta && colab < cfg.compat && sen.lf_cancion.unwrap_or(0.0) <= 0.0
                {
                    continue;
                }
            }
            puntos.push((total, c.id, esc, sen));
        }
        puntos.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
        puntos
    }

    /// Sustain300e: certifica afinidad para reservas de bibliotecas parciales sin cambiar v2.1.
    pub fn afines_reserva(&self, semilla: i64) -> Vec<i64> {
        self.puntajes_internos(semilla, &self.config)
            .into_iter()
            .filter(|(total, _, esc, sen)| {
                *total >= 0.45
                    && esc.is_some_and(|e| e >= self.config.compat.max(0.06))
                    && sen.genero.is_some_and(|g| g > 0.0)
            })
            .map(|(_, id, _, _)| id)
            .collect()
    }

    /// Todas las candidatas de la semilla con su puntuación, de mayor a menor (antes de filtros y topes).
    pub fn puntajes(&self, semilla: i64) -> Vec<(f64, i64, Senales)> {
        self.puntajes_internos(semilla, &self.config)
            .into_iter()
            .map(|(t, id, _, sen)| (t, id, sen))
            .collect()
    }

    fn candidatas_con(&self, semilla: i64, cfg: &Config) -> Vec<i64> {
        let Some(&si) = self.indice.get(&semilla) else {
            return Vec::new();
        };
        let s = &self.pistas[si];
        let mut salida = Vec::new();
        let mut cuenta: HashMap<u32, usize> = HashMap::new();
        let mut obras: HashSet<i64> = HashSet::new();
        if cfg.obra {
            obras.insert(s.obra);
        }
        for (_, cid, esc, sen) in self.puntajes_internos(semilla, cfg) {
            if cfg.compat != 0.0 && esc.is_some_and(|e| e < cfg.compat) && !Self::directa(&sen) {
                continue;
            }
            let c = &self.pistas[self.indice[&cid]];
            if cfg.obra && !obras.insert(c.obra) {
                continue;
            }
            // Sustain300e: las canciones propias de más, además, no se saltan el filtro de escena.
            let escena_ok = cfg.compat == 0.0 || !esc.is_some_and(|e| e < cfg.compat);
            let lleno = c.arts.iter().any(|a| {
                let misma_familia = matches!((&s.genre, &c.genre), (Some(g1), Some(g2))
                    if !g1.is_empty() && !g2.is_empty() && self.familia(g1, g2) > 0.0);
                let tope = if s.arts.contains(a) {
                    if misma_familia && escena_ok {
                        cfg.tope_propio
                    } else {
                        1
                    }
                } else {
                    cfg.tope
                };
                cuenta.get(a).copied().unwrap_or(0) >= tope
            });
            if lleno {
                continue;
            }
            for a in &c.arts {
                *cuenta.entry(*a).or_insert(0) += 1;
            }
            salida.push(cid);
            if salida.len() >= cfg.k {
                break;
            }
        }
        salida
    }

    /// Las k candidatas que el iPod recibe para esta canción (el grafo de Genius), en orden.
    pub fn candidatas(&self, semilla: i64) -> Vec<i64> {
        self.candidatas_con(semilla, &self.config)
    }

    fn lista_variante_con(
        &self,
        semilla: i64,
        largo: usize,
        variante: u64,
        cfg: &Config,
    ) -> Vec<i64> {
        if !self.contiene(semilla) {
            return Vec::new();
        }
        let mut grafo: HashMap<i64, Vec<i64>> = HashMap::new();
        let primeras = self.candidatas_con(semilla, cfg);
        for x in &primeras {
            grafo.insert(*x, self.candidatas_con(*x, cfg));
        }
        grafo.insert(semilla, primeras);
        self.simular(semilla, &grafo, largo, variante)
    }

    /// La lista Genius de `largo` canciones que empieza en `semilla`, como la arma el firmware del iPod.
    pub fn lista(&self, semilla: i64, largo: usize) -> Vec<i64> {
        self.lista_variante(semilla, largo, 0)
    }

    /// Como `lista`, con otra tirada del azar del firmware ("Actualizar" en el iPod). La variante 0 es la lista
    /// de referencia, idéntica a la de Python.
    pub fn lista_variante(&self, semilla: i64, largo: usize, variante: u64) -> Vec<i64> {
        self.lista_variante_con(semilla, largo, variante, &self.config)
    }

    /// Sustain300e: configuración de la versión "v2.1" anterior (sin `colab_estricta` ni `castigo_skips`),
    /// conservada para comparar frente a "v2 final mejorado".
    pub fn config_v21_anterior(&self) -> Config {
        let mut cfg = self.config.clone();
        cfg.nombre = "v2.1".to_string();
        cfg.colab = false;
        cfg.colab_estricta = false;
        cfg.castigo_skips = 0.0;
        cfg
    }

    /// Candidatas usando la versión "v2.1" anterior (para comparar con el motor por omisión).
    pub fn candidatas_v21_anterior(&self, semilla: i64) -> Vec<i64> {
        let cfg = self.config_v21_anterior();
        self.candidatas_con(semilla, &cfg)
    }

    /// Lista Genius usando la versión "v2.1" anterior (para comparar con el motor por omisión).
    pub fn lista_v21_anterior(&self, semilla: i64, largo: usize) -> Vec<i64> {
        let cfg = self.config_v21_anterior();
        self.lista_variante_con(semilla, largo, 0, &cfg)
    }

    pub(crate) fn simular(
        &self,
        semilla: i64,
        grafo: &HashMap<i64, Vec<i64>>,
        largo: usize,
        variante: u64,
    ) -> Vec<i64> {
        let p = |id: i64| &self.pistas[self.indice[&id]];
        let mut rng = PyRandom::new(
            semilla
                .unsigned_abs()
                .wrapping_add(variante.wrapping_mul(1_000_003)),
        );
        let mut lista = vec![semilla];
        let mut vistos: HashSet<i64> = HashSet::from([semilla]);
        let mut grupo: Vec<i64> = grafo.get(&semilla).into_iter().flatten().copied().collect();
        let obra_ini = p(semilla).obra;
        for x in &grupo {
            if p(*x).obra == obra_ini {
                vistos.insert(*x);
            }
        }
        let (mut dist_art, mut dist_alb, mut azar) = (6usize, 10usize, true);
        while lista.len() < largo {
            let mut elegida = None;
            for &cid in &grupo {
                if vistos.contains(&cid) || !self.contiene(cid) {
                    continue;
                }
                let c = p(cid);
                let desde = lista.len().saturating_sub(dist_art);
                if lista[desde..].iter().any(|&x| Self::comparten(p(x), c)) {
                    continue;
                }
                let desde = lista.len().saturating_sub(dist_alb);
                if lista[desde..].iter().any(|&x| p(x).alb == c.alb) {
                    continue;
                }
                if azar && rng.random() < 0.3 {
                    continue;
                }
                elegida = Some(cid);
                break;
            }
            let Some(elegida) = elegida else {
                if dist_art <= 1 && dist_alb <= 1 && !azar {
                    break;
                }
                azar = false;
                dist_art = dist_art.saturating_sub(1).max(1);
                dist_alb = dist_alb.saturating_sub(1).max(1);
                continue;
            };
            lista.push(elegida);
            vistos.insert(elegida);
            let obra = p(elegida).obra;
            for x in &grupo {
                if p(*x).obra == obra {
                    vistos.insert(*x);
                }
            }
            if let Some(siguientes) = grafo.get(&elegida) {
                grupo.extend(siguientes.iter().filter(|x| !vistos.contains(x)));
            }
        }
        lista
    }

    /// El desglose de por qué `candidata` salió para `semilla` (para mostrarlo o depurar).
    pub fn explicar(&self, semilla: i64, candidata: i64) -> Option<(f64, Senales)> {
        let s = &self.pistas[*self.indice.get(&semilla)?];
        let c = &self.pistas[*self.indice.get(&candidata)?];
        Some(self.puntuar_con(s, c, &self.config))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn datos() -> String {
        let pista = |id: i64, art: &str, alb: &str, tags: &str, year: i64| {
            format!(
                r#"{{"id":{id},"arts":["{art}"],"nt":"t{id}","pa":"{art}","n_artist":"{art}","alb":"{alb}",
                "obra":{id},"vtipo":"estudio","idioma":"es","genre":"rock","year":{year},"plays":0,
                "z":[0.1,0.2,{z}],"tagv":{tags},"simart":{{}},"lf_can":{{}}}}"#,
                z = id as f64 / 10.0
            )
        };
        let rock = r#"[["rock",0.8],["metal",0.6]]"#;
        let pop = r#"[["pop",1.0]]"#;
        let mut pistas = Vec::new();
        for i in 1..=40 {
            let tags = if i % 5 == 0 { pop } else { rock };
            pistas.push(pista(
                i,
                &format!("a{}", i % 9),
                &format!("al{}", i % 13),
                tags,
                1990 + i,
            ));
        }
        format!(
            r#"{{"version":1,"config":{{"nombre":"v2.1","pesos":{{"acustica":0.22,"lf_cancion":0.25,
            "lf_artista":0.18,"escena":0.25,"genero":0.05,"epoca":0.05}},"dinamico":true,"k":32,"tope":2,
            "compat":0.06,"idioma":"castigo","obra":true,"version_asim":true}},"familias":[["rock","metal"]],
            "pistas":[{}]}}"#,
            pistas.join(",")
        )
    }

    #[test]
    fn reserva_afin_exige_genero_escena_y_puntuacion() {
        let m = Motor::desde_json(datos().as_bytes()).unwrap();
        let afines = m.afines_reserva(1);
        assert!(!afines.is_empty());
        assert!(afines.iter().all(|id| id % 5 != 0));
        for id in afines {
            let (puntos, sen) = m.explicar(1, id).unwrap();
            assert!(puntos >= 0.45);
            assert!(sen.genero.unwrap_or(0.0) > 0.0);
        }
    }

    #[test]
    fn la_escena_incompatible_queda_fuera_y_respeta_topes() {
        let m = Motor::desde_json(datos().as_bytes()).unwrap();
        let c = m.candidatas(1);
        assert!(!c.is_empty());
        assert!(
            c.iter().all(|x| x % 5 != 0),
            "pop no entra con una semilla de rock: {c:?}"
        );
        // Sustain300e: el artista propio admite cinco; los demás, máximo dos.
        let mut cuenta = HashMap::new();
        for x in &c {
            *cuenta.entry(x % 9).or_insert(0) += 1;
        }
        assert!(cuenta.get(&1).copied().unwrap_or(0) <= 5);
        assert!(
            cuenta
                .iter()
                .all(|(&a, &n)| n <= if a == 1 { 5 } else { 2 })
        );
    }

    #[test]
    fn cupo_propio_configurable_solo_en_la_familia_conocida() {
        let mut m = Motor::desde_json(datos().as_bytes()).unwrap();
        for p in &mut m.pistas {
            p.arts = vec![0];
            p.genre = Some("rock".into());
        }
        assert_eq!(m.candidatas(1).len(), 5);
        m.config.tope_propio = 3;
        assert_eq!(m.candidatas(1).len(), 3);
        for p in &mut m.pistas {
            p.genre = Some("metal".into());
        }
        m.pistas[m.indice[&1]].genre = Some("rock".into());
        assert_eq!(m.candidatas(1).len(), 3);
        for p in &mut m.pistas {
            p.genre = None;
        }
        assert_eq!(m.candidatas(1).len(), 1);
        for p in &mut m.pistas {
            p.genre = Some("pop".into());
        }
        m.pistas[m.indice[&1]].genre = Some("rock".into());
        assert_eq!(m.candidatas(1).len(), 1);
    }

    #[test]
    fn la_lista_empieza_en_la_semilla_sin_repetir() {
        let m = Motor::desde_json(datos().as_bytes()).unwrap();
        let l = m.lista(1, 25);
        assert_eq!(l[0], 1);
        let unicos: HashSet<_> = l.iter().collect();
        assert_eq!(unicos.len(), l.len());
        assert_eq!(l, m.lista(1, 25), "misma semilla, misma lista");
    }

    /// Compara con las listas de referencia de Python (`genius_datos.py --referencias N`). Se activa con
    /// SUSTAIN300E_GENIUS_DATOS=<ruta a genius-datos.json>.
    #[test]
    fn equivalencia_con_python() {
        let Ok(ruta) = std::env::var("SUSTAIN300E_GENIUS_DATOS") else {
            return;
        };
        let m = Motor::cargar(Path::new(&ruta)).unwrap();
        assert!(
            !m.referencias().is_empty(),
            "el archivo no trae referencias"
        );
        for r in m.referencias() {
            assert_eq!(
                m.candidatas(r.semilla),
                r.candidatas,
                "candidatas de {}",
                r.semilla
            );
            assert_eq!(m.lista(r.semilla, 25), r.lista, "lista de {}", r.semilla);
        }
        eprintln!(
            "equivalencia: {} referencias idénticas",
            m.referencias().len()
        );
    }

    #[test]
    fn colaboracion_estricta_filtra_colaborador_incompatible_salvo_lf_cancion() {
        let json = r#"{
            "version": 1,
            "config": {
                "nombre": "v2 final mejorado",
                "pesos": {"acustica":0.22,"lf_cancion":0.25,"lf_artista":0.18,"escena":0.25,"genero":0.05,"epoca":0.05},
                "dinamico": true, "k": 32, "tope": 2, "compat": 0.06, "idioma": "castigo",
                "obra": true, "version_asim": true, "colab": true, "colab_estricta": true, "castigo_skips": 0.08
            },
            "familias": [["urbano", "regional"]],
            "art_tags": {
                "yomo": [["reggaeton", 1.0]],
                "arcangel": [["reggaeton", 1.0]],
                "grupofrontera": [["norteno", 1.0]]
            },
            "pistas": [
                {"id":1,"arts":["yomo"],"nt":"seed","pa":"yomo","n_artist":"yomo","alb":"a1","obra":1,"vtipo":"estudio","idioma":"es","genre":"urbano","year":2020,"plays":5,"skips":0,"z":[0.0],"tagv":[["reggaeton",1.0]],"simart":{"arcangel":0.7},"lf_can":{"arcangel\u001falv_directa":0.9}},
                {"id":2,"arts":["arcangel","grupofrontera"],"nt":"alv","pa":"arcangel","n_artist":"arcangel","alb":"a2","obra":2,"vtipo":"estudio","idioma":"es","genre":"urbano","year":2023,"plays":5,"skips":0,"z":[0.0],"tagv":[["reggaeton",1.0]],"simart":{},"lf_can":{}},
                {"id":3,"arts":["arcangel","grupofrontera"],"nt":"alv_directa","pa":"arcangel","n_artist":"arcangel","alb":"a3","obra":3,"vtipo":"estudio","idioma":"es","genre":"urbano","year":2023,"plays":5,"skips":0,"z":[0.0],"tagv":[["reggaeton",1.0]],"simart":{},"lf_can":{}}
            ]
        }"#;
        let m = Motor::desde_json(json.as_bytes()).unwrap();
        let cands = m.candidatas(1);
        assert!(
            !cands.contains(&2),
            "colaboración con norteño sin relación de canción debe quedar fuera: {cands:?}"
        );
        assert!(
            cands.contains(&3),
            "colaboración con relación directa de canción debe conservarse: {cands:?}"
        );
        let cands_v21 = m.candidatas_v21_anterior(1);
        assert!(
            cands_v21.contains(&2),
            "v2.1 anterior sí dejaba entrar la colaboración: {cands_v21:?}"
        );
    }

    #[test]
    fn castigo_skips_penaliza_canciones_muy_saltadas_y_conserva_v21_anterior() {
        let json = r#"{
            "version": 1,
            "config": {
                "nombre": "v2 final mejorado",
                "pesos": {"acustica":0.22,"lf_cancion":0.25,"lf_artista":0.18,"escena":0.25,"genero":0.05,"epoca":0.05},
                "dinamico": true, "k": 32, "tope": 2, "compat": 0.06, "idioma": "castigo",
                "obra": true, "version_asim": true, "colab": true, "colab_estricta": true, "castigo_skips": 0.08
            },
            "familias": [["rock"]],
            "pistas": [
                {"id":1,"arts":["a"],"nt":"t1","pa":"a","n_artist":"a","alb":"al1","obra":1,"vtipo":"estudio","idioma":"es","genre":"rock","year":2010,"plays":5,"skips":0,"z":[0.0],"tagv":[["rock",1.0]],"simart":{},"lf_can":{}},
                {"id":2,"arts":["b"],"nt":"t2","pa":"b","n_artist":"b","alb":"al2","obra":2,"vtipo":"estudio","idioma":"es","genre":"rock","year":2010,"plays":0,"skips":5,"z":[0.0],"tagv":[["rock",1.0]],"simart":{},"lf_can":{}},
                {"id":3,"arts":["c"],"nt":"t3","pa":"c","n_artist":"c","alb":"al3","obra":3,"vtipo":"estudio","idioma":"es","genre":"rock","year":2010,"plays":2,"skips":1,"z":[0.1],"tagv":[["rock",1.0]],"simart":{},"lf_can":{}}
            ]
        }"#;
        let m = Motor::desde_json(json.as_bytes()).unwrap();
        let (sc_saltada, _) = m.explicar(1, 2).unwrap();
        let (sc_normal, _) = m.explicar(1, 3).unwrap();
        assert!(
            sc_normal > sc_saltada,
            "normal={sc_normal} debe superar a saltada={sc_saltada}"
        );
        let cands = m.candidatas(1);
        assert_eq!(cands, vec![3, 2]);
        let cands_v21 = m.candidatas_v21_anterior(1);
        assert_eq!(cands_v21, vec![2, 3]);
    }

    #[test]
    fn art_tags_se_infieren_de_solistas_si_faltan() {
        let json = r#"{
            "version": 1,
            "config": {
                "nombre": "v2 final mejorado",
                "pesos": {"acustica":0.22,"lf_cancion":0.25,"lf_artista":0.18,"escena":0.25,"genero":0.05,"epoca":0.05},
                "dinamico": true, "k": 32, "tope": 2, "compat": 0.06, "idioma": "castigo",
                "obra": true, "version_asim": true, "colab": true, "colab_estricta": true, "castigo_skips": 0.08
            },
            "familias": [],
            "pistas": [
                {"id":1,"arts":["yomo"],"nt":"seed","pa":"yomo","n_artist":"yomo","alb":"a1","obra":1,"vtipo":"estudio","idioma":"es","genre":"urbano","year":2020,"plays":5,"skips":0,"z":[0.0],"tagv":[["reggaeton",1.0]],"simart":{},"lf_can":{}},
                {"id":2,"arts":["norteno"],"nt":"solo","pa":"norteno","n_artist":"norteno","alb":"a2","obra":2,"vtipo":"estudio","idioma":"es","genre":"regional","year":2020,"plays":5,"skips":0,"z":[0.0],"tagv":[["norteno",1.0]],"simart":{},"lf_can":{}},
                {"id":3,"arts":["amigo","norteno"],"nt":"colab","pa":"amigo","n_artist":"amigo","alb":"a3","obra":3,"vtipo":"estudio","idioma":"es","genre":"urbano","year":2020,"plays":5,"skips":0,"z":[0.0],"tagv":[["reggaeton",1.0]],"simart":{},"lf_can":{}}
            ]
        }"#;
        let m = Motor::desde_json(json.as_bytes()).unwrap();
        let cands = m.candidatas(1);
        assert!(
            !cands.contains(&3),
            "sin art_tags explícito debe inferir de solistas y filtrar colaboración: {cands:?}"
        );
    }
}
