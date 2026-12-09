// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Sustain300e: voces de VoiceOver para el iPod shuffle, con síntesis local en español (sin Internet).
//!
//! Usa Piper con voz mexicana (`<datos>/piper`, o `SUSTAIN300E_PIPER`; voz `SUSTAIN300E_PIPER_VOZ`, por omisión
//! `es_MX-claude-high`, elegida el 27 nov) y, si no está, `pico2wave` (es-ES) o `espeak-ng` (es-419). El WAV de cada texto se guarda en una caché
//! (`$SUSTAIN300E_DIR/voiceover`, o `<datos>/voiceover`) para no volver a sintetizarlo.
//!
//! Cada WAV generado se normaliza linealmente a −16 LUFS con techo −1.0 dBTP (sin compresión ni
//! alterar la voz), midiendo el resultado final, y la clave de caché incluye el sintetizador activo.

use std::path::{Path, PathBuf};
use std::process::Command;

const VOICEOVER_TARGET_LUFS: f32 = -16.0;
const VOICEOVER_PRE_CEILING_DB: f64 = -1.5;
const VOICEOVER_POST_CEILING_DB: f64 = -1.0;
const VOICEOVER_MAX_GAIN_DB: f64 = 20.0;
const VOICEOVER_CACHE_VERSION: &str = "norm-v2";

fn cache_dir() -> PathBuf {
    std::env::var_os("SUSTAIN300E_DIR")
        .map(PathBuf::from)
        .or_else(|| sustain_domain::identity::data_dir())
        .unwrap_or_else(std::env::temp_dir)
        .join("voiceover")
}

/// Sustain300e: identifica qué sintetizador está disponible para incluirlo en la clave de caché.
fn active_synthesizer(language: Option<&str>) -> &'static str {
    let dir = piper_dir();
    if dir.join("venv/bin/piper").is_file() && piper_model_for_language(&dir, language).is_some() {
        return "piper";
    }
    if Command::new("pico2wave").arg("--help").output().is_ok() {
        return "pico2wave";
    }
    "espeak-ng"
}

fn key(text: &str, language: Option<&str>, synth: &str) -> String {
    use sha2::{Digest, Sha256};
    let lang = language.unwrap_or("es_MX");
    let digest = Sha256::digest(
        format!(
            "{VOICEOVER_CACHE_VERSION}:{VOICEOVER_TARGET_LUFS}:{VOICEOVER_PRE_CEILING_DB}:{VOICEOVER_POST_CEILING_DB}:{VOICEOVER_MAX_GAIN_DB}\u{1f}{synth}\u{1f}{lang}\u{1f}{}\u{1f}{}\u{1f}{text}",
            voice_name(),
            speed()
        )
        .as_bytes(),
    );
    digest.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// El WAV (PCM 16 bits, mono) que dice `text`, o `None` si no hay sintetizador o falla.
#[allow(dead_code)]
pub(crate) fn speak(text: &str) -> Option<Vec<u8>> {
    speak_with_language(text, None)
}

/// Sustain300e: sintetiza `text` en el idioma elegido (`es_MX`, `es_ES`, `en_US`, etc.).
pub(crate) fn speak_with_language(text: &str, language: Option<&str>) -> Option<Vec<u8>> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let dir = cache_dir();
    let expected_synth = active_synthesizer(language);
    let cache_key = key(text, language, expected_synth);
    let cached = dir.join(format!("{cache_key}.wav"));
    if let Ok(bytes) = std::fs::read(&cached) {
        return Some(bytes);
    }
    std::fs::create_dir_all(&dir).ok()?;
    let pid = std::process::id();
    let raw_partial = dir.join(format!("{cache_key}.{pid}.raw.wav"));
    let norm_partial = dir.join(format!("{cache_key}.{pid}.norm.wav"));
    let (pico_lang, espeak_lang) = synthesizer_langs(language);
    let actual_synth = if piper(text, &raw_partial, language) {
        Some("piper")
    } else if Command::new("pico2wave")
        .args(["-l", pico_lang, "-w"])
        .arg(&raw_partial)
        .arg("--")
        .arg(text)
        .output()
        .is_ok_and(|out| out.status.success())
    {
        Some("pico2wave")
    } else if Command::new("espeak-ng")
        .args(["-v", espeak_lang, "-s", "150", "-w"])
        .arg(&raw_partial)
        .arg("--")
        .arg(text)
        .output()
        .is_ok_and(|out| out.status.success())
    {
        Some("espeak-ng")
    } else {
        None
    };

    let Some(actual_synth) = actual_synth else {
        let _ = std::fs::remove_file(&raw_partial);
        return None;
    };

    // Sustain300e: no publicar ni cachear audio sin normalizar bajo esta receta.
    if normalize_voiceover_wav(&raw_partial, &norm_partial).is_err() {
        let _ = std::fs::remove_file(&raw_partial);
        let _ = std::fs::remove_file(&norm_partial);
        return None;
    }
    let final_source = &norm_partial;

    // Usar la clave del sintetizador que realmente generó el WAV (no envenenar la clave de Piper).
    let actual_key = key(text, language, actual_synth);
    let actual_cached = dir.join(format!("{actual_key}.wav"));
    let renamed = std::fs::rename(final_source, &actual_cached).is_ok();
    let _ = std::fs::remove_file(&raw_partial);
    let _ = std::fs::remove_file(&norm_partial);
    if !renamed {
        return None;
    }
    std::fs::read(&actual_cached).ok()
}

/// Sustain300e: normaliza linealmente un WAV de VoiceOver a −16 LUFS (techo −1 dBTP) y mide el resultado.
pub(crate) fn normalize_voiceover_wav(
    input: &Path,
    output: &Path,
) -> Result<(Option<f32>, f64), String> {
    let (lufs, peak) = measure_wav_loudness_peak(input)?;
    let mut gain_db = match lufs.filter(|v| v.is_finite()) {
        Some(level) => {
            let desired = f64::from(VOICEOVER_TARGET_LUFS - level)
                .clamp(-VOICEOVER_MAX_GAIN_DB, VOICEOVER_MAX_GAIN_DB);
            if peak.is_finite() {
                desired.min(
                    (VOICEOVER_PRE_CEILING_DB - peak)
                        .clamp(-VOICEOVER_MAX_GAIN_DB, VOICEOVER_MAX_GAIN_DB),
                )
            } else {
                0.0
            }
        }
        None => 0.0,
    };

    for attempt in 0..3 {
        let status = Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-y", "-threads", "1", "-i"])
            .arg(input)
            .args([
                "-af",
                &format!("volume={gain_db:.4}dB"),
                "-c:a",
                "pcm_s16le",
                "-ac",
                "1",
            ])
            .arg(output)
            .status()
            .map_err(|e| format!("no pude ejecutar ffmpeg para VoiceOver: {e}"))?;
        if !status.success() {
            return Err("ffmpeg falló al normalizar VoiceOver".into());
        }
        let (after_lufs, after_peak) = measure_wav_loudness_peak(output)?;
        if !after_peak.is_finite() || after_peak <= VOICEOVER_POST_CEILING_DB {
            return Ok((after_lufs, after_peak));
        }
        if attempt == 2 {
            break;
        }
        gain_db -= (after_peak - VOICEOVER_POST_CEILING_DB) + 0.4;
    }
    Err("no se pudo normalizar VoiceOver".into())
}

fn measure_wav_loudness_peak(path: &Path) -> Result<(Option<f32>, f64), String> {
    // Sustain300e: R128 necesita 400 ms; rellenar solo el análisis de frases cortas.
    let out = Command::new("ffmpeg")
        .args(["-nostdin", "-hide_banner", "-threads", "1", "-i"])
        .arg(path)
        .args([
            "-af",
            "apad=whole_dur=0.4,ebur128=peak=true",
            "-f",
            "null",
            "-",
        ])
        .output()
        .map_err(|e| format!("no pude medir VoiceOver: {e}"))?;
    if !out.status.success() {
        return Err("ffmpeg ebur128 falló en VoiceOver".into());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let lufs = stderr
        .lines()
        .filter_map(|line| line.trim().strip_prefix("I:"))
        .filter_map(|val| val.split_whitespace().next()?.parse::<f32>().ok())
        .rfind(|v| v.is_finite());
    let peak = stderr
        .lines()
        .filter_map(|line| line.trim().strip_prefix("Peak:"))
        .filter_map(|val| val.split_whitespace().next()?.parse::<f64>().ok())
        .rfind(|v| v.is_finite() || *v == f64::NEG_INFINITY)
        .ok_or_else(|| "ffmpeg no informó pico verdadero de VoiceOver".to_owned())?;
    let lufs = if peak.is_finite() { lufs } else { None };
    Ok((lufs, peak))
}

/// Sustain300e: mapea el código de idioma de VoiceOver a los códigos de `pico2wave` y `espeak-ng`.
fn synthesizer_langs(language: Option<&str>) -> (&'static str, &'static str) {
    match language.unwrap_or("es_MX") {
        "es_ES" => ("es-ES", "es"),
        "en_US" => ("en-US", "en-us"),
        "en_GB" => ("en-GB", "en-gb"),
        "fr_FR" => ("fr-FR", "fr"),
        "de_DE" => ("de-DE", "de"),
        "it_IT" => ("it-IT", "it"),
        "pt_BR" => ("es-ES", "pt-br"),
        "ja_JP" => ("en-US", "ja"),
        _ => ("es-ES", "es-419"),
    }
}

fn piper_dir() -> PathBuf {
    std::env::var_os("SUSTAIN300E_PIPER")
        .map(PathBuf::from)
        .or_else(|| sustain_domain::identity::data_dir().map(|root| root.join("piper")))
        .unwrap_or_default()
}

/// Velocidad de Piper (`--length-scale`: menos es más rápido). Configurable por el usuario.
fn speed() -> String {
    std::env::var("SUSTAIN300E_PIPER_VELOCIDAD").unwrap_or_else(|_| "0.85".to_owned())
}

fn voice_name() -> String {
    std::env::var("SUSTAIN300E_PIPER_VOZ").unwrap_or_else(|_| "es_MX-claude-high".to_owned())
}

/// Piper lee el texto por la entrada estándar y escribe el WAV.
fn piper(text: &str, out: &std::path::Path, language: Option<&str>) -> bool {
    use std::io::Write as _;
    let dir = piper_dir();
    let model = piper_model_for_language(&dir, language);
    let Some(model) = model else {
        return false;
    };
    let Ok(mut child) = Command::new(dir.join("venv/bin/piper"))
        .arg("-m")
        .arg(&model)
        .arg("--length-scale")
        .arg(speed())
        .arg("-f")
        .arg(out)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    child.wait().is_ok_and(|status| status.success()) && out.is_file()
}

/// Sustain300e: elige el modelo `.onnx` de Piper para `language` (por defecto `es_MX-claude-high`;
/// para otros idiomas busca un `.onnx` cuyo nombre comience por el código de idioma).
fn piper_model_for_language(dir: &std::path::Path, language: Option<&str>) -> Option<PathBuf> {
    let lang = language.unwrap_or("es_MX");
    if lang == "es_MX" {
        let default_model = dir.join(format!("{}.onnx", voice_name()));
        if default_model.is_file() {
            return Some(default_model);
        }
    }
    let prefix = format!("{lang}-");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return None;
    };
    entries.flatten().map(|e| e.path()).find(|path| {
        path.extension().and_then(|e| e.to_str()) == Some("onnx")
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| name.starts_with(&prefix))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clave_de_cache_distingue_sintetizador() {
        assert_ne!(
            key("Hola mundo", Some("es_MX"), "piper"),
            key("Hola mundo", Some("es_MX"), "espeak-ng")
        );
    }

    #[test]
    fn normaliza_wav_de_voiceover_a_nivel_de_musica() {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            return;
        }
        let dir = tempfile::tempdir().expect("tmp");
        let raw = dir.path().join("raw.wav");
        let norm = dir.path().join("norm.wav");
        // Sustain300e: señal normal y señal que exige más de +20 dB; la segunda
        // debe quedar por debajo del objetivo para respetar el tope de ganancia.
        for (volume, duration) in [
            ("volume=-10dB", "1"),
            ("volume=-20dB", "1"),
            ("volume=-10dB", "0.2"),
        ] {
            assert!(
                Command::new("ffmpeg")
                    .args([
                        "-nostdin",
                        "-v",
                        "error",
                        "-y",
                        "-f",
                        "lavfi",
                        "-i",
                        &format!("sine=frequency=440:sample_rate=22050:duration={duration}"),
                        "-af",
                        volume,
                        "-c:a",
                        "pcm_s16le",
                        "-ac",
                        "1",
                    ])
                    .arg(&raw)
                    .status()
                    .expect("ffmpeg")
                    .success()
            );
            let before = measure_wav_loudness_peak(&raw)
                .expect("mide origen")
                .0
                .expect("LUFS");
            let (lufs, peak) = normalize_voiceover_wav(&raw, &norm).expect("normaliza");
            let lufs = lufs.expect("lufs finito");
            eprintln!("VoiceOver {duration}s, {volume}: {before} → {lufs} LUFS; pico {peak} dBTP");
            let expected = VOICEOVER_TARGET_LUFS.min(before + VOICEOVER_MAX_GAIN_DB as f32);
            assert!(
                (lufs - expected).abs() <= 0.3,
                "LUFS {lufs}, esperado {expected}"
            );
            assert!(peak <= -1.0, "pico excedido: {peak}");
        }
    }
}
