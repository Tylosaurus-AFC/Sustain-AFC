// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Sustain300e: motor modular de conversión, normalización y verificación de audio para iPod.
//!
//! Separa:
//! - Selección y ejecución de codificadores AAC-LC (`fdkaac` externo si está instalado,
//!   o `ffmpeg` nativo con `twoloop`, sin PNS ni Intensity Stereo).
//! - Sondeo (`ffprobe`), medición BS.1770 (`ebur128=peak=true`) y verificación obligatoria
//!   posterior de cada copia.
//! - Ejecución cancelable de subprocesos (mata al hijo si la sincronización se cancela).
//! - Informe consultable en JSON con mediciones antes/después por pista.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

use serde_json::{Value, json};

/// Techo de pico verdadero antes de codificar a AAC (dBTP).
pub(crate) const PRE_ENCODE_PEAK_CEILING_DB: f64 = -2.0;
/// Techo máximo de pico verdadero permitido tras decodificar el AAC (dBTP).
pub(crate) const POST_DECODE_PEAK_CEILING_DB: f64 = -1.0;
/// Ganancia máxima aplicable en normalización lineal (±20 dB).
pub(crate) const MAX_GAIN_DB: f64 = 20.0;
/// Objetivo de sonoridad por omisión (LUFS), equivalente a Sound Check moderno.
pub(crate) const DEFAULT_TARGET_LUFS: f32 = -16.0;
/// Versión de la receta del motor de audio; cambiarla invalida solo copias incompatibles.
pub(crate) const AUDIO_RECIPE_VERSION: &str = "m3";

/// Etiquetas de volumen/gapless heredadas que nunca deben copiarse del original al archivo convertido.
pub(crate) const STRIPPED_METADATA_KEYS: &[&str] = &[
    "iTunNORM",
    "iTunSMPB",
    "REPLAYGAIN_TRACK_GAIN",
    "REPLAYGAIN_TRACK_PEAK",
    "REPLAYGAIN_ALBUM_GAIN",
    "REPLAYGAIN_ALBUM_PEAK",
    "REPLAYGAIN_REFERENCE_LOUDNESS",
    "REPLAYGAIN_MINMAX",
    "REPLAYGAIN_ALBUM_MINMAX",
    "replaygain_track_gain",
    "replaygain_track_peak",
    "replaygain_album_gain",
    "replaygain_album_peak",
    "replaygain_reference_loudness",
    "R128_TRACK_GAIN",
    "R128_ALBUM_GAIN",
    "r128_track_gain",
    "r128_album_gain",
];

/// Elección de codificador AAC-LC por configuración o variable de entorno.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AacEncoderChoice {
    Auto,
    FdkAac,
    Ffmpeg,
}

impl AacEncoderChoice {
    pub(crate) fn from_env() -> Self {
        match std::env::var("SUSTAIN300E_AAC_ENCODER")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "fdkaac" | "fdk" => Self::FdkAac,
            "ffmpeg" | "aac" | "native" => Self::Ffmpeg,
            _ => Self::Auto,
        }
    }
}

/// Configuración activa del motor de audio para iPod.
#[derive(Clone, Debug)]
pub(crate) struct AudioEngineConfig {
    pub(crate) encoder_choice: AacEncoderChoice,
    pub(crate) target_lufs: f32,
    pub(crate) pre_encode_peak_ceiling_db: f64,
    pub(crate) post_decode_peak_ceiling_db: f64,
    pub(crate) limiter_enabled: bool,
}

impl AudioEngineConfig {
    pub(crate) fn from_env() -> Self {
        let target_lufs = std::env::var("SUSTAIN300E_TARGET_LUFS")
            .ok()
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && (-30.0..=-6.0).contains(v))
            .unwrap_or(DEFAULT_TARGET_LUFS);
        let limiter_enabled = std::env::var("SUSTAIN300E_AUDIO_LIMITER")
            .ok()
            .is_some_and(|v| {
                matches!(
                    v.trim().to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes" | "si"
                )
            });
        Self {
            encoder_choice: AacEncoderChoice::from_env(),
            target_lufs,
            pre_encode_peak_ceiling_db: PRE_ENCODE_PEAK_CEILING_DB,
            post_decode_peak_ceiling_db: POST_DECODE_PEAK_CEILING_DB,
            limiter_enabled,
        }
    }

    /// Identidad estable de la receta activa (para la clave de caché).
    pub(crate) fn recipe_key(&self, encoder: &dyn AacEncoder) -> String {
        format!(
            "{}:{}:{}:lufs{:.1}:pre{:.1}:post{:.1}:lim{}",
            AUDIO_RECIPE_VERSION,
            encoder.id(),
            encoder.version_token(),
            self.target_lufs,
            self.pre_encode_peak_ceiling_db,
            self.post_decode_peak_ceiling_db,
            u8::from(self.limiter_enabled),
        )
    }
}

/// Datos de reproducción sin pausas medidos de la copia (`iTunSMPB`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GaplessInfo {
    pub(crate) pregap: u32,
    pub(crate) postgap: u32,
    pub(crate) sample_count: u64,
}

/// Información estructural obtenida con `ffprobe`.
#[derive(Clone, Debug)]
pub(crate) struct AudioProbe {
    pub(crate) codec_name: String,
    pub(crate) profile: Option<String>,
    pub(crate) sample_rate_hz: u32,
    pub(crate) channels: u8,
    pub(crate) bitrate_kbps: Option<u32>,
    pub(crate) duration_secs: Option<f64>,
    pub(crate) has_conflicting_gain_tags: bool,
    #[allow(dead_code)]
    pub(crate) gapless: Option<GaplessInfo>,
}

/// Medición BS.1770 integrada y pico verdadero.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LoudnessPeak {
    /// `None` si la pista es silencio puro (`-inf` LUFS).
    pub(crate) integrated_lufs: Option<f32>,
    /// Pico verdadero en dBTP (`f64::NEG_INFINITY` en silencio puro).
    pub(crate) true_peak_db: f64,
}

/// Resultado verificado de una copia convertida.
#[derive(Clone, Debug)]
pub(crate) struct CopyVerification {
    pub(crate) probe: AudioProbe,
    pub(crate) loudness: LoudnessPeak,
}

/// Petición de codificación AAC-LC para un backend modular.
pub(crate) struct AacEncodeRequest<'a> {
    pub(crate) source: &'a Path,
    pub(crate) output: &'a Path,
    pub(crate) staging_dir: &'a Path,
    pub(crate) bitrate_kbps: u32,
    pub(crate) sample_rate_hz: u32,
    pub(crate) channels: u8,
    pub(crate) gain_db: f64,
    pub(crate) limiter: bool,
    pub(crate) preserve_artwork: bool,
}

/// Interfaz modular de codificadores AAC-LC.
pub(crate) trait AacEncoder: Send + Sync {
    fn id(&self) -> &'static str;
    fn version(&self) -> String;
    fn version_token(&self) -> String {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(self.version().as_bytes());
        digest.iter().take(4).map(|b| format!("{b:02x}")).collect()
    }
    fn encode(
        &self,
        req: &AacEncodeRequest<'_>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), String>;
}

/// Ejecuta un subproceso permitiendo cancelación limpia (mata al hijo si `cancelled()` es true).
pub(crate) fn run_command_cancellable(
    command: &mut Command,
    cancelled: &dyn Fn() -> bool,
) -> Result<Output, String> {
    if cancelled() {
        return Err("operación cancelada".into());
    }
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| format!("no pude iniciar subproceso: {error}"))?;

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let stdout_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut pipe) = stdout_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });
    let stderr_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut pipe) = stderr_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });

    let status = loop {
        if cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = stdout_thread.join();
            let _ = stderr_thread.join();
            return Err("operación cancelada".into());
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("error esperando subproceso: {error}"));
            }
        }
    };

    let stdout = stdout_thread.join().unwrap_or_default();
    let stderr = stderr_thread.join().unwrap_or_default();
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

/// Construye la cadena de filtros de audio (ganancia lineal + limitador opcional desactivado por omisión).
pub(crate) fn build_audio_filter(gain_db: f64, limiter: bool) -> String {
    if limiter {
        format!("volume={gain_db:.6}dB,alimiter=limit=-1.5dB:attack=5:release=50")
    } else {
        format!("volume={gain_db:.6}dB")
    }
}

/// Añade argumentos a `ffmpeg` para eliminar etiquetas heredadas de ganancia y gapless.
pub(crate) fn append_strip_gain_metadata_args(command: &mut Command) {
    for key in STRIPPED_METADATA_KEYS {
        command.args(["-metadata", &format!("{key}=")]);
    }
}

/// Codificador AAC-LC nativo de FFmpeg (`twoloop`, sin PNS ni Intensity Stereo).
pub(crate) struct FfmpegAacEncoder;

impl FfmpegAacEncoder {
    fn detected_version() -> String {
        static VERSION: OnceLock<String> = OnceLock::new();
        VERSION
            .get_or_init(|| {
                Command::new("ffmpeg")
                    .arg("-version")
                    .output()
                    .ok()
                    .and_then(|out| {
                        String::from_utf8_lossy(&out.stdout)
                            .lines()
                            .next()
                            .map(|line| line.trim().to_owned())
                    })
                    .unwrap_or_else(|| "ffmpeg-desconocido".to_owned())
            })
            .clone()
    }
}

impl AacEncoder for FfmpegAacEncoder {
    fn id(&self) -> &'static str {
        "ffmpeg-aac"
    }

    fn version(&self) -> String {
        Self::detected_version()
    }

    fn encode(
        &self,
        req: &AacEncodeRequest<'_>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        let mut command = super::ipod_transcode::ffmpeg_cmd();
        command
            .args(["-nostdin", "-v", "error", "-y", "-threads", "1", "-i"])
            .arg(req.source)
            .args(["-map", "0:a:0"]);
        if req.preserve_artwork {
            command.args([
                "-map",
                "0:v?",
                "-c:v",
                "copy",
                "-disposition:v",
                "attached_pic",
            ]);
        } else {
            command.arg("-vn");
        }
        command.args(["-map_metadata", "0"]);
        append_strip_gain_metadata_args(&mut command);
        let filter = build_audio_filter(req.gain_db, req.limiter);
        command
            .args(["-af", &filter])
            .args([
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
            ])
            .arg(format!("{}k", req.bitrate_kbps))
            .args([
                "-ar",
                &req.sample_rate_hz.to_string(),
                "-ac",
                &req.channels.to_string(),
                "-f",
                "ipod",
            ])
            .arg(req.output);

        let output = run_command_cancellable(&mut command, cancelled)?;
        if !output.status.success() {
            return Err(format!(
                "ffmpeg-aac no pudo convertir {}: {}",
                req.source.display(),
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(())
    }
}

/// Codificador AAC-LC externo `fdkaac` (Debian contrib; biblioteca en non-free).
pub(crate) struct FdkAacEncoder;

impl FdkAacEncoder {
    pub(crate) fn is_available() -> bool {
        Self::detected_version_opt().is_some()
    }

    fn detected_version_opt() -> Option<String> {
        static VERSION: OnceLock<Option<String>> = OnceLock::new();
        VERSION
            .get_or_init(|| {
                // Sustain300e: fdkaac no ofrece --version y --help devuelve 1;
                // la cabecera de ayuda identifica la versión, independientemente del estado.
                let out = Command::new("fdkaac").arg("--help").output().ok()?;
                let text = format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                text.lines()
                    .find(|line| line.starts_with("fdkaac "))
                    .map(|line| line.trim().to_owned())
                    .filter(|s| !s.is_empty())
            })
            .clone()
    }
}

impl AacEncoder for FdkAacEncoder {
    fn id(&self) -> &'static str {
        "fdkaac"
    }

    fn version(&self) -> String {
        Self::detected_version_opt().unwrap_or_else(|| "fdkaac-no-disponible".to_owned())
    }

    fn encode(
        &self,
        req: &AacEncodeRequest<'_>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        let wav_path = req.staging_dir.join("pcm.wav");
        let raw_m4a = req.staging_dir.join("fdkaac.m4a");

        // Paso 1: decodificar y aplicar ganancia lineal / remuestreo / canales a WAV PCM 16-bit.
        let filter = build_audio_filter(req.gain_db, req.limiter);
        let mut decode = super::ipod_transcode::ffmpeg_cmd();
        decode
            .args(["-nostdin", "-v", "error", "-y", "-threads", "1", "-i"])
            .arg(req.source)
            .args(["-map", "0:a:0", "-vn", "-af", &filter])
            .args([
                "-c:a",
                "pcm_s16le",
                "-ar",
                &req.sample_rate_hz.to_string(),
                "-ac",
                &req.channels.to_string(),
            ])
            .arg(&wav_path);
        let out_dec = run_command_cancellable(&mut decode, cancelled)?;
        if !out_dec.status.success() {
            return Err(format!(
                "ffmpeg (decodificación para fdkaac) falló en {}: {}",
                req.source.display(),
                String::from_utf8_lossy(&out_dec.stderr).trim()
            ));
        }

        // Paso 2: codificar AAC-LC con fdkaac (escribe iTunSMPB medido automáticamente).
        let mut fdk = Command::new("fdkaac");
        fdk.args([
            "-p",
            "2",
            "-m",
            "0",
            "-b",
            &(req.bitrate_kbps * 1000).to_string(),
        ]);
        // Sustain300e: receta elegida con las 99 canciones; otras tasas usan su ancho automático.
        if req.bitrate_kbps == 128 {
            fdk.args(["-w", "19000"]);
        }
        fdk.arg("-o").arg(&raw_m4a).arg(&wav_path);
        let out_fdk = run_command_cancellable(&mut fdk, cancelled)?;
        let _ = std::fs::remove_file(&wav_path);
        if !out_fdk.status.success() {
            return Err(format!(
                "fdkaac falló en {}: {}",
                req.source.display(),
                String::from_utf8_lossy(&out_fdk.stderr).trim()
            ));
        }

        // Leer iTunSMPB generado por fdkaac antes de remuxear metadatos y carátula.
        let measured_smpb = probe_raw_itun_smpb(&raw_m4a);

        // Paso 3: copiar metadatos limpios y carátula del original conservando el audio y el iTunSMPB de fdkaac.
        let mut remux = super::ipod_transcode::ffmpeg_cmd();
        remux
            .args(["-nostdin", "-v", "error", "-y", "-threads", "1", "-i"])
            .arg(&raw_m4a)
            .arg("-i")
            .arg(req.source)
            .args(["-map", "0:a:0"]);
        if req.preserve_artwork {
            remux.args([
                "-map",
                "1:v?",
                "-c:v",
                "copy",
                "-disposition:v",
                "attached_pic",
            ]);
        } else {
            remux.arg("-vn");
        }
        remux.args(["-c:a", "copy", "-map_metadata", "1"]);
        append_strip_gain_metadata_args(&mut remux);
        if let Some(smpb) = measured_smpb {
            remux.args(["-metadata", &format!("iTunSMPB={smpb}")]);
        }
        remux.args(["-f", "ipod"]).arg(req.output);

        let out_remux = run_command_cancellable(&mut remux, cancelled)?;
        let _ = std::fs::remove_file(&raw_m4a);
        if !out_remux.status.success() {
            return Err(format!(
                "ffmpeg (remux tras fdkaac) falló en {}: {}",
                req.source.display(),
                String::from_utf8_lossy(&out_remux.stderr).trim()
            ));
        }
        Ok(())
    }
}

/// Selecciona el codificador AAC-LC activo según configuración y disponibilidad.
pub(crate) fn select_aac_encoder(
    config: &AudioEngineConfig,
) -> Result<Box<dyn AacEncoder>, String> {
    match config.encoder_choice {
        AacEncoderChoice::Ffmpeg => Ok(Box::new(FfmpegAacEncoder)),
        AacEncoderChoice::FdkAac => {
            if FdkAacEncoder::is_available() {
                Ok(Box::new(FdkAacEncoder))
            } else {
                Err("se pidió el codificador fdkaac pero no está instalado en PATH".into())
            }
        }
        AacEncoderChoice::Auto => {
            if FdkAacEncoder::is_available() {
                Ok(Box::new(FdkAacEncoder))
            } else {
                Ok(Box::new(FfmpegAacEncoder))
            }
        }
    }
}

/// Sondea el flujo de audio y etiquetas de un archivo con `ffprobe`.
pub(crate) fn probe_audio_file(path: &Path) -> Result<AudioProbe, String> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=codec_name,profile,sample_rate,channels,bit_rate,duration:stream_tags:format=duration,bit_rate:format_tags",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .map_err(|error| format!("no pude ejecutar ffprobe: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "ffprobe falló en {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let json: Value = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("salida JSON inválida de ffprobe: {error}"))?;
    let stream = json
        .get("streams")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .ok_or_else(|| format!("sin flujo de audio en {}", path.display()))?;

    let codec_name = stream
        .get("codec_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let profile = stream
        .get("profile")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let sample_rate_hz = stream
        .get("sample_rate")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    let channels = stream
        .get("channels")
        .and_then(Value::as_u64)
        .and_then(|c| u8::try_from(c).ok())
        .unwrap_or(0);
    let parse_bps = |v: Option<&Value>| {
        v.and_then(Value::as_str)
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|bps| *bps > 0)
            .map(|bps| (bps / 1000) as u32)
    };
    let bitrate_kbps = parse_bps(stream.get("bit_rate"))
        .or_else(|| parse_bps(json.get("format").and_then(|f| f.get("bit_rate"))));
    let parse_dur = |v: Option<&Value>| {
        v.and_then(Value::as_str)
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|d| d.is_finite() && *d >= 0.0)
    };
    let duration_secs = parse_dur(stream.get("duration"))
        .or_else(|| parse_dur(json.get("format").and_then(|f| f.get("duration"))));

    let mut has_conflicting_gain_tags = false;
    let mut raw_smpb = None;
    for tags_obj in [
        stream.get("tags").and_then(Value::as_object),
        json.get("format")
            .and_then(|f| f.get("tags"))
            .and_then(Value::as_object),
    ]
    .into_iter()
    .flatten()
    {
        for (k, v) in tags_obj {
            if is_conflicting_gain_tag(k) && v.as_str().is_some_and(|s| !s.trim().is_empty()) {
                has_conflicting_gain_tags = true;
            }
            if k.eq_ignore_ascii_case("iTunSMPB")
                && let Some(s) = v.as_str()
            {
                raw_smpb = Some(s.to_owned());
            }
        }
    }
    let gapless = raw_smpb.as_deref().and_then(parse_itun_smpb);

    Ok(AudioProbe {
        codec_name,
        profile,
        sample_rate_hz,
        channels,
        bitrate_kbps,
        duration_secs,
        has_conflicting_gain_tags,
        gapless,
    })
}

fn probe_raw_itun_smpb(path: &Path) -> Option<String> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format_tags=iTunSMPB",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
        ])
        .arg(path)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// Comprueba si una clave de metadato representa ganancia heredada conflictiva.
pub(crate) fn is_conflicting_gain_tag(key: &str) -> bool {
    let upper = key.trim().to_ascii_uppercase();
    upper == "ITUNNORM"
        || upper.starts_with("REPLAYGAIN_")
        || upper.starts_with("R128_")
        || upper.ends_with(":ITUNNORM")
        || upper.ends_with(":REPLAYGAIN_TRACK_GAIN")
        || upper.ends_with(":REPLAYGAIN_ALBUM_GAIN")
}

/// Parsea `iTunSMPB` (formato Apple: 12 campos hexadecimales; 2.º=pregap, 3.º=postgap, 4.º=muestras).
pub(crate) fn parse_itun_smpb(raw: &str) -> Option<GaplessInfo> {
    let parts: Vec<&str> = raw.split_whitespace().collect();
    if parts.len() < 4 {
        return None;
    }
    let pregap = u32::from_str_radix(parts[1], 16).ok()?;
    let postgap = u32::from_str_radix(parts[2], 16).ok()?;
    let sample_count = u64::from_str_radix(parts[3], 16).ok()?;
    if sample_count == 0 {
        return None;
    }
    Some(GaplessInfo {
        pregap,
        postgap,
        sample_count,
    })
}

/// Mide sonoridad integrada BS.1770 y pico verdadero decodificando el archivo completo.
/// En silencio puro (`-inf` LUFS), devuelve `integrated_lufs: None` y `true_peak_db: -inf` sin error.
pub(crate) fn measure_loudness_and_peak(
    path: &Path,
    cancelled: &dyn Fn() -> bool,
) -> Result<LoudnessPeak, String> {
    let mut command = super::ipod_transcode::ffmpeg_cmd();
    command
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
        ]);
    let output = run_command_cancellable(&mut command, cancelled)?;
    if !output.status.success() {
        return Err(format!(
            "error decodificando/midiendo {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let true_peak_db = super::ipod_transcode::parse_true_peak(&stderr).ok_or_else(|| {
        format!(
            "ffmpeg no informó pico verdadero válido de {}",
            path.display()
        )
    })?;
    let integrated_lufs = if true_peak_db.is_finite() {
        super::ipod_transcode::parse_integrated_lufs(&stderr)
    } else {
        None
    };
    Ok(LoudnessPeak {
        integrated_lufs,
        true_peak_db,
    })
}

/// Calcula la ganancia lineal (dB) para normalizar al objetivo respetando ±20 dB y techo previo.
/// Devuelve `(ganancia_aplicada_db, limitado_por_picos)`.
pub(crate) fn compute_linear_gain(
    measured_lufs: Option<f32>,
    source_peak_db: f64,
    target_lufs: f32,
    pre_encode_ceiling_db: f64,
) -> (f64, bool) {
    let Some(lufs) = measured_lufs.filter(|v| v.is_finite()) else {
        // Silencio puro: no amplificar ni abortar.
        return (0.0, false);
    };
    let desired = f64::from(target_lufs - lufs).clamp(-MAX_GAIN_DB, MAX_GAIN_DB);
    if !source_peak_db.is_finite() {
        // Pico -inf (silencio): no amplificar sin tope.
        return (0.0, false);
    }
    let max_by_peak = (pre_encode_ceiling_db - source_peak_db).clamp(-MAX_GAIN_DB, MAX_GAIN_DB);
    let applied = desired.min(max_by_peak);
    let peak_limited = applied < desired - 0.05;
    (applied, peak_limited)
}

/// Verificación obligatoria posterior de cada copia convertida.
pub(crate) fn verify_converted_copy(
    source_probe: &AudioProbe,
    target_path: &Path,
    expected_lossless: bool,
    expected_max_peak_db: Option<f64>,
    cancelled: &dyn Fn() -> bool,
) -> Result<CopyVerification, String> {
    let probe = probe_audio_file(target_path)?;
    if expected_lossless {
        if probe.codec_name != "alac" {
            return Err(format!(
                "códec inesperado tras conversión ALAC: {}",
                probe.codec_name
            ));
        }
    } else {
        if probe.codec_name != "aac" {
            return Err(format!(
                "códec inesperado tras conversión AAC: {}",
                probe.codec_name
            ));
        }
        if let Some(ref profile) = probe.profile
            && !profile.eq_ignore_ascii_case("LC")
        {
            return Err(format!("perfil AAC no compatible con iPod: {profile}"));
        }
    }
    if probe.sample_rate_hz == 0 || probe.sample_rate_hz > 48_000 {
        return Err(format!(
            "frecuencia de muestreo fuera de rango: {} Hz",
            probe.sample_rate_hz
        ));
    }
    if probe.channels == 0 || probe.channels > 2 {
        return Err(format!(
            "número de canales no compatible con iPod: {}",
            probe.channels
        ));
    }
    if let (Some(src_dur), Some(dst_dur)) = (source_probe.duration_secs, probe.duration_secs) {
        let diff = (src_dur - dst_dur).abs();
        let tolerance = (src_dur * 0.05).max(2.0);
        if diff > tolerance {
            return Err(format!(
                "duración inconsistente: origen {src_dur:.2}s vs copia {dst_dur:.2}s"
            ));
        }
    }
    let loudness = measure_loudness_and_peak(target_path, cancelled)?;
    if let Some(max_peak) = expected_max_peak_db
        && loudness.true_peak_db.is_finite()
        && loudness.true_peak_db > max_peak
    {
        return Err(format!(
            "pico verdadero {:.2} dBTP excede el techo permitido ({:.2} dBTP)",
            loudness.true_peak_db, max_peak
        ));
    }
    Ok(CopyVerification { probe, loudness })
}

/// Registro por pista en el informe consultable de conversión.
#[derive(Clone, Debug)]
pub(crate) struct TrackConversionRecord {
    pub(crate) source_path: String,
    pub(crate) output_path: Option<String>,
    pub(crate) action: String,
    pub(crate) encoder: String,
    pub(crate) encoder_version: String,
    pub(crate) before_lufs: Option<f32>,
    pub(crate) before_peak_db: Option<f64>,
    pub(crate) before_sample_rate_hz: u32,
    pub(crate) before_channels: u8,
    pub(crate) before_bitrate_kbps: Option<u32>,
    pub(crate) after_lufs: Option<f32>,
    pub(crate) after_peak_db: Option<f64>,
    pub(crate) after_sample_rate_hz: Option<u32>,
    pub(crate) after_channels: Option<u8>,
    pub(crate) after_bitrate_kbps: Option<u32>,
    pub(crate) after_codec: Option<String>,
    pub(crate) after_profile: Option<String>,
    pub(crate) applied_gain_db: Option<f64>,
    pub(crate) attempts: u8,
    pub(crate) peak_limited: bool,
    pub(crate) error: Option<String>,
}

/// Informe consultable de mediciones antes/después (guardado en JSON).
#[derive(Clone, Debug, Default)]
pub(crate) struct AudioConversionReport {
    pub(crate) records: Vec<TrackConversionRecord>,
}

impl AudioConversionReport {
    pub(crate) fn push(&mut self, record: TrackConversionRecord) {
        self.records.push(record);
    }

    pub(crate) fn to_json_value(&self) -> Value {
        let items: Vec<Value> = self
            .records
            .iter()
            .map(|r| {
                json!({
                    "source_path": r.source_path,
                    "output_path": r.output_path,
                    "action": r.action,
                    "encoder": r.encoder,
                    "encoder_version": r.encoder_version,
                    "before": {
                        "lufs": r.before_lufs,
                        "true_peak_db": r.before_peak_db.filter(|v| v.is_finite()),
                        "sample_rate_hz": r.before_sample_rate_hz,
                        "channels": r.before_channels,
                        "bitrate_kbps": r.before_bitrate_kbps,
                    },
                    "after": {
                        "lufs": r.after_lufs,
                        "true_peak_db": r.after_peak_db.filter(|v| v.is_finite()),
                        "sample_rate_hz": r.after_sample_rate_hz,
                        "channels": r.after_channels,
                        "bitrate_kbps": r.after_bitrate_kbps,
                        "codec": r.after_codec,
                        "profile": r.after_profile,
                    },
                    "applied_gain_db": r.applied_gain_db,
                    "attempts": r.attempts,
                    "peak_limited": r.peak_limited,
                    "error": r.error,
                })
            })
            .collect();
        json!({
            "version": 1,
            "tracks": items,
        })
    }

    pub(crate) fn save_atomic(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let staging = tempfile::tempdir_in(path.parent().unwrap_or(Path::new(".")))
            .map_err(|e| e.to_string())?;
        let partial = staging.path().join("informe.json");
        let bytes = serde_json::to_vec_pretty(&self.to_json_value()).map_err(|e| e.to_string())?;
        std::fs::write(&partial, bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&partial, path).map_err(|e| e.to_string())
    }
}

pub(crate) fn default_report_path(cache_dir: &Path) -> PathBuf {
    if let Some(path) = std::env::var_os("SUSTAIN300E_AUDIO_REPORT") {
        PathBuf::from(path)
    } else {
        cache_dir.join("informe-audio.json")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seleccion_automatica_detecta_fdkaac_instalado() {
        // Sustain300e: --help devuelve 1 en fdkaac 1.0.6; eso no significa ausencia.
        let installed = Command::new("fdkaac").arg("--help").output().is_ok();
        let mut config = AudioEngineConfig::from_env();
        config.encoder_choice = AacEncoderChoice::Auto;
        assert_eq!(
            select_aac_encoder(&config).expect("codificador").id(),
            if installed { "fdkaac" } else { "ffmpeg-aac" }
        );
        config.encoder_choice = AacEncoderChoice::Ffmpeg;
        assert_eq!(
            select_aac_encoder(&config).expect("respaldo").id(),
            "ffmpeg-aac"
        );
    }

    #[test]
    fn ganancia_lineal_respeta_tope_silencio_y_picos() {
        // Silencio puro -> 0 dB, no limitado por picos.
        assert_eq!(
            compute_linear_gain(None, f64::NEG_INFINITY, -16.0, -2.0),
            (0.0, false)
        );
        // Casi silencio (-65 LUFS) con pico muy bajo (-50 dBTP) -> tope +20 dB.
        let (gain, limited) = compute_linear_gain(Some(-65.0), -50.0, -16.0, -2.0);
        assert!((gain - 20.0).abs() < 1e-6);
        assert!(!limited);
        // Pista dinámica (-24 LUFS, pico -1 dBTP) -> deseada +8 dB, pero techo -2 dBTP limita a -1 dB.
        let (gain, limited) = compute_linear_gain(Some(-24.0), -1.0, -16.0, -2.0);
        assert!((gain - (-1.0)).abs() < 1e-6);
        assert!(limited);
        // Pista fuerte (-8 LUFS, pico 0 dBTP) -> -8 dB (por debajo del techo -2 dBTP).
        let (gain, limited) = compute_linear_gain(Some(-8.0), 0.0, -16.0, -2.0);
        assert!((gain - (-8.0)).abs() < 1e-6);
        assert!(!limited);
    }

    #[test]
    fn detecta_etiquetas_de_ganancia_conflictivas() {
        assert!(is_conflicting_gain_tag("iTunNORM"));
        assert!(is_conflicting_gain_tag("REPLAYGAIN_TRACK_GAIN"));
        assert!(is_conflicting_gain_tag("replaygain_album_peak"));
        assert!(is_conflicting_gain_tag("R128_TRACK_GAIN"));
        assert!(!is_conflicting_gain_tag("title"));
        assert!(!is_conflicting_gain_tag("iTunSMPB"));
    }

    #[test]
    fn parsea_itun_smpb_valido() {
        let info = parse_itun_smpb(" 00000000 00000840 00000238 00000000000AC440 00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000")
            .expect("iTunSMPB válido");
        assert_eq!(info.pregap, 0x840);
        assert_eq!(info.postgap, 0x238);
        assert_eq!(info.sample_count, 0xAC440);
        assert!(parse_itun_smpb("00000000 00000000 00000000 00000000").is_none());
    }
}
