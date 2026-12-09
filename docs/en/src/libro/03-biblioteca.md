# From File to Song

A file is a sequence of bytes. A song in the library also has identity, star ratings, listening history, and playlist membership. Replacing `Faro.mp3` with a better copy should not erase twenty plays; unplugging a drive should not empty the collection. The manager's job is to keep those distinctions clear.

Sustain already separated the library model from its files. Sustain300e added, among other things, per-song playback options, checkboxes, an incoming folder, and controls to work without touching tags. This chapter describes tree `ebbc307`, with SQLite schema version **46**, even when historical notes mention earlier versions.

## Entering the Library

Scanning starts with a root directory and an exclusion list. `LibraryScanner` walks supported files through the `walk` module, skips working directories whose name starts with `.sustain-`, and queries `MetadataService`. The metadata backend uses `lofty` and native readers depending on format. Downloaded podcast episodes are excluded before tags are read: they belong to a separate catalog, even if their files sit nearby.

For a new file, tags provide initial values. For an already-known file, the size and modification-time fingerprint lets the scanner skip unnecessary tag parsing. That fingerprint saves work; **it does not prove identical content**. Two files with the same size and mtime can contain different bytes.

```mermaid
flowchart LR
    R[Root and exclusions] --> W[Directory walk]
    W --> K{Known and unchanged?}
    K -->|yes| U[Unchanged observation]
    K -->|no| M[Read initial metadata]
    U --> C[Reconcile with existing catalog]
    M --> C
    C --> S[Persist and reload SQLite]
    S --> V[Update catalog and views]
```

`run_library_scan_task` merges the scan output with existing tracks. Scanner observations do not freely overwrite canonical values edited in SQLite. After persisting, the store reloads ground truth from the database so edits and plays that happened during the scan are preserved too. If cancelled, completed work can still be kept. A root access error must not be interpreted automatically as "every song was deleted".

### Identity and Paths

`TrackId` is a positive identifier, distinct from the title, table order, and file path. `TrackLocation` pairs a path with `Available` or `Missing` status. Relative paths are stored as BLOBs in SQLite: Linux filenames can contain non-UTF-8 bytes, and lossy conversion to text would discard information.

The `Track` model stores metadata, the `checked` checkbox, rating, and `PlayStatistics`. It does not store a canonical SHA-256 of the audio: embedding cover art can change the file hash without changing the recording. Operations that need byte-level verification compute or validate their own fingerprints; device sync keeps a derived cache tied to full file state.

## SQLite: What Lives Where

| Table family | Information stored |
|---|---|
| `tracks` | Path, canonical tags, rating, counters, timestamps, and file observations |
| `playlists`, `playlist_entries`, `playlist_folders` | Playlists, ordered members, and folder tree |
| `smart_playlists`, `smart_playlist_rules` | Match mode, rules, limit, and smart playlist selection |
| `smart_playlist_frozen_tracks` | Members and order of a frozen selection |
| `track_analysis`, `track_online_status` | Analysis and online lookup results or attempts, with versions |
| `track_synced_lyrics` | Time-synced lyric lines and provenance |
| Option, album, podcast, and history tables | Per-item settings and complementary catalogs |
| Device and sync tables | Selections, manifests, and incremental staging |
| Tag outbox | Pending intents to mirror database edits back to files |

This is a map of table families, not the full DDL. `schema.rs` contains the initial schema and subsequent SQL steps; `migrations.rs` sets the order up to `CURRENT_SCHEMA_VERSION = 46`. Reading only the first `CREATE TABLE tracks` misses columns added later.

Migrations run inside transactions and advance `PRAGMA user_version`. Any failure must roll back its step. A database newer than the program is rejected; an unversioned database that already contains tables is not treated as an empty library either. The policy is append-only: add new steps while preserving published ones. Having a backup never makes quietly rewriting migration history acceptable.

Artist, album, album artist, composer, and genre are track attributes; views group the catalog on top of them. Do not picture a master artists table with a universal ID per name. Sort keys and normalization help compare and display variants; album ratings have their own representation in `album_rating.rs`.

## Cover Art and Lyrics

Cover art is not just another text column in `tracks`. `sustain-artwork` normalizes images and manages content-addressed assets by hash. The catalog records whether the scanner saw an embedded image; schedulers can use that observation to avoid redundant downloads. There are caches and payloads outside SQLite, including those used by the tag outbox. Backing up only the `.sqlite` file does not automatically preserve those external files.

Plain lyrics are part of track metadata; `SyncedLyrics` represents timestamped lines, and the store persists them along with their source. The remote module queries LRClib. Available text, correct track match, and audible timing accuracy are three different things: a provider response guarantees none of the other two.

## Duplicates: Two Tools, Two Criteria

Finding duplicates, consolidating records, and reviewing an incoming folder are not the same operation. The domain provides grouping and a consolidation plan choosing audio, tags, artwork, and rating. It rewrites playlist references to the survivor and preserves listening data according to the plan's rules. The runtime coordinates files and the recovery journal.

One unintuitive detail: `DuplicateAudioQuality` derives ordering from its fields. It compares `bitrate_kbps` first and uses `lossless` only as a tiebreaker. The test `highest_quality_audio_prefers_bitrate_then_lossless_on_tie` enforces this. Describing the whole application as "FLAC always wins" would therefore be inaccurate; besides, the user can override the proposed choice.

The incoming folder uses a different comparison. `incoming::same_song` requires matching normalized artists, title variants, and duration within a **6-second** tolerance. An older comment still mentions three; the active constant and implementation use six. Acoustic fingerprinting is not required for this match. That simplification can conflate live versions or remasters: stripping parentheticals from titles helps surface candidates, not prove musical identity.

Its `quality` function compares lexicographically:

```text
(estimated_lossless, bit_depth, sample_rate, kbps, extension_is_m4a)
```

Estimation relies on file extension, M4A above 500 kbps, or bit depth above 16 bits. For sources estimated as lossless, missing values default to 16 bits and 44,100 Hz; for others, bit depth and sample rate are zero. These are heuristics, not codec or provenance certification. An auxiliary spectral check looks for drops of at least 18 dB between adjacent high-frequency bands during the first minute; it cannot certify an original master either.

## New Songs and an Exception Worth Calling Out

`analyze_incoming_with_exclusions` classifies candidates as new, better, equal or worse, unreadable, video versions, and duplicates within the incoming folder. `copy_incoming` creates the destination exclusively, syncs, and compares every byte; it does not overwrite an existing target. The dialog presents proposals. New files are copied; better ones go through a staged file and the ID-preserving replacement path. Discarded items stay in the incoming folder.

Folder watching combines filesystem events with a signature poll every **60 seconds**, because changes made by another computer on a network share may not emit local events.

There is an important exception in this private snapshot: before showing results, the dialog calls `remove_duplicates_already_backed_up`. For a `NotBetter` candidate, it verifies that the corresponding track exists in the library and that **library and backup** match byte for byte; then it may remove the incoming file. It does not necessarily compare that incoming file against the other two. This is implemented behavior, not a conservative cleanup guarantee for the public product. Public policy requires explicit confirmation before cleaning the incoming folder; documenting this finding neither alters nor endorses that flow. Nothing in this chapter suggests running it on real music.

## Example: Swapping the File Without Losing the Song

The fictional library contains id 17, "Faro de papel" by "Órbita de cartón", a 128 kbps MP3 with four stars and twenty plays. A FLAC arrives with the same title, artist, and duration. The incoming folder proposes it as better under its heuristic; that alone does not authorize replacement.

After review, the operation stages the copy and swaps the file through the runtime's replacement path. Keeping id 17 preserves playlist references and statistics. If the original file was simply moved outside the app, missing-track relocation is used instead: the candidate is validated and the existing record's location is updated. Deleting the row and rescanning would mint a new ID and break associations.

This example illustrates the flow; its numbers are not a transcript of any user library. Copying bytes accurately also does not prove the audio decodes cleanly or is the intended version.

## Multiple Libraries and File Read-Only Mode

The picker lets you choose a database on startup; `--database` and `--config` make targets explicit, and `--local-scope` supports isolated test runs. Each database represents a library, not a tab over one global catalog. Preferences and caches also need attention when switching libraries.

`--no-tocar-archivos` and its startup environment variable inhibit normal tag writes and protected organization operations. Edits still save to SQLite. The mode does not make the database read-only, nor does it sandbox every helper feature; the cleanup exception described above requires separate review.

Using tags as the authority would avoid a database early on, but could not offer these guarantees. A more realistic alternative is exporting XML for interchange while keeping SQLite as internal state. Library XML includes IDs, scaled ratings, counters, dates, and playlist members; it is not a full application backup.

## Tests, Evidence, and Limits

The synthetic matrix in `migration_regression_tests.rs` walks versions up to the current constant, checking integrity, foreign keys, preservation, and idempotency; it also includes an independent fixture of the original 0.10.2 schema. Historical comments that say "42" do not change the active loop range. Metadata and scan tests cover fingerprints, exclusions, cancellation, and initial values. Incoming tests cover classification and non-overwriting copy.

These tests do not prove survival across every power loss, audible quality, or restoration of a real library. Before touching a collection, a backup must include a consistent database, the music, and required auxiliary files; restoration is rehearsed on a copy. With WAL active, blindly copying only the main database file while writes occur does not guarantee a coherent snapshot. The [backups](15-respaldos.md) chapter covers that procedure.

## Code References

- `crates/metadata/src/{scan,walk,read,exclusions}.rs`: `LibraryScanner`, traversal, and exclusions.
- `crates/app_runtime/src/library_scan.rs`: `run_library_scan_task`, reconciliation, and persistence.
- `crates/domain/src/{track,id,metadata,album_rating,synced_lyrics}.rs`: model and grouping.
- `crates/library_store/src/{schema,migrations,migration_regression_tests}.rs`: schema and tested guarantees.
- `crates/library_store/src/sqlite/{tracks,tag_mirror,synced_lyrics}.rs`: specific persistence modules.
- `crates/app_runtime/src/{metadata_writer,library_mutation,duplicate_consolidation,incoming}.rs`: outbox, relocation, and replacements.
- `crates/domain/src/duplicate_consolidation.rs`: `DuplicateAudioQuality` and consolidation plan.
- `crates/ui_gtk/src/{incoming_dialog,library_picker}.rs` and `crates/app/src/main.rs`: review, picker, and startup.
