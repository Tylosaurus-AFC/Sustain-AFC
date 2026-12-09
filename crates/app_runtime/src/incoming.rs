// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Fase 7: carpeta de "Canciones nuevas".
//!
//! El usuario deja archivos en una carpeta configurable. Sustain los analiza
//! y propone, con vista previa y confirmación:
//! - **Nueva**: no está en la biblioteca → se copia a la biblioteca y se importa.
//! - **Mejor**: ya está, pero esta tiene mejor calidad → reemplaza el archivo
//!   de la biblioteca (conserva reproducciones, estrellas y listas).
//! - **Igual o peor**: ya está con igual o mejor calidad → se aparta.
//! - **Dañada**: no se puede leer → se aparta.
//!
//! Emparejamiento: artista + título normalizados y duración ±3 s (el álbum
//! no cuenta: la misma canción sale en sencillo, álbum y recopilación).
//! Calidad: sin pérdida > con pérdida; luego bits, frecuencia y tasa de bits.
//! Sustain300e: la vista previa conserva todos los originales en la entrada.

use std::path::{Path, PathBuf};
use std::time::Duration;

use sustain_domain::{Track, TrackId, TrackMetadata};
use sustain_metadata::MetadataService;

// Sustain300e: 6 s; lo bajado de YouTube suele durar unos segundos más (silencios).
const MAX_DURATION_DIFFERENCE: Duration = Duration::from_secs(6);
const AUDIO: [&str; 9] = [
    "mp3", "m4a", "mp4", "aac", "flac", "wav", "aif", "aiff", "ogg",
];
const LOSSLESS: [&str; 5] = ["flac", "wav", "aif", "aiff", "alac"];
/// Carpetas de la entrada que no se analizan (lo ya procesado).
pub const PROCESSED_DIR: &str = "_procesadas";
pub const DISCARDED_DIR: &str = "_descartadas";

/// Sustain300e: carpeta configurable; la instalación pública usa sus propios datos XDG.
pub fn incoming_dir() -> PathBuf {
    std::env::var_os("SUSTAIN300E_ENTRADA").map_or_else(
        || sustain_domain::identity::auxiliary_data_dir().join("incoming"),
        PathBuf::from,
    )
}

#[derive(Clone, Debug, PartialEq)]
pub enum IncomingVerdict {
    New,
    /// Mejor que la pista `TrackId` de la biblioteca.
    Better(TrackId),
    /// Igual o peor que la pista de la biblioteca.
    NotBetter(TrackId),
    Unreadable,
    /// Sustain300e: versión de video (intro, pausas o partes habladas): no
    /// entra a la biblioteca.
    VideoVersion,
    /// Sustain300e: la misma canción viene otra vez en la carpeta en mejor
    /// calidad (p. ej. el MP3 y luego el FLAC): entra solo la mejor.
    RepeatedInFolder,
}

#[derive(Clone, Debug)]
pub struct IncomingFile {
    pub path: PathBuf,
    pub metadata: Option<TrackMetadata>,
    pub verdict: IncomingVerdict,
    /// Sustain300e: el archivo no traía artista o título y se tomaron de su nombre ("Artista - Título.m4a");
    /// al importarla se guardan en la base (no se escribe el archivo).
    pub named_from_file: bool,
}

impl IncomingFile {
    /// "Artista — Título", o el nombre del archivo.
    pub fn label(&self) -> String {
        let name = || {
            self.path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        match &self.metadata {
            Some(metadata) => match (&metadata.artist, &metadata.title) {
                (Some(artist), Some(title)) => format!("{artist} \u{2014} {title}"),
                (None, Some(title)) => title.clone(),
                _ => name(),
            },
            None => name(),
        }
    }

    /// Formato y calidad, p. ej. "FLAC · 1411 kbps · 44.1 kHz / 16 bits".
    pub fn quality_label(&self) -> String {
        describe(&extension(&self.path), self.metadata.as_ref())
    }
}

/// Analiza la carpeta (recursivo, sin `_procesadas`/`_descartadas`).
pub fn analyze_incoming(
    dir: &Path,
    library: &[Track],
    library_root: Option<&Path>,
    metadata_service: &dyn MetadataService,
) -> Vec<IncomingFile> {
    analyze_incoming_with_exclusions(
        dir,
        library,
        library_root,
        metadata_service,
        &Default::default(),
    )
}

// Sustain300e: excluir antes del recorrido y de cualquier lectura de etiquetas.
pub fn analyze_incoming_with_exclusions(
    dir: &Path,
    library: &[Track],
    library_root: Option<&Path>,
    metadata_service: &dyn MetadataService,
    exclusions: &sustain_metadata::ImportExclusions,
) -> Vec<IncomingFile> {
    let mut files = Vec::new();
    collect(dir, &mut files, exclusions);
    files.sort();
    let mut found = files
        .into_iter()
        .map(|path| {
            let mut metadata = metadata_service
                .read_persisted_tags(&path)
                .ok()
                .map(|tags| tags.metadata)
                .filter(|metadata| metadata.duration.is_some());
            let mut named_from_file = metadata
                .as_mut()
                .is_some_and(|m| fill_from_file_name(&path, m));
            // Sustain300e: detectar videos antes de quitar sus marcas del título.
            let video = metadata
                .as_ref()
                .is_some_and(|m| is_video_version(&path, m));
            if let Some(metadata) = metadata.as_mut() {
                named_from_file |= clean_proposed_metadata(metadata);
            }
            let verdict = match &metadata {
                None => IncomingVerdict::Unreadable,
                Some(_) if video => IncomingVerdict::VideoVersion,
                Some(metadata) => classify(&path, metadata, library, library_root),
            };
            IncomingFile {
                path,
                metadata,
                verdict,
                named_from_file,
            }
        })
        .collect::<Vec<_>>();
    keep_best_of_repeated(&mut found);
    found
}

/// Sustain300e: entre las que entrarían (nuevas o que mejoran), si la misma
/// canción viene más de una vez en la carpeta, se queda la de mejor calidad.
fn keep_best_of_repeated(found: &mut [IncomingFile]) {
    let enters = |file: &IncomingFile| {
        matches!(
            file.verdict,
            IncomingVerdict::New | IncomingVerdict::Better(_)
        )
    };
    for i in 0..found.len() {
        if !enters(&found[i]) {
            continue;
        }
        for j in (i + 1)..found.len() {
            if !enters(&found[j]) || !enters(&found[i]) {
                continue;
            }
            let (Some(a), Some(b)) = (&found[i].metadata, &found[j].metadata) else {
                continue;
            };
            if !same_song(a, b) {
                continue;
            }
            let qa = quality(&extension(&found[i].path), a);
            let qb = quality(&extension(&found[j].path), b);
            if qb > qa {
                found[i].verdict = IncomingVerdict::RepeatedInFolder;
            } else {
                found[j].verdict = IncomingVerdict::RepeatedInFolder;
            }
        }
    }
}

/// Misma canción: comparten un artista, el título (con o sin lo que va antes
/// de " - ") y la duración (±6 s).
fn same_song(a: &TrackMetadata, b: &TrackMetadata) -> bool {
    let (Some(artist_a), Some(title_a), Some(dur_a)) = (&a.artist, &a.title, a.duration) else {
        return false;
    };
    let (Some(artist_b), Some(title_b), Some(dur_b)) = (&b.artist, &b.title, b.duration) else {
        return false;
    };
    let titles_a = title_variants(title_a);
    !artist_set(artist_a).is_disjoint(&artist_set(artist_b))
        && title_variants(title_b).iter().any(|t| titles_a.contains(t))
        && dur_a.abs_diff(dur_b) <= MAX_DURATION_DIFFERENCE
}

/// Sustain300e: si faltan artista o título, los toma del nombre del archivo ("Artista - Título"). `true` si
/// completó algo.
pub fn fill_from_file_name(path: &Path, metadata: &mut TrackMetadata) -> bool {
    let blank = |v: &Option<String>| v.as_deref().is_none_or(|s| s.trim().is_empty());
    if !blank(&metadata.artist) && !blank(&metadata.title) {
        return false;
    }
    let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().into_owned()) else {
        return false;
    };
    let (artist, title) = match stem.split_once(" - ") {
        Some((artist, title)) => (Some(artist.trim().to_owned()), title.trim().to_owned()),
        None => (None, stem.trim().to_owned()),
    };
    let mut changed = false;
    if blank(&metadata.title) && !title.is_empty() {
        metadata.title = Some(title);
        changed = true;
    }
    if blank(&metadata.artist)
        && let Some(artist) = artist.filter(|a| !a.is_empty())
    {
        metadata.artist = Some(artist);
        changed = true;
    }
    changed
}

/// Sustain300e: limpieza equivalente al ayudante de títulos de YouTube.
pub fn clean_proposed_metadata(metadata: &mut TrackMetadata) -> bool {
    use std::sync::LazyLock;
    static MARKS: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
        r"(?i)\s*[\(\[]\s*(?:official\s*(?:music\s*)?(?:video|audio|lyric\s*video|visualizer)|v[i\x{ed}]deo\s*oficial|audio\s*oficial|lyric\s*video|video\s*lyric|v[i\x{ed}]deo\s*letra|letra|lyrics?|audio|visualizer|hd|4k|video\s*musical|videoclip|clip\s*oficial)\s*[\)\]]"
    ).expect("expresión de marcas válida")
    });
    static END: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)\s*(?:\|[^|]*|\bLETRA\b|\(\s*\)|[\x{1F300}-\x{1FAFF}\x{2600}-\x{27BF}]+)\s*$",
        )
        .expect("expresión de finales válida")
    });
    static CHANNEL: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)(?:\bmusic$|records$|canal$|\btv$|official|oficial|topic$)")
            .expect("expresión de canal válida")
    });
    let original = (metadata.artist.clone(), metadata.title.clone());
    if let Some(title) = &metadata.title {
        let mut cleaned = MARKS.replace_all(title, "").into_owned();
        loop {
            let next = END.replace(&cleaned, "").trim().to_owned();
            if next == cleaned {
                break;
            }
            cleaned = next;
        }
        cleaned = cleaned
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .trim_matches([' ', '-'])
            .to_owned();
        if metadata
            .artist
            .as_deref()
            .is_some_and(|a| CHANNEL.is_match(a.trim()))
            && let Some((a, b)) = cleaned.split_once(" - ")
        {
            let upper =
                |t: &str| t.chars().any(char::is_uppercase) && !t.chars().any(char::is_lowercase);
            let (artist, title) = if upper(b) && !upper(a) {
                (b, a)
            } else {
                (a, b)
            };
            metadata.artist = Some(artist.trim().to_owned());
            cleaned = title.trim().to_owned();
        }
        if !cleaned.is_empty() {
            metadata.title = Some(cleaned);
        }
    }
    original != (metadata.artist.clone(), metadata.title.clone())
}

/// Sustain300e: carpeta de la biblioteca respaldada, configurable por el lanzador.
pub fn backup_library_dir() -> PathBuf {
    std::env::var_os("SUSTAIN300E_RESPALDO")
        .map_or_else(
            || sustain_domain::identity::auxiliary_data_dir().join("backups"),
            PathBuf::from,
        )
        .join("biblioteca")
}

fn same_bytes(a: &Path, b: &Path) -> std::io::Result<bool> {
    use std::io::Read;
    let len = std::fs::metadata(a)?.len();
    if len == 0 || len != std::fs::metadata(b)?.len() {
        return Ok(false);
    }
    let mut a = std::io::BufReader::new(std::fs::File::open(a)?);
    let mut b = std::io::BufReader::new(std::fs::File::open(b)?);
    let mut left = vec![0; 65536];
    let mut right = vec![0; 65536];
    loop {
        let n = a.read(&mut left)?;
        if n == 0 {
            return Ok(true);
        }
        b.read_exact(&mut right[..n])?;
        if left[..n] != right[..n] {
            return Ok(false);
        }
    }
}

/// Sustain300e: lo que ya está en la biblioteca en igual o mejor calidad se
/// quita de la carpeta de entrada. Solo se borra si el archivo de la biblioteca existe y hay una
/// copia idéntica en el respaldo del disco de red; si falta, se deja y se reintenta en la
/// siguiente revisión. Devuelve las rutas borradas.
pub fn remove_duplicates_already_backed_up(
    found: &[IncomingFile],
    library: &[Track],
    library_root: Option<&Path>,
    backup_root: &Path,
) -> Vec<PathBuf> {
    let Some(root) = library_root else {
        return Vec::new();
    };
    // Sustain300e: comparar rutas canónicas evita borrar a través de un alias o enlace
    // que apunte a la biblioteca o al respaldo. Un error siempre conserva la entrada.
    let (Ok(root), Ok(backup_root)) = (root.canonicalize(), backup_root.canonicalize()) else {
        return Vec::new();
    };
    let mut removed = Vec::new();
    for file in found {
        let IncomingVerdict::NotBetter(id) = &file.verdict else {
            continue;
        };
        let Some(track) = library.iter().find(|track| track.id == *id) else {
            continue;
        };
        let relative = track.location.relative_path.as_path();
        let in_library = root.join(relative);
        let in_backup = backup_root.join(relative);
        let Ok(candidate) = file.path.canonicalize() else {
            continue;
        };
        if candidate.starts_with(&root)
            || candidate.starts_with(&backup_root)
            || !in_library
                .canonicalize()
                .is_ok_and(|path| path.starts_with(&root))
            || !in_backup
                .canonicalize()
                .is_ok_and(|path| path.starts_with(&backup_root))
            || !in_library.is_file()
            || !same_bytes(&in_library, &in_backup).unwrap_or(false)
        {
            continue;
        }
        if std::fs::remove_file(&file.path).is_ok() {
            removed.push(file.path.clone());
        }
    }
    removed
}

/// Sustain300e: copia exclusiva, verifica bytes completos y conserva la entrada.
pub fn copy_incoming(source: &Path, target: &Path) -> std::io::Result<()> {
    use std::io::{Read, Write};
    let mut input = std::fs::File::open(source)?;
    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)?;
    let result = (|| {
        std::io::copy(&mut input, &mut output)?;
        output.flush()?;
        output.sync_all()?;
        let mut original = std::io::BufReader::new(std::fs::File::open(source)?);
        let mut copied = std::io::BufReader::new(std::fs::File::open(target)?);
        let mut a = vec![0; 65536];
        let mut b = vec![0; 65536];
        loop {
            let n = original.read(&mut a)?;
            if n == 0 {
                if copied.read(&mut b[..1])? != 0 {
                    return Err(std::io::Error::other("copia distinta"));
                }
                break;
            }
            copied.read_exact(&mut b[..n])?;
            if a[..n] != b[..n] {
                return Err(std::io::Error::other("copia distinta"));
            }
        }
        Ok(())
    })();
    if result.is_err() {
        drop(output);
        let _ = std::fs::remove_file(target);
    }
    result
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>, exclusions: &sustain_metadata::ImportExclusions) {
    if exclusions.excludes(dir) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if exclusions.excludes(&path) {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || name == PROCESSED_DIR || name == DISCARDED_DIR {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            collect(&path, out, exclusions);
        } else if kind.is_file() && AUDIO.contains(&extension(&path).as_str()) {
            out.push(path);
        }
    }
}

fn classify(
    path: &Path,
    metadata: &TrackMetadata,
    library: &[Track],
    library_root: Option<&Path>,
) -> IncomingVerdict {
    let (Some(artist), Some(title), Some(duration)) =
        (&metadata.artist, &metadata.title, metadata.duration)
    else {
        return IncomingVerdict::New;
    };
    // Sustain300e: lo bajado de YouTube trae "Artista, Invitado" donde la
    // biblioteca dice "Artista", o títulos como "Artista - Canción (Video
    // Oficial)": basta con que coincida uno de los artistas y el título (con o
    // sin lo que va antes de " - ").
    let artists = artist_set(artist);
    let titles = title_variants(title);
    let candidate = library
        .iter()
        .filter(|track| {
            let artist_ok =
                [&track.metadata.artist, &track.metadata.album_artist]
                    .into_iter()
                    .flatten()
                    .any(|a| !artist_set(a).is_disjoint(&artists))
                    || track.metadata.title.as_deref().is_some_and(|t| {
                        // "Artista - Artista Ft Invitado - Canción":
                        // el artista de la biblioteca aparece dentro del título bajado.
                        let whole = normalize(title);
                        track.metadata.artist.as_deref().is_some_and(|a| {
                            artist_set(a).iter().any(|x| whole.contains(x.as_str()))
                        }) && titles.contains(&normalize(t))
                    });
            artist_ok
                && track
                    .metadata
                    .title
                    .as_deref()
                    .is_some_and(|t| titles.contains(&normalize(t)))
                && track
                    .metadata
                    .duration
                    .is_some_and(|d| d.abs_diff(duration) <= MAX_DURATION_DIFFERENCE)
        })
        // Si hay varias copias, se compara con la mejor.
        .max_by_key(|track| quality(&track_extension(track, library_root), &track.metadata));
    match candidate {
        None => IncomingVerdict::New,
        Some(track) => {
            let mine = quality(&track_extension(track, library_root), &track.metadata);
            let mut theirs = quality(&extension(path), metadata);
            // Un FLAC/ALAC hecho a partir de un MP3 no es mejor que el MP3:
            // sin contenido por encima de ~17 kHz se trata como con pérdida.
            if theirs.0 && lossless_looks_transcoded(path) == Some(true) {
                theirs.0 = false;
                theirs.3 = theirs.3.min(320);
            }
            if theirs > mine {
                IncomingVerdict::Better(track.id)
            } else {
                IncomingVerdict::NotBetter(track.id)
            }
        }
    }
}

fn track_extension(track: &Track, _library_root: Option<&Path>) -> String {
    extension(track.location.relative_path.as_path())
}

/// Orden de calidad: (sin pérdida, bits, frecuencia, tasa de bits, AAC sobre MP3).
fn quality(extension: &str, metadata: &TrackMetadata) -> (bool, u8, u32, u32, bool) {
    let kbps = metadata.bitrate_kbps.unwrap_or(0);
    let lossless = LOSSLESS.contains(&extension)
        || (extension == "m4a" && kbps > 500)
        || metadata.bit_depth.is_some_and(|bits| bits > 16);
    let bits = if lossless {
        metadata.bit_depth.unwrap_or(16)
    } else {
        0
    };
    let rate = if lossless {
        metadata.sample_rate_hz.unwrap_or(44_100)
    } else {
        0
    };
    (lossless, bits, rate, kbps, extension == "m4a")
}

fn normalize(text: &str) -> String {
    let lower = text.to_lowercase();
    // Sin lo que va entre paréntesis o corchetes ("(Remastered)", "[Live]")
    // ni "feat." al final: así se reconoce la misma canción con otro título.
    let mut out = String::new();
    let mut depth = 0u32;
    for ch in lower.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    let out = out
        .split(" feat.")
        .next()
        .unwrap_or("")
        .split(" ft.")
        .next()
        .unwrap_or("");
    out.chars()
        .filter(|ch| ch.is_alphanumeric())
        .map(fold_accent)
        .collect()
}

/// Sustain300e: lo bajado de un video (título o nombre de archivo con
/// "video oficial", "official video", "videoclip"…) trae intro, pausas o
/// partes habladas: se ofrece por separado en la vista previa.
fn is_video_version(path: &Path, metadata: &TrackMetadata) -> bool {
    const MARKS: [&str; 7] = [
        "video oficial",
        "official video",
        "official music video",
        "videoclip",
        "video clip",
        "(video)",
        "[video]",
    ];
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let title = metadata.title.as_deref().unwrap_or("").to_lowercase();
    MARKS
        .iter()
        .any(|mark| name.contains(mark) || title.contains(mark))
}

/// Sustain300e: si un archivo sin pérdida parece venir de uno con pérdida.
///
/// Se mide con ffmpeg la energía del primer minuto en bandas de 1 kHz entre
/// 14.5 y 21.5 kHz. Un MP3/AAC tiene un "corte en seco": la energía cae
/// ≥ 18 dB de una banda a la siguiente en algún punto hasta 20.5 kHz. Un
/// original sin pérdida baja poco a poco (solo cae cerca de 21.5 kHz, el
/// límite del CD). Calibrado el 26 nov con ALAC reales de la biblioteca y
/// FLAC hechos de MP3 de 128–320 kbps. `None` si no se pudo medir.
pub fn lossless_looks_transcoded(path: &Path) -> Option<bool> {
    let mut previous: Option<f64> = None;
    for centre in [14_500, 15_500, 16_500, 17_500, 18_500, 19_500, 20_500] {
        let level = band_rms_db(path, centre)?;
        if let Some(before) = previous
            && before - level >= CUTOFF_DROP_DB
        {
            return Some(true);
        }
        previous = Some(level);
    }
    Some(false)
}

/// Caída entre bandas vecinas que delata el corte de un códec con pérdida.
const CUTOFF_DROP_DB: f64 = 18.0;

fn band_rms_db(path: &Path, centre: u32) -> Option<f64> {
    let filter = format!(
        "bandpass=f={centre}:width_type=h:w=900,bandpass=f={centre}:width_type=h:w=900,         astats=measure_perchannel=none"
    );
    let output = std::process::Command::new("ffmpeg")
        .args(["-nostdin", "-v", "info", "-t", "60", "-i"])
        .arg(path)
        .args(["-map", "0:a", "-af", &filter, "-f", "null", "-"])
        .output()
        .ok()?;
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .rev()
        .filter_map(|line| line.split("RMS level dB:").nth(1))
        .find_map(|value| value.trim().parse::<f64>().ok())
}

/// Los artistas de "A, B & C feat. D" (o "A/B", "A y B", "A x B"), normalizados.
fn artist_set(text: &str) -> std::collections::HashSet<String> {
    let lower = text.to_lowercase();
    let mut parts = vec![lower];
    for sep in [
        ",", "&", "/", " y ", " x ", " feat.", " feat ", " ft.", " ft ", " and ",
    ] {
        parts = parts
            .iter()
            .flat_map(|part| part.split(sep).map(str::to_owned).collect::<Vec<_>>())
            .collect();
    }
    parts
        .iter()
        .map(|part| artist_alias(normalize(part)))
        .filter(|part| !part.is_empty())
        .collect()
}

/// Sustain300e: equivalencias de artistas opcionales, JSON del lanzador privado.
/// Solo cambia el nombre normalizado completo, nunca una coincidencia parcial.
fn artist_alias(normalized: String) -> String {
    use std::{collections::HashMap, sync::LazyLock};
    static ALIASES: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
        std::env::var("SUSTAIN_ARTIST_ALIASES")
            .ok()
            .and_then(|text| serde_json::from_str::<HashMap<String, String>>(&text).ok())
            .unwrap_or_default()
            .into_iter()
            .map(|(alias, canonical)| (normalize(&alias), normalize(&canonical)))
            .filter(|(alias, canonical)| !alias.is_empty() && !canonical.is_empty())
            .collect()
    });
    resolve_artist_alias(normalized, &ALIASES)
}

fn resolve_artist_alias(
    normalized: String,
    aliases: &std::collections::HashMap<String, String>,
) -> String {
    aliases.get(&normalized).cloned().unwrap_or(normalized)
}

/// El título normalizado y, si trae " - ", también lo que va después del
/// último guion ("Artista - Canción (Video Oficial)").
fn title_variants(title: &str) -> Vec<String> {
    let mut out = vec![normalize(title)];
    if let Some((_, rest)) = title.rsplit_once(" - ") {
        out.push(normalize(rest));
    }
    out.retain(|t| !t.is_empty());
    out
}

fn fold_accent(ch: char) -> char {
    match ch {
        'á' | 'à' | 'ä' | 'â' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        other => other,
    }
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

fn describe(extension: &str, metadata: Option<&TrackMetadata>) -> String {
    let mut parts = vec![extension.to_ascii_uppercase()];
    if let Some(metadata) = metadata {
        if let Some(kbps) = metadata.bitrate_kbps {
            parts.push(format!("{kbps} kbps"));
        }
        if let Some(hz) = metadata.sample_rate_hz {
            let mut rate = format!("{:.1} kHz", f64::from(hz) / 1000.0);
            if let Some(bits) = metadata.bit_depth {
                rate.push_str(&format!(" / {bits} bits"));
            }
            parts.push(rate);
        }
    }
    parts.join(" \u{b7} ")
}

/// Dónde va una canción nueva dentro de la biblioteca:
/// `Canciones nuevas/<Artista>/<Álbum>/<archivo>`, sin pisar nada.
pub fn new_track_destination(library_root: &Path, file: &IncomingFile) -> PathBuf {
    let clean = |text: Option<&String>, fallback: &str| {
        let text: String = text
            .map(String::as_str)
            .unwrap_or(fallback)
            .chars()
            .map(|ch| {
                if "/\\:*?\"<>|".contains(ch) || ch.is_control() {
                    '_'
                } else {
                    ch
                }
            })
            .collect();
        let text = text.trim().trim_end_matches('.').to_owned();
        if text.is_empty() {
            fallback.to_owned()
        } else {
            text
        }
    };
    let metadata = file.metadata.as_ref();
    let artist = clean(
        metadata.and_then(|m| m.album_artist.as_ref().or(m.artist.as_ref())),
        "Artista desconocido",
    );
    let album = clean(metadata.and_then(|m| m.album.as_ref()), "Álbum desconocido");
    let folder = library_root
        .join("Canciones nuevas")
        .join(artist)
        .join(album);
    let name = file.path.file_name().map(PathBuf::from).unwrap_or_default();
    let mut candidate = folder.join(&name);
    let stem = name
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = extension(&name);
    let mut n = 2;
    while candidate.exists() {
        candidate = folder.join(format!("{stem} {n}.{ext}"));
        n += 1;
    }
    candidate
}

/// Mueve un archivo de la entrada a `_procesadas/<fecha>/` o
/// `_descartadas/<fecha>/` (conservando su subcarpeta), sin pisar nada.
pub fn set_aside(dir: &Path, file: &Path, discarded: bool, date: &str) -> std::io::Result<PathBuf> {
    let relative = file.strip_prefix(dir).unwrap_or(file);
    let base = dir
        .join(if discarded {
            DISCARDED_DIR
        } else {
            PROCESSED_DIR
        })
        .join(date);
    let mut target = base.join(relative);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut n = 2;
    while target.exists() {
        let stem = relative
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        target = base
            .join(relative)
            .with_file_name(format!("{stem} {n}.{}", extension(relative)));
        n += 1;
    }
    std::fs::rename(file, &target).or_else(|_| {
        // Otro sistema de archivos: copiar y luego quitar el original.
        std::fs::copy(file, &target)?;
        std::fs::remove_file(file)
    })?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;
    use sustain_domain::{PlayStatistics, Rating, TrackLocation, TrackRelativePath};

    fn meta(artist: &str, title: &str, secs: u64, kbps: u32) -> TrackMetadata {
        TrackMetadata {
            artist: Some(artist.to_owned()),
            title: Some(title.to_owned()),
            duration: Some(Duration::from_secs(secs)),
            bitrate_kbps: Some(kbps),
            ..TrackMetadata::default()
        }
    }

    fn track(id: i64, file: &str, metadata: TrackMetadata) -> Track {
        Track {
            id: TrackId::new(id).expect("id"),
            location: TrackLocation::available(TrackRelativePath::new(file).expect("ruta")),
            metadata,
            rating: Rating::unrated(),
            statistics: PlayStatistics::default(),
            file_size_bytes: Some(1),
            has_embedded_artwork: Some(false),
            checked: true,
            file_modified_at: Some(SystemTime::UNIX_EPOCH),
        }
    }

    #[test]
    fn propuesta_limpia_canal_y_marcas() {
        let mut metadata = meta(
            "Canal Official",
            "Artist - Song (Audio) | Estreno 2024",
            180,
            128,
        );
        assert!(clean_proposed_metadata(&mut metadata));
        assert_eq!(metadata.artist.as_deref(), Some("Artist"));
        assert_eq!(metadata.title.as_deref(), Some("Song"));
        assert!(!clean_proposed_metadata(&mut metadata));
    }

    fn nueva_entrada(dir: &Path, name: &str, verdict: IncomingVerdict) -> IncomingFile {
        let path = dir.join(name);
        std::fs::write(&path, b"descarga de menor calidad").expect("datos de prueba");
        IncomingFile {
            path,
            metadata: None,
            verdict,
            named_from_file: false,
        }
    }

    #[test]
    fn solo_borra_de_la_entrada_lo_que_tiene_copia_en_el_respaldo() {
        let base = tempfile::tempdir().expect("datos de prueba");
        let (entrada, biblioteca, respaldo) = (
            base.path().join("entrada"),
            base.path().join("biblioteca"),
            base.path().join("respaldo"),
        );
        for dir in [&entrada, &biblioteca, &respaldo] {
            std::fs::create_dir_all(dir).expect("datos de prueba");
        }
        let library = vec![
            track(1, "a.flac", meta("A", "Uno", 200, 900)),
            track(2, "b.flac", meta("B", "Dos", 200, 900)),
            track(3, "c.flac", meta("C", "Tres", 200, 900)),
        ];
        for name in ["a.flac", "b.flac", "c.flac"] {
            std::fs::write(biblioteca.join(name), b"buena calidad").expect("datos de prueba");
        }
        std::fs::write(respaldo.join("a.flac"), b"buena calidad").expect("datos de prueba");
        std::fs::write(respaldo.join("c.flac"), b"otra cosa").expect("datos de prueba");
        let id = |n| IncomingVerdict::NotBetter(TrackId::new(n).expect("id"));
        let found = vec![
            nueva_entrada(&entrada, "uno.m4a", id(1)),
            nueva_entrada(&entrada, "dos.m4a", id(2)),
            nueva_entrada(&entrada, "tres.m4a", id(3)),
            nueva_entrada(&entrada, "nueva.m4a", IncomingVerdict::New),
        ];
        let borrados =
            remove_duplicates_already_backed_up(&found, &library, Some(&biblioteca), &respaldo);
        assert_eq!(borrados, vec![entrada.join("uno.m4a")]);
        assert!(!entrada.join("uno.m4a").exists());
        // Sin copia en el respaldo, con copia distinta, o no repetida: se quedan.
        assert!(entrada.join("dos.m4a").exists());
        assert!(entrada.join("tres.m4a").exists());
        assert!(entrada.join("nueva.m4a").exists());
        // Sustain300e: un audio truncado a cero bytes nunca justifica borrar una descarga.
        std::fs::write(biblioteca.join("b.flac"), b"").expect("truncado");
        std::fs::write(respaldo.join("b.flac"), b"").expect("truncado");
        assert!(
            remove_duplicates_already_backed_up(&found, &library, Some(&biblioteca), &respaldo)
                .is_empty()
        );
        assert!(entrada.join("dos.m4a").exists());
        // La biblioteca y el respaldo no se tocan.
        assert!(biblioteca.join("a.flac").exists() && respaldo.join("a.flac").exists());
        assert!(remove_duplicates_already_backed_up(&found, &library, None, &respaldo).is_empty());
    }

    #[test]
    fn conserva_entrada_si_desaparece_el_archivo_de_biblioteca_despues_de_la_vista_previa() {
        let base = tempfile::tempdir().expect("datos de prueba");
        let root = base.path().join("library");
        let backup = base.path().join("backup");
        let incoming = base.path().join("incoming");
        for dir in [&root, &backup, &incoming] {
            std::fs::create_dir(dir).expect("mkdir");
        }
        let library = vec![track(1, "song.flac", meta("Artist", "Song", 200, 900))];
        std::fs::write(backup.join("song.flac"), b"backup").expect("fixture");
        let file = nueva_entrada(
            &incoming,
            "song.mp3",
            IncomingVerdict::NotBetter(library[0].id),
        );
        assert!(
            remove_duplicates_already_backed_up(
                std::slice::from_ref(&file),
                &library,
                Some(&root),
                &backup
            )
            .is_empty()
        );
        assert!(file.path.is_file());
    }

    #[test]
    #[cfg(unix)]
    fn no_borra_la_biblioteca_mediante_un_enlace_en_la_entrada() {
        let base = tempfile::tempdir().expect("datos de prueba");
        let root = base.path().join("library");
        let backup = base.path().join("backup");
        let incoming = base.path().join("incoming");
        for dir in [&root, &backup, &incoming] {
            std::fs::create_dir(dir).expect("mkdir");
        }
        let library = vec![track(1, "song.flac", meta("Artist", "Song", 200, 900))];
        std::fs::write(root.join("song.flac"), b"original").expect("fixture");
        std::fs::write(backup.join("song.flac"), b"original").expect("fixture");
        std::os::unix::fs::symlink(&root, incoming.join("alias")).expect("link");
        let file = IncomingFile {
            path: incoming.join("alias/song.flac"),
            metadata: None,
            verdict: IncomingVerdict::NotBetter(library[0].id),
            named_from_file: false,
        };
        assert!(
            remove_duplicates_already_backed_up(&[file], &library, Some(&root), &backup).is_empty()
        );
        assert_eq!(
            std::fs::read(root.join("song.flac")).expect("original"),
            b"original"
        );
    }

    #[test]
    fn copia_conserva_original_y_no_sobrescribe() {
        let dir = tempfile::tempdir().expect("datos de prueba");
        let source = dir.path().join("source.mp3");
        let target = dir.path().join("target.mp3");
        let bytes = vec![42; 150_000];
        std::fs::write(&source, &bytes).expect("datos de prueba");
        copy_incoming(&source, &target).expect("datos de prueba");
        assert_eq!(std::fs::read(&source).expect("datos de prueba"), bytes);
        assert_eq!(std::fs::read(&target).expect("datos de prueba"), bytes);
        std::fs::write(&source, b"different").expect("datos de prueba");
        assert!(copy_incoming(&source, &target).is_err());
        assert_eq!(std::fs::read(&target).expect("datos de prueba"), bytes);
        assert_eq!(
            std::fs::read(&source).expect("datos de prueba"),
            b"different"
        );
    }

    #[test]
    fn un_flac_mejora_al_mp3_de_128() {
        let library = vec![track(
            1,
            "a.mp3",
            meta("Artista Sintético", "Canción de Prueba", 210, 128),
        )];
        let nuevo = meta(
            "Artista Sintético",
            "Cancion de Prueba (Remastered)",
            211,
            1411,
        );
        assert_eq!(
            classify(Path::new("x.flac"), &nuevo, &library, None),
            IncomingVerdict::Better(TrackId::new(1).unwrap_or_else(|| unreachable!()))
        );
    }

    #[test]
    fn un_mp3_no_mejora_a_un_alac() {
        let library = vec![track(1, "a.m4a", meta("Artista Á", "Título", 300, 900))];
        let nuevo = meta("Artista A", "Título", 301, 320);
        assert!(matches!(
            classify(Path::new("x.mp3"), &nuevo, &library, None),
            IncomingVerdict::NotBetter(_)
        ));
    }

    #[test]
    fn reconoce_lo_bajado_de_youtube_con_varios_artistas() {
        let library = vec![track(
            1,
            "a.m4a",
            meta("Grupo Ficticio", "Pieza de Ejemplo", 169, 1058),
        )];
        let incoming = meta(
            "Grupo Ficticio, Invitado Uno, Invitado Dos",
            "Pieza de Ejemplo",
            169,
            135,
        );
        assert_eq!(
            classify(Path::new("x.m4a"), &incoming, &library, None),
            IncomingVerdict::NotBetter(TrackId::new(1).expect("id"))
        );
        let video = meta(
            "Grupo Imaginario",
            "Grupo Imaginario Ft Banda Ficticia - Pieza Dos (Video Oficial)",
            200,
            130,
        );
        let library = vec![track(
            2,
            "b.m4a",
            meta("Banda Ficticia & Grupo Imaginario", "Pieza Dos", 201, 968),
        )];
        assert_eq!(
            classify(Path::new("y.m4a"), &video, &library, None),
            IncomingVerdict::NotBetter(TrackId::new(2).expect("id"))
        );
    }

    #[test]
    fn la_repetida_en_la_carpeta_entra_una_vez() {
        let mut found = vec![
            IncomingFile {
                path: PathBuf::from("Ensamble de Prueba - Tema Tres.mp3"),
                metadata: Some(meta("Ensamble de Prueba", "Tema Tres", 299, 195)),
                verdict: IncomingVerdict::New,
                named_from_file: false,
            },
            IncomingFile {
                path: PathBuf::from("Ensamble de prueba, Invitado Tres - Tema Tres.flac"),
                metadata: Some(meta(
                    "Ensamble de prueba, Invitado Tres",
                    "Tema Tres",
                    297,
                    841,
                )),
                verdict: IncomingVerdict::New,
                named_from_file: false,
            },
        ];
        keep_best_of_repeated(&mut found);
        assert_eq!(found[0].verdict, IncomingVerdict::RepeatedInFolder);
        assert_eq!(found[1].verdict, IncomingVerdict::New);
    }

    #[test]
    fn alias_configurado_solo_cambia_el_nombre_completo() {
        let aliases =
            std::collections::HashMap::from([("grupoalterno".into(), "grupoficticio".into())]);
        assert_eq!(
            resolve_artist_alias(normalize("Grupo Alterno"), &aliases),
            "grupoficticio"
        );
        assert_eq!(
            resolve_artist_alias(normalize("Grupo Alterno Dos"), &aliases),
            "grupoalternodos"
        );
        assert_eq!(
            resolve_artist_alias(normalize("Grupo Alterno"), &Default::default()),
            "grupoalterno"
        );
    }

    #[test]
    fn las_versiones_de_video_no_entran() {
        let video = meta(
            "Grupo Imaginario",
            "Grupo Imaginario Ft Banda Ficticia - Pieza Dos (Video Oficial)",
            289,
            130,
        );
        assert!(is_video_version(Path::new("x.m4a"), &video));
        let normal = meta("Grupo Imaginario", "Pieza Dos", 231, 130);
        assert!(!is_video_version(
            Path::new("Grupo Imaginario - Pieza Dos.m4a"),
            &normal
        ));
        assert!(is_video_version(
            Path::new("A - B (Official Video).m4a"),
            &normal
        ));
    }

    #[test]
    fn otra_duracion_es_otra_cancion() {
        let library = vec![track(1, "a.mp3", meta("Artista Á", "Título", 300, 128))];
        let en_vivo = meta("Artista Á", "Título", 340, 320);
        assert_eq!(
            classify(Path::new("x.mp3"), &en_vivo, &library, None),
            IncomingVerdict::New
        );
    }

    #[test]
    fn apartar_no_pisa_y_conserva_la_subcarpeta() {
        let dir = tempfile::tempdir().expect("tmp");
        std::fs::create_dir_all(dir.path().join("disco")).expect("sub");
        let a = dir.path().join("disco/c.mp3");
        std::fs::write(&a, b"1").expect("a");
        let movido = set_aside(dir.path(), &a, false, "2026-11-26").expect("mueve");
        assert_eq!(
            movido,
            dir.path().join("_procesadas/2026-11-26/disco/c.mp3")
        );
        std::fs::write(&a, b"2").expect("otra vez");
        let segundo = set_aside(dir.path(), &a, false, "2026-11-26").expect("mueve");
        assert_eq!(
            segundo,
            dir.path().join("_procesadas/2026-11-26/disco/c 2.mp3")
        );
        assert!(!a.exists());
    }
}

#[cfg(test)]
mod nombre_de_archivo {
    use super::*;

    #[test]
    fn toma_artista_y_titulo_del_nombre_si_faltan() {
        let mut m = TrackMetadata {
            duration: Some(std::time::Duration::from_secs(200)),
            ..TrackMetadata::default()
        };
        assert!(fill_from_file_name(
            Path::new("/x/Artista Ficticia - Tema de Ejemplo.m4a"),
            &mut m
        ));
        assert_eq!(m.artist.as_deref(), Some("Artista Ficticia"));
        assert_eq!(m.title.as_deref(), Some("Tema de Ejemplo"));
        let mut con_tags = TrackMetadata {
            artist: Some("A".into()),
            title: Some("T".into()),
            ..TrackMetadata::default()
        };
        assert!(!fill_from_file_name(
            Path::new("/x/Otro - Nombre.mp3"),
            &mut con_tags
        ));
        assert_eq!(con_tags.title.as_deref(), Some("T"));
    }
}
