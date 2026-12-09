# Backing Up So You Can Come Back

A music library accumulates more than audio files. Star ratings, playlist order, play counts, bookmarks, and game saves can represent years of use. Rescanning a folder recovers titles; it does not necessarily rebuild that history. A backup strategy must know which data is authoritative and which can be regenerated.

This project protects those states with different mechanisms: consistent SQLite snapshots, SHA-256-verified game backups, sync manifests, and per-file atomic publishing. None replaces all the others. A manifest knows what was copied; a backup preserves the bytes to restore it.

## Map of What Is Worth Keeping

| State | What it protects | Recovery and limits |
|---|---|---|
| Original media files | Audio, video, tags, embedded cover art | Independent copy of the media; cannot be rebuilt from the database |
| SQLite library | Authoritative metadata, ratings, playlists, stats, options, device selections, and persistent queue | Consistent snapshot compatible with the app version |
| Configuration | Paths, preferences, and service choices | Reviewed copy; never publish credentials or personal paths |
| iPod catalogs and events | Firmware view and unimported activity | Back up catalog and event files together before replacing them |
| Games and saves | `Games_RO`, `GameData_RW`, `GameStats_WO`, same-device authorization | Verified backup and targeted restore |
| Extra local data | Podcast downloads, local game library, user files | Do not assume they live inside the music folder |
| Caches | Transcodes, prepared artwork, analysis, and waveforms | Generally regenerable, though keeping them saves time |

In Sustain, the database outranks file tags after import: rescuing only audio files can revert ratings or edited metadata if you rebuild from scratch. Exporting XML or M3U helps move data around, but it is not a full snapshot of SQLite and its options.

## SQLite and the WAL Journal

An open database can hold committed writes in `-wal` that have not yet checkpointed into the main file. Copying only `biblioteca.sqlite` with a plain file copy does not guarantee a consistent snapshot. That is why automated paths use SQLite APIs:

- Before migrating a persistent database, `backup_before_migration` uses `rusqlite::backup::Backup`, capturing committed WAL state.
- Before a batch edit, `SqliteLibraryStore::backup_before_batch_edit` uses `VACUUM main INTO ?1` with a unique nanosecond-timestamped filename.
- The packaging periodic-backup helper uses `sqlite3 .backup`, also a consistent logical copy.

The pre-batch-edit backup writes a fresh standalone copy next to the database. If there is no persistent storage or the copy fails, it returns an error; an in-memory database never receives the same backup. A copy sitting next to the original helps undo a bad edit, not survive failure of the entire drive.

## Migrating Without Rewriting History

The documented tree's schema version is **46**, defined by `CURRENT_SCHEMA_VERSION`. The migration list is contiguous, and published steps are never edited retroactively to "fix" existing installs—you append a new step. Older notes still mention 42; `migrations.rs` is the authority for this edition.

`migrate` enables foreign keys, reads `PRAGMA user_version`, and rejects two dangerous states: a database newer than the app, and an unversioned database that already contains app tables. An empty database initializes schema and seed state in one transaction. An existing database runs each pending migration in its own transaction, advancing `user_version` as it goes.

Before the first change to an existing database, the app creates `<db>.antes-migracion-vN`, where N is the target version. The copy builds in an exclusive temp file via the backup API, closes and syncs, and publishes via hard link without overwriting any earlier copy. If a regular file with that name already exists, the first copy is preserved. If the path is another object type or the copy fails, migration aborts before touching the database. Preserving a pre-existing copy does not re-authenticate it, so verify and keep track of its provenance.

```mermaid
flowchart TD
    open[Open database] --> version[Read user_version]
    version --> invalid[Reject future version or ambiguous DB]
    version --> current[No-op if already current]
    version --> snapshot[Consistent snapshot of previous DB]
    snapshot --> fail[If it fails: abort without migrating]
    snapshot --> steps[Apply pending steps in transactions]
    steps --> ok[Keep prior backup and final version]
    steps --> rollback[Roll back failed step]
```

The pre-migration snapshot preserves the starting state of the whole upgrade. If a late step fails, earlier steps may already have committed—the sequence is not claimed as one giant atomic transaction. The prior copy lets you inspect and restore the starting point.

Recent schema additions include normalized frozen smart-playlist selections (42), per-episode artwork (43), explicit content flags (44), persistent Last.fm queue (45), and voice memos as a media kind (46). Notably, the Last.fm migration marks prior play history as already sent so inaugurating the queue never floods Last.fm. Restoring an old database must not be used to replay scrobbles already accepted by an external service.

## Periodic Backup: Implementation and Limits

The development tree includes a packaging helper and a systemd unit/timer. The timer combines a daily schedule, a post-boot run, persistence, and randomized delay; the service runs at low priority. The helper accepts environment variables for data directory, music, and destination. Its private defaults must be replaced with configuration on export—they are not a universal public recipe.

The database copies via `.backup` to a local temp file and then to a dated destination, keeping the 30 most recent database snapshots. A second run on the same day can overwrite that day's copy. Music mirrors with `rsync -a --inplace` and **without `--delete`**. That prevents propagating an accidental deletion into the backup, though it can update an existing file in place without keeping per-edit versions, and `--inplace` does not publish remote files atomically. Calling it an "immutable archive" would be false.

The helper verifies that the destination's parent directory is a mount point; if unmounted, it skips the run. It logs errors and can send desktop notifications. Its last-run timestamp writes even when part of the job fails, so that stamp alone does not prove success—check exit status, logs, and contents. It is not an all-in-one backup manager for every iPod, nor does it automatically include podcasts, config, or games outside its configured paths.

## An iPod Needs a Coherent Snapshot

Writing to an iPod requires a current backup, preserved stats, and a change preview. The syncer's `BackingUp` UI stage does not prove a full backup: in code it corresponds to reading stats first. The operational rule is broader than that UI label.

For Classic, keep at least `iTunesDB` and its original `Play Counts` together, alongside media and auxiliaries needed to recover the player. For nano, preserve `iTunesCDB`, the SQLite set, and events; for shuffle, keep `iTunesSD` and `iTunesStats`, never substituting another family's catalog. Position-based event files only make sense paired with the catalog from their own generation.

The local manifest and `CatalogueRecord` record known files and identities; they do not store audio copies. They help resume sync and block foreign libraries, yet if the iPod's disk dies they cannot rebuild its files without the library or a backup. Keep stats markers and reports while investigating a failure: deleting them can turn a retry into a duplicate import.

A general music restore must never overwrite `IC-Info*`, `Games_RO`, `GameData_RW`, or `GameStats_WO`. Rolling back `iTunesDB` and rolling back game saves are separate decisions. Authorization is bound to one physical device and never transfers to another iPod just because it is the same model.

## Game-Specific Backups

`ipod_games::operaciones::respaldar` logs every path with size and SHA-256 in `respaldo-juegos.json` and verifies each copy. `restaurar` validates the entire backup first, then copies missing files, leaves identical ones untouched, and reports conflicts. Overwriting differences requires an explicit flag, and extra destination files are never deleted.

Before uninstalling, the game and its saves are backed up and a journal is written. Recovering an interrupted uninstall re-verifies that backup before restoring files or completing removal. Before launching an external authorization tool, the dialog backs up the entire `iTunes` folder and save directories. Those backups can hold sensitive data and never belong in a public repository.

Manifests and SHA-256 detect tampering or corruption; they do not make an untrusted backup trustworthy or replace access controls. Verification applies to the user's own local backups. Authorizations are never downloaded or distributed as "repair files".

## Recovering on a Copy: Fictional Example

Suppose a test library sits at `/srv/ejemplo/biblioteca.sqlite` and a consistent backup sits at `/srv/rescate/biblioteca-copia.sqlite` (all fictional names). Close the writing app and preserve a copy of the damaged state for diagnosis. First inspect the backup read-only:

```sh
sqlite3 -readonly /srv/rescate/biblioteca-copia.sqlite 'PRAGMA integrity_check; PRAGMA user_version;'
sqlite3 -readonly /srv/rescate/biblioteca-copia.sqlite 'PRAGMA foreign_key_check;'
```

The first query should return `ok` followed by a version the app can open; the foreign-key check should return no violations. These queries do not prove the referenced audio files exist. Compare track counts, playlists, ratings, and recent plays against expectations.

Next, make a **fresh working copy** of the backup and test it in an isolated instance using `--database` and `--config`, or `--local-scope` in a scratch folder. Never open your only backup directly as a live database: startup could migrate it. Check the music root in that config and keep iPod writes off. Only after verifying the copy should you swap it into production—with the app closed and without mixing WAL files from another database.

For an iPod interrupted mid-copy, the usual first step is reconnecting and retrying with its recognized journal and catalog, not blindly restoring an entire folder. If identity verification fails, inspect the live catalog and backup rather than stripping the guard to force a write. Repairing FAT or firmware is a separate job not implemented as "restore iPod" in these engines.

## How This Was Tested

`migration_regression_tests.rs` builds synthetic libraries from older versions up to the current one, checking stable data, integrity, foreign keys, and idempotent reopening. It includes an independent fixture of Sustain 0.10.2's schema 26 so verification cannot hide a shared bug in today's registry.

`backup_and_failed_migration_preserve_data` holds committed WAL data, blocks the backup target, and verifies neither data nor version changes; it then injects a failing SQL step and confirms rollback, backup contents, and preservation of the first backup on retry. `batch_edit_backup_is_independent_and_includes_wal` checks standalone snapshots and readability of backed-up rows. These run on synthetic files, not personal database restores.

Game tests cover corrupted backups and interrupted recovery. `device_sync` disconnect simulations verify resume and protection of previous copies. Historical game recovery on a Classic 7G—with user-confirmed save files on November 28, 2026—is physical evidence for that case; it does not certify full restoration of every iPod or recovery of a failing disk.

There is no evidence here of a periodic full drill that wipes and rebuilds an entire environment from public backups. Snapshot retention, notices, and consistent copies are implemented mechanisms; actual recoverability also depends on healthy media, valid paths, permissions, and verifying the result.

Code references: `crates/library_store/src/migrations.rs` (`migrate`, `backup_before_migration`, `CURRENT_SCHEMA_VERSION`), `sqlite.rs` (`backup_before_batch_edit`), `migration_regression_tests.rs`, and `lib_tests.rs`; `crates/app_runtime/src/{device_sync,ipod_plays}.rs`; `crates/device_sync/src/{engine,journal,ipod_library}.rs`; `crates/ipod_games/src/operaciones.rs` (`respaldar`, `restaurar`, `recuperar`); `crates/ui_gtk/src/games_dialog.rs` (`preparar_iopenpod`). The packaging helper and internal migration, disconnect, and game logs were reviewed as development evidence without turning private paths into public defaults.
