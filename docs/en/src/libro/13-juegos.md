# Games: Preserving More Than Just a Folder

Click Wheel games pose a different problem from music. Copying a package without errors does not mean it shows up in the menu, its executable is authorized, or a saved game survives. The project had to separate those four outcomes and treat game directories as protected data off-limits to music sync.

Sustain-AFC manages a local library of packages and staged folders, installs and uninstalls in a controlled way, backs up saves, and diagnoses authorization. It ships no games, keys, donors, or firmware. Nor does it run game binaries on the PC or modify iPod firmware.

## IPG, Manifest, and Persistent Data

An `.ipg` is a ZIP archive, either flat or wrapped in a single top-level folder. Firmware consumes the installed tree, not the original ZIP:

```text
iPod_Control/
  Games_RO/<GUID>/
    Manifest.plist
    Manifest.plist.p7b
    Executables/…
    Resources/…
    iTunesArtwork
  GameData_RW/…
  GameStats_WO/…
  iTunes/IC-Info.sidb
```

`Manifest.plist` declares GUID, name, version, and platform variants with their executable and cover paths. A game GUID is a hex string of up to eight characters validated by `guid_valido`—not the device's FireWire GUID. The PKCS#7 signature and resources copy as opaque data; the project never re-signs them.

`GameData_RW` holds save files and `GameStats_WO` holds statistics written by the game or firmware. Both can outlive an uninstall: losing an executable and losing a save are distinct kinds of damage. `IC-Info.sidb` is the device-bound authorization store. Its presence does not prove it holds the authorization a specific game requires.

Executables carry `.sinf` files with opaque account references and protection material. Original metadata may also contain buyer name and email. The analyzer strips personal fields from its records, keeping only what inventory and compatibility need. Copying a package locally preserves its original contents, so real packages must never be published as test fixtures either.

## Inspecting a Package Without Trusting It

`ipod_games::zip::Zip` implements bounded reading of ZIP methods 0 and 8. It rejects encrypted ZIPs, ZIP64, duplicate entries (even case-insensitively), absolute paths, `..`, backslashes, control characters, and FAT32-incompatible names. Caps are 20,000 entries, 512 MiB per file, and 2 GiB total; suspicious compression ratios trigger on `size > compressed × 400 + 1 MiB`. Every extraction checks size and CRC-32.

`paquete::Origen` also accepts an already-staged folder. Its traversal rejects symlinks and enforces the same name and size limits; copying checks that file size does not shift mid-read. It lacks a ZIP's CRC and does not turn Apple's manifest digests into our own cryptographic verification. Importing into the local library adds a folder SHA-256 fingerprint and verifies the copy.

macOS packaging clutter such as `.DS_Store` and `__MACOSX` is skipped. One damaged file must not halt importing the rest: `Biblioteca::importar_carpeta` returns one result per source.

## Local Library and Compatibility

`biblioteca::Biblioteca` stores `juegos.json`, packages, staged trees, and extracted cover art. It deduplicates by SHA-256 and distinguishes a newer version of an existing GUID from an exact duplicate. Best-version selection requires compatibility and compares numeric version components—sorting "1.10" and "1.9" as plain text is not enough.

`compat::veredicto` uses manifest platforms and a mapping derived from packages and third-party documentation:

| Game family | Platforms accepted by code | Limit of the claim |
|---|---|---|
| video 5G / 5.5G | 1 | Executable availability; no own physical test across all games |
| Classic and nano 3G | 2 or 3 | Equivalence comes from formats and variants; own physical test was on Classic 7G |
| nano 4G / 5G | 4 | Packages with only 2/3 remain "uncertain", not confirmed |
| Families without Click Wheel games | None | Never installs as if they were a Classic |

Device identity reads `FamilyID`, `UpdaterFamilyID`, and firmware from SysInfo/SysInfoExtended. If no readable family exists, the UI never assumes Classic. The `firmware_probado` table reflects versions investigated by the iOpenPod reference, not firmware versions where Sustain physically ran games.

## Installing: Stage First, Make Visible Last

```mermaid
flowchart LR
    package[Local package] --> inspect[Validate and check compatibility]
    inspect --> backup[Back up authorization and saves in UI]
    backup --> staging[Copy into owned staging folder]
    staging --> verify[Verify and write Manifest last]
    verify --> publish[Rename to Games_RO / GUID]
    publish --> visible[Test menu and launch on iPod]
```

`operaciones::instalar` rejects already-installed games, packages missing `.sinf`, incompatibility, and insufficient space when the caller provides free-space info (reserving installed size plus 16 MiB). The UI supplies device identity and pre-checks; calling the library with empty options does not prove the device was backed up or identified.

Staging lives in an owned directory outside `Games_RO`. Each file copies and syncs, with `Manifest.plist` ordered last. Only then is the complete folder renamed to its final path. On error or cancellation, staging is cleaned up. An abrupt disconnect can leave owned remnants recognized by `limpiar_preparacion`; that cleanup never touches other game folders.

An `Instalado` result reports files and bytes transferred. **It does not mean "playable".** Rename-based publishing avoids exposing a half-installed game under normal conditions, but it does not replace checking hardware persistence after power removal. The code creates top-level save directories if missing; it never fabricates foreign save data.

## Uninstalling and Recovery

`desinstalar` backs up the game and its saves with SHA-256 verification before removing anything. It writes an operation journal with GUID, folder, and backup path, removes the manifest first so the menu hides the game immediately, and then removes read-only assets. Saves stay on the device.

If interrupted, the dialog offers to put missing files back or finish removal. `recuperar` verifies the full backup before taking either path; if damaged, it aborts and preserves the journal for another attempt. It never mistakes an invisible manifest-less folder for a healthy install.

`respaldar` writes `respaldo-juegos.json` with per-file size and SHA-256. `restaurar` verifies every backup file before copying; by default it adds missing files, counts identical ones, and reports conflicts without overwriting. Overwriting differences is an explicit option; extra destination files are never deleted. It can restore a backed-up authorization byte for byte, never mint one or adapt it to another device. General music restore excludes `IC-Info*`; game-specific recovery is reviewed separately.

Fictional example: "Laberinto de neón", GUID `AB123`, is installed with a save file. Uninstalling creates a verified backup and removes `Games_RO/AB123`; the save stays put. If interrupted after deleting the manifest, "Put it back" restores missing files from the backup and makes the game visible again. If the backup fails SHA-256, neither copying nor deleting begins. None of this example comes from a real collection.

## Authorization: Diagnosing Is Not Decrypting

`autorizacion::diagnosticar` reports family, firmware, catalog state, and the outer shape of `IC-Info.sidb`: size, envelope version, and a short fingerprint. It inspects which accounts installed `.sinf` files require and can compare installed contents against a local iOpenPod reference catalog. It never reveals accounts inside `IC-Info.sidb`, because it does not decrypt it.

The UI can back up databases and saves and launch iOpenPod for independent intervention. Sustain contains neither its authorization codec nor copied crypto tables or keys. Diagnostic logs omit account IDs and key material and truncate device identity.

One proven operational limit: in historical testing, opening the iPod with iOpenPod 2.1.4 rewrote the music database and moved `Play Counts` aside alongside its game work. Invoking an external tool therefore does not guarantee only authorization changes. Preserve stats and back up the catalog beforehand, then inspect what changed afterward.

## The Phase Playlist

Phase uses music on the iPod and expects its special playlist. A playlist named exactly `Phase` gets `mhyp+0x52 = 25` in `itunesdb::write_playlist`. Genius Mixes use value 32 on their own path, so neither overwrites the other. This is serialization support; it does not prove every music-referencing game keeps its links across a full library reorganization.

## Distribution and Usage Boundaries

The manager's GPL covers its own code, not Apple's or publishers' games, assets, firmware, or account keys. An open license on a preservation tool grants no rights over packages it handles. Public docs describe formats and data protection; they include neither games nor instructions for obtaining third-party keys.

Choosing to use a backup or external tool must respect applicable rights and authorizations. Technical ability to copy, diagnose, or restore does not establish ownership or settle local rules on technological protection measures. We claim no blanket legal exception for "preservation". The [iOpenPod license](https://github.com/TheRealSavi/iOpenPod) and local licenses are reviewed separately from game materials.

## What Was Verified

Synthetic tests in `tests/juegos.rs` cover ZIP layouts, hostile entries, compatibility, low space, interrupted installs, non-overwrite, backup/restore, staged folders, and metadata privacy. `tests/autorizacion.rs` adds unknown identity, read-only diagnosis, scrubbed logs, interrupted uninstall, and corrupted backup. A few real-package comparisons are ignored by default and require external files—never count them as public fixtures or universally executed tests.

The `device_sync` regression verifies that syncing and removing owned music leaves games, saves, and authorization untouched. That is an automated byte comparison on synthetic data, distinct from launching a game after a real sync.

The physical log from November 28, 2026 covers a **Classic 7G on firmware 2.0.4**: Tetris transferred via Sustain's operation and later opened and played; Bejeweled resumed an existing save and completed it. Asphalt4, Tamagotchi, SONG SUMMONER, and Cake Mania 3 also launched after fixing authorization with an external tool and restoring missing files. Sustain is not credited with generating that authorization, nor does this certify all titles or other generations.

The concrete lesson of that trial: a game can appear in the menu with its manifest while missing most of its resources, and an authorization store can have a valid-looking header without a usable session. File inspection and firmware execution answer different questions.

Code references: `crates/ipod_games/src/{paquete,zip,biblioteca,compat,dispositivo,autorizacion,operaciones,huella}.rs` (`Origen`, `Zip::abrir`, `Biblioteca::importar`, `veredicto`, `diagnosticar`, `instalar`, `desinstalar`, `respaldar`, `restaurar`, `recuperar`); `crates/ui_gtk/src/games_dialog.rs`; `crates/ipod/src/itunesdb.rs` (`write_playlist`); `crates/device_sync/src/tests/ipod.rs` (`la_musica_no_toca_juegos_partidas_ni_autorizacion`). Internal game research—especially its physical log and recovery recipe—backs the historical claims without publishing packages or account data.
