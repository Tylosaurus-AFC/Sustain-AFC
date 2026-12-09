// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Sustain300e: conversión al sincronizar un iPod:
//! lo que el iPod no reproduce (FLAC, OGG/Opus, más de 48 kHz…) se convierte
//! con `ffmpeg` a **ALAC** si la fuente es sin pérdida, o a **AAC 256k** si ya
//! es con pérdida. MP3, AAC y ALAC de hasta 48 kHz van tal cual.
//!
//! Los originales nunca se tocan: la conversión va a una caché
//! (`$XDG_CACHE_HOME/sustain300e/ipod`, o `SUSTAIN300E_CACHE_IPOD`) cuyo
//! nombre sale de la ruta, el tamaño y la fecha del original, así que una
//! pista que no cambió no se vuelve a convertir. La caché tiene tope
//! (`SUSTAIN300E_CACHE_IPOD_GB`, 20 GB por omisión): se borran primero las
//! conversiones más viejas.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

use sha2::{Digest, Sha256};
use sustain_device_sync::SyncInputTrack;

use crate::ipod_audio_engine::{
    AacEncodeRequest, AudioConversionReport, AudioEngineConfig, TrackConversionRecord,
    append_strip_gain_metadata_args, compute_linear_gain, measure_loudness_and_peak,
    probe_audio_file, run_command_cancellable, select_aac_encoder, verify_converted_copy,
};

// Sustain300e: contador local al hilo para comprobar que la vista previa no codifica.
#[cfg(test)]
thread_local! { static FFMPEG_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

pub(crate) fn ffmpeg_cmd() -> Command {
    #[cfg(test)]
    FFMPEG_CALLS.with(|calls| calls.set(calls.get() + 1));
    Command::new("ffmpeg")
}

fn ffmpeg() -> Command {
    ffmpeg_cmd()
}

#[cfg(test)]
pub(crate) fn ffmpeg_calls() -> usize {
    FFMPEG_CALLS.with(|calls| calls.get())
}

// Sustain300e: cada sincronización mantiene sus archivos fijados hasta terminar.
// El registro compartido también protege sincronizaciones concurrentes.
static PINNED: std::sync::Mutex<
    Vec<std::sync::Arc<std::sync::Mutex<std::collections::HashSet<PathBuf>>>>,
> = std::sync::Mutex::new(Vec::new());

pub(crate) struct CacheSession {
    paths: std::sync::Arc<std::sync::Mutex<std::collections::HashSet<PathBuf>>>,
}

impl CacheSession {
    pub(crate) fn new() -> Self {
        let paths = std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashSet::new()));
        PINNED
            .lock()
            .expect("registro de caché")
            .push(paths.clone());
        Self { paths }
    }
}

impl Drop for CacheSession {
    fn drop(&mut self) {
        PINNED
            .lock()
            .expect("registro de caché")
            .retain(|paths| !std::sync::Arc::ptr_eq(paths, &self.paths));
        trim_cache(&cache_dir(), Path::new(""));
    }
}

pub(crate) fn protect_cached(path: &Path) {
    protect_active(path);
}

fn protect_active(path: &Path) {
    for paths in PINNED.lock().expect("registro de caché").iter() {
        paths
            .lock()
            .expect("archivos de caché")
            .insert(path.to_owned());
    }
}

const IPOD_MAX_SAMPLE_RATE_HZ: u32 = 48_000;
const IPOD_MAX_BIT_DEPTH: u16 = 16;

/// La frecuencia que recibe el iPod: la misma hasta 48 kHz; arriba, la de su
/// familia con relación exacta (88.2/176.4 → 44.1; 96/192 → 48). Si falta (0), 44.1 kHz.
pub(crate) fn ipod_sample_rate(source_hz: u32) -> u32 {
    if source_hz == 0 {
        44_100
    } else if source_hz <= IPOD_MAX_SAMPLE_RATE_HZ {
        source_hz
    } else if source_hz.is_multiple_of(44_100) {
        44_100
    } else {
        48_000
    }
}

/// Sustain300e: identidad estable de la receta y codificador activos para invalidación selectiva.
pub(crate) fn active_audio_recipe_id() -> String {
    let config = AudioEngineConfig::from_env();
    match select_aac_encoder(&config) {
        Ok(encoder) => config.recipe_key(encoder.as_ref()),
        Err(_) => format!("unavailable:{:?}", config.encoder_choice),
    }
}
const PLAYABLE: [&str; 6] = ["mp3", "m4a", "m4b", "wav", "aif", "aiff"];
const LOSSLESS: [&str; 6] = ["flac", "wav", "aif", "aiff", "ape", "wv"];
const DEFAULT_CACHE_GB: u64 = 20;

// Sustain300e: decisión pura; las consultas de la fuente se hacen fuera de ella.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConversionPlan {
    Copy,
    Compact(u32),
    Video,
    Audio { lossless: bool, rate: u32 },
}

fn decide_conversion(track: &SyncInputTrack, compact: Option<u32>, alac: bool) -> ConversionPlan {
    let extension = track.extension.to_ascii_lowercase();
    if let Some(kbps) = compact {
        let fine = track.sample_rate_hz <= IPOD_MAX_SAMPLE_RATE_HZ;
        let small = track.bitrate_kbps.is_none_or(|rate| rate <= kbps + 8);
        return if (extension == "mp3" || (matches!(extension.as_str(), "m4a" | "m4b") && !alac))
            && fine
            && small
        {
            ConversionPlan::Copy
        } else {
            ConversionPlan::Compact(kbps)
        };
    }
    if matches!(extension.as_str(), "m4v" | "mp4") || track.plays.options.media_type.is_video() {
        return ConversionPlan::Video;
    }
    if PLAYABLE.contains(&extension.as_str())
        && track.sample_rate_hz <= IPOD_MAX_SAMPLE_RATE_HZ
        && track.bit_depth <= IPOD_MAX_BIT_DEPTH
    {
        ConversionPlan::Copy
    } else {
        ConversionPlan::Audio {
            lossless: LOSSLESS.contains(&extension.as_str()) || alac,
            rate: ipod_sample_rate(track.sample_rate_hz),
        }
    }
}

fn conversion_plan(track: &SyncInputTrack, compact: Option<u32>) -> ConversionPlan {
    let extension = track.extension.to_ascii_lowercase();
    let needs_codec = compact.is_some()
        || track.sample_rate_hz > IPOD_MAX_SAMPLE_RATE_HZ
        || track.bit_depth > IPOD_MAX_BIT_DEPTH;
    let alac =
        needs_codec && matches!(extension.as_str(), "m4a" | "m4b") && is_alac(&track.source_path);
    // Sustain300e: la imagen compatible no garantiza audio seguro; los M4V
    // también se convierten y se reutilizan solo desde la caché medida.
    decide_conversion(track, compact, alac)
}

/// Sustain300e: solo estas recetas cambian el nivel; ALAC y copias conservan el original.
pub(crate) fn attenuates_for_ipod(track: &SyncInputTrack, compact: Option<u32>) -> bool {
    matches!(
        conversion_plan(track, compact),
        ConversionPlan::Compact(_)
            | ConversionPlan::Video
            | ConversionPlan::Audio {
                lossless: false,
                ..
            }
    )
}

fn conversion_target(source: &Path, plan: ConversionPlan) -> Result<PathBuf, String> {
    let recipe = active_audio_recipe_id();
    let lossless = matches!(plan, ConversionPlan::Audio { lossless: true, .. });
    let base = cached_path_with_recipe(
        source,
        lossless,
        match plan {
            ConversionPlan::Audio {
                lossless: true,
                rate,
            } => format!("alac-r{rate}"),
            ConversionPlan::Audio {
                lossless: false,
                rate,
            } => format!("aac256-r{rate}-{recipe}"),
            ConversionPlan::Compact(kbps) => format!("compact-{kbps}-{recipe}"),
            ConversionPlan::Video => "video-v3-tp".to_owned(),
            ConversionPlan::Copy => String::new(),
        },
    )?;
    Ok(match plan {
        ConversionPlan::Compact(kbps) => base.with_extension(format!("compacto{kbps}m2.m4a")),
        ConversionPlan::Video => base.with_extension("v3-tp.m4v"),
        _ => base,
    })
}

// Sustain300e: los mismos metadatos proyectados se publican al convertir realmente.
fn apply_conversion(track: &mut SyncInputTrack, target: PathBuf, plan: ConversionPlan) {
    track.source_path = target;
    track.extension = if plan == ConversionPlan::Video {
        "m4v"
    } else {
        "m4a"
    }
    .into();
    match plan {
        ConversionPlan::Audio { lossless, rate } => {
            track.sample_rate_hz = rate;
            if lossless {
                track.bit_depth = 16;
                track.bitrate_kbps = None;
            } else {
                track.bitrate_kbps = Some(256);
            }
        }
        ConversionPlan::Compact(kbps) => {
            // Sustain300e: nano 6G/shuffle reciben solo audio; no marcarlo como video.
            if track.podcast.is_some() {
                track.plays.options.media_type = sustain_domain::MediaType::Music;
            }
            track.sample_rate_hz = 44_100;
            track.bit_depth = 16;
            track.bitrate_kbps = Some(kbps);
        }
        _ => {}
    }
}

/// Sustain300e: solo proyecta el resultado; no abre la caché ni prepara audio o etiquetas.
pub(crate) fn plan_for_ipod(
    track: &mut SyncInputTrack,
    compact: Option<u32>,
) -> Result<(), String> {
    let plan = conversion_plan(track, compact);
    if plan != ConversionPlan::Copy {
        let target = conversion_target(&track.source_path, plan)?;
        apply_conversion(track, target, plan);
    }
    if track.podcast.is_none()
        && let Some(target) = lyrics_target(
            &track.source_path,
            &track.extension,
            track.lyrics.as_deref().unwrap_or(""),
            &cache_dir(),
        )?
    {
        track.extension = target
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("m4a")
            .to_owned();
        track.source_path = target;
    }
    Ok(())
}

/// Si `track` necesita conversión para el iPod, la hace (o la toma de la
/// caché) y apunta la pista al archivo convertido. `Ok(false)`: va tal cual.
pub(crate) fn convert_for_ipod(
    track: &mut SyncInputTrack,
    compact: Option<u32>,
) -> Result<bool, String> {
    convert_for_ipod_with_options(track, compact, &|| false, None)
}

pub(crate) fn convert_for_ipod_with_options(
    track: &mut SyncInputTrack,
    compact: Option<u32>,
    cancelled: &dyn Fn() -> bool,
    report: Option<&mut AudioConversionReport>,
) -> Result<bool, String> {
    let mut plan = conversion_plan(track, compact);
    // Sustain300e: copia directa solo si cumple canales ≤ 2, frecuencia válida y sin etiquetas de ganancia conflictivas.
    if plan == ConversionPlan::Copy
        && compact.is_some()
        && let Ok(probe) = probe_audio_file(&track.source_path)
    {
        let bad_channels = probe.channels == 0 || probe.channels > 2;
        let bad_rate = probe.sample_rate_hz == 0 || probe.sample_rate_hz > IPOD_MAX_SAMPLE_RATE_HZ;
        // Sustain300e: en Classic/nano el volumen va en la base (Sound Check): un iTunNORM del original no
        // justifica recodificar miles de canciones con pérdida. El shuffle sí lo exige en su propia ruta.
        if bad_channels || bad_rate {
            plan = if let Some(kbps) = compact {
                ConversionPlan::Compact(kbps)
            } else {
                ConversionPlan::Audio {
                    lossless: LOSSLESS.contains(&track.extension.to_ascii_lowercase().as_str())
                        || probe.codec_name == "alac",
                    rate: ipod_sample_rate(probe.sample_rate_hz),
                }
            };
        }
    }
    match plan {
        ConversionPlan::Copy => return Ok(false),
        ConversionPlan::Compact(kbps) => {
            return convert_compact_with_options(track, kbps, cancelled, report);
        }
        ConversionPlan::Video => return convert_video_for_ipod_with_cancel(track, cancelled),
        ConversionPlan::Audio { .. } => {}
    }
    let ConversionPlan::Audio {
        lossless,
        rate: target_rate,
    } = plan
    else {
        unreachable!()
    };
    let target = conversion_target(&track.source_path, plan)?;
    protect_active(&target);
    if !target.exists() {
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        transcode_with_options(
            &track.source_path,
            &target,
            lossless,
            target_rate,
            cancelled,
            report,
        )?;
        trim_cache(target.parent().unwrap_or(Path::new(".")), &target);
    }
    apply_conversion(track, target, plan);
    Ok(true)
}

/// Sustain300e: el iPod shuffle (2–4 GB, sin pantalla): todo lo que no sea MP3 o AAC va a AAC
/// (también el sin pérdida: no cabría), y de un video musical solo el audio.
/// Sustain300e: con `kbps` elegido por el usuario (128/192/256), también se convierte un MP3/AAC de mayor calidad.
fn convert_compact_with_options(
    track: &mut SyncInputTrack,
    kbps: u32,
    cancelled: &dyn Fn() -> bool,
    report: Option<&mut AudioConversionReport>,
) -> Result<bool, String> {
    let config = AudioEngineConfig::from_env();
    let encoder = select_aac_encoder(&config)?;
    let target = conversion_target(&track.source_path, ConversionPlan::Compact(kbps))?;
    protect_active(&target);
    if !target.exists() {
        let source_probe = probe_audio_file(&track.source_path)?;
        let before_loudness = measure_loudness_and_peak(&track.source_path, cancelled)?;
        let channels = source_probe.channels.clamp(1, 2);
        let target_rate = 44_100;
        let parent = target.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let staging = tempfile::tempdir_in(parent).map_err(|error| error.to_string())?;
        let partial = staging.path().join("compacto.m4a");
        // Sustain300e: techo -2 dBTP antes de codificar y verificación <= -1 dBTP tras decodificar.
        let mut gain_db = if before_loudness.true_peak_db.is_finite() {
            (config.pre_encode_peak_ceiling_db - before_loudness.true_peak_db).clamp(-20.0, -2.0)
        } else {
            0.0
        };
        let mut verified = None;
        let mut attempts = 0u8;
        let mut last_error = String::new();
        for attempt in 0..4u8 {
            attempts = attempt + 1;
            let req = AacEncodeRequest {
                source: &track.source_path,
                output: &partial,
                staging_dir: staging.path(),
                bitrate_kbps: kbps,
                sample_rate_hz: target_rate,
                channels,
                gain_db,
                limiter: config.limiter_enabled,
                preserve_artwork: false,
            };
            encoder.encode(&req, cancelled)?;
            match verify_converted_copy(
                &source_probe,
                &partial,
                false,
                Some(config.post_decode_peak_ceiling_db),
                cancelled,
            ) {
                Ok(v) => {
                    verified = Some(v);
                    break;
                }
                Err(err) => {
                    last_error = err;
                    if let Ok(m) = measure_loudness_and_peak(&partial, cancelled)
                        && m.true_peak_db.is_finite()
                        && m.true_peak_db > config.post_decode_peak_ceiling_db
                        && attempt < 3
                    {
                        gain_db -= (m.true_peak_db - config.post_decode_peak_ceiling_db) + 0.5;
                        continue;
                    }
                    break;
                }
            }
        }
        let Some(v) = verified else {
            if let Some(rep) = report {
                rep.push(TrackConversionRecord {
                    source_path: track.source_path.display().to_string(),
                    output_path: None,
                    action: "failed".into(),
                    encoder: encoder.id().into(),
                    encoder_version: encoder.version(),
                    before_lufs: before_loudness.integrated_lufs,
                    before_peak_db: Some(before_loudness.true_peak_db),
                    before_sample_rate_hz: source_probe.sample_rate_hz,
                    before_channels: source_probe.channels,
                    before_bitrate_kbps: source_probe.bitrate_kbps,
                    after_lufs: None,
                    after_peak_db: None,
                    after_sample_rate_hz: None,
                    after_channels: None,
                    after_bitrate_kbps: None,
                    after_codec: None,
                    after_profile: None,
                    applied_gain_db: Some(gain_db),
                    attempts,
                    peak_limited: false,
                    error: Some(last_error.clone()),
                });
            }
            return Err(format!(
                "la conversión compacta de {} no superó la verificación: {last_error}",
                track.source_path.display()
            ));
        };
        std::fs::rename(&partial, &target).map_err(|error| error.to_string())?;
        if let Some(rep) = report {
            rep.push(TrackConversionRecord {
                source_path: track.source_path.display().to_string(),
                output_path: Some(target.display().to_string()),
                action: "converted".into(),
                encoder: encoder.id().into(),
                encoder_version: encoder.version(),
                before_lufs: before_loudness.integrated_lufs,
                before_peak_db: Some(before_loudness.true_peak_db),
                before_sample_rate_hz: source_probe.sample_rate_hz,
                before_channels: source_probe.channels,
                before_bitrate_kbps: source_probe.bitrate_kbps,
                after_lufs: v.loudness.integrated_lufs,
                after_peak_db: Some(v.loudness.true_peak_db),
                after_sample_rate_hz: Some(v.probe.sample_rate_hz),
                after_channels: Some(v.probe.channels),
                after_bitrate_kbps: v.probe.bitrate_kbps,
                after_codec: Some(v.probe.codec_name),
                after_profile: v.probe.profile,
                applied_gain_db: Some(gain_db),
                attempts,
                peak_limited: false,
                error: None,
            });
        }
        trim_cache(parent, &target);
    }
    apply_conversion(track, target, ConversionPlan::Compact(kbps));
    track.sample_rate_hz = 44_100;
    Ok(true)
}

// Sustain300e: Sound Check del shuffle se aplica al audio, no a la escala desconocida de rths.
fn shuffle_plan(track: &SyncInputTrack, compact: Option<u32>, lufs: Option<f32>) -> ConversionPlan {
    let plan = conversion_plan(track, compact.or(Some(256)));
    if plan == ConversionPlan::Copy
        && lufs.is_some_and(|level| {
            level.is_finite() && (SOUND_CHECK_TARGET_LUFS - level).abs() <= 1.0
        })
    {
        ConversionPlan::Copy
    } else {
        // Sustain300e: se respeta la tasa elegida para el aparato (128/192/256).
        ConversionPlan::Compact(compact.unwrap_or(256))
    }
}

fn shuffle_target(track: &SyncInputTrack, kbps: u32, lufs: Option<f32>) -> Result<PathBuf, String> {
    let recipe = active_audio_recipe_id();
    let lufs_bits = lufs.filter(|v| v.is_finite()).map_or(0, f32::to_bits);
    Ok(cached_path_with_recipe(
        &track.source_path,
        false,
        format!("shuffle-{kbps}k-{lufs_bits:08x}-{recipe}"),
    )?
    .with_extension(format!("shuffle-m2-{kbps}k-{lufs_bits:08x}.m4a")))
}

pub(crate) fn plan_for_shuffle(
    track: &mut SyncInputTrack,
    compact: Option<u32>,
    lufs: Option<f32>,
) -> Result<(), String> {
    let plan = shuffle_plan(track, compact, lufs);
    if plan != ConversionPlan::Copy {
        let target = shuffle_target(track, compact.unwrap_or(256), lufs)?;
        apply_conversion(track, target, plan);
    }
    plan_for_ipod(track, Some(compact.unwrap_or(256)))
}

pub(crate) fn convert_for_shuffle(
    track: &mut SyncInputTrack,
    compact: Option<u32>,
    lufs: Option<f32>,
) -> Result<bool, String> {
    convert_for_shuffle_with_options(track, compact, lufs, &|| false, None)
}

pub(crate) fn convert_for_shuffle_with_options(
    track: &mut SyncInputTrack,
    compact: Option<u32>,
    lufs: Option<f32>,
    cancelled: &dyn Fn() -> bool,
    report: Option<&mut AudioConversionReport>,
) -> Result<bool, String> {
    let config = AudioEngineConfig::from_env();
    let encoder = select_aac_encoder(&config)?;
    let source_probe = probe_audio_file(&track.source_path)?;
    let before_loudness = measure_loudness_and_peak(&track.source_path, cancelled)?;
    let measured = lufs
        .filter(|level| level.is_finite())
        .or(before_loudness.integrated_lufs);

    // Sustain300e: copia directa solo si cumple formato, tasa, volumen (±1 LU),
    // pico verdadero (<= -1 dBTP), canales <= 2 y sin etiquetas de ganancia conflictivas.
    let direct_copy_ok = shuffle_plan(track, compact, measured) == ConversionPlan::Copy
        && source_probe.sample_rate_hz > 0
        && source_probe.sample_rate_hz <= IPOD_MAX_SAMPLE_RATE_HZ
        && source_probe.channels >= 1
        && source_probe.channels <= 2
        && !source_probe.has_conflicting_gain_tags
        && measured.is_some_and(|m| (config.target_lufs - m).abs() <= 1.0)
        && (!before_loudness.true_peak_db.is_finite()
            || before_loudness.true_peak_db <= config.post_decode_peak_ceiling_db);

    if direct_copy_ok {
        if let Some(rep) = report {
            rep.push(TrackConversionRecord {
                source_path: track.source_path.display().to_string(),
                output_path: Some(track.source_path.display().to_string()),
                action: "copied".into(),
                encoder: "direct".into(),
                encoder_version: String::new(),
                before_lufs: measured,
                before_peak_db: Some(before_loudness.true_peak_db),
                before_sample_rate_hz: source_probe.sample_rate_hz,
                before_channels: source_probe.channels,
                before_bitrate_kbps: source_probe.bitrate_kbps,
                after_lufs: measured,
                after_peak_db: Some(before_loudness.true_peak_db),
                after_sample_rate_hz: Some(source_probe.sample_rate_hz),
                after_channels: Some(source_probe.channels),
                after_bitrate_kbps: source_probe.bitrate_kbps,
                after_codec: Some(source_probe.codec_name),
                after_profile: source_probe.profile,
                applied_gain_db: Some(0.0),
                attempts: 0,
                peak_limited: false,
                error: None,
            });
        }
        track.plays.sound_check = 0;
        return Ok(false);
    }

    let kbps = compact.unwrap_or(256);
    // Sustain300e: la identidad usa el análisis recibido por el plan; la medición
    // posterior decide la ganancia, pero no puede cambiar la ruta proyectada.
    let target = shuffle_target(track, kbps, lufs)?;
    protect_active(&target);
    if !target.exists() {
        let parent = target.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let staging = tempfile::tempdir_in(parent).map_err(|error| error.to_string())?;
        let partial = staging.path().join("shuffle.m4a");
        let channels = source_probe.channels.clamp(1, 2);
        let target_rate = 44_100;
        let (mut gain, peak_limited) = compute_linear_gain(
            measured,
            before_loudness.true_peak_db,
            config.target_lufs,
            config.pre_encode_peak_ceiling_db,
        );
        let mut verified = None;
        let mut attempts = 0u8;
        let mut last_error = String::new();
        for attempt in 0..4u8 {
            attempts = attempt + 1;
            let req = AacEncodeRequest {
                source: &track.source_path,
                output: &partial,
                staging_dir: staging.path(),
                bitrate_kbps: kbps,
                sample_rate_hz: target_rate,
                channels,
                gain_db: gain,
                limiter: config.limiter_enabled,
                preserve_artwork: false,
            };
            encoder.encode(&req, cancelled)?;
            match verify_converted_copy(
                &source_probe,
                &partial,
                false,
                Some(config.post_decode_peak_ceiling_db),
                cancelled,
            ) {
                Ok(v) => {
                    verified = Some(v);
                    break;
                }
                Err(err) => {
                    last_error = err;
                    if let Ok(m) = measure_loudness_and_peak(&partial, cancelled)
                        && m.true_peak_db.is_finite()
                        && m.true_peak_db > config.post_decode_peak_ceiling_db
                        && attempt < 3
                    {
                        gain -= (m.true_peak_db - config.post_decode_peak_ceiling_db) + 0.4;
                        continue;
                    }
                    break;
                }
            }
        }
        let Some(v) = verified else {
            if let Some(rep) = report {
                rep.push(TrackConversionRecord {
                    source_path: track.source_path.display().to_string(),
                    output_path: None,
                    action: "failed".into(),
                    encoder: encoder.id().into(),
                    encoder_version: encoder.version(),
                    before_lufs: measured,
                    before_peak_db: Some(before_loudness.true_peak_db),
                    before_sample_rate_hz: source_probe.sample_rate_hz,
                    before_channels: source_probe.channels,
                    before_bitrate_kbps: source_probe.bitrate_kbps,
                    after_lufs: None,
                    after_peak_db: None,
                    after_sample_rate_hz: None,
                    after_channels: None,
                    after_bitrate_kbps: None,
                    after_codec: None,
                    after_profile: None,
                    applied_gain_db: Some(gain),
                    attempts,
                    peak_limited,
                    error: Some(last_error.clone()),
                });
            }
            return Err(format!(
                "el AAC del shuffle para {} no superó la verificación: {last_error}",
                track.source_path.display()
            ));
        };
        std::fs::rename(&partial, &target).map_err(|error| error.to_string())?;
        if let Some(rep) = report {
            rep.push(TrackConversionRecord {
                source_path: track.source_path.display().to_string(),
                output_path: Some(target.display().to_string()),
                action: "converted".into(),
                encoder: encoder.id().into(),
                encoder_version: encoder.version(),
                before_lufs: measured,
                before_peak_db: Some(before_loudness.true_peak_db),
                before_sample_rate_hz: source_probe.sample_rate_hz,
                before_channels: source_probe.channels,
                before_bitrate_kbps: source_probe.bitrate_kbps,
                after_lufs: v.loudness.integrated_lufs,
                after_peak_db: Some(v.loudness.true_peak_db),
                after_sample_rate_hz: Some(v.probe.sample_rate_hz),
                after_channels: Some(v.probe.channels),
                after_bitrate_kbps: v.probe.bitrate_kbps,
                after_codec: Some(v.probe.codec_name),
                after_profile: v.probe.profile,
                applied_gain_db: Some(gain),
                attempts,
                peak_limited,
                error: None,
            });
        }
        trim_cache(parent, &target);
    }
    apply_conversion(track, target, ConversionPlan::Compact(kbps));
    track.sample_rate_hz = 44_100;
    track.plays.sound_check = 0;
    Ok(true)
}

/// Sustain300e: si el iPod montado en `mount` es un shuffle 3G/4G (por su id de producto USB).
pub(crate) fn is_compact_ipod(mount: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(meta) = std::fs::metadata(mount) else {
        return false;
    };
    let dev = meta.dev();
    let major = ((dev >> 8) & 0xfff) | ((dev >> 32) & !0xfff);
    let minor = (dev & 0xff) | ((dev >> 12) & !0xff);
    let Ok(block) = std::fs::canonicalize(format!("/sys/dev/block/{major}:{minor}")) else {
        return false;
    };
    block
        .ancestors()
        .take_while(|path| path.starts_with("/sys/devices"))
        .find(|path| path.join("idVendor").is_file())
        .and_then(|usb| std::fs::read_to_string(usb.join("idProduct")).ok())
        .and_then(|text| u16::from_str_radix(text.trim(), 16).ok())
        .and_then(sustain_ipod::Family::from_usb_product)
        .is_some()
}

/// Si la pista que recibe el iPod es con pérdida (MP3, o AAC: un M4A de
/// hasta 400 kbps; un ALAC pasa de eso).
pub(crate) fn is_lossy(track: &SyncInputTrack) -> bool {
    match track.extension.to_ascii_lowercase().as_str() {
        "mp3" => true,
        "m4a" | "m4b" => track.bitrate_kbps.is_some_and(|kbps| kbps <= 400),
        _ => false,
    }
}

/// Nivel al que Sound Check lleva las pistas con pérdida, en LUFS.
const SOUND_CHECK_TARGET_LUFS: f32 = -16.0;

/// Sustain300e: mide la copia final, incluso si procede de una caché antigua.
/// Así se incluyen todas las pasadas de margen y la recodificación del video.
/// En silencio puro (`-inf` LUFS) devuelve `Ok(0)` en lugar de abortar.
pub(crate) fn measured_sound_check(path: &Path) -> Result<u32, String> {
    let m = measure_loudness_and_peak(path, &|| false)?;
    Ok(m.integrated_lufs.map_or(0, sound_check))
}

pub(crate) fn parse_integrated_lufs(text: &str) -> Option<f32> {
    text.lines()
        .filter_map(|line| line.trim().strip_prefix("I:"))
        .filter_map(|value| value.split_whitespace().next()?.parse::<f32>().ok())
        .rfind(|lufs| lufs.is_finite())
}

/// El valor de Sound Check (`soundcheck` de libgpod: 1000·10^(−ganancia/10))
/// que lleva una pista medida en `integrated_lufs` al nivel objetivo.
pub(crate) fn sound_check(integrated_lufs: f32) -> u32 {
    if !integrated_lufs.is_finite() {
        return 0;
    }
    let gain_db = sound_check_gain_db(integrated_lufs);
    let value = 1000.0 * 10f64.powf(-gain_db / 10.0);
    // Acotado arriba: no cabe más en el campo.
    value.round().clamp(1.0, f64::from(u32::MAX)) as u32
}

pub(crate) fn sound_check_gain_db(integrated_lufs: f32) -> f64 {
    if integrated_lufs.is_finite() {
        f64::from(SOUND_CHECK_TARGET_LUFS - integrated_lufs).clamp(-20.0, 20.0)
    } else {
        0.0
    }
}

pub(crate) fn cache_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("SUSTAIN300E_CACHE_IPOD") {
        return PathBuf::from(dir);
    }
    sustain_domain::identity::cache_dir()
        .unwrap_or_else(|| sustain_domain::identity::auxiliary_data_dir().join("cache"))
        .join("ipod")
}

/// Sustain300e: publica una copia con letra, incluso en modo «no tocar archivos».
/// Nunca usa enlaces duros ni modifica la fuente; la letra participa en la clave.
pub(crate) fn prepare_lyrics(track: &mut SyncInputTrack) -> Result<(), String> {
    let lyrics = track.lyrics.as_deref().unwrap_or("");
    let target = lyrics_copy(&track.source_path, &track.extension, lyrics, &cache_dir())?;
    if let Some(target) = target {
        track.extension = target
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("m4a")
            .to_owned();
        track.source_path = target;
    }
    Ok(())
}

fn lyrics_target(
    source: &Path,
    extension: &str,
    lyrics: &str,
    directory: &Path,
) -> Result<Option<PathBuf>, String> {
    if lyrics.trim().is_empty() {
        return Ok(None);
    }
    let base = if source.parent() == Some(directory) {
        source.to_owned()
    } else {
        cached_path(source, false)?
    };
    let mut hash = Sha256::new();
    hash.update(base.as_os_str().as_encoded_bytes());
    hash.update(b"lyrics-v1");
    hash.update(lyrics.as_bytes());
    let name: String = hash.finalize()[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let pcm = matches!(extension, "wav" | "aif" | "aiff");
    let extension = if pcm { "m4a" } else { extension };
    let target = directory.join(format!("{name}.letra.{extension}"));
    Ok(Some(target))
}

fn lyrics_copy(
    source: &Path,
    extension: &str,
    lyrics: &str,
    directory: &Path,
) -> Result<Option<PathBuf>, String> {
    let Some(target) = lyrics_target(source, extension, lyrics, directory)? else {
        return Ok(None);
    };
    let pcm = matches!(extension, "wav" | "aif" | "aiff");
    let extension = if pcm { "m4a" } else { extension };
    protect_active(&target);
    if !target.exists() {
        std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
        let staging = tempfile::tempdir_in(directory).map_err(|error| error.to_string())?;
        let converted = staging.path().join("audio.m4a");
        let source = if pcm {
            let output = ffmpeg()
                .args(["-nostdin", "-v", "error", "-i"])
                .arg(source)
                .args(["-map", "0:a:0", "-map_metadata", "0", "-c:a", "alac"])
                .arg(&converted)
                .output()
                .map_err(|error| error.to_string())?;
            if !output.status.success() {
                return Err(format!(
                    "no se pudo preparar la letra: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                ));
            }
            &converted
        } else {
            source
        };
        let partial = staging.path().join(format!("letra.{extension}"));
        sustain_metadata::copy_with_ipod_lyrics(source, &partial, lyrics)
            .map_err(|error| format!("no se pudo escribir la letra: {error:?}"))?;
        std::fs::rename(&partial, &target).map_err(|error| error.to_string())?;
        trim_cache(directory, &target);
    }
    Ok(Some(target))
}

fn cached_path(source: &Path, lossless: bool) -> Result<PathBuf, String> {
    cached_path_with_recipe(source, lossless, String::new())
}

fn cached_path_with_recipe(
    source: &Path,
    lossless: bool,
    recipe: String,
) -> Result<PathBuf, String> {
    let metadata =
        std::fs::metadata(source).map_err(|error| format!("{}: {error}", source.display()))?;
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos());
    Ok(cache_path_for_source_and_recipe(
        source,
        lossless,
        metadata.len(),
        modified,
        &recipe,
        &cache_dir(),
    ))
}

// Sustain300e: la identidad de salida incluye original, modo, codificador, tasa y receta.
fn cache_path_for_source_and_recipe(
    source: &Path,
    lossless: bool,
    size: u64,
    modified: u128,
    recipe: &str,
    directory: &Path,
) -> PathBuf {
    let mut hasher = Sha256::new();
    hasher.update(source.as_os_str().as_encoded_bytes());
    hasher.update(size.to_le_bytes());
    hasher.update(modified.to_le_bytes());
    hasher.update([u8::from(lossless)]);
    if !recipe.is_empty() {
        hasher.update(b"|");
        hasher.update(recipe.as_bytes());
    }
    let name: String = hasher.finalize()[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    directory.join(format!("{name}.m4a"))
}

/// Sustain300e: todos los videos pasan por H.264 Baseline hasta 640×480,
/// conservando la proporción, con AAC-LC 160k y pico verdadero medido.
fn convert_video_for_ipod_with_cancel(
    track: &mut SyncInputTrack,
    cancelled: &dyn Fn() -> bool,
) -> Result<bool, String> {
    let target = conversion_target(&track.source_path, ConversionPlan::Video)?;
    protect_active(&target);
    if !target.exists() {
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        transcode_video_with_cancel(&track.source_path, &target, cancelled)?;
        trim_cache(target.parent().unwrap_or(Path::new(".")), &target);
    }
    apply_conversion(track, target, ConversionPlan::Video);
    Ok(true)
}

#[cfg(test)]
fn transcode_video(source: &Path, target: &Path) -> Result<(), String> {
    transcode_video_with_cancel(source, target, &|| false)
}

// Sustain300e: staging privado; solo se publica AAC con pico verdadero seguro.
fn transcode_video_with_cancel(
    source: &Path,
    target: &Path,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    let staging = tempfile::tempdir_in(target.parent().unwrap_or(Path::new(".")))
        .map_err(|error| error.to_string())?;
    let partial = staging.path().join("video.m4v");
    let mut gain_db = -3.0_f64;
    for _ in 0..4 {
        let mut command = ffmpeg();
        command
            .args(["-nostdin", "-v", "error", "-y", "-threads", "1", "-i"])
            .arg(source)
            .args(["-map", "0:v:0", "-map", "0:a:0?", "-map_metadata", "0"]);
        append_strip_gain_metadata_args(&mut command);
        command
            .args([
                "-vf",
                "scale=w=640:h=480:force_original_aspect_ratio=decrease:force_divisible_by=2",
            ])
            .args([
                "-c:v",
                "libx264",
                "-profile:v",
                "baseline",
                "-level",
                "3.0",
                "-preset",
                "slow",
            ])
            .args([
                "-b:v", "1500k", "-maxrate", "2500k", "-bufsize", "4000k", "-pix_fmt", "yuv420p",
            ])
            .args([
                "-af",
                &format!("aresample=48000,aformat=channel_layouts=stereo,volume={gain_db:.2}dB"),
                "-c:a",
                "aac",
                "-profile:a",
                "aac_low",
                "-aac_coder",
                "twoloop",
                "-aac_pns",
                "0",
                "-aac_is",
                "0",
                "-b:a",
                "160k",
                "-ar",
                "48000",
                "-ac",
                "2",
            ])
            .args(["-movflags", "+faststart", "-f", "ipod"])
            .arg(&partial);
        let output = run_command_cancellable(&mut command, cancelled)?;
        if !output.status.success() {
            let _ = std::fs::remove_file(&partial);
            return Err(format!(
                "ffmpeg no pudo convertir el video {}: {}",
                source.display(),
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        match video_true_peak_db(&partial)? {
            None => return std::fs::rename(&partial, target).map_err(|error| error.to_string()),
            Some(peak) if peak < -0.3 => {
                return std::fs::rename(&partial, target).map_err(|error| error.to_string());
            }
            Some(peak) => gain_db -= peak + 0.5,
        }
    }
    Err("el audio del video no alcanzó un pico menor que −0.3 dBTP tras 4 pasadas".into())
}

// Sustain300e: ebur128 mide también picos entre muestras del AAC decodificado.
// Un video sin audio es válido; un fallo de medición no permite publicarlo.
fn video_true_peak_db(path: &Path) -> Result<Option<f64>, String> {
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=index",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .map_err(|error| error.to_string())?;
    if !probe.status.success() {
        return Err("no se pudo comprobar el audio del video".into());
    }
    if probe.stdout.is_empty() {
        return Ok(None);
    }
    let output = ffmpeg()
        .args(["-nostdin", "-hide_banner", "-threads", "1", "-i"])
        .arg(path)
        .args([
            "-map",
            "0:a:0",
            "-vn",
            "-af",
            "ebur128=peak=true",
            "-f",
            "null",
            "-",
        ])
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err("no se pudo medir el pico verdadero del video".into());
    }
    parse_true_peak(&String::from_utf8_lossy(&output.stderr))
        .map(Some)
        .ok_or_else(|| "ffmpeg no informó un pico verdadero válido".into())
}

pub(crate) fn parse_true_peak(text: &str) -> Option<f64> {
    text.lines()
        .filter_map(|line| line.trim().strip_prefix("Peak:"))
        .filter_map(|value| value.split_whitespace().next()?.parse::<f64>().ok())
        .rfind(|peak| peak.is_finite() || *peak == f64::NEG_INFINITY)
}

fn is_alac(path: &Path) -> bool {
    Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=codec_name",
        ])
        .args(["-of", "csv=p=0"])
        .arg(path)
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).trim() == "alac")
}

#[cfg(test)]
fn transcode(source: &Path, target: &Path, lossless: bool, rate_hz: u32) -> Result<(), String> {
    transcode_with_options(source, target, lossless, rate_hz, &|| false, None)
}

fn transcode_with_options(
    source: &Path,
    target: &Path,
    lossless: bool,
    rate_hz: u32,
    cancelled: &dyn Fn() -> bool,
    report: Option<&mut AudioConversionReport>,
) -> Result<(), String> {
    let source_probe = probe_audio_file(source)?;
    let channels = source_probe.channels.clamp(1, 2);
    let safe_rate = ipod_sample_rate(if rate_hz == 0 {
        source_probe.sample_rate_hz
    } else {
        rate_hz
    });
    let parent = target.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let staging = tempfile::tempdir_in(parent).map_err(|error| error.to_string())?;
    let partial = staging.path().join("audio.m4a");

    if lossless {
        // ALAC de 16 bits: el iPod Classic no reproduce más; nunca multicanal ni tags de ganancia heredados.
        let mut command = ffmpeg();
        command
            .args(["-nostdin", "-v", "error", "-y", "-threads", "1", "-i"])
            .arg(source)
            .args(["-map", "0:a:0", "-map", "0:v?", "-map_metadata", "0"])
            .args(["-c:v", "copy", "-disposition:v", "attached_pic"]);
        append_strip_gain_metadata_args(&mut command);
        command
            .args([
                "-c:a",
                "alac",
                "-sample_fmt",
                "s16p",
                "-ar",
                &safe_rate.to_string(),
                "-ac",
                &channels.to_string(),
                "-f",
                "ipod",
            ])
            .arg(&partial);
        let output = run_command_cancellable(&mut command, cancelled)?;
        if !output.status.success() {
            return Err(format!(
                "ffmpeg no pudo convertir {}: {}",
                source.display(),
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        let verified = verify_converted_copy(&source_probe, &partial, true, None, cancelled)?;
        std::fs::rename(&partial, target).map_err(|error| error.to_string())?;
        if let Some(rep) = report {
            rep.push(TrackConversionRecord {
                source_path: source.display().to_string(),
                output_path: Some(target.display().to_string()),
                action: "converted".into(),
                encoder: "ffmpeg-alac".into(),
                encoder_version: String::new(),
                before_lufs: None,
                before_peak_db: None,
                before_sample_rate_hz: source_probe.sample_rate_hz,
                before_channels: source_probe.channels,
                before_bitrate_kbps: source_probe.bitrate_kbps,
                after_lufs: verified.loudness.integrated_lufs,
                after_peak_db: Some(verified.loudness.true_peak_db),
                after_sample_rate_hz: Some(verified.probe.sample_rate_hz),
                after_channels: Some(verified.probe.channels),
                after_bitrate_kbps: verified.probe.bitrate_kbps,
                after_codec: Some(verified.probe.codec_name),
                after_profile: verified.probe.profile,
                applied_gain_db: Some(0.0),
                attempts: 1,
                peak_limited: false,
                error: None,
            });
        }
        return Ok(());
    }

    // Sustain300e: AAC 256k también usa el codificador modular y verificación obligatoria de true peak.
    let config = AudioEngineConfig::from_env();
    let encoder = select_aac_encoder(&config)?;
    let before_loudness = measure_loudness_and_peak(source, cancelled)?;
    let mut gain_db = if before_loudness.true_peak_db.is_finite() {
        (config.pre_encode_peak_ceiling_db - before_loudness.true_peak_db).clamp(-20.0, -2.0)
    } else {
        0.0
    };
    let mut verified = None;
    let mut attempts = 0u8;
    let mut last_error = String::new();
    for attempt in 0..4u8 {
        attempts = attempt + 1;
        let req = AacEncodeRequest {
            source,
            output: &partial,
            staging_dir: staging.path(),
            bitrate_kbps: 256,
            sample_rate_hz: safe_rate,
            channels,
            gain_db,
            limiter: config.limiter_enabled,
            preserve_artwork: true,
        };
        encoder.encode(&req, cancelled)?;
        match verify_converted_copy(
            &source_probe,
            &partial,
            false,
            Some(config.post_decode_peak_ceiling_db),
            cancelled,
        ) {
            Ok(v) => {
                verified = Some(v);
                break;
            }
            Err(err) => {
                last_error = err;
                if let Ok(m) = measure_loudness_and_peak(&partial, cancelled)
                    && m.true_peak_db.is_finite()
                    && m.true_peak_db > config.post_decode_peak_ceiling_db
                    && attempt < 3
                {
                    gain_db -= (m.true_peak_db - config.post_decode_peak_ceiling_db) + 0.5;
                    continue;
                }
                break;
            }
        }
    }
    let Some(v) = verified else {
        return Err(format!(
            "la conversión AAC de {} no superó la verificación: {last_error}",
            source.display()
        ));
    };
    std::fs::rename(&partial, target).map_err(|error| error.to_string())?;
    if let Some(rep) = report {
        rep.push(TrackConversionRecord {
            source_path: source.display().to_string(),
            output_path: Some(target.display().to_string()),
            action: "converted".into(),
            encoder: encoder.id().into(),
            encoder_version: encoder.version(),
            before_lufs: before_loudness.integrated_lufs,
            before_peak_db: Some(before_loudness.true_peak_db),
            before_sample_rate_hz: source_probe.sample_rate_hz,
            before_channels: source_probe.channels,
            before_bitrate_kbps: source_probe.bitrate_kbps,
            after_lufs: v.loudness.integrated_lufs,
            after_peak_db: Some(v.loudness.true_peak_db),
            after_sample_rate_hz: Some(v.probe.sample_rate_hz),
            after_channels: Some(v.probe.channels),
            after_bitrate_kbps: v.probe.bitrate_kbps,
            after_codec: Some(v.probe.codec_name),
            after_profile: v.probe.profile,
            applied_gain_db: Some(gain_db),
            attempts,
            peak_limited: false,
            error: None,
        });
    }
    Ok(())
}

/// Deja la caché por debajo del tope, borrando primero lo más viejo (menos
/// `keep`, que se acaba de crear).
fn trim_cache(dir: &Path, keep: &Path) {
    let limit = std::env::var("SUSTAIN300E_CACHE_IPOD_GB")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(DEFAULT_CACHE_GB)
        .saturating_mul(1 << 30);
    trim_cache_to_limit(dir, keep, limit);
}

fn trim_cache_to_limit(dir: &Path, keep: &Path, limit: u64) {
    let pinned = PINNED.lock().expect("registro de caché");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let metadata = entry.metadata().ok()?;
            metadata.is_file().then(|| {
                (
                    metadata.modified().unwrap_or(UNIX_EPOCH),
                    metadata.len(),
                    entry.path(),
                )
            })
        })
        .collect();
    let mut total: u64 = files.iter().map(|(_, size, _)| size).sum();
    files.sort();
    for (_, size, path) in files {
        if total <= limit {
            break;
        }
        if path != keep
            && !pinned
                .iter()
                .any(|paths| paths.lock().expect("archivos de caché").contains(&path))
            && std::fs::remove_file(&path).is_ok()
        {
            total = total.saturating_sub(size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{LOSSLESS, PLAYABLE, transcode};
    use std::process::Command;

    #[test]
    fn sound_check_usa_el_resumen_integrado_final() {
        assert_eq!(
            super::parse_integrated_lufs(" I: -9.1 LUFS\n I: -12.6 LUFS"),
            Some(-12.6)
        );
        assert_eq!(super::parse_integrated_lufs(" I: NaN LUFS"), None);
        assert_eq!(super::parse_integrated_lufs("sin audio"), None);
        let sc = super::sound_check(-12.6);
        let gain = -10.0 * (f64::from(sc) / 1000.0).log10();
        assert!((-12.6 + gain + 16.0).abs() < 0.01);
    }

    #[test]
    fn video_true_peak_parser_rejects_invalid_measurements() {
        assert_eq!(super::parse_true_peak(" Peak: -0.5 dBFS"), Some(-0.5));
        assert_eq!(
            super::parse_true_peak(" Peak: -inf dBFS"),
            Some(f64::NEG_INFINITY)
        );
        for text in ["", "Peak: NaN dBFS", "Peak: inf dBFS", "Peak: invalid"] {
            assert_eq!(super::parse_true_peak(text), None);
        }
    }

    // Sustain300e: ffmpeg del chroot, sin canciones ni dispositivos reales.
    #[test]
    fn video_aac_stress_has_measured_headroom() {
        let dir = tempfile::tempdir().expect("tmp");
        for (index, audio) in [
            "aevalsrc=2*sgn(sin(2*PI*997*t))|2*sgn(sin(2*PI*11003*t)):s=96000:d=1",
            "aevalsrc=1.8*sin(2*PI*19000*t)|1.8*sin(2*PI*17000*t):s=44100:d=1",
            "anoisesrc=amplitude=1:sample_rate=48000:duration=1:seed=42",
            "anullsrc=r=48000:cl=stereo:d=1",
        ]
        .iter()
        .enumerate()
        {
            let source = dir.path().join(format!("source{index}.mkv"));
            let target = dir.path().join(format!("output{index}.m4v"));
            assert!(
                Command::new("ffmpeg")
                    .args([
                        "-nostdin",
                        "-v",
                        "error",
                        "-f",
                        "lavfi",
                        "-i",
                        "color=s=64x64:r=25:d=1",
                        "-f",
                        "lavfi",
                        "-i",
                        audio,
                        "-c:v",
                        "ffv1",
                        "-c:a",
                        "pcm_f32le",
                        "-shortest"
                    ])
                    .arg(&source)
                    .status()
                    .expect("ffmpeg del chroot")
                    .success()
            );
            let before = super::video_true_peak_db(&source).expect("mide fuente");
            super::transcode_video(&source, &target).expect("convierte video");
            // Sustain300e: el Sound Check del video también se obtiene del AAC final.
            assert!(super::measured_sound_check(&target).is_ok());
            let peak = super::video_true_peak_db(&target)
                .expect("mide salida")
                .expect("audio");
            eprintln!("video sintético {index}: entrada {before:?}, salida {peak} dBTP");
            assert!(peak < -0.3, "pico inseguro: {peak}");
            let probe = Command::new("ffprobe")
                .args([
                    "-v",
                    "error",
                    "-select_streams",
                    "a:0",
                    "-show_entries",
                    "stream=codec_name,profile,sample_rate,channels",
                    "-of",
                    "csv=p=0",
                ])
                .arg(&target)
                .output()
                .expect("ffprobe");
            assert!(probe.status.success());
            assert_eq!(
                String::from_utf8_lossy(&probe.stdout).trim(),
                "aac,LC,48000,2"
            );
        }
    }

    #[test]
    fn video_cache_invalidates_old_recipe() {
        let dir = tempfile::tempdir().expect("tmp");
        let source = dir.path().join("video.mp4");
        std::fs::write(&source, b"synthetic").expect("fuente");
        let target =
            super::conversion_target(&source, super::ConversionPlan::Video).expect("clave");
        assert!(target.to_string_lossy().ends_with(".v3-tp.m4v"));
        let old = super::cached_path(&source, false)
            .expect("clave anterior")
            .with_extension("v2.m4v");
        assert_ne!(target, old);
        assert_eq!(
            target,
            super::conversion_target(&source, super::ConversionPlan::Video).expect("clave estable")
        );
    }

    #[test]
    fn video_without_audio_and_failed_conversion() {
        let dir = tempfile::tempdir().expect("tmp");
        let source = dir.path().join("silent.mkv");
        let target = dir.path().join("silent.m4v");
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=s=64x64:r=25:d=0.2",
                    "-c:v",
                    "ffv1"
                ])
                .arg(&source)
                .status()
                .expect("ffmpeg")
                .success()
        );
        super::transcode_video(&source, &target).expect("video sin audio");
        assert_eq!(super::video_true_peak_db(&target).expect("mide"), None);
        let failed = dir.path().join("failed.m4v");
        assert!(super::transcode_video(&dir.path().join("missing.mkv"), &failed).is_err());
        assert!(!failed.exists());
    }

    #[test]
    fn active_sync_survives_tiny_cache_with_many_tracks() {
        let directory = tempfile::tempdir().expect("dato de prueba");
        let session = super::CacheSession::new();
        let stale = directory.path().join("stale.m4a");
        std::fs::write(&stale, [0; 64]).expect("dato de prueba");
        let mut prepared = Vec::new();
        for index in 0..100 {
            let path = directory.path().join(format!("{index}.letra.m4a"));
            super::protect_active(&path);
            std::fs::write(&path, [1; 64]).expect("dato de prueba");
            super::trim_cache_to_limit(directory.path(), &path, 1);
            prepared.push(path);
        }
        assert!(!stale.exists());
        let destination = tempfile::tempdir().expect("dato de prueba");
        for (index, path) in prepared.iter().enumerate() {
            std::fs::copy(path, destination.path().join(index.to_string()))
                .expect("dato de prueba");
        }
        drop(session);
        super::trim_cache_to_limit(directory.path(), std::path::Path::new(""), 1);
        assert!(prepared.iter().all(|path| !path.exists()));
    }

    #[test]
    fn lyrics_copy_serializes_tags_and_preserves_source() {
        use sustain_metadata::{LoftyMetadataService, MetadataService};
        let directory = tempfile::tempdir().expect("dato de prueba");
        let cache = directory.path().join("cache");
        for (extension, codec) in [("mp3", "libmp3lame"), ("m4a", "aac"), ("wav", "pcm_s16le")] {
            let source = directory.path().join(format!("source.{extension}"));
            assert!(
                Command::new("ffmpeg")
                    .args([
                        "-nostdin",
                        "-v",
                        "error",
                        "-f",
                        "lavfi",
                        "-i",
                        "sine=frequency=440:duration=0.1",
                        "-c:a",
                        codec
                    ])
                    .arg(&source)
                    .status()
                    .expect("dato de prueba")
                    .success()
            );
            let before = std::fs::read(&source).expect("dato de prueba");
            let lyrics = "Primera l\u{00ed}nea\nSegunda canci\u{00f3}n";
            let copy = super::lyrics_copy(&source, extension, lyrics, &cache)
                .expect("dato de prueba")
                .expect("dato de prueba");
            assert_eq!(
                LoftyMetadataService
                    .read_initial_tags(&copy)
                    .expect("dato de prueba")
                    .metadata
                    .lyrics
                    .as_deref(),
                Some(lyrics)
            );
            assert_eq!(std::fs::read(&source).expect("dato de prueba"), before);
            assert_eq!(
                super::lyrics_copy(&source, extension, lyrics, &cache).expect("dato de prueba"),
                Some(copy.clone())
            );
            let changed = super::lyrics_copy(&source, extension, "Otra letra", &cache)
                .expect("dato de prueba")
                .expect("dato de prueba");
            assert_ne!(changed, copy);
            assert_eq!(
                LoftyMetadataService
                    .read_initial_tags(&changed)
                    .expect("dato de prueba")
                    .metadata
                    .lyrics
                    .as_deref(),
                Some("Otra letra")
            );
            assert_eq!(
                super::lyrics_copy(&source, extension, "", &cache).expect("dato de prueba"),
                None
            );
        }
    }

    #[test]
    fn un_flac_se_convierte_a_alac() {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            return;
        }
        let dir = tempfile::tempdir().expect("tmp");
        let flac = dir.path().join("prueba.flac");
        let ok = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1",
            ])
            .arg(&flac)
            .status()
            .expect("ffmpeg");
        assert!(ok.success());
        let m4a = dir.path().join("salida.m4a");
        transcode(&flac, &m4a, true, 44_100).expect("convierte");
        let codec = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "a:0",
                "-show_entries",
                "stream=codec_name",
            ])
            .args(["-of", "csv=p=0"])
            .arg(&m4a)
            .output()
            .expect("ffprobe");
        assert_eq!(String::from_utf8_lossy(&codec.stdout).trim(), "alac");
    }

    #[test]
    fn sound_check_como_libgpod() {
        use super::sound_check;
        // Ya en −16 LUFS: sin cambio (1000).
        assert_eq!(sound_check(-16.0), 1000);
        // 10 dB más fuerte: bajar 10 dB → 10 000.
        assert_eq!(sound_check(-6.0), 10_000);
        // 10 dB más quieta: subir 10 dB → 100.
        assert_eq!(sound_check(-26.0), 100);
        assert_eq!(sound_check(f32::NAN), 0);
    }

    #[test]
    fn la_frecuencia_baja_a_la_de_su_familia() {
        use super::ipod_sample_rate;
        assert_eq!(ipod_sample_rate(44_100), 44_100);
        assert_eq!(ipod_sample_rate(48_000), 48_000);
        assert_eq!(ipod_sample_rate(88_200), 44_100);
        assert_eq!(ipod_sample_rate(176_400), 44_100);
        assert_eq!(ipod_sample_rate(96_000), 48_000);
        assert_eq!(ipod_sample_rate(192_000), 48_000);
        assert_eq!(ipod_sample_rate(32_000), 32_000);
    }

    /// Un FLAC de 24 bits y 96 kHz sale como ALAC de 16 bits y 48 kHz.
    #[test]
    fn un_flac_hires_queda_en_el_maximo_del_ipod() {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            return;
        }
        let dir = tempfile::tempdir().expect("tmp");
        let flac = dir.path().join("hires.flac");
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:duration=1:sample_rate=96000"
                ])
                .args(["-sample_fmt", "s32", "-bits_per_raw_sample", "24"])
                .arg(&flac)
                .status()
                .expect("ffmpeg")
                .success()
        );
        let m4a = dir.path().join("salida.m4a");
        transcode(&flac, &m4a, true, super::ipod_sample_rate(96_000)).expect("convierte");
        let info = Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", "a:0"])
            .args([
                "-show_entries",
                "stream=codec_name,sample_rate,sample_fmt",
                "-of",
                "csv=p=0",
            ])
            .arg(&m4a)
            .output()
            .expect("ffprobe");
        assert_eq!(
            String::from_utf8_lossy(&info.stdout).trim(),
            "alac,s16p,48000"
        );
    }

    #[test]
    fn lo_que_el_ipod_reproduce_no_se_convierte() {
        for extension in ["mp3", "m4a"] {
            assert!(PLAYABLE.contains(&extension));
        }
        for extension in ["flac", "ogg", "opus"] {
            assert!(!PLAYABLE.contains(&extension));
        }
        assert!(LOSSLESS.contains(&"flac"));
        assert!(!LOSSLESS.contains(&"opus"));
    }

    fn make_test_track(
        path: &std::path::Path,
        ext: &str,
        rate: u32,
        kbps: Option<u32>,
    ) -> sustain_device_sync::SyncInputTrack {
        sustain_device_sync::SyncInputTrack {
            track_id: sustain_domain::TrackId::new(1).expect("id"),
            source_path: path.to_path_buf(),
            extension: ext.to_owned(),
            sample_rate_hz: rate,
            bit_depth: 16,
            bitrate_kbps: kbps,
            duration_ms: 1000,
            title: "Prueba".into(),
            artist: "Artista".into(),
            album: "Álbum".into(),
            album_artist: None,
            genre: None,
            composer: None,
            comment: None,
            sort_title: None,
            sort_artist: None,
            sort_album: None,
            sort_album_artist: None,
            sort_composer: None,
            compilation: false,
            track_number: Some(1),
            track_total: Some(1),
            disc_number: None,
            disc_total: None,
            year: Some(2026),
            rating: 0,
            album_rating: 0,
            bpm: None,
            key: None,
            date_added: None,
            lyrics: None,
            fallback_artwork_path: None,
            plays: Default::default(),
            podcast: None,
            source: sustain_device_sync::SourceSnapshot::provisional(
                sustain_domain::SourceFileStat {
                    device: 0,
                    inode: 0,
                    size_bytes: 0,
                    modified_at_ns: 0,
                    changed_at_ns: 0,
                },
            ),
            manifest_source_state: None,
        }
    }

    #[test]
    fn regresion_silencio_casi_silencio_multicanal_mono_rate0_y_danado() {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            return;
        }
        let dir = tempfile::tempdir().expect("tmp");

        // 1. Silencio puro: measured_sound_check devuelve Ok(0) y shuffle no aborta.
        let silent = dir.path().join("silencio.wav");
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "anullsrc=r=44100:cl=stereo:d=1"
                ])
                .arg(&silent)
                .status()
                .expect("ffmpeg")
                .success()
        );
        assert_eq!(
            super::measured_sound_check(&silent).expect("silencio ok"),
            0
        );
        let mut t_silent = make_test_track(&silent, "wav", 0, None);
        assert!(
            super::convert_for_shuffle(&mut t_silent, Some(128), None).expect("shuffle silencio")
        );
        assert_eq!(t_silent.plays.sound_check, 0);

        // 2. Casi silencio (-65 LUFS): ganancia acotada a +20 dB y no aborta.
        let quiet = dir.path().join("casi_silencio.wav");
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:sample_rate=44100:duration=1",
                    "-af",
                    "volume=-62dB",
                ])
                .arg(&quiet)
                .status()
                .expect("ffmpeg")
                .success()
        );
        let mut report = crate::ipod_audio_engine::AudioConversionReport::default();
        let mut t_quiet = make_test_track(&quiet, "wav", 44_100, None);
        super::convert_for_shuffle_with_options(
            &mut t_quiet,
            Some(128),
            None,
            &|| false,
            Some(&mut report),
        )
        .expect("shuffle casi silencio");
        let rec = report.records.last().expect("registro");
        assert!(rec.applied_gain_db.unwrap_or(0.0) <= 20.0 + 1e-6);

        // 3. Multicanal 5.1 a 96 kHz -> baja a estéreo (2 canales) y 48 kHz (ALAC) o 44.1 kHz (shuffle).
        let multi = dir.path().join("multi51.flac");
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:sample_rate=96000:duration=1",
                    "-ac",
                    "6",
                ])
                .arg(&multi)
                .status()
                .expect("ffmpeg")
                .success()
        );
        let alac_out = dir.path().join("multi_alac.m4a");
        transcode(&multi, &alac_out, true, super::ipod_sample_rate(96_000)).expect("alac 5.1->2");
        let probe = crate::ipod_audio_engine::probe_audio_file(&alac_out).expect("probe");
        assert_eq!(probe.channels, 2);
        assert_eq!(probe.sample_rate_hz, 48_000);
        assert_eq!(probe.codec_name, "alac");

        // 4. Mono conserva mono (1 canal).
        let mono = dir.path().join("mono.wav");
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:sample_rate=44100:duration=1",
                    "-ac",
                    "1"
                ])
                .arg(&mono)
                .status()
                .expect("ffmpeg")
                .success()
        );
        let mut t_mono = make_test_track(&mono, "wav", 44_100, None);
        super::convert_for_shuffle(&mut t_mono, Some(128), None).expect("shuffle mono");
        let probe_mono =
            crate::ipod_audio_engine::probe_audio_file(&t_mono.source_path).expect("probe mono");
        assert_eq!(probe_mono.channels, 1);
        assert_eq!(probe_mono.sample_rate_hz, 44_100);

        // 5. Archivo dañado -> falla limpiamente sin publicar.
        let broken = dir.path().join("danado.flac");
        std::fs::write(&broken, b"esto no es audio valido").expect("escribe dañado");
        let mut t_broken = make_test_track(&broken, "flac", 44_100, None);
        assert!(super::convert_for_ipod(&mut t_broken, Some(128)).is_err());

        // 6. Etiquetas viejas/contradictorias (iTunNORM / REPLAYGAIN) -> bloquean copia directa y se eliminan.
        let tagged = dir.path().join("tagged.m4a");
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-nostdin", "-v", "error", "-f", "lavfi", "-i",
                    "sine=frequency=440:sample_rate=44100:duration=1",
                    "-af", "volume=-13dB",
                    "-c:a", "aac", "-b:a", "128k",
                    "-metadata", "iTunNORM= 00001000 00001000 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000",
                    "-metadata", "REPLAYGAIN_TRACK_GAIN=-9.50 dB",
                    "-movflags", "use_metadata_tags",
                    "-f", "ipod",
                ])
                .arg(&tagged)
                .status()
                .expect("ffmpeg")
                .success()
        );
        let mut t_tagged = make_test_track(&tagged, "m4a", 44_100, Some(128));
        assert!(
            crate::ipod_audio_engine::probe_audio_file(&tagged)
                .expect("etiquetas realmente escritas")
                .has_conflicting_gain_tags
        );
        let converted = super::convert_for_shuffle(&mut t_tagged, Some(128), Some(-16.0))
            .expect("shuffle tagged");
        assert!(
            converted,
            "debe recodificar si tiene etiquetas de ganancia conflictivas"
        );
        let probe_clean =
            crate::ipod_audio_engine::probe_audio_file(&t_tagged.source_path).expect("probe clean");
        assert!(!probe_clean.has_conflicting_gain_tags);

        // 7. Cancelación durante transcodificación responde rápido y devuelve error.
        let mut t_cancel = make_test_track(&mono, "wav", 44_100, None);
        assert!(
            super::convert_for_ipod_with_options(&mut t_cancel, Some(128), &|| true, None).is_err()
        );
    }
}
