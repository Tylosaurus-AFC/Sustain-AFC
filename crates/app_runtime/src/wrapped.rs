// SPDX-License-Identifier: GPL-3.0-or-later

//! Sustain300e: Wrapped propio («Wrapped»).
//!
//! Lee el historial de `play_events` (solo lectura), genera el mismo `escuchas.json` que
//! `generar_datos.py` (el generador original de la web, no distribuido) y sirve la web estática empaquetada en
//! 127.0.0.1 con un puerto efímero. Nada sale de la máquina: no hay fotos de artistas ni
//! llamadas de red. El servidor se apaga solo cuando la pestaña deja de latir.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

/// Una escucha ya expandida: segundo real, artista, pista, álbum, cliente, duración de la pista.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Escucha {
    pub ts: i64,
    pub artista: String,
    pub pista: String,
    pub album: String,
    pub cliente: String,
    pub duracion: i64,
}

/// Duración asumida (s) para escalonar repeticiones cuando la pista no la trae.
const DURACION_POR_DEFECTO: i64 = 210;

/// Normaliza igual que `norm()` del script: minúsculas, sin acentos, sin paréntesis/corchetes,
/// sin «feat/ft/with/remaster/version…» en adelante y solo `[a-z0-9 ]`.
pub fn normalizar(texto: &str) -> String {
    let bajo = texto.to_lowercase();
    let sin_acentos: String = bajo
        .nfkd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .collect();
    // «(…)» y «[…]» → espacio (no codicioso, sin cruzar saltos de línea como `.`).
    let mut sin_par = String::with_capacity(sin_acentos.len());
    let chars: Vec<char> = sin_acentos.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let cierre = match chars[i] {
            '(' => Some(')'),
            '[' => Some(']'),
            _ => None,
        };
        if let Some(cierre) = cierre
            && let Some(fin) = chars[i + 1..]
                .iter()
                .take_while(|c| **c != '\n')
                .position(|c| *c == cierre)
        {
            sin_par.push(' ');
            i += fin + 2;
            continue;
        }
        sin_par.push(chars[i]);
        i += 1;
    }
    let cortada = cortar_en_palabra_clave(&sin_par);
    let mut salida = String::with_capacity(cortada.len());
    for c in cortada.chars() {
        salida.push(if c.is_ascii_alphanumeric() || c == ' ' {
            c
        } else {
            ' '
        });
    }
    salida.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn es_palabra(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Reemplaza por espacio desde la primera palabra clave (`\b(feat|ft|with|remaster(ed)?|
/// version|versión)\b.*`) hasta el fin de esa línea.
fn cortar_en_palabra_clave(texto: &str) -> String {
    const CLAVES: [&str; 7] = [
        "remastered",
        "remaster",
        "version",
        "versión",
        "feat",
        "with",
        "ft",
    ];
    let chars: Vec<char> = texto.chars().collect();
    let mut salida = String::with_capacity(texto.len());
    let mut i = 0;
    while i < chars.len() {
        let inicio_ok = i == 0 || !es_palabra(chars[i - 1]);
        if inicio_ok && es_palabra(chars[i]) {
            let coincide = CLAVES.iter().find(|clave| {
                let n = clave.chars().count();
                chars.len() >= i + n
                    && chars[i..i + n].iter().copied().eq(clave.chars())
                    && (i + n == chars.len() || !es_palabra(chars[i + n]))
            });
            if coincide.is_some() {
                salida.push(' ');
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
                continue;
            }
        }
        salida.push(chars[i]);
        i += 1;
    }
    salida
}

/// ≥`minimo` escuchas seguidas con ≤`hueco` s entre ellas son volcados masivos.
fn quitar_rafagas(
    filas: Vec<Escucha>,
    hueco: i64,
    minimo: usize,
) -> (Vec<Escucha>, usize, Vec<[i64; 2]>) {
    let n = filas.len();
    let mut keep = Vec::with_capacity(n);
    let (mut quitadas, mut info, mut i) = (0, Vec::new(), 0);
    while i < n {
        let mut j = i;
        while j + 1 < n && filas[j + 1].ts - filas[j].ts <= hueco {
            j += 1;
        }
        let largo = j - i + 1;
        if largo >= minimo {
            quitadas += largo;
            info.push([filas[i].ts, largo as i64]);
        } else {
            keep.extend_from_slice(&filas[i..=j]);
        }
        i = j + 1;
    }
    (keep, quitadas, info)
}

/// Cadencia de máquina: ≥`minimo` escuchas con intervalo casi idéntico (±`tol`) y corto.
fn quitar_metronomo(
    filas: Vec<Escucha>,
    tol: i64,
    minimo: usize,
    maximo: i64,
) -> (Vec<Escucha>, usize, Vec<[i64; 2]>) {
    let n = filas.len();
    let mut marca = vec![false; n];
    let mut info = Vec::new();
    let mut i = 0;
    while i + 1 < n {
        let g0 = filas[i + 1].ts - filas[i].ts;
        if (3..=maximo).contains(&g0) {
            let mut j = i + 1;
            while j + 1 < n && ((filas[j + 1].ts - filas[j].ts) - g0).abs() <= tol {
                j += 1;
            }
            if j - i + 1 >= minimo {
                for m in &mut marca[i..=j] {
                    *m = true;
                }
                info.push([filas[i].ts, (j - i + 1) as i64]);
                i = j;
                continue;
            }
        }
        i += 1;
    }
    let quitadas = marca.iter().filter(|m| **m).count();
    let keep = filas
        .into_iter()
        .zip(marca)
        .filter_map(|(f, m)| (!m).then_some(f))
        .collect();
    (keep, quitadas, info)
}

/// Misma pista ≥`umbral` veces en un día (día que arranca a las 6:00 UTC): audio ambiental.
fn quitar_ambiental(filas: Vec<Escucha>, umbral: usize) -> (Vec<Escucha>, usize, Vec<[i64; 2]>) {
    type Clave = ((String, String), i64);
    let claves: Vec<Clave> = filas
        .iter()
        .map(|f| {
            (
                (normalizar(&f.artista), normalizar(&f.pista)),
                (f.ts - 6 * 3600).div_euclid(86400),
            )
        })
        .collect();
    let mut orden: Vec<Clave> = Vec::new();
    let mut cuenta: HashMap<Clave, usize> = HashMap::new();
    for k in &claves {
        let c = cuenta.entry(k.clone()).or_insert(0);
        if *c == 0 {
            orden.push(k.clone());
        }
        *c += 1;
    }
    let info: Vec<[i64; 2]> = orden
        .iter()
        .filter(|k| cuenta[*k] >= umbral)
        .map(|k| [k.1 * 86400 + 6 * 3600, cuenta[k] as i64])
        .collect();
    let total = filas.len();
    let keep: Vec<Escucha> = filas
        .into_iter()
        .zip(claves)
        .filter(|(_, k)| cuenta[k] < umbral)
        .map(|(f, _)| f)
        .collect();
    let quitadas = total - keep.len();
    (keep, quitadas, info)
}

/// Contador que conserva el orden de inserción y devuelve el más frecuente (el primero en
/// empatar), igual que `Counter.most_common(1)`.
#[derive(Default)]
struct Formas(Vec<(String, usize)>);

impl Formas {
    fn sumar(&mut self, texto: &str) {
        if let Some(e) = self.0.iter_mut().find(|e| e.0 == texto) {
            e.1 += 1;
        } else {
            self.0.push((texto.to_owned(), 1));
        }
    }
    fn mas_comun(&self) -> &str {
        let mut mejor: Option<&(String, usize)> = None;
        for e in &self.0 {
            if mejor.is_none_or(|m| e.1 > m.1) {
                mejor = Some(e);
            }
        }
        mejor.map_or("", |e| e.0.as_str())
    }
}

/// Construye el `escuchas.json` (formato idéntico al de `generar_datos.py`) a partir de las
/// escuchas reales. `fuente` y `generado` se pasan para poder comparar con el script.
pub fn construir_json(mut filas: Vec<Escucha>, fuente: &str, generado: i64) -> Value {
    filas.sort_by_key(|f| f.ts);
    let (filas, mut descartadas, mut rafagas) = quitar_rafagas(filas, 2, 8);
    let (filas, d3, ambiental) = quitar_ambiental(filas, 30);
    let (filas, d2, metro) = quitar_metronomo(filas, 2, 40, 150);
    descartadas += d3 + d2;
    rafagas.extend(ambiental);
    rafagas.extend(metro);

    let mut art_idx: HashMap<String, usize> = HashMap::new();
    let mut art_forma: Vec<Formas> = Vec::new();
    let mut pis_idx: HashMap<(usize, String), usize> = HashMap::new();
    let mut pis_forma: Vec<Formas> = Vec::new();
    let mut pis_art: Vec<usize> = Vec::new();
    let mut pis_alb: Vec<Formas> = Vec::new();
    let mut pis_dur: Vec<i64> = Vec::new();
    let mut cli_idx: HashMap<String, usize> = HashMap::new();
    let mut clientes: Vec<String> = Vec::new();
    let (mut t, mut p, mut c) = (Vec::new(), Vec::new(), Vec::new());
    for f in &filas {
        if f.artista.is_empty() || f.pista.is_empty() {
            continue;
        }
        let mut ka = normalizar(&f.artista);
        if ka.is_empty() {
            ka = f.artista.to_lowercase();
        }
        let ai = *art_idx.entry(ka).or_insert_with(|| {
            art_forma.push(Formas::default());
            art_forma.len() - 1
        });
        art_forma[ai].sumar(&f.artista);
        let mut kt = normalizar(&f.pista);
        if kt.is_empty() {
            kt = f.pista.to_lowercase();
        }
        let pi = *pis_idx.entry((ai, kt)).or_insert_with(|| {
            pis_forma.push(Formas::default());
            pis_art.push(ai);
            pis_alb.push(Formas::default());
            pis_dur.push(0);
            pis_forma.len() - 1
        });
        pis_forma[pi].sumar(&f.pista);
        if !f.album.is_empty() {
            pis_alb[pi].sumar(&f.album);
        }
        if pis_dur[pi] == 0 && f.duracion > 0 {
            pis_dur[pi] = f.duracion;
        }
        let ci = *cli_idx.entry(f.cliente.clone()).or_insert_with(|| {
            clientes.push(f.cliente.clone());
            clientes.len() - 1
        });
        t.push(f.ts);
        p.push(pi);
        c.push(ci);
    }
    // El script ordena por tiempo con orden estable; ya están ordenadas.
    let artistas: Vec<&str> = art_forma.iter().map(Formas::mas_comun).collect();
    let con_dur = pis_dur.iter().filter(|d| **d > 0).count();
    let pistas: Vec<Value> = (0..pis_forma.len())
        .map(|i| {
            json!([
                pis_art[i],
                pis_forma[i].mas_comun(),
                pis_alb[i].mas_comun(),
                pis_dur[i]
            ])
        })
        .collect();
    json!({
        "meta": {
            "generado": generado, "fuente": fuente, "total": t.len(),
            "desde": t.first().copied().unwrap_or(0), "hasta": t.last().copied().unwrap_or(0),
            "pistas": pistas.len(), "artistas": artistas.len(),
            "rafagas_descartadas": descartadas, "rafagas": rafagas,
            "con_duracion": con_dur, "con_animo": 0,
        },
        "artistas": artistas, "clientes": clientes, "pistas": pistas, "t": t, "p": p, "c": c,
    })
}

/// Lee `play_events` (solo lectura) y expande cada evento en `play_count` escuchas. Las fechas
/// son las reales (`played_at_unix`; el ajuste para Last.fm se hace solo al enviar). Las
/// repeticiones de un mismo evento se escalonan hacia atrás por la duración de la pista, para
/// que no caigan en el mismo segundo y no se tomen por ráfaga.
pub fn leer_escuchas(base: &Path) -> Result<Vec<Escucha>, String> {
    let conexion = Connection::open_with_flags(
        base,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("no se pudo abrir la base en solo lectura: {e}"))?;
    let mut sentencia = conexion
        .prepare(
            "SELECT e.played_at_unix, COALESCE(t.artist,''), COALESCE(t.title,''), \
                    COALESCE(t.album,''), e.source, e.play_count, COALESCE(t.duration_seconds,0) \
             FROM play_events e JOIN tracks t ON t.id = e.track_id \
             ORDER BY e.played_at_unix ASC, e.id ASC",
        )
        .map_err(|e| format!("la base no tiene historial de reproducciones: {e}"))?;
    let filas = sentencia
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?.max(1),
                r.get::<_, i64>(6)?.max(0),
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut salida = Vec::new();
    for fila in filas {
        let (ts, artista, pista, album, fuente, veces, duracion) =
            fila.map_err(|e| e.to_string())?;
        let cliente = if fuente == "ipod" { "iPod" } else { "Laptop" };
        let paso = if duracion > 0 {
            duracion
        } else {
            DURACION_POR_DEFECTO
        };
        for k in 0..veces {
            salida.push(Escucha {
                ts: ts - (veces - 1 - k) * paso,
                artista: artista.clone(),
                pista: pista.clone(),
                album: album.clone(),
                cliente: cliente.to_owned(),
                duracion,
            });
        }
    }
    Ok(salida)
}

/// Genera el JSON como texto compacto, igual que el script (`separators=(",", ":")`).
pub fn generar_texto(base: &Path) -> Result<String, String> {
    let ahora = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let valor = construir_json(leer_escuchas(base)?, &base.display().to_string(), ahora);
    serde_json::to_string(&valor).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------------------
// Servidor local
// ---------------------------------------------------------------------------------------

macro_rules! recurso {
    ($ruta:literal, $tipo:literal) => {
        (
            $ruta,
            $tipo,
            include_bytes!(concat!("../wrapped_web/", $ruta)) as &[u8],
        )
    };
}

const RECURSOS: &[(&str, &str, &[u8])] = &[
    recurso!("index.html", "text/html; charset=utf-8"),
    recurso!("css/estilo.css", "text/css; charset=utf-8"),
    recurso!("js/analisis.js", "text/javascript; charset=utf-8"),
    recurso!("js/app.js", "text/javascript; charset=utf-8"),
    recurso!("js/datos.js", "text/javascript; charset=utf-8"),
    recurso!("js/laminas.js", "text/javascript; charset=utf-8"),
    recurso!("js/laminas2.js", "text/javascript; charset=utf-8"),
    recurso!("fonts/mona-sans.woff2", "font/woff2"),
    recurso!("fonts/maple-mono-regular.woff2", "font/woff2"),
    recurso!("fonts/maple-mono-semibold.woff2", "font/woff2"),
    recurso!("licencias/MonaSans-OFL.txt", "text/plain; charset=utf-8"),
    recurso!("licencias/MapleMono-OFL.txt", "text/plain; charset=utf-8"),
];

/// Latido que la página manda cada pocos segundos; sin él el servidor termina.
const LATIDO_JS: &str = "<script>setInterval(function(){fetch('ping',{cache:'no-store'}).catch(function(){})},3000);fetch('ping');</script>";
const ESPERA_PRIMER_LATIDO: Duration = Duration::from_secs(90);
const ESPERA_SIN_LATIDO: Duration = Duration::from_secs(60);

/// Idioma de la web: el de la app (por ahora español e inglés; el resto cae a inglés).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Idioma {
    #[default]
    Ingles,
    Espanol,
}

impl Idioma {
    /// Interpreta un código de idioma tipo `es`, `es_MX.UTF-8` o `es-419`.
    pub fn desde_codigo(codigo: &str) -> Self {
        let base = codigo
            .split(':')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if base == "es"
            || base.starts_with("es_")
            || base.starts_with("es-")
            || base.starts_with("es.")
        {
            Self::Espanol
        } else {
            Self::Ingles
        }
    }

    /// El idioma con que arrancó la app: el mismo orden de variables que usa gettext.
    pub fn del_entorno() -> Self {
        ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .filter_map(|nombre| std::env::var(nombre).ok())
            .find(|valor| !valor.trim().is_empty())
            .map_or(Self::Ingles, |valor| Self::desde_codigo(&valor))
    }
}

/// Traducciones al español de la web (fuente en inglés): por archivo, pares
/// (línea en inglés, línea en español). La línea completa es la clave, así que cualquier
/// cambio en el texto en inglés que no se refleje aquí lo detecta la prueba `tabla_es_*`.
const TABLA_ES: &str = include_str!("../wrapped_web/i18n/es.json");

type TablaIdioma = HashMap<String, HashMap<String, String>>;

fn tabla_es() -> &'static TablaIdioma {
    static TABLA: OnceLock<TablaIdioma> = OnceLock::new();
    TABLA.get_or_init(|| {
        let crudo: HashMap<String, Vec<[String; 2]>> =
            serde_json::from_str(TABLA_ES).unwrap_or_default();
        crudo
            .into_iter()
            .map(|(archivo, pares)| {
                (
                    archivo,
                    pares.into_iter().map(|[en, es]| (en, es)).collect(),
                )
            })
            .collect()
    })
}

/// Traduce un recurso de texto de la web (línea por línea); con inglés lo deja igual.
fn localizar(archivo: &str, texto: &str, idioma: Idioma) -> String {
    let Some(pares) = (idioma == Idioma::Espanol)
        .then(|| tabla_es().get(archivo))
        .flatten()
    else {
        return texto.to_owned();
    };
    texto
        .split('\n')
        .map(|linea| {
            let (cuerpo, fin) = match linea.strip_suffix('\r') {
                Some(c) => (c, "\r"),
                None => (linea, ""),
            };
            format!("{}{fin}", pares.get(cuerpo).map_or(cuerpo, String::as_str))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Lo que el servidor entrega además de la web empaquetada.
#[derive(Default)]
pub struct Contenido {
    pub idioma: Idioma,
    pub escuchas: String,
    /// `data/artistas.json`: artista (normalizado como la web) → carátula del álbum.
    pub artistas: String,
    /// Ruta (`img/artistas/N`) → (tipo MIME, bytes).
    pub imagenes: Imagenes,
}

/// Ruta → (tipo MIME, bytes).
pub type Imagenes = HashMap<String, (&'static str, Vec<u8>)>;

type PistasPorVeces = Vec<(i64, Vec<u8>)>;

/// Carátulas de los álbumes más escuchados de cada artista, leídas de los archivos de la
/// biblioteca (no se usa red ni fotos externas). Devuelve (`artistas.json`, imágenes).
pub fn portadas(base: &Path, raiz: &Path, maximo: usize) -> Result<(String, Imagenes), String> {
    let conexion = Connection::open_with_flags(
        base,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| e.to_string())?;
    let mut sentencia = conexion
        .prepare(
            "SELECT COALESCE(t.artist,''), COALESCE(t.album,''), t.relative_path, SUM(e.play_count) \
             FROM play_events e JOIN tracks t ON t.id = e.track_id GROUP BY t.id",
        )
        .map_err(|e| e.to_string())?;
    // clave de la web → (reproducciones, álbum → (reproducciones, pistas por reproducciones))
    type Albumes = HashMap<String, (i64, Vec<(i64, Vec<u8>)>)>;
    let mut artistas: HashMap<String, (i64, Albumes)> = HashMap::new();
    let filas = sentencia
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Vec<u8>>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    for fila in filas {
        let (artista, album, ruta, veces) = fila.map_err(|e| e.to_string())?;
        let clave = clave_web(&artista);
        if clave.is_empty() || album.is_empty() {
            continue;
        }
        let entrada = artistas.entry(clave).or_default();
        entrada.0 += veces;
        let alb = entrada.1.entry(album).or_default();
        alb.0 += veces;
        alb.1.push((veces, ruta));
    }
    let mut orden: Vec<(String, i64, Albumes)> =
        artistas.into_iter().map(|(k, (n, a))| (k, n, a)).collect();
    orden.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let servicio = sustain_metadata::LoftyMetadataService;
    let (mut mapa, mut imagenes) = (serde_json::Map::new(), HashMap::new());
    for (clave, _, albumes) in orden {
        if mapa.len() >= maximo {
            break;
        }
        let mut albumes: Vec<(i64, PistasPorVeces)> = albumes.into_values().collect();
        albumes.sort_by_key(|a| std::cmp::Reverse(a.0));
        'artista: for (_, mut pistas) in albumes.into_iter().take(3) {
            pistas.sort_by_key(|p| std::cmp::Reverse(p.0));
            for (_, ruta) in pistas.into_iter().take(4) {
                use std::os::unix::ffi::OsStrExt;
                let archivo = raiz.join(std::ffi::OsStr::from_bytes(&ruta));
                use sustain_metadata::MetadataService;
                if let Ok(Some(bytes)) = servicio.read_artwork(&archivo)
                    && let Some(tipo) = tipo_imagen(&bytes)
                    && bytes.len() <= 3_000_000
                {
                    let id = format!("img/artistas/{}", mapa.len());
                    imagenes.insert(id.clone(), (tipo, bytes));
                    mapa.insert(
                        clave.clone(),
                        json!({"img": id, "licencia": "Carátula del álbum", "autor": "tu biblioteca", "pagina": "", "wiki": ""}),
                    );
                    break 'artista;
                }
            }
        }
    }
    Ok((Value::Object(mapa).to_string(), imagenes))
}

fn tipo_imagen(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"\x89PNG") {
        Some("image/png")
    } else {
        None
    }
}

/// `snorm` de la web: minúsculas, NFKD, sin marcas combinantes, `[^a-z0-9]+` → espacio.
fn clave_web(texto: &str) -> String {
    let limpio: String = texto
        .to_lowercase()
        .nfkd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect();
    limpio.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Respuesta a una ruta: (estado, tipo, cuerpo).
fn responder(ruta: &str, datos: &Contenido) -> (&'static str, String, Vec<u8>) {
    let limpia = ruta.split(['?', '#']).next().unwrap_or("");
    let limpia = limpia.trim_start_matches('/');
    let limpia = if limpia.is_empty() {
        "index.html"
    } else {
        limpia
    };
    match limpia {
        "data/escuchas.json" => (
            "200 OK",
            "application/json; charset=utf-8".into(),
            datos.escuchas.as_bytes().to_vec(),
        ),
        "data/artistas.json" => (
            "200 OK",
            "application/json; charset=utf-8".into(),
            datos.artistas.as_bytes().to_vec(),
        ),
        "ping" => ("204 No Content", "text/plain".into(), Vec::new()),
        _ if datos.imagenes.contains_key(limpia) => {
            let (tipo, bytes) = &datos.imagenes[limpia];
            ("200 OK", (*tipo).into(), bytes.clone())
        }
        _ => match RECURSOS.iter().find(|r| r.0 == limpia) {
            Some((_, tipo, cuerpo)) if limpia == "index.html" => {
                let texto = localizar(limpia, &String::from_utf8_lossy(cuerpo), datos.idioma)
                    .replace("</body>", &format!("{LATIDO_JS}</body>"));
                ("200 OK", (*tipo).into(), texto.into_bytes())
            }
            Some((_, tipo, cuerpo)) if tipo.starts_with("text/javascript") => {
                let texto = localizar(limpia, &String::from_utf8_lossy(cuerpo), datos.idioma);
                ("200 OK", (*tipo).into(), texto.into_bytes())
            }
            Some((_, tipo, cuerpo)) => ("200 OK", (*tipo).into(), cuerpo.to_vec()),
            None => (
                "404 Not Found",
                "text/plain".into(),
                b"no encontrado".to_vec(),
            ),
        },
    }
}

fn atender(mut flujo: TcpStream, datos: &Contenido) -> bool {
    let _ = flujo.set_read_timeout(Some(Duration::from_secs(5)));
    // Leer toda la cabecera antes de responder; cerrar con bytes sin leer provoca un RST.
    let mut leido = Vec::new();
    let mut buf = [0u8; 2048];
    while leido.len() < 16384 && !leido.windows(4).any(|w| w == b"\r\n\r\n") {
        match flujo.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => leido.extend_from_slice(&buf[..n]),
        }
    }
    let peticion = String::from_utf8_lossy(&leido);
    let mut partes = peticion.lines().next().unwrap_or("").split(' ');
    let (metodo, ruta) = (partes.next().unwrap_or(""), partes.next().unwrap_or("/"));
    if metodo != "GET" {
        let _ = flujo.write_all(
            b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        return false;
    }
    let (estado, tipo, cuerpo) = responder(ruta, datos);
    let cabecera = format!(
        "HTTP/1.1 {estado}\r\nContent-Type: {tipo}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        cuerpo.len()
    );
    let _ = flujo.write_all(cabecera.as_bytes());
    let _ = flujo.write_all(&cuerpo);
    ruta.starts_with("/ping")
}

/// Abre el puerto efímero en 127.0.0.1 y devuelve el oyente y la dirección.
pub fn abrir_oyente() -> std::io::Result<(TcpListener, SocketAddr)> {
    let oyente = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let direccion = oyente.local_addr()?;
    Ok((oyente, direccion))
}

/// Sirve hasta que la página deje de latir. Cada conexión va en su propio hilo: Chrome abre
/// conexiones de reserva que no mandan nada y no deben bloquear a las demás. Con `limite`
/// atiende solo esas peticiones (para pruebas).
pub fn servir(
    oyente: &TcpListener,
    datos: &Contenido,
    limite: Option<usize>,
) -> std::io::Result<()> {
    servir_con(oyente, datos, limite, true, &AtomicBool::new(false))
}

/// Como [`servir`]; sin `con_latido` no caduca (lo usa la ventana integrada, que lo apaga con
/// `parar`).
fn servir_con(
    oyente: &TcpListener,
    datos: &Contenido,
    limite: Option<usize>,
    con_latido: bool,
    parar: &AtomicBool,
) -> std::io::Result<()> {
    oyente.set_nonblocking(true)?;
    let inicio = Instant::now();
    let ultimo_latido: Mutex<Option<Instant>> = Mutex::new(None);
    let mut atendidas = 0usize;
    std::thread::scope(|alcance| {
        loop {
            match oyente.accept() {
                Ok((flujo, de)) => {
                    if !de.ip().is_loopback() {
                        continue;
                    }
                    let _ = flujo.set_nonblocking(false);
                    let latido = &ultimo_latido;
                    alcance.spawn(move || {
                        if atender(flujo, datos)
                            && let Ok(mut t) = latido.lock()
                        {
                            *t = Some(Instant::now());
                        }
                    });
                    atendidas += 1;
                    if limite.is_some_and(|l| atendidas >= l) {
                        return Ok(());
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(e) => return Err(e),
            }
            if parar.load(Ordering::Relaxed) {
                return Ok(());
            }
            let ultimo = ultimo_latido.lock().ok().and_then(|t| *t);
            let caducado = con_latido
                && match ultimo {
                    Some(t) => t.elapsed() > ESPERA_SIN_LATIDO,
                    None => inicio.elapsed() > ESPERA_PRIMER_LATIDO,
                };
            if caducado {
                return Ok(());
            }
        }
    })
}

/// Genera el JSON y las carátulas (lo que tarda ~2 s con decenas de miles de escuchas).
pub fn preparar_contenido(
    base: &Path,
    raiz: Option<&Path>,
    idioma: Idioma,
) -> Result<Contenido, String> {
    let mut datos = Contenido {
        idioma,
        escuchas: generar_texto(base)?,
        artistas: "{}".into(),
        imagenes: HashMap::new(),
    };
    match raiz {
        Some(raiz) => match portadas(base, raiz, 40) {
            Ok((artistas, imagenes)) => {
                eprintln!("Sustain Wrapped: {} carátulas de artistas", imagenes.len());
                datos.artistas = artistas;
                datos.imagenes = imagenes;
            }
            Err(error) => eprintln!("Sustain Wrapped: sin carátulas ({error})"),
        },
        None => eprintln!("Sustain Wrapped: sin carpeta de biblioteca, se usan emblemas"),
    }
    Ok(datos)
}

/// Servidor local para la vista integrada (WebView): vive hasta que se suelta.
pub struct ServidorWrapped {
    pub url: String,
    parar: Arc<AtomicBool>,
}

impl Drop for ServidorWrapped {
    fn drop(&mut self) {
        self.parar.store(true, Ordering::Relaxed);
    }
}

/// Prepara los datos (bloquea; llamar desde un hilo) y arranca el servidor en otro hilo.
pub fn iniciar_servidor(
    base: &Path,
    raiz: Option<&Path>,
    idioma: Idioma,
) -> Result<ServidorWrapped, String> {
    let datos = preparar_contenido(base, raiz, idioma)?;
    let (oyente, direccion) = abrir_oyente().map_err(|e| e.to_string())?;
    let parar = Arc::new(AtomicBool::new(false));
    let parar_hilo = Arc::clone(&parar);
    std::thread::spawn(move || {
        let _ = servir_con(&oyente, &datos, None, false, &parar_hilo);
    });
    Ok(ServidorWrapped {
        url: format!("http://{direccion}/"),
        parar,
    })
}

/// Punto de entrada de `sustain --wrapped`: genera, abre el navegador y sirve. `raiz` es la
/// carpeta de la biblioteca; con ella se usan las carátulas como imagen de cada artista.
pub fn ejecutar(base: &Path, raiz: Option<&Path>, idioma: Idioma) -> Result<(), String> {
    let datos = preparar_contenido(base, raiz, idioma)?;
    let (oyente, direccion) = abrir_oyente().map_err(|e| e.to_string())?;
    let url = format!("http://{direccion}/");
    eprintln!("Sustain Wrapped: {url} (se cierra solo al cerrar la pestaña)");
    let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
    servir(&oyente, &datos, None).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests;
