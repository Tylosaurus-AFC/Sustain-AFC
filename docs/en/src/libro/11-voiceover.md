# VoiceOver: Giving a Screenless Library a Voice

The shuffle has no screen for checking song titles or picking a playlist. VoiceOver fills that gap with short spoken audio clips tied to the catalog. The desktop app synthesizes the phrases locally; the iPod plays the matching WAV. It never sends song names to an internet speech service.

The implementation below belongs to the shuffle 3G/4G engine. Sync has been tested on a **4G**; that does not confirm 3G behavior or turn nano VoiceOver support into a feature implemented by this path.

## One Identifier, One Phrase, One File

`write_shuffle_catalogue` in `crates/device_sync/src/ipod_library.rs` iterates over tracks and playlists. For a track it builds `title. artist` when an artist exists, or just the title otherwise. Empty text is skipped. Playlist names are spoken verbatim.

```text
iPod_Control/
  Speakable/
    Tracks/<identifier>.wav
    Playlists/<identifier>.wav
    Messages/                  existing system prompts
    System/                    existing system prompts
  iTunes/iTunesSD
```

`voiceover_file_name` derives the filename from the persistent identifier (`dbid` for tracks, `id` for playlists), not from table position or artist name. Thus "Faro de sal" by "Orquesta Bruma" can be renamed while staying linked to the same track; the spoken clip updates accordingly. This never exports synthesis models to the device.

WAV files are written first, then position-dependent event files are cleared, and finally `iTunesSD` is published. The VoiceOver flag is enabled only if there is at least one track and **every track** received a voice clip. Playlist synthesis is attempted, but failures there do not flip that counter: the flag alone does not guarantee every playlist has a voice clip. That distinction is visible in code and worth checking on hardware.

`write_voiceover_if_changed` compares both size **and bytes**. Normalization can alter samples without changing WAV length; checking size alone left stale clips behind. Fix `15387e0` added byte comparison plus a regression test protecting `Messages` and `System`. Normal sync never regenerates those system prompts; historical runs that translated them were a separate operation.

## From Text to Synthesizer

Preferences are stored per device: enabled state and language. Maps `device_voiceover_enabled` and `device_voiceover_language` flow into `PreparedSyncRequest` and then into `speak_with_language`. Disabling VoiceOver skips track synthesis and publishes the database with the flag off; it does not delete protected system prompts.

```mermaid
flowchart TD
    A[Title and artist, or playlist name] --> B[Per-device language]
    B --> C{Valid WAV in cache?}
    C -->|Yes| H[Compare bytes and write if changed]
    C -->|No| D[Local Piper]
    D -->|Fails or missing| E[pico2wave]
    E -->|Fails or missing| F[espeak-ng]
    D --> G[Normalize and measure WAV]
    E --> G
    F --> G
    G --> H
    H --> I[Publish iTunesSD once tracks complete]
```

Piper expects its binary at `venv/bin/piper` inside the configured directory plus an `.onnx` model. For `es_MX` it tries the configured voice first; for other languages it picks the first file matching the language prefix. If multiple models share a language, directory read order is not a reproducible selection—keep one candidate per language.

If Piper fails, the engine tries `pico2wave`, then `espeak-ng` at 150 words per minute. Preliminary engine detection feeds into the cache key, but the written entry records the **engine that actually produced the audio**, so a temporary Piper hiccup never caches a fallback voice under a bogus Piper identity.

| Requested language | pico2wave fallback | espeak-ng fallback |
|---|---|---|
| Mexican Spanish or unknown | `es-ES` | `es-419` |
| Spain Spanish | `es-ES` | `es` |
| US / UK English | `en-US` / `en-GB` | `en-us` / `en-gb` |
| French, German, Italian | `fr-FR`, `de-DE`, `it-IT` | `fr`, `de`, `it` |
| Brazilian Portuguese | **`es-ES`** | `pt-br` |
| Japanese | **`en-US`** | `ja` |

Bold fallbacks are real limitations: selecting a language does not guarantee a native voice if models are missing. Piper's dialect also depends on the installed model. Listen to a sample phrase before generating hundreds of clips.

## Level, Speed, and Cache

`normalize_voiceover_wav` outputs 16-bit mono PCM. It does not force a new sample rate via `-ar`, keeping whatever the synthesizer outputs. It measures LUFS and true peak, applies linear gain, and re-verifies. Target: −16 LUFS; pre-normalization ceiling: −1.5 dBTP; final ceiling: −1 dBTP; max gain ±20 dB. The gain is the minimum of target gain and peak-allowed gain, both clamped. Up to three attempts run, each overshoot reducing gain by the excess plus 0.4 dB. If no safe output is reached, no normalized WAV is published.

Phrases shorter than 400 ms are padded with silence **only during measurement** so R128 has a valid window; that padding never lengthens the delivered file. Normalization changes neither timbre nor speed; Piper speed is set earlier via `--length-scale` (default `0.85`; smaller values speak faster).

The truncated SHA-256 cache key folds in text, language, voice name, speed, engine, and normalization constants `norm-v2`. WAVs publish via temp file and rename. Caching avoids re-synthesizing identical phrases, but it does not hash the `.onnx` file contents or full binary version: swapping a model under the exact same filename can reuse older audio. Changing the voice name or clearing just the generated cache resolves that without touching music.

Fictional example: choose Mexican Spanish and synthesize "Camino de espuma. Cuarteto del Alba". With Piper present, the Mexican model speaks; if absent, `pico2wave` speaks Spain Spanish. Both outputs can pass the technical loudness check, yet only listening tells you whether pronunciation matches expectations. Afterward, verify that the track WAV and the playlist WAV for "Viaje corto" map to their proper IDs.

## Engines and Models Carry Different Licenses

No Apple voice is included. Nor should a commercial voice be extracted from another installation for redistribution. Running a synthesizer locally grants no rights over its models.

| Component | Verified license / provenance | Consequence for distribution |
|---|---|---|
| Historical Rhasspy Piper | MIT in its license file | Keep notice and license if redistributing that version; check dependencies |
| OHF Piper, `piper1-gpl` | GPL-3.0 per its repository | Do not label every binary named Piper as MIT; pin version and notices |
| eSpeak NG | GPL-3.0-or-later per its official README | Review data and any extra voices too; code calls standard synthesis and assumes no MBROLA voice license |
| pico2wave / SVOX Pico | Apache-2.0 code; Debian treats `pico/lang` data separately as `other`, without full source | Package lives in `non-free`, though Debian considers it redistributable; preserve the exact version's `copyright` and do not call all its data Apache |
| Model `es_MX-claude-high` | Its `MODEL_CARD` declares `apache-2.0` for the dataset and points to the training project | Statement of provenance, not an independent audit of voice rights or every model file |

Primary sources checked for these distinctions: [historical Piper license](https://github.com/rhasspy/piper/blob/master/LICENSE.md), [OHF Piper](https://github.com/OHF-Voice/piper1-gpl), [eSpeak NG license](https://github.com/espeak-ng/espeak-ng#license-information), [SVOX copyright in Debian](https://metadata.ftp-master.debian.org/changelogs/non-free/s/svox/svox_1.0+git20130326-13_copyright), and [Mexican model card](https://huggingface.co/rhasspy/piper-voices/blob/main/es/es_MX/claude/high/MODEL_CARD). The [official voices documentation](https://github.com/OHF-Voice/piper1-gpl/blob/main/docs/VOICES.md) requires checking each model's individual license. Public lookups included no texts or files from real libraries.

To swap a voice, obtain a version with appropriate permissions from its provider and keep `MODEL_CARD`, license, and notices. Place the `.onnx` and matching `.onnx.json` in a local directory and configure `SUSTAIN300E_PIPER`, `SUSTAIN300E_PIPER_VOZ`, and optionally `SUSTAIN300E_PIPER_VELOCIDAD`. These are existing parameter names. The voice variable applies directly to Mexican Spanish; other languages rely on prefix search. Before packaging models for third parties, resolve any documentation ambiguity explicitly. An operational alternative is installing eSpeak NG from the distribution and shipping no neural models at all.

## Evidence and Pending Checks

The December 2, 2026 log documents Spanish prompts generated with Piper and verified by transcription on a shuffle 4G. Transcribing a WAV verifies spoken words; it does not test the VoiceOver button, playlist order, or headphone listening. Moreover, those system prompts are separate from the ordinary `Tracks/Playlists` flow.

The December 4 wrap-up records automated tests for level, quiet signals clamped at +20 dB, rejection after exhausting retries, and replacing same-size WAVs. Regressions live in `crates/device_sync/src/voiceover.rs` and `ipod_library.rs`. No new physical test was run while writing this chapter.

Still pending on a shuffle 4G: accurate per-song titles, playlist selector and names, system prompts, loudness relative to music, and persistence across eject/reconnect. The shuffle 3G needs its own session. A set flag in `iTunesSD`, an accurate transcription, and a synthetic test are three distinct kinds of evidence—none replaces pressing the buttons yourself.

Code references: `crates/device_sync/src/voiceover.rs` (`speak_with_language`, `active_synthesizer`, `piper_model_for_language`, `normalize_voiceover_wav`, `measure_wav_loudness_peak`); `crates/device_sync/src/ipod_library.rs` (`write_voiceover_if_changed`, `write_shuffle_catalogue`); `crates/ipod/src/shuffle.rs` (`voiceover_file_name`, `write_itunes_sd`); `crates/app_runtime/src/device_sync.rs` (preference wiring). Private historical evidence: `OTROS-IPODS.md`, `AUDIO-IPOD.md`, `PLAN.md`, and nano/shuffle test cards, with personal data omitted.
