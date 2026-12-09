//! Genius Mixes personalizados (docs/GENIUS-MIXES.md).
//!
//! Un mix es un **contenedor de semillas**: el iPod (y Sustain) eligen una semilla al azar y arman una tanda con
//! el grafo Genius v2.1 (`Motor::candidatas`). Aquí se decide:
//! 1. qué mixes existen (definiciones con identidad estable: `clave` → `id`, nombre en español),
//! 2. qué semillas lleva cada uno (afinidad personal × pertenencia × centralidad en el grafo),
//! 3. cómo suena (simulación de tandas: retención de identidad, coherencia, alcance),
//! 4. cuáles 12 van al Classic (cobertura, coherencia, afinidad y diversidad, con fijar / excluir / regenerar).
//!
//! Sustain puede además **anclar** la secuencia (solo aceptar del grafo canciones que pertenezcan al mix); el
//! firmware no: en el iPod lo único controlable es la elección de semillas y el grafo publicado.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{Motor, PyRandom};

pub const DIA: i64 = 86_400;
/// Mixes que muestra el iPod Classic (iOpenPod, ADR-0289).
pub const MAXIMO_CLASSIC: usize = 12;
/// Canciones por tanda que arma el firmware antes de tomar otra semilla (`genius_config`: objetivo 10).
pub const TANDA: usize = 10;

/// Lo que Sustain sabe de cada canción además de lo que trae `genius-datos.json`.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Historial {
    pub id: i64,
    /// Nombre del artista para mostrar (los del motor están normalizados).
    #[serde(default)]
    pub artista: String,
    /// 0–5 estrellas.
    #[serde(default)]
    pub estrellas: u8,
    #[serde(default)]
    pub plays: i64,
    #[serde(default)]
    pub skips: i64,
    /// Unix, última reproducción.
    pub ultima: Option<i64>,
    /// Unix, fecha en que se agregó.
    pub agregada: Option<i64>,
    /// Reproducciones con fecha en los últimos 7 días (Last.fm / iPod / Sustain).
    #[serde(default)]
    pub semana: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tipo {
    Escena,
    Genero,
    Epoca,
    Idioma,
    Energia,
    Artista,
    Favoritas,
    FueraDeRutina,
    EnElOlvido,
    TuSemana,
    OtraOportunidad,
    Recientes,
    Etapa,
}

impl Tipo {
    /// Mixes de identidad (la canción pertenece por lo que es) frente a mixes de conducta (por cómo la escuchas).
    pub fn de_identidad(self) -> bool {
        matches!(
            self,
            Tipo::Escena
                | Tipo::Genero
                | Tipo::Epoca
                | Tipo::Idioma
                | Tipo::Energia
                | Tipo::Artista
        )
    }
}

/// Un mix posible: identidad estable y pertenencia (0–1) de cada canción.
#[derive(Debug, Clone)]
pub struct Definicion {
    pub clave: String,
    pub nombre: String,
    pub tipo: Tipo,
    pub miembros: HashMap<i64, f64>,
}

impl Definicion {
    pub fn id(&self) -> u64 {
        id_estable(&self.clave)
    }
}

/// FNV-1a de 64 bits: el mismo mix (misma clave) conserva su id entre sincronizaciones y versiones.
pub fn id_estable(clave: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in clave.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Metricas {
    /// Fracción de canciones generadas (sin contar semillas) que pertenecen al mix, por posición en la tanda.
    pub retencion_posicion: Vec<f64>,
    /// Retención media de las canciones generadas (posiciones 2..10).
    pub retencion: f64,
    /// Puntuación media del motor entre canciones consecutivas.
    pub coherencia: f64,
    /// Afinidad personal media de lo que suena.
    pub afinidad: f64,
    /// Canciones distintas que llegaron a sonar en la simulación.
    pub alcance: usize,
    /// Largo medio de las tandas (el anclado puede quedarse corto si el mix es chico).
    pub largo: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mix {
    pub clave: String,
    pub id: u64,
    pub nombre: String,
    pub tipo: Tipo,
    pub semillas: Vec<i64>,
    /// Cuatro carátulas para el mosaico: semillas de álbumes distintos, las más representativas.
    pub mosaico: Vec<i64>,
    pub firmware: Metricas,
    pub anclado: Metricas,
    /// Lo que suena al reproducirlo en Sustain (tandas ancladas al mix, ~50 canciones).
    pub secuencia: Vec<i64>,
    #[serde(skip, default)]
    pub sonadas: HashSet<i64>,
}

/// Preferencias del usuario sobre los mixes (se guardan en `genius-mixes.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Preferencias {
    #[serde(default)]
    pub fijados: Vec<String>,
    #[serde(default)]
    pub excluidos: Vec<String>,
    /// Regenerar = otra tirada de semillas con la misma identidad (clave y nombre no cambian).
    #[serde(default)]
    pub variantes: HashMap<String, u64>,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct PesosSeleccion {
    pub cobertura: f64,
    pub coherencia: f64,
    pub afinidad: f64,
    pub diversidad: f64,
}

/// Calibrados con la biblioteca real (27 nov 2026, `examples/mixes_experimento.rs`; ver docs/GENIUS-MIXES.md).
pub const PESOS_CALIBRADOS: PesosSeleccion = PesosSeleccion {
    cobertura: 0.25,
    coherencia: 0.25,
    afinidad: 0.25,
    diversidad: 0.75,
};

/// Calibrado: ver `Contexto::exp_interior`.
pub const EXP_INTERIOR: f64 = 2.0;

/// El grafo completo (k candidatas por canción), como el que se publica en `Extras.itdb`.
pub type Grafo = HashMap<i64, Vec<i64>>;

impl Motor {
    /// Calcula las candidatas de todas las canciones en paralelo.
    pub fn grafo_completo(&self) -> Grafo {
        let ids: Vec<i64> = self.pistas.iter().map(|p| p.id).collect();
        let hilos = std::thread::available_parallelism()
            .map_or(2, |n| n.get())
            .max(1);
        let trozo = ids.len().div_ceil(hilos).max(1);
        std::thread::scope(|s| {
            let tareas: Vec<_> = ids
                .chunks(trozo)
                .map(|parte| {
                    s.spawn(move || {
                        parte
                            .iter()
                            .map(|&i| (i, self.candidatas(i)))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            tareas
                .into_iter()
                .flat_map(|t| t.join().unwrap_or_default())
                .collect()
        })
    }

    /// Una tanda del firmware desde `semilla` sobre el grafo completo.
    pub fn tanda(&self, semilla: i64, grafo: &Grafo, largo: usize, variante: u64) -> Vec<i64> {
        if !self.contiene(semilla) {
            return Vec::new();
        }
        self.simular(semilla, grafo, largo, variante)
    }

    /// Energía acústica normalizada: volumen, ataques, agudos y tempo (z-scores del análisis de audio).
    pub fn energia(&self, id: i64) -> Option<f64> {
        let z = self.pistas[*self.indice.get(&id)?].z.as_ref()?;
        let dims = [(0usize, 1.0), (2, 1.0), (5, 0.5), (8, 1.0), (7, -0.5)];
        let (mut s, mut w) = (0.0, 0.0);
        for (i, peso) in dims {
            if let Some(Some(v)) = z.get(i) {
                s += peso * v;
                w += f64::abs(peso);
            }
        }
        (w > 0.0).then(|| s / w)
    }

    fn escenas_de(&self, id: i64, n: usize) -> Vec<(String, f64)> {
        let Some(&i) = self.indice.get(&id) else {
            return Vec::new();
        };
        let Some((lista, _)) = &self.pistas[i].tagv else {
            return Vec::new();
        };
        let mut v = lista.clone();
        v.sort_by(|a, b| b.1.total_cmp(&a.1));
        v.truncate(n);
        v.into_iter()
            .filter_map(|(t, x)| Some((self.nombre_de(t)?.to_string(), x)))
            .collect()
    }

    fn nombre_de(&self, t: u32) -> Option<&str> {
        self.nombres.get(t as usize).map(String::as_str)
    }

    fn puntaje_par(&self, a: i64, b: i64) -> f64 {
        self.explicar(a, b).map_or(0.0, |x| x.0)
    }
}

/// Afinidad personal 0–1: estrellas, reproducciones (log), saltos y si sigue sonando.
pub fn afinidad(h: &Historial, max_plays: i64, ahora: i64) -> f64 {
    let estrellas = f64::from(h.estrellas.min(5)) / 5.0;
    let plays = ((1 + h.plays.max(0)) as f64).ln() / ((2 + max_plays.max(0)) as f64).ln();
    let total = (h.plays + h.skips).max(1) as f64;
    let saltos = h.skips.max(0) as f64 / total;
    let reciente = h.ultima.map_or(0.0, |u| {
        (-((ahora - u).max(0) as f64) / (180.0 * DIA as f64)).exp()
    });
    let base = if h.estrellas > 0 {
        0.4 * estrellas + 0.35 * plays
    } else {
        0.75 * plays
    };
    (base + 0.25 * reciente - 0.3 * saltos).clamp(0.0, 1.0)
}

fn percentil(v: &mut [i64], p: f64) -> i64 {
    if v.is_empty() {
        return 0;
    }
    v.sort_unstable();
    v[((v.len() - 1) as f64 * p).round() as usize]
}

fn mayuscula(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |p| {
        p.to_uppercase().collect::<String>() + c.as_str()
    })
}

fn decada(y: i64) -> String {
    match y {
        1900..=1999 => format!("Los {}", (y % 100) / 10 * 10),
        _ => format!("{}s", y / 10 * 10),
    }
}

/// Tags de Last.fm que son lugar o idioma (ya cubiertos por los mixes de idioma) o demasiado vagos.
const TAGS_NO_ESCENA: &[&str] = &[
    "mexico",
    "mexican",
    "spanish",
    "latin",
    "puerto rico",
    "usa",
    "american",
    "argentina",
    "colombia",
    "chile",
    "spain",
    "espanol",
    "seen live",
    "favorites",
    "favourite",
    "male vocalists",
    "female vocalists",
    "80s",
    "90s",
    "00s",
    "2000s",
    "2010s",
    "british",
    "uk",
    "canadian",
    "chileno",
    "musica mexicana",
    "latino",
];

/// Nombre en español para escenas y géneros (los tags de Last.fm vienen en inglés y sin acentos).
fn nombre_escena(t: &str) -> String {
    let n = match t {
        "alternative" => "Alternativo",
        "alternative rock" => "Rock alternativo",
        "electronic" => "Electrónica",
        "rock en espanol" | "rock en español" => "Rock en español",
        "singer-songwriter" => "Cantautores",
        "sierreno" => "Sierreño",
        "electronica y dance" => "Electrónica y dance",
        "hip-hop" | "hip hop" => "Hip hop",
        "r&b y soul" => "R&B y soul",
        "musica romantica" => "Música romántica",
        "balada" | "ballad" => "Baladas",
        "dance" => "Para bailar",
        "chill" | "chillout" => "Relajado",
        otro => return mayuscula(otro),
    };
    n.to_string()
}

fn idioma_nombre(c: &str) -> String {
    match c {
        "es" => "En español".into(),
        "en" => "En inglés".into(),
        "pt" => "En portugués".into(),
        "fr" => "En francés".into(),
        "it" => "En italiano".into(),
        "de" => "En alemán".into(),
        otro => format!("En {otro}"),
    }
}

/// Todo el contexto para definir y evaluar mixes.
pub struct Contexto<'a> {
    pub motor: &'a Motor,
    pub grafo: &'a Grafo,
    pub historial: HashMap<i64, Historial>,
    pub ahora: i64,
    afin: HashMap<i64, f64>,
    /// Cuántas favoritas tienen a cada canción entre sus candidatas (cercanía al gusto).
    cercania: HashMap<i64, f64>,
    /// Cuántas canciones la tienen como candidata (centralidad en el grafo).
    entrada: HashMap<i64, f64>,
    /// Exponente del "interior" de una semilla (fracción de sus candidatas que pertenecen al mix). Es lo único con
    /// que se controla la deriva en el firmware; calibrado en el experimento (docs/GENIUS-MIXES.md).
    pub exp_interior: f64,
}

impl<'a> Contexto<'a> {
    pub fn new(motor: &'a Motor, grafo: &'a Grafo, historial: Vec<Historial>, ahora: i64) -> Self {
        let historial: HashMap<i64, Historial> = historial
            .into_iter()
            .filter(|h| motor.contiene(h.id))
            .map(|h| (h.id, h))
            .collect();
        let max_plays = historial.values().map(|h| h.plays).max().unwrap_or(0);
        let afin: HashMap<i64, f64> = motor
            .pistas
            .iter()
            .map(|p| {
                (
                    p.id,
                    historial
                        .get(&p.id)
                        .map_or(0.0, |h| afinidad(h, max_plays, ahora)),
                )
            })
            .collect();
        let mut orden: Vec<(f64, i64)> = afin.iter().map(|(&i, &a)| (a, i)).collect();
        orden.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let favoritas: Vec<i64> = orden
            .iter()
            .take((orden.len() / 10).max(1))
            .map(|x| x.1)
            .collect();
        let mut cercania: HashMap<i64, f64> = HashMap::new();
        for f in &favoritas {
            for (pos, c) in grafo.get(f).into_iter().flatten().enumerate() {
                *cercania.entry(*c).or_default() += 1.0 / (1.0 + pos as f64 / 8.0);
            }
        }
        let mut entrada: HashMap<i64, f64> = HashMap::new();
        for vs in grafo.values() {
            for c in vs {
                *entrada.entry(*c).or_default() += 1.0;
            }
        }
        Self {
            motor,
            grafo,
            historial,
            ahora,
            afin,
            cercania,
            entrada,
            exp_interior: EXP_INTERIOR,
        }
    }

    pub fn afinidad(&self, id: i64) -> f64 {
        self.afin.get(&id).copied().unwrap_or(0.0)
    }

    pub fn cercania(&self, id: i64) -> f64 {
        self.cercania.get(&id).copied().unwrap_or(0.0)
    }

    fn h(&self, id: i64) -> Historial {
        self.historial.get(&id).cloned().unwrap_or(Historial {
            id,
            ..Historial::default()
        })
    }

    /// Todas las definiciones posibles con la biblioteca actual (cada una con al menos `minimo` miembros).
    pub fn definiciones(&self, minimo: usize) -> Vec<Definicion> {
        let m = self.motor;
        let ids: Vec<i64> = m.pistas.iter().map(|p| p.id).collect();
        let mut defs: Vec<Definicion> = Vec::new();
        let mut agregar =
            |clave: String, nombre: String, tipo: Tipo, miembros: HashMap<i64, f64>| {
                if miembros.len() >= minimo {
                    defs.push(Definicion {
                        clave,
                        nombre,
                        tipo,
                        miembros,
                    });
                }
            };

        // Escenas: tags de Last.fm dominantes (top-3 de cada canción).
        let mut escenas: HashMap<String, HashMap<i64, f64>> = HashMap::new();
        for &i in &ids {
            let top = m.escenas_de(i, 3);
            let max = top.first().map_or(1.0, |x| x.1).max(1e-9);
            for (t, x) in top {
                escenas
                    .entry(t)
                    .or_default()
                    .insert(i, (x / max).clamp(0.0, 1.0));
            }
        }
        let mut lista: Vec<_> = escenas.into_iter().collect();
        lista.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
        let mut escenas_ok = Vec::new();
        for (t, miembros) in lista {
            if TAGS_NO_ESCENA.contains(&t.as_str()) || escenas_ok.len() >= 24 {
                continue;
            }
            escenas_ok.push((t, miembros));
        }

        // Géneros homologados.
        let mut generos: HashMap<String, HashMap<i64, f64>> = HashMap::new();
        for p in &m.pistas {
            if let Some(g) = p.genre.as_deref().filter(|g| !g.is_empty()) {
                generos.entry(g.to_string()).or_default().insert(p.id, 1.0);
            }
        }
        let generos: Vec<(String, HashMap<i64, f64>)> = generos.into_iter().collect();
        for (g, miembros) in &generos {
            agregar(
                format!("genero:{g}"),
                nombre_escena(g),
                Tipo::Genero,
                miembros.clone(),
            );
        }
        // Una escena casi igual a un género (o con el mismo nombre) sobra: se queda el género.
        for (t, miembros) in escenas_ok {
            let nombre = nombre_escena(&t);
            let repetida = generos.iter().any(|(g, gm)| {
                let i = miembros.keys().filter(|k| gm.contains_key(k)).count() as f64;
                nombre_escena(g) == nombre || i / (miembros.len() + gm.len()) as f64 * 2.0 > 0.6
            });
            if !repetida {
                agregar(format!("escena:{t}"), nombre, Tipo::Escena, miembros);
            }
        }

        // Idioma y época dentro de un idioma (no todo un decenio revuelto).
        let mut idiomas: HashMap<String, HashMap<i64, f64>> = HashMap::new();
        let mut epocas: HashMap<(i64, String), HashMap<i64, f64>> = HashMap::new();
        for p in &m.pistas {
            let Some(l) = p.idioma.as_deref().filter(|l| !l.is_empty()) else {
                continue;
            };
            idiomas.entry(l.to_string()).or_default().insert(p.id, 1.0);
            if let Some(y) = p.year.filter(|&y| y > 1900) {
                epocas
                    .entry((y / 10 * 10, l.to_string()))
                    .or_default()
                    .insert(p.id, 1.0);
            }
        }
        for (l, miembros) in idiomas {
            agregar(
                format!("idioma:{l}"),
                idioma_nombre(&l),
                Tipo::Idioma,
                miembros,
            );
        }
        for ((d, l), miembros) in epocas {
            let nombre = format!("{} {}", decada(d), idioma_nombre(&l).to_lowercase());
            agregar(format!("epoca:{d}:{l}"), nombre, Tipo::Epoca, miembros);
        }

        // Energía: extremos del análisis de audio.
        let mut en: Vec<(f64, i64)> = ids
            .iter()
            .filter_map(|&i| Some((m.energia(i)?, i)))
            .collect();
        en.sort_by(|a, b| a.0.total_cmp(&b.0));
        let n = en.len() / 6;
        if n > 0 {
            let baja = en[..n].iter().map(|x| (x.1, 1.0)).collect();
            let alta = en[en.len() - n..].iter().map(|x| (x.1, 1.0)).collect();
            agregar(
                "energia:baja".into(),
                "Tranquilo".into(),
                Tipo::Energia,
                baja,
            );
            agregar(
                "energia:alta".into(),
                "Con energía".into(),
                Tipo::Energia,
                alta,
            );
        }

        // Artista y su círculo (Last.fm artist.getSimilar ya está en `simart`).
        let mut por_artista: HashMap<String, (f64, Vec<i64>)> = HashMap::new();
        for p in &m.pistas {
            let e = por_artista.entry(p.pa.clone()).or_default();
            e.0 += self.afinidad(p.id);
            e.1.push(p.id);
        }
        let mut arts: Vec<_> = por_artista
            .into_iter()
            .filter(|x| x.1.1.len() >= 5 && !x.0.contains('/'))
            .collect();
        arts.sort_by(|a, b| b.1.0.total_cmp(&a.1.0).then(a.0.cmp(&b.0)));
        for (pa, (_, propias)) in arts.into_iter().take(10) {
            let mut miembros: HashMap<i64, f64> = propias.iter().map(|&i| (i, 1.0)).collect();
            let ejemplo = &m.pistas[m.indice[&propias[0]]];
            for p in &m.pistas {
                let s = ejemplo
                    .simart
                    .get(&p.pa)
                    .or_else(|| ejemplo.simart.get(&p.n_artist))
                    .copied();
                if let Some(s) = s.filter(|&s| s >= 0.25) {
                    miembros.entry(p.id).or_insert(s.min(0.9));
                }
            }
            // El nombre que más se repite entre sus canciones (sin colaboraciones "A/B" ni "feat.").
            let mut votos: HashMap<String, usize> = HashMap::new();
            for i in &propias {
                if let Some(h) = self.historial.get(i).filter(|h| !h.artista.is_empty()) {
                    *votos.entry(h.artista.clone()).or_default() += 1;
                }
            }
            let Some(visible) = votos
                .into_iter()
                .filter(|(a, _)| !a.contains('/') && !a.to_lowercase().contains("feat"))
                .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
                .map(|x| x.0)
                .or_else(|| (!self.historial.contains_key(&propias[0])).then(|| mayuscula(&pa)))
            else {
                continue;
            };
            agregar(
                format!("artista:{pa}"),
                format!("{visible} y similares"),
                Tipo::Artista,
                miembros,
            );
        }

        // Conducta (personales).
        let mut plays: Vec<i64> = ids.iter().map(|&i| self.h(i).plays).collect();
        let p30 = percentil(&mut plays.clone(), 0.30);
        let p90 = percentil(&mut plays, 0.90).max(3);
        let corte_fav = {
            let mut a: Vec<f64> = ids.iter().map(|&i| self.afinidad(i)).collect();
            a.sort_by(|x, y| y.total_cmp(x));
            a.get(a.len() / 10).copied().unwrap_or(1.0)
        };
        let mut favs = HashMap::new();
        let mut fuera = HashMap::new();
        let mut olvido = HashMap::new();
        let mut otra = HashMap::new();
        let mut recientes = HashMap::new();
        for &i in &ids {
            let h = self.h(i);
            let a = self.afinidad(i);
            let cerca = self.cercania(i);
            if a >= corte_fav && a > 0.0 {
                favs.insert(i, a);
            }
            if h.plays >= 1 && h.plays <= p30.max(2) && cerca >= 1.5 && h.skips <= h.plays {
                fuera.insert(i, (cerca / 6.0).min(1.0));
            }
            let dias = h.ultima.map(|u| (self.ahora - u) / DIA);
            if h.plays >= p90 && dias.is_some_and(|d| d >= 120) {
                olvido.insert(i, (h.plays as f64 / (p90 as f64 * 3.0)).min(1.0));
            }
            if h.plays <= 1 && h.skips == 0 && cerca >= 1.0 {
                otra.insert(i, (cerca / 4.0).min(1.0));
            }
            if h.agregada
                .is_some_and(|t| self.ahora - t <= VENTANA_RECIENTES_DIAS * DIA)
            {
                recientes.insert(i, 1.0);
            }
        }
        // Sustain300e: 21 días; si en ese lapso no alcanzan, las `minimo` agregadas más recientes,
        // para que la mezcla no desaparezca en los meses sin canciones nuevas.
        if recientes.len() < minimo {
            let mut por_fecha: Vec<(i64, i64)> = ids
                .iter()
                .filter_map(|&i| self.h(i).agregada.map(|t| (t, i)))
                .collect();
            por_fecha.sort_by_key(|&x| std::cmp::Reverse(x));
            recientes = por_fecha
                .into_iter()
                .take(minimo)
                .map(|(_, i)| (i, 1.0))
                .collect();
        }
        agregar(
            "favoritas".into(),
            "Tus favoritas".into(),
            Tipo::Favoritas,
            favs,
        );
        agregar(
            "fuera-de-rutina".into(),
            "Fuera de tu rutina".into(),
            Tipo::FueraDeRutina,
            fuera,
        );
        agregar(
            "en-el-olvido".into(),
            "En el olvido".into(),
            Tipo::EnElOlvido,
            olvido,
        );
        agregar(
            "otra-oportunidad".into(),
            "Dale otra oportunidad".into(),
            Tipo::OtraOportunidad,
            otra,
        );
        agregar(
            "recientes".into(),
            "Recién llegadas".into(),
            Tipo::Recientes,
            recientes,
        );

        // Tu semana: artistas y escenas de lo que sonó en los últimos 7 días.
        let mut peso_art: HashMap<String, f64> = HashMap::new();
        let mut peso_esc: HashMap<String, f64> = HashMap::new();
        for &i in &ids {
            let h = self.h(i);
            let w = f64::from(h.semana)
                + if h.ultima.is_some_and(|u| self.ahora - u <= 7 * DIA) {
                    1.0
                } else {
                    0.0
                };
            if w > 0.0 {
                *peso_art
                    .entry(m.pistas[m.indice[&i]].pa.clone())
                    .or_default() += w;
                for (t, x) in m.escenas_de(i, 2) {
                    *peso_esc.entry(t).or_default() += w * x;
                }
            }
        }
        if !peso_art.is_empty() {
            let max_a = peso_art.values().copied().fold(0.0, f64::max);
            let max_e = peso_esc.values().copied().fold(0.0, f64::max).max(1e-9);
            let mut semana = HashMap::new();
            for &i in &ids {
                let p = &m.pistas[m.indice[&i]];
                let a = peso_art.get(&p.pa).map_or(0.0, |w| w / max_a);
                let e = m
                    .escenas_de(i, 2)
                    .iter()
                    .map(|(t, _)| peso_esc.get(t).copied().unwrap_or(0.0))
                    .fold(0.0, f64::max)
                    / max_e;
                let v = a.max(0.6 * e);
                if v >= 0.3 {
                    semana.insert(i, v);
                }
            }
            agregar(
                "tu-semana".into(),
                "Tu semana musical".into(),
                Tipo::TuSemana,
                semana,
            );
        }

        // Etapas: lo que entró a la biblioteca en cada periodo y se escuchó (cohortes por fecha agregada).
        let mut por_anio: std::collections::BTreeMap<i64, Vec<i64>> =
            std::collections::BTreeMap::new();
        for &i in &ids {
            let h = self.h(i);
            if let Some(t) = h.agregada.filter(|_| h.plays > 0) {
                por_anio
                    .entry(1970 + t / (365 * DIA + DIA / 4))
                    .or_default()
                    .push(i);
            }
        }
        let mut grupo: Vec<i64> = Vec::new();
        let mut desde = None;
        let anios: Vec<_> = por_anio.into_iter().collect();
        for (k, (anio, vs)) in anios.iter().enumerate() {
            desde.get_or_insert(*anio);
            grupo.extend(vs);
            let ultimo = k + 1 == anios.len();
            if grupo.len() >= minimo.max(60) || ultimo {
                // Una "etapa" con más de la cuarta parte de la biblioteca es la fecha de una importación masiva,
                // no un periodo de escucha: no dice nada.
                if grupo.len() * 4 > ids.len() {
                    grupo.clear();
                    desde = None;
                    continue;
                }
                let d = desde.take().unwrap_or(*anio);
                let rango = if d == *anio {
                    d.to_string()
                } else {
                    format!("{d}–{anio}")
                };
                let max = grupo
                    .iter()
                    .map(|&i| self.h(i).plays)
                    .max()
                    .unwrap_or(1)
                    .max(1) as f64;
                let miembros = grupo
                    .iter()
                    .map(|&i| (i, (self.h(i).plays as f64 / max).sqrt().max(0.2)))
                    .collect();
                agregar(
                    format!("etapa:{rango}"),
                    format!("Tu etapa {rango}"),
                    Tipo::Etapa,
                    miembros,
                );
                grupo.clear();
            }
        }
        defs.sort_by(|a, b| a.clave.cmp(&b.clave));
        defs
    }

    /// Semillas: pertenencia × (afinidad + cercanía al gusto) × centralidad, máximo 3 por artista.
    /// `variante` > 0 = regenerar: muestreo ponderado con otra tirada (misma identidad).
    pub fn semillas(&self, d: &Definicion, n: usize, variante: u64) -> Vec<i64> {
        let m = self.motor;
        let max_ent = d
            .miembros
            .keys()
            .map(|i| self.entrada.get(i).copied().unwrap_or(0.0))
            .fold(1.0, f64::max);
        let mut puntos: Vec<(f64, i64)> = d
            .miembros
            .iter()
            .filter(|(i, _)| self.grafo.get(i).is_some_and(|g| g.len() >= 2))
            .map(|(&i, &w)| {
                let interior = self.grafo[&i]
                    .iter()
                    .filter(|c| d.miembros.contains_key(c))
                    .count() as f64
                    / self.grafo[&i].len().max(1) as f64;
                let central = self.entrada.get(&i).copied().unwrap_or(0.0) / max_ent;
                let gusto = if d.tipo.de_identidad() || d.tipo == Tipo::Etapa {
                    0.5 + self.afinidad(i)
                } else {
                    1.0
                };
                (
                    w * gusto * (0.05 + interior).powf(self.exp_interior) * (0.6 + 0.4 * central),
                    i,
                )
            })
            .collect();
        puntos.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        if variante > 0 {
            let mut rng = PyRandom::new(id_estable(&d.clave) ^ variante.wrapping_mul(0x9e37_79b9));
            let mut pool: Vec<(f64, i64)> = puntos.iter().take(n * 3).copied().collect();
            let mut nuevo = Vec::new();
            while !pool.is_empty() {
                let total: f64 = pool.iter().map(|x| x.0.max(1e-6)).sum();
                let mut r = rng.random() * total;
                let mut k = 0;
                for (j, x) in pool.iter().enumerate() {
                    r -= x.0.max(1e-6);
                    k = j;
                    if r <= 0.0 {
                        break;
                    }
                }
                nuevo.push(pool.remove(k));
            }
            puntos = nuevo;
        }
        let mut por_art: HashMap<String, usize> = HashMap::new();
        let mut salida = Vec::new();
        let propio = d.clave.strip_prefix("artista:");
        for (_, i) in puntos {
            let pa = &m.pistas[m.indice[&i]].pa;
            let tope = if propio == Some(pa.as_str()) { 10 } else { 3 };
            let c = por_art.entry(pa.clone()).or_default();
            if *c >= tope {
                continue;
            }
            *c += 1;
            salida.push(i);
            if salida.len() >= n {
                break;
            }
        }
        salida
    }

    /// Simula `tandas` tandas: el firmware (grafo libre) o Sustain anclado (solo miembros del mix).
    pub fn simular(
        &self,
        d: &Definicion,
        semillas: &[i64],
        tandas: usize,
        anclado: bool,
    ) -> (Metricas, HashSet<i64>) {
        let mut met = Metricas {
            retencion_posicion: vec![0.0; TANDA],
            ..Metricas::default()
        };
        let mut cuenta = [0usize; TANDA];
        let mut sonadas = HashSet::new();
        if semillas.is_empty() {
            return (met, sonadas);
        }
        let filtrado: Grafo;
        let grafo = if anclado {
            filtrado = self
                .grafo
                .iter()
                .map(|(k, v)| {
                    (
                        *k,
                        v.iter()
                            .copied()
                            .filter(|c| d.miembros.contains_key(c))
                            .collect(),
                    )
                })
                .collect();
            &filtrado
        } else {
            self.grafo
        };
        let mut rng = PyRandom::new(id_estable(&d.clave));
        let (mut coh, mut ncoh, mut af, mut naf) = (0.0, 0usize, 0.0, 0usize);
        for t in 0..tandas {
            let s = semillas[(rng.random() * semillas.len() as f64) as usize % semillas.len()];
            let l = self.motor.tanda(s, grafo, TANDA, t as u64 + 1);
            met.largo += l.len() as f64 / tandas as f64;
            for (pos, x) in l.iter().enumerate() {
                sonadas.insert(*x);
                af += self.afinidad(*x);
                naf += 1;
                if pos > 0 {
                    cuenta[pos] += 1;
                    if d.miembros.contains_key(x) {
                        met.retencion_posicion[pos] += 1.0;
                    }
                    coh += self.motor.puntaje_par(l[pos - 1], *x);
                    ncoh += 1;
                }
            }
        }
        let (mut r, mut nr) = (0.0, 0usize);
        for (ret, &c) in met.retencion_posicion[1..TANDA]
            .iter_mut()
            .zip(&cuenta[1..TANDA])
        {
            if c > 0 {
                r += *ret;
                nr += c;
                *ret /= c as f64;
            }
        }
        met.retencion_posicion[0] = 1.0;
        met.retencion = if nr > 0 { r / nr as f64 } else { 0.0 };
        met.coherencia = if ncoh > 0 { coh / ncoh as f64 } else { 0.0 };
        met.afinidad = if naf > 0 { af / naf as f64 } else { 0.0 };
        met.alcance = sonadas.len();
        (met, sonadas)
    }

    /// Una sesión de escucha: tandas desde semillas al azar, sin repetir canciones, hasta `largo`.
    pub fn secuencia(
        &self,
        d: &Definicion,
        semillas: &[i64],
        largo: usize,
        variante: u64,
        anclado: bool,
    ) -> Vec<i64> {
        if semillas.is_empty() {
            return Vec::new();
        }
        let filtrado: Grafo;
        let grafo = if anclado {
            filtrado = self
                .grafo
                .iter()
                .map(|(k, v)| {
                    (
                        *k,
                        v.iter()
                            .copied()
                            .filter(|c| d.miembros.contains_key(c))
                            .collect(),
                    )
                })
                .collect();
            &filtrado
        } else {
            self.grafo
        };
        let mut rng = PyRandom::new(id_estable(&d.clave) ^ variante.wrapping_mul(0x5851_f42d));
        let mut vistas = HashSet::new();
        let mut salida = Vec::new();
        for t in 0..largo * 2 {
            if salida.len() >= largo {
                break;
            }
            let s = semillas[(rng.random() * semillas.len() as f64) as usize % semillas.len()];
            for x in self
                .motor
                .tanda(s, grafo, TANDA, variante * 1000 + t as u64)
            {
                if salida.len() < largo && vistas.insert(x) {
                    salida.push(x);
                }
            }
        }
        salida
    }

    pub fn construir(&self, d: &Definicion, variante: u64) -> Mix {
        let semillas = self.semillas(d, 30, variante);
        let (firmware, sonadas) = self.simular(d, &semillas, 40, false);
        let (anclado, _) = self.simular(d, &semillas, 40, true);
        let mut albumes = HashSet::new();
        let mosaico = semillas
            .iter()
            .copied()
            .filter(|i| albumes.insert(self.motor.pistas[self.motor.indice[i]].alb.clone()))
            .take(4)
            .collect();
        let secuencia = self.secuencia(d, &semillas, 50, variante, true);
        Mix {
            secuencia,
            clave: d.clave.clone(),
            id: d.id(),
            nombre: d.nombre.clone(),
            tipo: d.tipo,
            semillas,
            mosaico,
            firmware,
            anclado,
            sonadas,
        }
    }
}

/// Resultado de una selección, con las métricas del conjunto (para calibrar).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Seleccion {
    pub claves: Vec<String>,
    pub cobertura: f64,
    /// Retención media de los mixes de identidad elegidos.
    pub retencion: f64,
    pub coherencia: f64,
    pub afinidad: f64,
    pub distincion: f64,
    pub tipos: usize,
}

fn jaccard(a: &HashSet<i64>, b: &HashSet<i64>) -> f64 {
    let i = a.intersection(b).count() as f64;
    let u = (a.len() + b.len()) as f64 - i;
    if u == 0.0 { 0.0 } else { i / u }
}

/// Retención mínima en el firmware para que un mix de identidad vaya al iPod: por debajo, en el Classic sonaría a
/// otra cosa a las pocas canciones (en Sustain se sigue pudiendo escuchar anclado).
pub const RETENCION_MINIMA: f64 = 0.3;

/// Sustain300e: ventana de "Recién llegadas".
pub const VENTANA_RECIENTES_DIAS: i64 = 21;

pub fn apto_classic(m: &Mix) -> bool {
    m.semillas.len() >= 2 && (!m.tipo.de_identidad() || m.firmware.retencion >= RETENCION_MINIMA)
}

/// Elige hasta `cupo` mixes (voraz): los fijados primero; luego el que más suma cobertura nueva, coherencia
/// (retención en el firmware: lo que de verdad pasa en el iPod), afinidad y diferencia con los ya elegidos.
pub fn elegir(
    mixes: &[Mix],
    total: usize,
    pesos: PesosSeleccion,
    prefs: &Preferencias,
    cupo: usize,
) -> Seleccion {
    let validos: Vec<&Mix> = mixes
        .iter()
        .filter(|m| apto_classic(m) && !prefs.excluidos.contains(&m.clave))
        .collect();
    let max_alc = validos
        .iter()
        .map(|m| m.sonadas.len())
        .max()
        .unwrap_or(1)
        .max(1) as f64;
    let mut elegidos: Vec<&Mix> = Vec::new();
    let mut cubiertas: HashSet<i64> = HashSet::new();
    for f in &prefs.fijados {
        if let Some(m) = validos.iter().find(|m| &m.clave == f)
            && elegidos.len() < cupo
        {
            cubiertas.extend(&m.sonadas);
            elegidos.push(m);
        }
    }
    // Cada criterio se normaliza al rango de los candidatos para que los pesos sean comparables.
    let rango = |f: &dyn Fn(&Mix) -> f64| {
        let v: Vec<f64> = validos.iter().map(|m| f(m)).collect();
        let (lo, hi) = (
            v.iter().copied().fold(f64::MAX, f64::min),
            v.iter().copied().fold(f64::MIN, f64::max),
        );
        move |x: f64| if hi > lo { (x - lo) / (hi - lo) } else { 0.5 }
    };
    let n_coh = rango(&|m| m.firmware.coherencia);
    let n_ret = rango(&|m| m.firmware.retencion);
    let n_afi = rango(&|m| m.firmware.afinidad);
    while elegidos.len() < cupo {
        let mut mejor: Option<(f64, &Mix)> = None;
        for m in &validos {
            if elegidos.iter().any(|e| e.clave == m.clave) {
                continue;
            }
            let nuevas = m.sonadas.difference(&cubiertas).count() as f64 / max_alc;
            let parecido = elegidos
                .iter()
                .map(|e| jaccard(&e.sonadas, &m.sonadas))
                .fold(0.0, f64::max);
            let mismos = elegidos.iter().filter(|e| e.tipo == m.tipo).count() as f64;
            // Identidad: que no derive. Conducta (olvido, otra oportunidad...): su identidad son las semillas; lo
            // que sigue solo tiene que sonar coherente.
            let ret = if m.tipo.de_identidad() {
                0.5 * n_ret(m.firmware.retencion) + 0.5 * n_coh(m.firmware.coherencia)
            } else {
                n_coh(m.firmware.coherencia)
            };
            let p = pesos.cobertura * nuevas
                + pesos.coherencia * ret
                + pesos.afinidad * n_afi(m.firmware.afinidad)
                + pesos.diversidad * (1.0 - parecido - 0.3 * mismos);
            if mejor.is_none_or(|(x, b)| p > x || (p == x && m.clave < b.clave)) {
                mejor = Some((p, m));
            }
        }
        let Some((_, m)) = mejor else { break };
        cubiertas.extend(&m.sonadas);
        elegidos.push(m);
    }
    let n = elegidos.len().max(1) as f64;
    let mut dist = 0.0;
    let mut pares = 0usize;
    for (i, a) in elegidos.iter().enumerate() {
        for b in &elegidos[i + 1..] {
            dist += 1.0 - jaccard(&a.sonadas, &b.sonadas);
            pares += 1;
        }
    }
    Seleccion {
        claves: elegidos.iter().map(|m| m.clave.clone()).collect(),
        cobertura: cubiertas.len() as f64 / total.max(1) as f64,
        retencion: {
            let id: Vec<_> = elegidos.iter().filter(|m| m.tipo.de_identidad()).collect();
            id.iter().map(|m| m.firmware.retencion).sum::<f64>() / id.len().max(1) as f64
        },
        coherencia: elegidos.iter().map(|m| m.firmware.coherencia).sum::<f64>() / n,
        afinidad: elegidos.iter().map(|m| m.firmware.afinidad).sum::<f64>() / n,
        distincion: if pares > 0 { dist / pares as f64 } else { 1.0 },
        tipos: elegidos
            .iter()
            .map(|m| m.tipo)
            .collect::<HashSet<_>>()
            .len(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn motor() -> Motor {
        let pista = |id: i64, art: &str, tags: &str, year: i64, idioma: &str| {
            format!(
                r#"{{"id":{id},"arts":["{art}"],"nt":"t{id}","pa":"{art}","n_artist":"{art}","alb":"al{id}",
                "obra":{id},"vtipo":"estudio","idioma":"{idioma}","genre":"rock","year":{year},"plays":0,
                "z":[{z},0.2,{z},0.1,0.1,0.1,0.1,0.1,{z}],"tagv":{tags},"simart":{{}},"lf_can":{{}}}}"#,
                z = (id % 7) as f64 / 3.0 - 1.0
            )
        };
        let rock = r#"[["rock",0.8],["metal",0.6]]"#;
        let pop = r#"[["pop",1.0]]"#;
        let mut pistas = Vec::new();
        for i in 1..=60 {
            let (tags, l) = if i % 3 == 0 {
                (pop, "en")
            } else {
                (rock, "es")
            };
            pistas.push(pista(i, &format!("a{}", i % 11), tags, 1980 + i % 30, l));
        }
        let json = format!(
            r#"{{"config":{{"nombre":"v2.1","pesos":{{"acustica":0.22,"lf_cancion":0.25,"lf_artista":0.18,
            "escena":0.25,"genero":0.05,"epoca":0.05}},"dinamico":true,"k":12,"tope":2,"compat":0.06,
            "idioma":"castigo","obra":true,"version_asim":true}},"familias":[],"pistas":[{}]}}"#,
            pistas.join(",")
        );
        Motor::desde_json(json.as_bytes()).unwrap()
    }

    fn historial() -> Vec<Historial> {
        (1..=60)
            .map(|i| Historial {
                id: i,
                artista: format!("A{}", i % 11),
                estrellas: if i % 10 == 0 { 5 } else { 0 },
                plays: if i < 20 { 40 - i } else { i % 2 },
                skips: 0,
                ultima: Some(1_000_000_000 - if i < 10 { 200 * DIA } else { DIA }),
                agregada: Some(1_000_000_000 - i * 40 * DIA),
                semana: u32::from(i % 13 == 0),
            })
            .collect()
    }

    #[test]
    fn ids_estables_y_definiciones_deterministas() {
        assert_eq!(id_estable("escena:rock"), id_estable("escena:rock"));
        assert_ne!(id_estable("escena:rock"), id_estable("escena:pop"));
        let m = motor();
        let g = m.grafo_completo();
        let c1 = Contexto::new(&m, &g, historial(), 1_000_000_000);
        let c2 = Contexto::new(&m, &g, historial(), 1_000_000_000);
        let a: Vec<_> = c1.definiciones(5).iter().map(|d| d.clave.clone()).collect();
        let b: Vec<_> = c2.definiciones(5).iter().map(|d| d.clave.clone()).collect();
        assert_eq!(a, b);
        assert!(a.iter().any(|k| k == "genero:rock"), "{a:?}");
        assert!(a.iter().any(|k| k == "en-el-olvido"), "{a:?}");
    }

    #[test]
    fn recien_llegadas_amplia_a_las_mas_recientes_si_no_alcanza() {
        // En el historial de prueba se agrega una canción cada 40 días: ninguna cae en la ventana de 21.
        let m = motor();
        let g = m.grafo_completo();
        let c = Contexto::new(&m, &g, historial(), 1_000_000_000);
        let d = c
            .definiciones(5)
            .into_iter()
            .find(|d| d.clave == "recientes")
            .unwrap();
        let mut ids: Vec<i64> = d.miembros.keys().copied().collect();
        ids.sort_unstable();
        assert_eq!(ids, vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn el_anclado_retiene_identidad_y_regenerar_cambia_semillas() {
        let m = motor();
        let g = m.grafo_completo();
        let c = Contexto::new(&m, &g, historial(), 1_000_000_000);
        let d = c
            .definiciones(5)
            .into_iter()
            .find(|d| d.clave == "idioma:en")
            .unwrap();
        let mix = c.construir(&d, 0);
        assert!(mix.semillas.iter().all(|s| d.miembros.contains_key(s)));
        assert!(mix.anclado.retencion >= mix.firmware.retencion);
        assert!(mix.anclado.retencion > 0.99, "{:?}", mix.anclado);
        let otra = c.construir(&d, 7);
        assert_eq!(otra.id, mix.id);
        assert_eq!(otra.nombre, mix.nombre);
        assert!(mix.mosaico.len() <= 4);
    }

    #[test]
    fn eleccion_respeta_fijar_excluir_y_cupo() {
        let m = motor();
        let g = m.grafo_completo();
        let c = Contexto::new(&m, &g, historial(), 1_000_000_000);
        let mixes: Vec<Mix> = c
            .definiciones(5)
            .iter()
            .map(|d| c.construir(d, 0))
            .collect();
        let prefs = Preferencias {
            fijados: vec!["en-el-olvido".into()],
            excluidos: vec!["genero:rock".into()],
            ..Preferencias::default()
        };
        let s = elegir(&mixes, m.len(), PESOS_CALIBRADOS, &prefs, 4);
        assert_eq!(s.claves.len(), 4);
        assert_eq!(s.claves[0], "en-el-olvido");
        assert!(!s.claves.contains(&"genero:rock".to_string()));
        assert_eq!(
            s.claves,
            elegir(&mixes, m.len(), PESOS_CALIBRADOS, &prefs, 4).claves
        );
    }
}
