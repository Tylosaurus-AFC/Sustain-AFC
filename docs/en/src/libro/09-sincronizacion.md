# Syncing Is a Round Trip

The initial problem was not filling an iPod: it was doing so without losing what you listened to away from home. The firmware records plays, skips, and ratings in files tied to its current catalog. If the app overwrites that catalog first and tries to read those files afterward, it can credit a play to the wrong song or lose it altogether. Sync begins by bringing information back before preparing the next trip.

Sustain-AFC splits the work among a coordinator in `app_runtime`, an incremental engine in `device_sync`, and format writers in `ipod`. The interface asks for a plan and receives progress; disk operations run off the GTK thread. There is no single "copy to iPod" that treats Classic, nano, and shuffle alike.

```mermaid
flowchart TD
    detect[Detect volume and identity] --> read[Read stats against previous catalog]
    read --> ledger[Apply deltas and save markers]
    ledger --> select[Resolve selection and options]
    select --> prep[Prepare transcodes, fingerprints, and artwork]
    prep --> plan[Diff manifest against present files]
    plan --> audio[Publish music copies]
    audio --> formats[Publish model-specific indexes]
    formats --> stale[Remove owned stale files if authorized]
    stale --> finish[Save state and set clock]
    finish --> eject[Safe eject and device check]
```

The diagram shows execution; the UI preview may be calculated before the final stats read. An old confirmation does not freeze the volume or files in place: the worker re-reads state and re-checks conditions when running.

## Detection and Guards Before Writing

`ipod_library::identify` inspects volume metadata and `iPod_Control/Device/SysInfo`; when that is not enough, it falls back to USB IDs for nano 6G/7G and shuffle 3G/4G. It rejects HFS+ volumes, read-only mounts, unknown models, and devices whose signing scheme requires a GUID that could not be obtained. The GUID can come from SysInfo or the hex prefix of the USB serial—data that must never appear in public examples.

`ensure_library_is_ours` allows an `iTunesDB` recognized by size and SHA-256, an empty one with zero tracks, or a missing one. On nano, it checks `iTunesCDB` when present. An unrecognized foreign database blocks sync. One concrete limitation on shuffle: this function still checks the `iTunesDB` path and does not authenticate `iTunesSD` directly; if `iTunesDB` is absent, it lets sync proceed. Its adoption barrier therefore does not extend to a foreign `iTunesSD`. Stats checks, owned filenames, and the manifest add other safeguards without turning them into proof of ownership over the whole volume.

The development tree also keeps an explicit write switch and a check that `Play Counts` was read. These are safeguards inherited from early testing; they do not replace a backup and preview. Model detection is not physical proof of compatibility either.

## Coming Back With Plays: Three Readers

### Classic: Positions, IDs, and a Content Marker

`ipod_plays::read_with_manifest` reads `Play Counts` before writing. `ipod::read_play_counts` requires an `mhdp` header, valid entry length, and an entry count matching the tracks in the previous catalog. Entry N pairs with track N's `dbid`; using the new catalog would be wrong even if both had the same row count.

The read marker stores the SHA-256 of the file read. If its contents are unchanged, a second read applies nothing. Another marker, tied to the catalog digest, records counts already applied per `dbid`. `apply_entries_at` computes:

```text
new_plays = current_count.saturating_sub(already_applied_count)
new_skips = current_skips.saturating_sub(already_applied_skips)
```

Thus, if a sync aborts and the user listens to more music, the next read applies only the delta, not the full cumulative total. Star ratings update as current state rather than summing. Local Mac timestamps convert to UTC using the system timezone. Local play events are added for statistics and the built-in Last.fm queue.

### nano: Dynamic.itdb Is the Source of Truth

`read_nano` opens `Dynamic.itdb` and `Library.itdb` read-only. For each track it first computes `max(play_count_user - play_count_user_original, 0)` (and similarly for skips), then subtracts what is already recorded in the import journal. The generation ties to the contents of `Library.itdb` and, if present, `iTunesCDB`. Ratings in `item_stats` are validated in `0..=100` in steps of 20 and compared against prior state.

A direct ID is accepted only if it belongs to this library's manifest. If an ID disappeared after a merge, a unique match by normalized artist, title, and duration within 2,000 ms is allowed. It never guesses the first of multiple candidates. Unmatched entries keep diagnostic data instead of crediting a similar song. The nano's auxiliary `Play Counts` file is marked read after this import so it is not double-counted.

### shuffle: Order Belongs to iTunesSD

`read_shuffle` parses `iTunesStats` according to the `iTunesSD` variant; `iTunesSD` positions determine file paths. It matches via the manifest and, when an auxiliary catalog exists, can fall back to a unique metadata-and-duration match within the same 2-second window. It never assumes the auxiliary catalog shares the same ordering.

The generation derives from `iTunesSD` plus any auxiliary database, because `iTunesSD` can remain byte-identical across syncs. A per-position log records what has been applied. If the device provides no valid timestamp, the entire import shares one estimated time; a CSV preserves that flag explicitly outside `play_events`, whose schema has no such column. Unmatched tracks are also saved to a report. An import timestamp must never be presented as an exact listening time.

After a sync, firmware may not recreate `iTunesStats` until the player is used. Its absence is accepted when our own log records a prior read; without that history, reading blocks. That case is distinct from a present but malformed file.

Journals and deltas are covered by retry tests. They are not an exactly-once distributed transaction: SQLite updates and device markers write in separate steps. A crash right between them requires diagnosis; never claim absolute immunity to power loss.

## Selection, Preview, and Preparation

The coordinator resolves full library, playlists, artists, manual selection, and checked tracks, adding media kinds according to per-device options. Manual mode preserves an explicit list fed by drag-and-drop or autofill. Choosing a smart playlist fixes its members for that run; when rules have native equivalents, they are also serialized for firmware. Untranslatable rules materialize as static playlists.

`engine::plan` computes additions, replacements, unchanged files, proposed removals, unplayable formats, and free space. `compute_diff` compares paths as the device sees them, along with manifest, fingerprint, and on-disk size. Music paths are stable: `F{id mod 50}/S{id in base 36, at least six digits}.{ext}`. Fictional track id 51 lands at `F01/S00001f.mp3`; editing its title does not mint a new path.

Space needed to replace a copy includes the full temporary file: the previous copy still occupies disk until rename. `ipod_copy_peak` computes that high-water mark over the sequence and does not credit space from removals that must wait. That fixed false out-of-space blocks when replacing AACs on small devices without sacrificing the old copy if transfer fails.

`prepare_sync_request` reuses caches keyed by recipe, options, and original file state; for tracks already on-device it checks manifest size, mtime, and options to avoid opening and re-encoding everything each time. A conversion cache is regenerable; the original is not. Cover art can be re-read without re-encoding audio. Sources are checked before copying to catch changes made mid-preparation.

Classic keeps native copies when recompression is not requested; the modular audio engine runs on shuffle or when compact compression is chosen. Incompatible formats and lossless sources follow their own transcode paths. Shuffle receives audio even when the source is video; no video catalog is sent to it. Leveling and recipe details are in [Volume](10-volumen.md).

## Publishing Order by Engine

| Phase | Classic | nano 6G/7G | shuffle 3G/4G |
|---|---|---|---|
| Copies | Prepared audio | Prepared audio | Prepared audio |
| Auxiliaries | `.ithmb`, ArtworkDB; Genius Extras when enabled | `.ithmb`, ArtworkDB; SQLite DBs and CBK | VoiceOver WAVs |
| Old events | Remove already-preserved `Play Counts` and `OTGPlaylistInfo` | Remove already-read auxiliary events | Remove already-preserved `iTunesStats` and `iTunesPState` |
| Catalog | Signed `iTunesDB` | Signed `iTunesCDB`, then empty `iTunesDB` | `iTunesSD` |
| Post-catalog | Owned stale artwork; photos if selected | Owned stale artwork | Final catalog state |

The table simplifies exact order: on Classic, event removal precedes Extras; on nano, it precedes SQLite publishing. `write_catalogue` builds entries only for copies actually present, so a vanished source that the engine may skip never leaves a new track pointing at thin air. Unrecoverable transport errors stop the sync. Genius data is pruned to actually present tracks before publishing.

Every successful copy is recorded immediately via `ManifestJournal`. Before swapping the catalog, both old and new identities are logged; afterward only the published one remains. If power drops between rename and final log, the next run recognizes either database as ours. Music deletions touch only manifest-owned files and only when `remove_stale` is authorized. That mirror capability is not blanket permission to delete music: usage policy requires a backup and review for destructive operations.

## What "Atomic" Means During a Disconnect

`DeviceRoot::publish_file_with` creates an exclusive temp file in the same directory, writes and checks length, calls `flush` and `sync_all`, publishes via `renameat`, and syncs the parent directory. It operates through relative directory descriptors and rejects symlinks or non-regular targets. A failure before rename leaves the previous final file intact; a failure afterward may already have published the new file even though the call returns an error.

This guarantee is **per file**, bounded by filesystem and hardware guarantees. It does not turn all SQLite DBs, CDB, audio, and artwork into one atomic transaction; a drop between files can leave mixed versions. Nor can it heal a corrupted FAT volume or a device that dropped buffered writes. Publishing order minimizes broken references and the journal lets you resume; backups remain mandatory.

On retry, `cleanup_stale_temporary_files` removes only our own `.sustain-write-<pid>-<id>.tmp` files inside known audio, database, artwork, voice, and photo directories. It never sweeps the whole volume indiscriminately. Foreign files and other programs' temp files are left alone.

## Backups and Protecting Foreign Areas

The UI stage `BackingUp` in `DeviceSyncPreparation::run` accompanies reading statistics. **It does not create a full iPod backup.** The code reviewed does not perform an automatic full backup before every sync. Operational rules require a current backup, a preview, and rehearsing on a copy before major writes; the [backups chapter](15-respaldos.md) explains the difference.

Music sync never manages `Games_RO`, `GameData_RW`, `GameStats_WO`, or `IC-Info.sidb`. A general restore of the `iTunes` folder must exclude the `IC-Info*` family; restoring authorizations is a dedicated operation, not part of the music catalog. Nor should you replace the whole `iPod_Control` folder to "fix" a database: it holds data the music engine does not own.

Contacts, calendars, and notes use a separate surface and manifest outside `iPod_Control`. Runtime photo sync is wired for Classic via `family.is_classic()`: having photo serialization code does not prove an equivalent flow on nano. Device firmware and system restores are out of scope for these engines.

## A Fictional Retry

A library has 10 plays of "Bruma de cartón". The Classic reports 3 new plays; the read brings the total to 13 and logs 3 applied. Copying another song fails before rename, leaving its old file untouched. Later the user plays "Bruma" twice more: the same `Play Counts` file now reports 5. The retry adds `5 − 3 = 2`, reaching 15, copies only the pending file, and publishes the catalog. This assumes the previous markers saved cleanly; it does not hide the failure window between database and journal.

## Evidence and What Still Requires Hardware

`ipod_disconnections.rs` injects `BrokenPipe` and partial temp files during audio copy and catalog publishing on Classic, nano 6G, and shuffle 4G, plus artwork/Genius on their respective engines. It also tests space recovery during replacements and temp-file cleanup. These are transport simulations on temporary directories, not physical USB pulls.

`ipod_plays.rs` covers incremental Classic rereads, nano deltas, and shuffle variants with ambiguous matches and estimated timestamps. The regression `la_musica_no_toca_juegos_partidas_ni_autorizacion` compares protected areas before and after syncing and removing owned music. Operational logs from December 2, 2026 document real play/skip imports on the three reference devices; December 3 Genius playlists add specific physical validation. They do not extend those results to every generation or real disconnects. No new device writes were performed for this edition.

Code references: `crates/app_runtime/src/device_sync.rs` (`DeviceSyncPreparation::run`, `prepare_sync_request`, `build_worker_sync_request`), `ipod_plays.rs` (`read_with_manifest`, `read_nano`, `read_shuffle`, `apply_entries_at`); `crates/device_sync/src/{engine,ipod_library,device_root,journal}.rs` (`plan`, `compute_diff`, `ipod_copy_peak`, `write_catalogue`, `publish_file_with`, `ManifestJournal`); `crates/device_sync/src/tests/{ipod,ipod_disconnections}.rs`. Disconnect research and sync logs serve as historical evidence within the stated bounds.
