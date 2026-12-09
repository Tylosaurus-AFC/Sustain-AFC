# What Happens When You Press Play

A selected song does not start playing because GTK opens an MP3. Pressing Play starts a conversation among a queue, a library, a session controller, and an audio backend. If that conversation confuses "request accepted" with "audio is actually playing", the position freezes, synced lyrics drift behind, and play counters can record a listen that never happened.

Sustain contributed the playback contract, queue, and GStreamer backend. Sustain300e added per-song options, an equalizer, transitions, Sound Check, and a visualizer, among other extensions. This chapter follows the implementation in tree `ebbc307`, without assuming that a test with simulated output equals listening over speakers.

## The Path of a Command

1. The interface emits a `PlaybackCommand`, such as `PlayTrack { track_id, queue }`.
2. The runtime builds the requested queue, locates the track, and checks source access. A missing file is handled differently from a decoding failure.
3. Options are prepared: start/end range, remembered position, playback rate, equalizer curve, and gain.
4. `PlaybackService::play_track` receives a `PlaybackSource`. The backend loads its URI and prepares GStreamer.
5. State may pass through `Loading`. The bus reports actual start via `Started`, or delivers a `FatalError` discovered after the request was accepted.
6. The runtime manages the session, statistics, and the next transition. The interface and MPRIS query that state, not a stopwatch invented by the play button.

`PlayableId` distinguishes library tracks, CD tracks, podcasts, and YouTube Music sources. The local example should not be generalized to every remote output: each backend has different capabilities. `NullPlaybackService` tracks state for tests, but neither decodes nor plays audio.

## The Actual Pipeline

`GStreamerPlaybackService::new` creates **`playbin`**, not a hand-built chain for every codec. GStreamer resolves the source and decoders. The application installs a bin in the `audio-filter` property with this layout:

```mermaid
flowchart TD
    PB[playbin: source and decoder] --> C[audioconvert]
    C --> F[capsfilter: F32LE]
    F --> P[volume: EQ preamp]
    P --> E[equalizer-nbands: 10 bands]
    E --> G[volume: per-song gain]
    G --> L[audiodynamic: limiter]
    L --> O[audioconvert]
    O --> T[scaletempo]
    T --> V[tee]
    V --> I[identity: filter output]
    I --> S[playbin audio sink]
    V -. visualizer active .-> Q[bounded queue]
    Q --> FFT[spectrum]
    FFT --> K[synchronized fakesink]
```

Audio is converted to 32-bit float before applying gains. `audiodynamic` is configured as a hard-knee compressor with threshold 1 and ratio 0; it limits samples before output conversion. By itself, that does not guarantee true-peak ceilings after an external converter or codec.

The backend attempts to use `pulsesink` with application-identification properties. The desktop sound server and chosen output device sit outside that filter. Tests can replace the sink with `fakesink`, avoiding opening an audio device.

The GStreamer bus delivers end-of-stream, errors, relevant state changes, and output pause requests. Its watch guard must live as long as the service. Dropping it at the end of the constructor would leave the player unaware that a song ended: a very strongly typed silence.

## The Queue Keeps the Wheel

`PlaybackQueue` represents the source, cursor, items, and shuffle/repeat options. The runtime handles play next, append to queue, remove, reorder, previous, and next. iTunes DJ mode has its own upcoming/recent logic. Smart Shuffle uses its index and context; it is not the same as shuffling all IDs once.

Unchecked songs are skipped during applicable auto-advance, and `skip_shuffle` applies when shuffle is active. An explicit user request and an automatic advance do not necessarily follow the same policy. Preparing a transition does not move the cursor yet. When `TransitionStarted` arrives, the runtime adopts the track that has already started playing instead of reloading it.

Statistics are managed through `PlaybackSession` and pending runtime records. Pressing Play does not unconditionally add a play count. Pauses, skips, completions, and source changes are processed as session events. Counters are saved in SQLite, not by rewriting tags on every listen.

## Gapless and Crossfade Are Two Separate Mechanisms

`prepare_next_transition` checks playback state, options for both songs, the next candidate, repeat mode, and exclusions. Audiobooks are excluded from these transitions. If both tracks are marked as part of a gapless album and share album and album artist—or fallback artist—gapless takes priority. Otherwise, if crossfade is enabled, a crossfade is prepared with the configured duration of 1 to 12 seconds.

For gapless, the backend uses `playbin`'s `about-to-finish` signal and stages the next URI. The streaming thread swaps the plan through synchronized state; notification lets the model catch up. It is continuity handled by the backend, not opening another file from a GTK callback after silence hits.

For crossfade, `SeamlessPlaybackService` lazily spins up a second `GStreamerPlaybackService` near the end of the track. Two pipelines run during the overlap. A 25 ms GLib timer drives the gains. For normalized progress `x`, amplitudes follow cosine and sine of `x·π/2`: outgoing `cos(x·π/2)`, incoming `sin(x·π/2)`, scaled by master volume. That is an equal-power curve; correlated signals can still sum differently to the ear.

The fade is not announced until the incoming track is actually playing. An EOS or error from the outgoing pipeline must not advance the queue a second time. Cancelling tears down the timer and outgoing playback and restores the active pipeline's volume. Pausing, skipping, and changing repeat mode also require keeping the queue and transition plan aligned.

## Equalizer and Sound Check

The equalizer has ten center frequencies: **32, 64, 125, 250, 500, 1,000, 2,000, 4,000, 8,000, and 16,000 Hz**. Band gains and preamp are stored in tenths of a dB, clamped to −120…120 (±12 dB). Both built-in and custom presets exist. A per-song preset takes priority over the global curve; turning the equalizer off neutralizes both.

Constructing `equalizer-nbands` is serialized because the plugin registers band types and concurrent construction could race. A test spins up eight concurrent services and checks all ten frequencies. A small mutex around that construction is narrower than locking the entire audio engine.

Sound Check queries analyzed loudness matching current analyzer versions. The desktop formula is:

```text
dB = clamp(-16 - integrated_LUFS, -20, +20)
gain = (1 + manual_volume_percent / 100) × 10^(dB / 20)
```

If Sound Check is off or no usable measurement exists, its contribution is 0 dB. Master player volume is a separate factor, and equalizer preamp is independent as well. This gain is not baked into the original file when you press Play.

Fictional example: "Patio orbital" measures −20 LUFS and has a −50% manual adjustment. That asks for +4 dB: `0.5 × 10^(4/20)`, roughly **0.7924**, before master volume. This checks the math, not subjective loudness perception. Recipes for iPod copies—especially shuffle—apply volume differently and are covered in the [volume](10-volumen.md) chapter.

## Per-Song Options

`SongOptions` stores start/end in milliseconds, bookmark, remember-position, skip-when-shuffling, gapless album, volume adjustment, and media kind. `valid` checks the range against known duration. The initial position can come from the bookmark; on completion, it resets according to the persistence flow. Audiobooks remember position and support 0.75, 1, 1.25, 1.5, and 2x playback speeds via `scaletempo`, preserving pitch in tested cases.

The range seek is applied after preroll. Seeking too early can fail because the stream is not yet known. Table metadata, playback bounds, and physical file duration are related values, not interchangeable ones.

## Visualizer and the Cost of Leaving It Open

`Analyzer` attaches a detachable branch after `scaletempo`: a leaky downstream queue with at most two buffers, `spectrum` with **32 bands every 40 ms**, −80 dB threshold, no phase, and `fakesink sync=true async=false`. Synchronization matters: a branch draining audio ahead of the clock could throw off position queries and fades.

Only the latest `SpectrumFrame` is kept, not an unbounded message history. Closing the visualizer disables analysis, unlinks the branch, releases the request pad, and clears the frame. The window draws the visualization with a palette derived from cover art. It is not a mastering-grade analyzer, nor a reason to keep FFT and timers spinning while the window is closed.

## Formats, Errors, and Resources

Tag reading and playback have different capability sets. Support for MP3, AAC/ALAC, FLAC, Ogg, WAV, or AIFF also depends on installed plugins. Recognizing a file extension does not guarantee decoding a damaged file; importing a DRM-protected file does not make it playable. CD playback uses a `cdda` source with drive and track number; network sources add their own failure modes.

Immediate errors include a missing backend, missing path, and invalid URI. Asynchronous errors include failures discovered during preroll or playback. The backend reports `FatalError` with the track ID when available. Output pause requests flow through the runtime's pause handling. System suspend preserves intent and position and releases the audio device on a worker thread so GTK does not block.

Outside a crossfade, one transport is active; during a fade, decoding and output temporarily double. The visualizer adds processing. The [performance](16-rendimiento.md) measurements should be read with those conditions in mind, alongside background analysis jobs.

## Tests and Limits of the Evidence

Tests with synthetic tones and `fakesink` cover range playback, live gain changes without stopping audio, sample limiting, and pitch-preserving playback rate. Transition tests verify advancing and cancellation with generated audio. Runtime tests use instrumented backends to verify options and queue behavior. These provide automated behavioral evidence; they are not a listening session or an analog distortion measurement.

The historical one-hour test polled `Playing` at intervals and recorded resource usage. That proves observed state continuity, not the absence of every possible dropout between samples. Crossfade, Sound Check, and the visualizer still have pending perceptual or physical evaluation items in the project's review log. This chapter does not declare those closed.

## Code References

- `crates/domain/src/{playback,playback_session,song_options,equalizer}.rs` and `crates/domain/src/playback/`: queue, sessions, and options.
- `crates/app_runtime/src/playback.rs`: `handle_playback_command`, `prepare_next_transition`, and events.
- `crates/app_runtime/src/{song_options,equalizer,ipod_transcode}.rs`: `song_gain`, precedence, and `sound_check_gain_db`.
- `crates/playback/src/lib.rs`: `GStreamerPlaybackService`, filter construction, bus, and synthetic tests.
- `crates/playback/src/transitions.rs`: `SeamlessPlaybackService`, advancing, and cancellation.
- `crates/playback/src/visualizer.rs`: `Analyzer`, `SpectrumFrame`, detachable branch.
- `crates/ui_gtk/src/{visualizer,sleep_monitor}.rs`: drawing and suspend handling.
