# Volume: Converting a File Is Not Equalizing Its Loudness

An iPod can accept two songs and play one far louder than the other. Format answers "can it decode this?"; loudness answers "what perceived level does it reach?". The shuffle forced us to separate those two questions. It also showed that a number written into a binary database can look plausible and still behave unexpectedly on firmware.

This chapter describes the code integrated through the audio-engine wrap-up of December 4, 2026. Earlier recipes explain the decisions, not the active parameters. Historical measurements are not a controlled comparison against iTunes.

## Five Quantities Not to Confuse

| Quantity | What it expresses | What it does not prove |
|---|---|---|
| Codec/container | MP3, AAC-LC, ALAC; M4A is a container | An `.m4a` can hold either AAC or ALAC |
| Bitrate, kb/s | Data per second; governs size and compression | 256 kb/s is not louder than 128 kb/s |
| Sample rate and bit depth | Samples per second and PCM resolution | Raising them never recovers lost detail |
| Integrated LUFS | Weighted loudness of the measured audio | Does not describe peaks or dynamics alone |
| True peak, dBTP | Estimated maximum upon signal reconstruction | Samples below 0 dBFS do not prevent inter-sample peaks |

*Clipping* happens when a signal exceeds representable range. A lossy encoder can create peaks higher than the input PCM. That is why the engine measures AAC **after** decoding it. Linear normalization multiplies every sample by the same factor, preserving dynamic proportions. A limiter alters signal crests; here it is off by default as an experimental option.

Library analysis and copy verification are separate paths. `crates/analysis/src/lib.rs` (`Analyzer`) computes BPM, key, acoustics, and waveforms; vendored DSP keeps its own provenance in `crates/dsp/PROVENANCE.md`. Analysis docs distinguish shipped code from proposals and BS.1770 conformance limits. The iPod engine measures copies with FFmpeg `ebur128=peak=true`; it does not treat an earlier analyzer estimate as a certificate for final output. Prior analysis can still supply the LUFS used when preparing shuffle copies.

## What Copies and What Converts

`ConversionPlan` in `crates/app_runtime/src/ipod_transcode.rs` chooses among copy, audio, compact, and video. Outside compact mode, compatible MP3/M4A/M4B/WAV/AIFF up to 48 kHz and 16-bit (per available metadata) take the copy path. Inherited volume tags alone do **not** force re-encoding on Classic/nano: that exception was fixed in `cf7960c`. Wrap-up `2262aed` preserves the standard Classic path; the new normalization engine runs where recompression happens.

Incompatible lossless sources convert to 16-bit ALAC. Higher sample rates keep their family: 88.2/176.4 kHz map to 44.1; 96/192 kHz map to 48. Missing sample rates default to 44.1 kHz. Ogg/Opus and other lossy sources needing conversion transcode to AAC. Re-encoding MP3 to AAC never restores lost quality; compact mode is a space/compatibility trade-off, not an upgrade to the original.

In compact mode, an MP3/AAC source is kept if it meets sample rate and bitrate (up to the chosen rate plus 8 kb/s) and passes reuse checks. Shuffle adds loudness and peak checks. When re-encoded, AAC-LC lands at 44.1 kHz, mono or stereo, at 128/192/256 kb/s per selection (fallback 256 kb/s).

Originals are never modified. The cache keys on path, size, mtime, and recipe; for AAC it folds in encoder, version, and parameters. `CacheSession` pins copies during sync so pruning cannot evict them before they are copied. The default cache cap is 20 GB—a direct fix for a real bug where a lyrics-embedded copy vanished before the copy phase.

```mermaid
flowchart TD
    A[Original] --> B[Plan by model and options]
    B --> C[Compatible copy]
    B --> D[Transcode in private cache]
    D --> E[Decode and measure final copy]
    E --> F{Passes verification?}
    F -->|Yes| G[Publish prepared copy]
    F -->|No| H[Retry for peaks or report error]
    C --> I[Classic and nano: separate Sound Check]
    G --> I
    G --> J[Shuffle: level baked into audio]
```

## Exact Shuffle Gain

In `compute_linear_gain`, given finite LUFS `L`, true peak `P`, target `T`, and pre-encode ceiling `C`:

```text
desired      = clamp(T − L, −20, +20)
peak_allowed = clamp(C − P, −20, +20)
applied      = min(desired, peak_allowed)
peak_limited = applied < desired − 0.05
amplitude_factor = 10^(applied / 20)
```

Recipe `m3` uses `T = −16 LUFS`, `C = −2 dBTP`, and requires a final decoded peak `≤ −1 dBTP`. If LUFS or peak is non-finite, it applies no boost. Pure silence is treated as missing loudness, not an order for infinite gain.

Fictional example: "Luz de puerto" measures −23 LUFS and −3 dBTP. It wants +7 dB, but only +1 dB fits before encoding. It lands near −22 LUFS without squashing its dynamics. "Kilómetro azul", at −9 LUFS and −0.2 dBTP, needs −7 dB, which also respects the ceiling. Having the first song stay quieter is expected. The report surfaces this via `peak_limited` instead of hiding it behind a fake promise of identical volume.

Up to four AAC attempts run. When the decoded peak exceeds the ceiling, gain drops by the overshoot plus 0.4 dB. A format or decode error is never blindly retried. `verify_converted_copy` checks codec, LC profile when reported, sample rate up to 48 kHz, 1–2 channels, duration, and full decode/measurement. Duration tolerance is `max(2 s, 5% of source)`. This routine returns achieved loudness; it **does not demand** every track hit −16 LUFS exactly.

Shuffle can keep an MP3/AAC already within ±1 LU of target, peak `≤ −1 dBTP`, no conflicting gain tags, and matching chosen rate/format. Otherwise correction is baked into the audio. The prepared shuffle track's `sound_check` field is zeroed so correction is not applied twice.

## Sound Check and Manual Volume

Classic and nano use a Sound Check field separate from manual volume adjustment. Here the caller matters as much as the helper: `measured_sound_check` can measure any decodable final copy, yet `prepare_sync_request` **does not call it for every track**. Wrap-up `2262aed` preserves standard Classic behavior and narrows the scope described in the initial engine note.

In current code, a track counts as re-encoded when its target changed and compact mode is active, or when it has current analysis and a plan that attenuates audio. In that case the final copy is measured. For a lossy track copied as-is, library-analysis LUFS is used if available; embedding lyrics does not count as audio re-encoding. ALAC and other lossless copies do not automatically get a universal fresh measurement. Without analysis or an applicable path, the existing value may remain or stay unadjusted depending on prepared data. Promising to normalize every unanalyzed track would be false.

If measurement fails—say, on protected material—the code logs the limitation and falls back to library analysis or zero. `68d6565` prevents that case from aborting the whole sync. When re-encoding does happen, measuring the output avoids stacking its attenuation on top of the original's calculation.

The `sound_check` formula is:

```text
g = clamp(−16 − LUFS, −20, +20)
soundcheck = round(1000 × 10^(−g / 10))
```

It clamps to `1..u32::MAX`; zero means no correction. For −10 LUFS, `g = −6 dB`, yielding roughly 3981. For −20 LUFS, `g = +4 dB`, yielding 398. These integers are neither decibels nor percentages.

In `crates/ipod/src/shuffle.rs`, `volume` is reserved for manual adjustment. The current writer converts percentage `p` to `20 log10(1 + p/100)`, rounded to signed integer dB clamped to −48..+18; −100% maps to the special value −144. That binary encoding alone does not prove the firmware's acoustic response. Normalization no longer relies on assuming it matches a percentage scale.

On desktop, Sound Check is an opt-in preference, off by default. It uses available analysis, combines with per-song and master volume, and limits peaks before output. It is not the same mechanism as baking gain into shuffle AACs. Nor are `iTunNORM` tags interchangeable with the binary database field.

## Encoders, Tags, and Report

`AacEncoder` separates `FdkAacEncoder` and `FfmpegAacEncoder`. `auto` prefers the external `fdkaac` executable when present and falls back to FFmpeg. The former produces intermediate PCM and AAC-LC, using 19 kHz bandwidth CBR at 128 kb/s. The latter uses `aac_low`, `twoloop`, with PNS and Intensity Stereo disabled. The exact recipe depends on the installed executable version; Debian's `fdkaac` is detected from its help text because `--version` does not work on the tested build.

Transcoding strips `iTunNORM`, `REPLAYGAIN_*`, `R128_*`, and inherited `iTunSMPB`, keeping other metadata and cover art where supported. A fresh `iTunSMPB` produced by `fdkaac` is preserved: it describes the new copy rather than reusing old padding/gapless values.

| Current technical setting | Effect |
|---|---|
| `SUSTAIN300E_AAC_ENCODER=auto/fdkaac/ffmpeg` | Encoder selection |
| `SUSTAIN300E_TARGET_LUFS` | Target accepted from −30 to −6; default −16 |
| `SUSTAIN300E_AUDIO_LIMITER=1` | Experimental limiter, off by default |
| `SUSTAIN300E_AUDIO_REPORT` | JSON report output path |
| `SUSTAIN300E_CACHE_IPOD` / `SUSTAIN300E_CACHE_IPOD_GB` | Cache location and quota |

These are existing internal names, not personal paths. The report publishes atomically with input/output measurements, encoder, attempts, gain, peak limiting, and errors. It can contain library paths, so review and anonymize before sharing. A track whose conversion fails is reported and excluded rather than silently swapped with an incompatible original.

`fdkaac` is optional, and `libfdk-aac` is never linked into Sustain-AFC. Installing or redistributing it requires checking its licenses and those of the library; invoking an external tool does not pull its code under this project's license. The December 4 package review verified the recommendation notice and confirmed neither `fdkaac` nor `libfdk` is shipped in the package.

## Diagnosis and What Was Actually Measured

The first fix removed double attenuation: a conversion had lowered audio while the calculation still used the original's LUFS. The December 2 log reports an effective level of −19.1 to −16.0 LUFS on shuffle 4G material. It does not describe a calibrated analog capture, headphone volume, or full measurement chain, so those figures should not be cited as physical output loudness. Listening remained pending on the checklist.

Later, songs still showed uneven levels. Branch `gemini/shuffle-volumen` (whose commit `ed94d61` is a documentary analysis not merged into `master`) listed hypotheses: `rths.volume` scaling, missing analysis, peak ceiling, manual adjustments, and tags. No hypothesis becomes experimental fact just by being well written. Branch `codex/shuffle-ganancia` (merged in `c5194d6`) moved gain into the audio. The later `m3` engine added modular encoding and verification. The historical −0.3 dBTP limit from the December 3 trial was replaced by −1 dBTP for **AAC audio**; the separate video recipe still requires `< −0.3 dBTP`.

On December 2, seven converted video copies written to a Classic 7G measured peaks between −8.6 and −2.9 dBTP. Those are file measurements without confirmed device playback. They prove neither that every video is safe nor perceptual parity with iTunes transcoding.

The December 4 wrap-up records synthetic tests on Debian 13 with FFmpeg and `fdkaac` 1.0.6, passing runtime/device-sync/VoiceOver checks, and 2,174 non-GTK plus 537 GTK tests with clean `clippy`. Those are historical results for that revision. This chapter adds no new listening session or physical measurement.

## How to Verify a Different Library

A practical check uses a test tone plus two owned or free tracks: one heavily compressed and one dynamic. Record format, rate, LUFS, and peak first; prepare and measure copies; review the report and manual percentages. Then listen on the shuffle at one fixed physical volume without changing EQ or headphones. The goal is to confirm correction and peak limits, not to fake identical perceived loudness by ear. Every write requires a backup and the [sync](09-sincronizacion.md) procedure.

Code references: `crates/app_runtime/src/ipod_audio_engine.rs` (`AudioEngineConfig`, `compute_linear_gain`, `verify_converted_copy`, `AudioConversionReport`); `crates/app_runtime/src/ipod_transcode.rs` (`decide_conversion`, `convert_for_shuffle_with_options`, `sound_check`, `CacheSession`, `transcode_video_with_cancel`); `crates/app_runtime/src/device_sync.rs` (`prepare_sync_request`); `crates/ipod/src/shuffle.rs` (`write_itunes_sd`). Private historical sources consulted: `AUDIO-IPOD.md`, `analysis-dsp-ingest.md`, `analysis-dsp-roadmap.md`, `PLAN.md`, `CHECKLIST-ITUNES.md`, and the volume-branch analysis. Their real paths and libraries are deliberately omitted.
