# Inside the iPod: Files, Indexes, and Signatures

Copying a song onto an iPod like a USB thumb drive is not enough to make it show up in its menu. The firmware reads a catalog: that is where it finds titles, physical paths, playlists, and counters. Cover art lives in a separate index; some models also demand cryptographic signatures and auxiliary databases. The audio file is the merchandise; these structures are the warehouse inventory.

Sustain-AFC separates format encoding from file transfer. `crates/ipod` takes `IpodLibrary`, `IpodTrack`, and `IpodPlaylist` and produces bytes; `crates/device_sync` decides what to copy and how to publish it; `crates/app_runtime` prepares transcodes and imports statistics. Input types are neither GTK objects nor live connections to the user's library.

## Three Catalog Families

| Engine | Published catalog | Returning statistics | Signature |
|---|---|---|---|
| Classic; compatible earlier profiles | `iPod_Control/iTunes/iTunesDB` | `Play Counts`, tied to catalog order | hash58 on Classic and nano 3G/4G; none on earlier profiles |
| nano 6G/7G | `iTunesCDB`, databases under `iTunes Library.itlp`, empty `iTunesDB` | `Dynamic.itdb` | HashAB on CDB and `Locations.itdb.cbk` |
| shuffle 3G/4G | `iTunesSD` | `iTunesStats`; `iTunesPState` is auxiliary state | None |

This table describes code paths; it does not certify every listed device. Nano 5G has no music-sync profile in `Family`; shuffle 1G/2G has no integrated writer either, though the stats reader accepts an older format. Reading a format and safely writing it are different capabilities. See the [compatibility matrix](../compatibilidad.md) for per-generation evidence.

## iTunesDB: A Tree of Records

Every record starts with a four-byte tag and length fields. Ordinary integers are little-endian and metadata strings are UTF-16LE; smart-playlist rules are a deliberate big-endian exception. Do not picture the file as a single C struct: headers and child records have varying sizes.

```mermaid
flowchart TD
    root["mhbd: library"] --> songs["mhsd 1 / mhlt: tracks"]
    songs --> track["mhit: ID, duration, counters, options"]
    track --> text["mhod: title, path, artist, album…"]
    root --> lists["mhsd 3 & 2 / mhlp: playlists"]
    lists --> playlist["mhyp: identity and settings"]
    playlist --> members["mhip: members / mhod 100: position"]
    playlist --> rules["mhod 50 & 51: preferences and rules"]
    root --> albums["mhsd 4: albums"]
    root --> artists["mhsd 8: artists"]
    root --> genius["optional mhsd 9: Genius ID"]
```

`itunesdb::write` writes catalog version `0x30`, the track section, playlists in two representations, albums, artists, and empty sections 6, 10, and 5. Section 9 is added when Genius data is present. The master playlist comes first and carries navigation indexes and jump tables built by `sort.rs`.

An `mhod` does not always mean "string". Type 1 on a track is title, 2 is path, and 3 is album; on playlists it also represents members, preferences, and indexes. Smart playlists use MHOD 50 for settings and 51 for `SLst` rules. `device_sync::ipod_library::smart_rules` translates only known rules: if any lacks an equivalent, it emits a static playlist with pre-evaluated members. That preserves a reproducible selection without pretending firmware can evaluate an unknown rule.

Catalog paths use `:` separators, such as `:iPod_Control:Music:F01:S000001.mp3`; on disk they are ordinary Linux directories. Track record IDs start at 52 and depend on order; the persistent `dbid` derives from the song's local ID. They are not interchangeable. For playlists, `persistent_id` takes the first eight little-endian bytes of SHA-256 over NUL-separated components and maps zero to one. It includes device, name, and occurrence index to distinguish homonymous playlists; renaming a playlist can change its ID. Auxiliary nano entities use a different derivation, `nano::stable_pid`, based on SHA-1—do not confuse those with track IDs either.

## Signing Without Confusing Signature and Authorization

hash58 is an HMAC-SHA1 over the normalized file. Its key derives from eight bytes of the FireWire GUID: compute the least common multiple of each byte pair, apply the AES S-box and its inverse, and take SHA-1 of an 18-byte seed followed by the 16 mixed bytes. To sign, set scheme 1 at `mhbd+0x30`, zero out database ID `0x18..0x20`, bytes `0x32..0x46`, and signature slot `0x58..0x6c`; then restore the fields and write the digest. `hash58.rs` generates its S-boxes from their mathematical definition instead of copying lookup tables.

The signature proves the expected binding between catalog and device; it does not encrypt music and does not authorize games or protected content. A bad signature can make the firmware show an empty library even though the audio files remain on disk.

`compress_and_sign_hashab` preserves the `mhbd` header, compresses the body with zlib level 1, updates length, and sets `+0xA8=1`. It selects scheme 3 and computes SHA-1 with database ID, hash58, hash72, and HashAB zeroed. That digest enters `sustain_hashab::sign` alongside the GUID and returns 57 bytes for `+0xAB`. The wrapper uses 23 constant bytes as random input per the reference implementation.

The nano also requires `Locations.itdb.cbk`. `nano::locations_cbk` splits `Locations.itdb` into 1 KiB blocks, concatenates their SHA-1 digests, and takes another SHA-1 of that concatenation. The file holds, in order, a 57-byte HashAB signature, the 20-byte final digest, and one 20-byte digest per block. For 2,500 fictional bytes there are three blocks: the CBK is `57 + 20 + 3×20 = 137` bytes. It is not a per-song signature.

## The Nano Databases

`nano::databases` projects the library into these files:

| File | Primary contents |
|---|---|
| `Library.itdb` | `item`, albums, artists, containers/playlists, and navigation links |
| `Locations.itdb` | Physical paths, extensions, sizes, and file types |
| `Locations.itdb.cbk` | Signed checksum book for locations |
| `Dynamic.itdb` | Play counts, timestamps, ratings, and bookmarks |
| `Extras.itdb` | Auxiliary chapter and lyrics tables |
| `Genius.itdb` | Genius configuration, metadata, and similarities |

Databases are built off-device, closed, and serialized to bytes before publishing. `iTunesCDB` is the authoritative catalog in this design; keeping a populated `iTunesDB` alongside it would introduce a conflicting description, so `iTunesDB` is published empty. Timestamps in these databases use the 2001 Core Data epoch; `Play Counts` uses the 1904 Mac epoch in local time. Mixing them without conversion shifts listening history by decades.

## iTunesSD: The Shuffle Goes Its Own Way

`shuffle::write_itunes_sd` produces a 64-byte `bdhs` header, an `hths` offset table, one `0x174`-byte `rths` record per track, followed by `hphs` and `lphs` playlist records. Everything is little-endian, with neither hash58 nor HashAB. The master playlist uses ID zero; other playlists store table indices.

Each track carries a volume-root path, format, start/stop trim, bookmark, shuffle/remember flags, album/artist IDs, and VoiceOver ID. The path field holds 256 bytes: paths of 256 bytes or longer do not fit and are excluded, as are video records. Manual volume adjustment is stored in integer dB; Sound Check baked into audio samples is not added a second time there. Spoken-name WAV files live outside the catalog under `Speakable/Tracks` and `Speakable/Playlists`.

The firmware does not read a music `iTunesDB` as the shuffle's playback index. The reader may consult an existing auxiliary database to match metadata and distinguish stats generations; that does not turn it into the index the player runs.

## Cover Art: Index and Pixels Kept Apart

`ArtworkDB` stores image references, formats, paths, offsets, and sizes. Raw pixels live in `F<format>_<n>.ithmb`, typically little-endian RGB565 with the profile's row stride—not renamed JPEGs. A typical record chain runs `mhod 2 → mhni → mhod 3`, down to the pixel filename.

`CoverSet`, `artwork::shards`, and `database_with_mixes` keep image IDs aligned between catalog and ArtworkDB. Profiles with shared images reuse one cover across tracks; older ones keep a per-track identity even when sharing pixels. Sustain caps each shard at 32 MiB because it builds shards in memory. On Classic, F1061 is 55×55 with 112-byte rows; rounding it to 56×56 distorts the image. Nano 6G and 7G use different format sets; 7G adds the auxiliary MHAF record.

For example, two fictional songs from "Órbita de Papel" can share one cover. The code does not store two JPEGs: it prepares each profile size, assigns IDs, and writes indexes and pixel shards. A cover that looks valid on a PC can still fail on firmware due to geometry or ID linkage.

## What Comes From Third Parties

The original core of `ipod` is Sustain's own GPL-3.0-or-later code, written against formats documented by others. `crates/ipod/PROVENANCE.md` records referencing `libgpod` 0.8.3, revision `7982c5554f78dde47fd006afbeff659201d6db3d`, for format layout, profiles, and artwork. `libgpod` is LGPL-2.1-or-later and its hash58 file is BSD-3-Clause. Consulting it does not mean using its writer in production—in fact, rewriting libraries via `libgpod` was avoided because it dropped nested smart-playlist rules.

Extensions warrant a clarification: the historical header in PROVENANCE saying "no translations" describes the initial core. `nano.rs` explicitly states a translation of iOpenPod's SQLite schemas under GPL; artwork extensions reference its revision `a03fa8d44f1d90c7281723aa54321c08608937fe`. The shuffle format also cites the free iPod-Shuffle-4g project. Not all reverse engineering belongs to this project.

HashAB is **vendored C code**, built by `crates/hashab/build.rs`, and its Rust wrapper contains an explicit `unsafe` FFI boundary. The declared upstream is Dylan Staley, [dstaley/hashab](https://github.com/dstaley/hashab); its `LICENSE` carries the [Unlicense](https://unlicense.org/). In addition, `vendor/hashab/edonr.c` carries its own permissive notice from Aleksey Kravchenko. Both notices must be preserved: summarizing the whole folder as "no rights or notices" would be wrong. The local copy does not pin an exact upstream commit hash in a manifest—a traceability gap, not evidence of a different license. The wrapper's GPL neither erases those notices nor grants rights over games, firmware, or music.

## Evidence and Limits

An empty fixture generated by `libgpod` provides a known-answer test for hash58 independent of our own writer. PROVENANCE also logs synthetic catalogs of 0, 1, 4, and 500 tracks parsed by `libgpod` and Classic/video artwork decoded with expected colors and geometry: structural validations, not listening tests or generation certifications.

Logs from December 2, 2026 document real syncing and statistics reading on Classic 7G, nano 6G, and shuffle 4G. Genius playlists saved on Classic and nano on December 3 add evidence for that specific path. They do not automatically prove photos, every format, every playlist type, or other models. Nor is `read_contents` a lossless round-trip editor for every unknown field in a third-party database: rebuilding a catalog requires knowing what is dropped and holding a backup.

Code references: `crates/ipod/src/{itunesdb,model,hash58,nano,shuffle,artwork,profile,sort}.rs` (`write`, `read_contents`, `read_play_counts`, `locations_cbk`, `write_itunes_sd`); `crates/hashab/src/lib.rs` (`sign`), `crates/hashab/vendor/hashab/{LICENSE,edonr.c}`; `crates/device_sync/src/ipod_library.rs` (`identify`, `library`, `persistent_id`, `write_catalogue`). Internal format, device, and Genius test logs informed this reconstruction; none of their personal data is published.
