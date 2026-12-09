# Anatomy of a Music Manager

A window that lists songs looks simple until it has to stay responsive while reading tags, computing fingerprints, downloading cover art, and preparing a device. The architectural challenge is dividing that work without also dividing authority over the data. Who decides how many times a song was played? The GTK table, the MP3 tags, or SQLite?

In Sustain-AFC, the persistent library has the final word. The interface presents state and requests actions; the runtime coordinates; the domain defines what those actions mean; the services do the work. This separation was already present in Sustain. The private evolution, called Sustain300e, expanded that foundation to cover additional needs; Sustain-AFC is its public presentation.

## Four Pieces That Complement Each Other

Rust provides types to represent identifiers, states, and errors, along with ownership rules that force you to clarify who holds a resource. That helps prevent certain races and invalid accesses; it does not prove that a migration or a playlist is well designed.

GTK4 is the native Linux interface. Its widgets live on the UI thread. `Rc<RefCell<_>>` allows sharing local state with controlled mutability; it does not turn a widget into an object usable from any worker thread. GLib delivers events and runs result consumers on its main context.

GStreamer receives sources and controls decoding, clocking, filters, and audio output. The domain does not know about `playbin`: it talks through `PlaybackService`. SQLite preserves songs, playlists, statistics, options, and pending-work records. General settings are stored separately in TOML through `SettingsStore`.

```mermaid
flowchart TD
    UI[GTK: user action] --> CMD[ApplicationCommand]
    CMD --> RT[ApplicationRuntime]
    RT --> DOM[Domain rules]
    RT --> DB[LibraryStore / SQLite]
    RT --> JOB[Workers: files, analysis, network, and devices]
    JOB --> RES[Results and LibraryChanges]
    RES --> RT
    RT --> NOT[NotificationCenter]
    NOT --> UI
    RT --> PLAY[PlaybackService / GStreamer]
    PLAY --> EVT[PlaybackEvent]
    EVT --> RT
```

This is a flow of responsibilities, not of threads or Cargo dependencies. One call may run locally; another schedules a task that will execute later.

## Full Workspace Inventory

The reference tree is `ebbc307`, declared version `0.11.0-alpha.1`. The names below are directories under `crates/`, except `xtask`. The Cargo package name is usually `sustain-` followed by the hyphenated directory name; `app_runtime` corresponds to `sustain-app-runtime`. There are **28 members: 27 crates in `crates/` and `xtask`**.

The comparison was made against `d306c59`, the initial private snapshot whose crate code corresponds to upstream Sustain. "Inherited" means the crate existed there, not that every current feature in it is original. Upstream Sustain provenance is preserved through `b3a41491b0eb2cf8845c718fce49b2284da2032a`.

| Member | Responsibility | Crate provenance |
|---|---|---|
| `analysis` | Audio decoding and analysis: loudness, tempo, key, and beat grid | Inherited |
| `analysis_bench` | Corpus, synthetic data, and comparison of analysis results | Inherited |
| `app` | Binary, CLI arguments, paths, service startup, and boot | Inherited |
| `app_runtime` | Coordination of commands, library, background tasks, and playback | Inherited, extended |
| `artwork` | Image normalization and content-addressed storage | Inherited |
| `cd_import` | CD reading/import and track description | Inherited |
| `chromecast` | Google Cast discovery and playback transport | Added |
| `desktop` | Desktop integration and MPRIS/D-Bus control | Inherited, extended |
| `device_mtp` | Transport for MTP devices | Inherited |
| `device_sync` | Planning and execution of device exports | Inherited, extended |
| `domain` | Songs, IDs, rules, queue, statistics, and options without widgets | Inherited, extended |
| `genius` | Local recommendation engine and Genius data preparation | Added |
| `hashab` | Wrapper for the HashAB signature required by certain iPods | Added |
| `dsp` | Signal-processing primitives | Inherited |
| `i18n` | gettext, plurals, and translatable interpolation | Inherited |
| `ipod` | Models, reading/writing of iPod databases and formats | Inherited, extended |
| `ipod_games` | Inspection and controlled installation of game packages | Added |
| `library_store` | Persistence contract, SQLite, migrations, and caches | Inherited, extended |
| `metadata` | Tag reading/writing, directory walking, and file verification | Inherited |
| `metadata_remote` | Queries and matching against metadata providers | Inherited |
| `pioneer` | Exportable catalog and analysis for Pioneer devices | Inherited |
| `playback` | Playback contract and GStreamer backend | Inherited, extended |
| `profiler` | Timing instrumentation | Inherited |
| `search` | Normalization and search over the library | Inherited |
| `settings` | TOML persistence for preferences | Inherited |
| `smart_shuffle` | Index and selection for smart shuffle mode | Inherited |
| `ui_gtk` | Windows, tables, dialogs, and wiring to the runtime | Inherited, extended |
| `xtask` | Development tooling, including translations | Inherited |

There is not a separate crate for every visible feature. Last.fm, podcasts, audiobooks, XML exchange, and the incoming folder are modules inside the runtime. Nor should Smart Shuffle, inherited from Sustain, be confused with the Genius engine added later.

### Internal Dependency Graph

Arrows point from the consumer to its dependency. The graph below is extracted from `path` entries in the manifests; it includes dev-dependencies without repeating edges. It omits external libraries and calls to helper programs. Isolated nodes are still workspace members.

```mermaid
flowchart LR
    analysis
    analysis --> domain
    analysis --> dsp
    analysis_bench
    analysis_bench --> analysis
    analysis_bench --> domain
    app
    app --> app_runtime
    app --> cd_import
    app --> i18n
    app --> library_store
    app --> metadata
    app --> metadata_remote
    app --> playback
    app --> profiler
    app --> settings
    app --> ui_gtk
    app_runtime
    app_runtime --> analysis
    app_runtime --> artwork
    app_runtime --> cd_import
    app_runtime --> chromecast
    app_runtime --> device_mtp
    app_runtime --> device_sync
    app_runtime --> domain
    app_runtime --> i18n
    app_runtime --> ipod
    app_runtime --> library_store
    app_runtime --> metadata
    app_runtime --> metadata_remote
    app_runtime --> pioneer
    app_runtime --> playback
    app_runtime --> search
    app_runtime --> settings
    app_runtime --> smart_shuffle
    artwork
    cd_import
    cd_import --> domain
    chromecast
    chromecast --> domain
    chromecast --> playback
    desktop
    desktop --> app_runtime
    desktop --> profiler
    device_mtp
    device_mtp --> device_sync
    device_mtp --> domain
    device_sync
    device_sync --> domain
    device_sync --> ipod
    device_sync --> ipod_games
    device_sync --> pioneer
    domain
    genius
    hashab
    dsp
    i18n
    ipod
    ipod --> artwork
    ipod --> domain
    ipod --> hashab
    ipod_games
    library_store
    library_store --> artwork
    library_store --> domain
    metadata
    metadata --> artwork
    metadata --> domain
    metadata_remote
    metadata_remote --> artwork
    metadata_remote --> domain
    pioneer
    pioneer --> artwork
    pioneer --> domain
    playback
    playback --> domain
    profiler
    search
    search --> domain
    settings
    settings --> domain
    smart_shuffle
    smart_shuffle --> domain
    ui_gtk
    ui_gtk --> app_runtime
    ui_gtk --> artwork
    ui_gtk --> desktop
    ui_gtk --> domain
    ui_gtk --> genius
    ui_gtk --> i18n
    ui_gtk --> ipod
    ui_gtk --> ipod_games
    ui_gtk --> library_store
    ui_gtk --> metadata
    ui_gtk --> metadata_remote
    ui_gtk --> playback
    ui_gtk --> profiler
    ui_gtk --> settings
    xtask
```

## Authority, Communication, and Background Work

`ApplicationRuntime` holds the state required by the session: in-memory catalog, queue, preferences, and services. `LibraryHydrationWorker` loads the library off the GTK thread after the first idle; `LibraryHydrationSnapshot` carries the result. The window can appear before the entire library is ready. That is why "the window is up" and "I can browse every song" are different measurements.

Library operations have preparation, execution, and result-application phases. For example, `prepare_library_scan` gathers the previous catalog, root path, exclusions, services, and cancellation token; `run_library_scan_task` does the work; `apply_library_scan_result` adopts the catalog and wakes derived tasks. `LibraryChanges` communicates deltas so every view does not have to rebuild after every edit.

Schedulers for analysis, online lookups, devices, and Smart Shuffle use workers and channels. Cancellation is a cooperative request, not killing a thread at an arbitrary instruction. Tag writing uses a single worker: serializing it prevents two read-modify-write operations from clobbering each other. Its durable outbox records intents alongside the canonical SQLite edit, and later re-resolves the current path and values.

`SqliteLibraryStore` guards the connection and delegates SQL to per-table modules. An `Arc` shares services across tasks; a connection guard bounds access. This does not mean the application holds one giant transaction or that all work executes in parallel.

GStreamer streaming threads have a different job: moving audio. Gapless handoff uses synchronized state for the next URI; delivering events back to the runtime lets the queue and interface update on the right context. The details are covered in [playback](05-reproduccion.md).

## An End-to-End Example

Suppose the user changes the fictional song "Faro de papel" (id 17) to four stars. GTK requests the action; the runtime validates and persists the rating. SQLite saves the change and, when tag mirroring is enabled, records the durable intent. Views receive the delta and can recalculate a four-star smart playlist. The worker attempts to mirror the rating into the file. If that file has disappeared, the rating is not lost: the library remains the authority, and the file mirror stays pending.

Having each widget write its own tags directly would be shorter at first. It would make preserving that sequence across cancellations, restarts, or path changes far harder. Using tags as the primary database would also fail to handle playlists, play counts, or read-only files.

## Errors, Limits, and Provenance of Extensions

Services expose typed errors (`StoreError`, `MetadataError`, `PlaybackError`); the runtime turns them into application results and notices. `PlaybackBackendError` also distinguishes asynchronous failures discovered after accepting Play. `NotificationCenter` centralizes persistent and ephemeral notices; a task should not invent a separate message channel inside the status bar. Some conversions narrow the error detail, so preserving service context matters during diagnosis.

Rust alone does not eliminate native code. The workspace declares `unsafe_code = "deny"` with localized exceptions for process priority, locale initialization, and HashAB; describing it as an absolute prohibition with zero exceptions would be inaccurate. Safe wrappers still require review.

Comparing files against `d306c59` shows concrete additions: `domain/src/{smart_json,song_options,equalizer}.rs`, `playback/src/{transitions,visualizer}.rs`, `app_runtime/src/{incoming,library_exchange,lastfm,podcasts}.rs`, and `ipod/src/{nano,shuffle,photos}.rs`. The core iPod reader/writer already existed; attributing that entire crate to later work would erase original contributions.

Tests use in-memory implementations and `NullPlaybackService` to verify coordination without hardware. They prove observable contracts, not that every plugin or firmware is compatible. Build and test inventory for this edition are recorded in [testing](17-pruebas.md). The Cargo graph was checked against all 28 manifests; the separation of responsibilities was verified by reading the cited implementations rather than guessing from crate names.

## Code References

- `Cargo.toml`: `workspace.members` and lints; `crates/*/Cargo.toml` and `xtask/Cargo.toml`: internal dependencies.
- `crates/app/src/main.rs`: service construction and storage resolution.
- `crates/app_runtime/src/lib.rs`: `ApplicationRuntime`, commands, and injected services.
- `crates/app_runtime/src/library_hydration.rs`: `LibraryHydrationWorker`, `LibraryHydrationSnapshot`.
- `crates/app_runtime/src/library_scan.rs`: scan preparation, execution, and result application.
- `crates/app_runtime/src/{library_changes,metadata_writer,notifications}.rs`: changes, outbox, and notices.
- `crates/library_store/src/{lib,sqlite}.rs`: `LibraryStore`, `SqliteLibraryStore`, and connection access.
- `crates/playback/src/lib.rs`: `PlaybackService`, `PlaybackEvent`, and backend errors.
