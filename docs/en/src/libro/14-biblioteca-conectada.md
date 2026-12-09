# A Local Library That Can Talk to the Outside World

Keeping files and statistics locally does not mean isolating the player. Sustain-AFC can log listens to Last.fm, share files on the local network, answer desktop media controls, and cast audio to a Cast receiver. Each connection carries a different contract. A Spotify catalog is not its player; D-Bus is not a music network; discovering a TV does not prove audio is playing yet.

All of these integrations are optional. Turning them off must never turn a local library into a permanent login wall. External services change, and local tests only validate the code and messages that were actually exercised.

## Last.fm: Sending Events, Not Just Counters

A number like "played seven times" is not enough for scrobbling. You need events with track identity, timestamp, origin, and pending count. The library stores those listens in SQLite; the worker in `crates/app_runtime/src/lastfm.rs` handles networking and secrets off the GTK thread.

Authorization uses a Last.fm token exchanged for a session key. Credentials save via temporary file, Unix `0600` permissions, sync, and atomic publish. These are local secrets—never put them in examples, public logs, or unencrypted shared backups. DAAP uses a separate secret store and should not be confused with this file.

"Now playing" updates are separate from confirmed scrobbles. Options let you enable the integration and skip listens when the app or system output is muted (querying PipeWire via `wpctl`, with a `pactl` fallback). You do not need to dump the HTTP body to show a network error. An invalid session (error code 9) prompts reconnection; failing to fetch a display username does not block scrobbling on its own.

```mermaid
flowchart LR
    A[Valid local listen] --> C[Persistent SQLite event]
    B[New counters imported from iPod] --> C
    C --> D[Pending queue]
    D --> E[Worker with Last.fm session]
    E --> F{Per-item response}
    F -->|Accepted| G[Increment sent prefix]
    F -->|Permanent rejection| H[Mark rejected]
    F -->|Temporary error| D
```

The queue works offline. The worker polls commands and state roughly every two seconds and backs off exponentially after failures. The code computes `(5 << min(failures, 9))` seconds with a declared ceiling of 3,600; effective saturation of that expression is 2,560 seconds. An explicit wake-up allows immediate retry. Persistence keeps pending events across restarts.

`pending_scrobbles` excludes future timestamps and expires pending events older than 14 days. Local history is never deleted just because its submission window expired. `track_parameters` requires non-empty artist and title; without them, the event is marked rejected instead of fabricating metadata. Voice memos are explicitly excluded even if already queued.

Batches hold at most 50 entries. When an iPod reports multiple grouped plays, **one repetition of that event is sent per batch**. The persisted sent count tracks the accepted prefix so partial responses never resend gaps. Timestamps are spaced one second apart via `timestamp − (remaining − 1)`—a technical measure to avoid Last.fm deduplication, not recovery of each individual play time.

`finish_scrobble` advances the sent count only when appropriate. Individual error codes 1–3 are treated as permanent rejections; other errors stay retryable. A legacy queue can be imported read-only with a one-time import marker without modifying the legacy file.

### Listens From the iPod

The Classic, nano, and shuffle engines read their stats formats, map IDs back to library tracks, and subtract what was already imported. Receipts and recovery are covered in [sync](09-sincronizacion.md). The goal is that reconnecting the same device never double-counts or double-scrobbles the same listens.

Not every model records the same detail. When a grouped stat lacks a reliable timestamp, a documented estimate is used; the database never fabricates a full play timeline. The process preserves the distinction between a skip and a play. Per-device markers and the Last.fm sent counter are separate defenses: one stops re-importing, the other stops re-sending.

Fictional example: "Niebla de cobre" by "Trío Horizonte" gets three new plays on the device. One event with count 3 is imported. Last.fm accepts one; two remain. Offline, both survive app restart. Reconnecting the iPod does not create three more. The next flush picks up where the queue left off. If the event ages past the submission window, it expires for network delivery without subtracting plays from the library.

## DAAP: Lending Out Your Library Files

Preferences → Sharing lets you enable publishing, pick a share name, and expose either the whole library or selected playlists. Smart playlists resolve to their current members. The server starts when settings are applied; no library is broadcast by default.

`SharingServer` listens on TCP 3689 and uses Avahi to advertise `_daap._tcp`. It serves the catalog in DMAP and streams **original files** with HTTP `Range` support for seeking. Clients need their own decoders: DAAP does not automatically transcode ALAC or FLAC and provides no DRM.

The password lives in Secret Service via `secret-tool`, passed over stdin rather than as a visible CLI argument or TOML value. Secure storage does not turn HTTP into encrypted transport: the server uses HTTP Basic auth. It is meant for a trusted local network, never for exposing port 3689 to the internet. Network rules and sharing scope remain the user's responsibility.

The server restricts the catalog to supported files inside the configured root and handles paths and byte ranges; it exposes no tag or stats writes and serves no cover art over DAAP. Local catalog changes refresh its snapshot, though some clients need to reconnect to reload it.

An orphaned Avahi publisher process could keep advertising a library after the app crashed. Fix `a505081` ties its lifetime to a watched pipe: whether the app exits cleanly or dies abruptly, the guardian terminates the publisher. That is a lifecycle fix, not a fresh interoperability certification across every client.

DAAP does not implement Home Sharing or the Apple Remote protocol. Both iTunes names refer to different services that you do not get simply by sharing port 3689 or showing a library on the LAN.

## MPRIS and D-Bus: Desktop Controls

`crates/desktop/src/mpris.rs` exports `/org/mpris/MediaPlayer2` under `org.mpris.MediaPlayer2.sustain`. MPRIS 2.2 defines transport, position, volume, shuffle/repeat, and metadata. `TrackList` lets clients inspect and jump within the queue (editing disabled); `Playlists` exposes and activates playlists. Publishing properties and receiving commands use separate messages, and updates notify the desktop via signals.

The optional `org.mpris.MediaPlayer2.Ratings` extension accepts finite ratings between 0 and 1 and maps them to stars. Exposing the extension does not mean a phone remote will automatically draw five star buttons. `SetPosition` validates the track ID so a seek meant for the previous song never lands on the next one.

Commits `d6ae379` and `3a9be61` added lyrics/URI publication and a Genius extension for the current track. `CanStart` and `Start` take the MPRIS track ID and check with the runtime that it still matches the active song—it is not an arbitrary RPC turning any file path into a playlist. The extension's interface name lives in `GeniusInterface` and forms an extra contract beyond standard MPRIS.

Local check, without naming any personal machine:

```bash
playerctl --player=sustain status
playerctl --player=sustain play-pause
playerctl --player=sustain position 10+
```

To control the computer from a phone, use an external bridge that translates MPRIS controls, such as KDE Connect or GSConnect. Pairing and networking belong to that bridge. MPRIS lives on the session bus; it neither installs a remote audio server nor guarantees compatibility with Apple's Remote app.

## Chromecast: The Receiver Pulls Audio From Your Computer

Crate `crates/chromecast` implements `_googlecast._tcp.local.` discovery, the Cast protocol, client, ephemeral HTTP server, media prep, and a `PlaybackService` adapter. Discovery uses mDNS, collects ID/name/model, and prefers IPv4 when available; standard control port is 8009.

Picking a receiver opens a TLS Cast control channel and starts a local HTTP server on an ephemeral port. The app hands the receiver the audio URL, and the receiver connects back to the computer. Seeing a TV in the picker therefore does not prove that reverse connection works: Wi-Fi client isolation and firewalls can allow discovery while blocking audio.

`LocalMediaServer` serves only the active track and its cover art behind a per-track token, with HTTP range requests. Switching tracks invalidates the previous URL. That is a scope guard, not stream encryption: audio travels over plain HTTP on the LAN. The server lives only while the session is active.

`prepare_media` accepts MP3, AAC/M4A, FLAC, Ogg/Opus, and WAV by extension; final playback depends on the receiver. ALAC inside MP4/M4A is detected by scanning header/trailer windows for the codec atom and transcoded to a temporary FLAC—via GStreamer first, FFmpeg as fallback. That detection is a container heuristic, not a full MP4 parser. The temp file stays alive as needed and deletes when `PreparedMedia` drops.

The adapter runs connection, transcoding, and teardown on a worker thread so GTK stays responsive, forwarding state and events to the app. Tests can talk to a mock non-TLS receiver via a test-only entry point; that mock does not replicate every quirk of a real Android TV.

## YouTube Music: Catalog and Audio Resolution

`crates/app_runtime/src/youtube_music.rs` queries the public YouTube Music catalog on demand, parses music rows, and deduplicates results. It sends an Innertube request without cookies or private credentials, with a `yt-dlp` fallback search. External client constants are fragile and can break whenever the service shifts.

Playback resolves an **audio-only** stream URL with `yt-dlp` and hands it to the playback service. This is neither an official YouTube Music SDK nor a Premium subscription session. A search result, its temporary stream URL, and a downloaded file are distinct objects. The queue can play or enqueue results without immediately turning them into local library tracks.

Downloads land in an incoming folder with sanitized, unique filenames; the incoming-songs dialog decides later what enters the library. Neither a search result nor the technical ability to download grants redistribution rights. Use owned or authorized content and respect applicable service terms; this book provides no instructions for bypassing protected catalogs.

## Importing Service Playlists: Recovering Intent

Helper `herramientas-ipod/lista_streaming.py` reads public playlists from YouTube/YouTube Music via `yt-dlp`, Spotify web pages, and public Apple Music pages. It neither logs into those services nor plays their official streams. Page scrapers depend on markup and may see only a partial catalog; historical notes warned of roughly a 100-track ceiling on Spotify/Apple pages, not a service guarantee.

`normalizar` strips case, accents, punctuation, parenthetical fragments, and certain featuring credits. `emparejar` matches normalized artist+title and checks duration: ±3 seconds first, then ±10 seconds if nothing matches. That second tolerance exists in code even though the header comment only mentions ±3. A remix can mis-match if its qualifier gets stripped during normalization, so results need previewing.

For missing Spotify/Apple tracks, fallback search checks eight YouTube candidates, requires duration within ±5 seconds when known, and prefers Topic channels and titles without live/cover/karaoke markers. That remains heuristic matching: sharing a name does not prove identical mastering, mix, or rights.

Report mode returns local track IDs in source order so the UI can create or update a regular playlist. Direct database writing by the helper requires the app to be closed and the database backed up. Its historical defaults contain development settings and are not a public recipe—pass explicit generic/configured paths. The public adapter must preserve features via reviewed configuration without shipping private paths.

Fictional example: a public playlist "Tarde de lluvia" lists ten tracks. Eight match local files, one matches only at ±10 seconds, and one is missing. The local playlist builds from recognized tracks; the ambiguous case is reviewed, and the missing one stays pending. Having ten entries on a web page is never a promise of ten downloaded or playable tracks.

## What Is Tested and What Remains Open

| Integration | Evidence | Pending or limit |
|---|---|---|
| Last.fm | Signing, state, batch, and persistence tests; historical live submission log | Future delivery depends on session/network/service; old listens are not guaranteed accepted |
| iPod stats | Real import logged Dec 2 on Classic 7G, nano 6G, and shuffle 4G | Do not extrapolate timestamps/counters to other generations |
| DAAP | Mock DMAP client, ranges, and local tests; Dec 2 open port, Avahi ad, and HTTP 200 `server-info` | Full session from another machine with password and real client still pending |
| MPRIS | Isolated D-Bus tests and `playerctl`; local control verified | Phone remote flow pending; optional ratings extension depends on client |
| Cast | Protocol, server, and mock-receiver tests; real Avahi discovery logged | Playback, seeking, and disconnect on a real Android TV still pending |
| YouTube Music | Parsers and resolution on test inputs | Latest review still calls for live search/play/download check |
| Public playlists | Reader and matching implementation | Web pages can change or truncate; validate against a known catalog |

An acceptance test separates discovery, authentication, catalog, and playback. For DAAP, load a free track and seek inside it from another client. For Cast, check the same track and session teardown. For Last.fm, use an authorized test account and compare one event before and after. Never publish sessions, signed URLs, or screenshots containing personal data as proof.

Code references: `crates/app_runtime/src/lastfm.rs` (`Worker::send_batch`, `Retry`, `track_parameters`); `crates/library_store/src/sqlite.rs` (`pending_scrobbles`, `finish_scrobble`); `crates/app_runtime/src/ipod_plays.rs` (per-engine import); `crates/app_runtime/src/sharing.rs` (`SharingServer`, `shared_catalogue`, `store_password`, `tied_command`); `crates/desktop/src/mpris.rs` (`MprisService`, `RatingInterface`, `GeniusInterface`); `crates/chromecast/src/{discovery,media_server,transcode,playback_service}.rs` (`discover_devices`, `LocalMediaServer`, `prepare_media`, `CastPlaybackService`); `crates/app_runtime/src/youtube_music.rs` (`search_youtube_music`, `resolve_youtube_music_stream`, `download_youtube_music_to_incoming`); `herramientas-ipod/lista_streaming.py` (`emparejar`, `buscar_en_youtube`). Private evidence consulted: `PRUEBA-DAAP-REMOTO.md`, `DLNA-DAAP.md`, `GENIUS-DBUS.md`, `PLAN.md`, and `crates/desktop/tests/remoto.rs`; no machine names or library data are published.
