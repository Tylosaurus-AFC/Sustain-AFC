# Compatibility: One Feature, One Model, One Piece of Evidence

This matrix describes **Sustain-AFC**, based on the code integrated into `master` through `ebbc307`, reviewed on **December 8, 2026**. It is neither a list of theoretical hardware capabilities nor a certification of every firmware. A generation recognized over USB can still lack playback testing. A cleanly written database can still fail to appear on screen.

Historical logs initially called the test Classic a "6.5G"; later diagnostics identified **model MC297, firmware 2.0.4: Classic 7G**. Synthetic tests with model B562 correspond to `Classic2`/6.5G and **do not prove that a second physical unit was tested**. This correction avoids stretching one result across three generations.

## How to Read the Status Codes

| Code | Status | What it lets you claim |
|---|---|---|
| **PF** | Physically tested | A record exists of that operation on that device. Notes specify whether it was file reading, generation/saving, or user confirmation. It does not guarantee the entire experience. |
| **VP** | Partial validation | Automated tests, simulation, structural validation, or real sync exist; a substantial part of the firmware, listening, or retry flow is still missing. |
| **EX** | Experimental | An implementation or preparation path exists with specific limitations and insufficient end-to-end validation. |
| **NP** | Not tested | No specific evidence was found for that feature on that generation. Results are never extrapolated from another generation. |
| **NC** | Not supported | The functional path is not implemented/accepted by Sustain-AFC, or the format lacks that feature. It does not always imply hardware inability. |

Suffixes refer to [evidence](#evidence-and-conditions). **P** marks NP cells for recognized models; **U** marks unsupported ones. Capacity/color variants are not listed as separate generations. "Smart playlists" distinguishes native rules from an evaluated, frozen list; "recovery" means sync retry, not firmware restoration.

## Catalog and Statistics

| Model / generation | Music | Playlists | Smart | Artwork | Ratings | Plays | Skips |
|---|---|---|---|---|---|---|---|
| iPod 1G | NP·P | NP·P | NP·P | NC·P | NP·P | NP·P | NP·P |
| iPod 2G | NP·P | NP·P | NP·P | NC·P | NP·P | NP·P | NP·P |
| iPod 3G | NP·P | NP·P | NP·P | NC·P | NP·P | NP·P | NP·P |
| iPod 4G monochrome | NP·P | NP·P | NP·P | NC·P | NP·P | NP·P | NP·P |
| iPod photo / color | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P |
| mini 1G | NP·P | NP·P | NP·P | NC·P | NP·P | NP·P | NP·P |
| mini 2G | NP·P | NP·P | NP·P | NC·P | NP·P | NP·P | NP·P |
| video 5G | NP·V | NP·V | NP·V | NP·V | NP·V | NP·V | NP·V |
| video 5.5G | NP·V | NP·V | NP·V | NP·V | NP·V | NP·V | NP·V |
| Classic 6G (2007) | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P |
| Classic 6.5G (2008) | VP·R | VP·R | VP·R | VP·R | VP·R | VP·R | VP·R |
| **Classic 7G (2009)** | VP·C | VP·C | VP·C | VP·C | VP·C | **PF·C** | **PF·C** |
| nano 1G | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P |
| nano 2G | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P |
| nano 3G | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P |
| nano 4G | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P |
| nano 5G | NC·U | NC·U | NC·U | NC·U | NC·U | NC·U | NC·U |
| **nano 6G** | VP·N | VP·N | VP·N | VP·N | VP·N | **PF·N** | VP·N |
| nano 7G | NP·P | NP·P | NP·P | VP·N7 | NP·P | NP·P | NP·P |
| shuffle 1G | NC·U | NC·U | NC·U | NC·U | NC·U | NC·U | NC·U |
| shuffle 2G | NC·U | NC·U | NC·U | NC·U | NC·U | NC·U | NC·U |
| shuffle 3G | NP·P | NP·P | NP·S | NC·S | NC·S | NP·P | NP·P |
| **shuffle 4G** | VP·S | VP·S | VP·S | NC·S | NC·S | **PF·S** | **PF·S** |
| touch / iPhone | NC·U | NC·U | NC·U | NC·U | NC·U | NC·U | NC·U |

PF counter cells mean data coming from the device was **read and imported**. The full human test ("play/skip, sync twice, confirm exactly one import") remains open across scenarios. VP ratings cover catalog serialization/reading without closing a physical two-way editing round.

On shuffle, smart playlists are **materialized by Sustain**, with no on-device smart-rule engine. The `NP·S` status for 3G in that column reflects that while the shared writer is tested, music and real use on 3G remain physically untested. Artwork VP·N7 has dedicated format/link tests; it does not certify nano 7G playback.

## Genius, Voice, and Loudness

| Model / generation | Native song Genius | Native Genius Mixes | Generated VoiceOver | Sound Check / level |
|---|---|---|---|---|
| iPod 1G | NP·P | NP·P | NC·O | NP·P |
| iPod 2G | NP·P | NP·P | NC·O | NP·P |
| iPod 3G | NP·P | NP·P | NC·O | NP·P |
| iPod 4G monochrome | NP·P | NP·P | NC·O | NP·P |
| iPod photo / color | NP·P | NP·P | NC·O | NP·P |
| mini 1G | NP·P | NP·P | NC·O | NP·P |
| mini 2G | NP·P | NP·P | NC·O | NP·P |
| video 5G | NP·V | NP·V | NC·O | NP·V |
| video 5.5G | NP·V | NP·V | NC·O | NP·V |
| Classic 6G | NP·P | NP·P | NC·O | NP·P |
| Classic 6.5G | VP·R | VP·R | NC·O | VP·R |
| **Classic 7G** | **PF·G** | VP·G | NC·O | VP·A |
| nano 1G | NP·P | NP·P | NC·O | NP·P |
| nano 2G | NP·P | NP·P | NC·O | NP·P |
| nano 3G | NP·P | NP·P | NC·O | NP·P |
| nano 4G | NP·P | NP·P | NC·O | NP·P |
| nano 5G | NC·U | NC·U | NC·O | NC·U |
| **nano 6G** | VP·G | VP·G | NC·O | VP·A |
| nano 7G | NP·P | NP·P | NC·O | NP·P |
| shuffle 1G | NC·U | NC·U | NC·U | NC·U |
| shuffle 2G | NC·U | NC·U | NC·U | NC·U |
| shuffle 3G | NC·S | NC·S | VP·O | VP·A |
| **shuffle 4G** | NC·S | NC·S | VP·O | VP·A |
| touch / iPhone | NC·U | NC·U | NC·U | NC·U |

NP for Genius on an older model **does not claim its firmware supports Genius**. The general serializer can carry fields without menu/feature validation on that device; only generations marked G or R have bounded positive evidence here. On shuffle, a Genius playlist saved in Sustain can copy over as a regular playlist—that does not change the NC cells for native Genius.

Sound Check/level covers two distinct mechanisms: a native field on Classic/nano and gain baked into shuffle copies. Parity with iTunes's calculation is not claimed. The newer audio recipe and VoiceOver replacements after historical measurements still await physical listening.

## Other Media, Games, and Recovery

| Model / generation | Podcasts | Audiobooks | Videos | Photos | IPG games | Manual | Retry recovery |
|---|---|---|---|---|---|---|---|
| iPod 1G | NP·P | NP·P | NC·M | NC·M | NC·J | NP·P | NP·P |
| iPod 2G | NP·P | NP·P | NC·M | NC·M | NC·J | NP·P | NP·P |
| iPod 3G | NP·P | NP·P | NC·M | NC·M | NC·J | NP·P | NP·P |
| iPod 4G monochrome | NP·P | NP·P | NC·M | NC·M | NC·J | NP·P | NP·P |
| iPod photo / color | NP·P | NP·P | NC·M | NC·M | NC·J | NP·P | NP·P |
| mini 1G | NP·P | NP·P | NC·M | NC·M | NC·J | NP·P | NP·P |
| mini 2G | NP·P | NP·P | NC·M | NC·M | NC·J | NP·P | NP·P |
| video 5G | NP·V | NP·V | EX·V | NC·M | EX·J | NP·V | NP·V |
| video 5.5G | NP·V | NP·V | EX·V | NC·M | EX·J | NP·V | NP·V |
| Classic 6G | NP·P | NP·P | EX·M | VP·M | EX·J | NP·P | NP·P |
| Classic 6.5G | VP·M | VP·M | EX·M | VP·M | EX·J | VP·R | VP·R |
| **Classic 7G** | VP·M | VP·M | VP·M | VP·M | **PF·J** | VP·C | VP·R |
| nano 1G | NP·P | NP·P | NC·M | NC·M | NC·J | NP·P | NP·P |
| nano 2G | NP·P | NP·P | NC·M | NC·M | NC·J | NP·P | NP·P |
| nano 3G | NP·P | NP·P | EX·M | NC·M | EX·J | NP·P | NP·P |
| nano 4G | NP·P | NP·P | EX·M | NC·M | EX·J | NP·P | NP·P |
| nano 5G | NC·U | NC·U | NC·U | NC·U | EX·J | NC·U | NP·U |
| **nano 6G** | VP·M | VP·M | NC·M | NC·M | NC·J | VP·N | VP·R |
| nano 7G | NP·P | NP·P | NC·M | NC·M | NC·J | NP·P | NP·P |
| shuffle 1G | NC·U | NC·U | NC·U | NC·U | NC·J | NC·U | NP·U |
| shuffle 2G | NC·U | NC·U | NC·U | NC·U | NC·J | NC·U | NP·U |
| shuffle 3G | VP·M | VP·M | NC·S | NC·S | NC·J | NP·P | NP·P |
| **shuffle 4G** | VP·M | VP·M | NC·S | NC·S | NC·J | VP·S | VP·R |
| touch / iPhone | NC·U | NC·U | NC·U | NC·U | NC·J | NC·U | NP·U |

NC for photos outside Classic describes the current app: it does not mean an iPod photo or nano lacks a screen or photo support in other tools. Nano 7G supports video in hardware, yet Sustain's current profile does not set `plays_video`, so its cell is NC for this implementation. Recognizing IPG package compatibility for nano 5G does not enable its music engine either.

"Manual" means track/playlist selection keeping already-managed items per mode; touch drag-and-drop on hardware is not certified. "Recovery" requires recoverable files and databases via the journal and a retry. It does not repair FAT filesystems, failing disks, firmware, batteries, or factory resets. No firmware updater/restorer is implemented for any model.

## Evidence and Conditions

### P — Implemented Profiles, Per-Feature Validation Pending

`crates/ipod/src/profile.rs::Family`, `MODEL_NUMBERS`, `profile`, `uses_itunes_sd`, `uses_sqlite`, `is_classic`, and `supports_info_sync` distinguish generations. Profiles exist for 1G–4G, photo, mini 1/2, video 5/5.5, Classic 6/6.5/7, nano 1/2/3/4/6/7, and shuffle 3/4. `validated` stays `false` on all of them—it is not a live ledger of later tests. The file's top comment also predates newer nano/shuffle support; actual code variants and conditions were used instead.

NP indicates that neither that table nor a shared test suffices to certify a feature on every generation. Early families, mini, and shuffle have no artwork formats in their profiles. Serializer bounds/size tests do not verify firmware reading on other families.

### U — Devices Outside the Supported Engine

There is no `Family::Nano5`, `Shuffle1`, or `Shuffle2`, nor library transport for touch/iPhone. `unsupported_and_unknown_models_have_no_family` covers unsupported models. Future recovery may require external tools; NP here offers no tested restore procedure. [Inside the iPod](libro/08-interior-ipod.md).

### V — iPod Video 5G/5.5G: No Physical Storage Access

`crates/ipod/src/profile.rs` includes profiles for video 5G and 5.5G, and the video engine enables them alongside Classic and nano 3G/4G. However, the read-only attempt logged on **November 28, 2026** on a unit tentatively identified as 5G/5.5G got no USB enumeration, partition table, or disk access, and would not enter Disk Mode. Consequently there is no physical evidence of sync, playback, or recovery on these generations: general features stay NP and video stays EX. [Media paths](libro/12-medios.md).

### C — Real Classic 7G: Catalog and Statistics

The **December 2, 2026** log records a real Classic 7G sync, 16 plays and 10 skips imported, a Genius-enabled database, and a fixed Recently Added list free of podcasts, plus a games/authorization check against backup. Later syncs are also logged. PF for stats means real data acquisition; VP for music/playlists/artwork/ratings reflects that the full firmware and listening protocol remains open. Aggregate checkmarks in the checklist were not automatically promoted to PF for every feature.

Contrast sources: latest sections of `docs/PLAN.md`, per-feature checklist, `2262aed` history, and `crates/device_sync/src/tests/ipod.rs`. Physical model ID was corrected in the November 28 games diagnostic. [Sync](libro/09-sincronizacion.md).

### N and N7 — Nano, Two Distinct Generations

**N:** nano 6G synced on December 2 with 371 tracks and 28 plays imported; zero missing files or stray temps in the recorded check. Reading from `Dynamic.itdb` is physical evidence for counters. Playback after replacing AAC copies, playlists, and podcasts still required on-device verification. Artwork has serialization/link tests and audio-free updates; on-screen confirmation remains pending.

**N7:** `d2654bf` and tests in `crates/ipod/src/artwork/tests.rs` / `nano.rs` validate consistent artwork formats and links for both nano 6G **and** 7G. That is structural evidence; no physical nano 7G was used. HashAB, `iTunesCDB`, and SQLite databases share code without extending 6G physical results to 7G. [Formats](libro/08-interior-ipod.md).

### S — Real Shuffle 4G and Shared 3G Representation

The initial implementation logs a shuffle 4G with 25 tracks and 25 voice clips; on December 2, 99 tracks synced and two plays plus three skips were imported from `iTunesStats`. That proves real file read/write without closing listening tests for current audio and VoiceOver recipes. Commits `b91cce9`, `15387e0`, and the later audio engine fix retries without initial Stats, voice replacement, and loudness prep.

Writer `crates/ipod/src/shuffle.rs` serves 3G/4G; its `iTunesSD` and materialized-playlist tests do not become physical playback on a 3G. Ratings, artwork, and native Genius do not exist in those formats. [Volume](libro/10-volumen.md), [VoiceOver](libro/11-voiceover.md).

### G — Genius: Separating Song, Mix, and Pruning Revision

**Classic 7G:** the **December 3** log records four 25-track playlists saved on-device matching `24/25`, `24/25`, `23/25`, and `23/25` against "v2 final". PF covers observed per-song generation/saving, not every seed or control.

**Nano 6G:** saved playlists exist from before the partial-affinity fix, with low overlap against the full library. Fix `1049a32` enforces affinity, 15–25 candidates, and >10% missing for partial mode. On-firmware verification needs rerunning, so current behavior stays VP.

**Mixes:** containers and members were written and read back on Classic and nano; screen display, mosaics, sustained playback, and settling whether firmware stays inside members or expands the graph remain open. `PRUEBA-GENIUS-CLASSIC.md` describes the test plan, not a completed run. [Genius](libro/06-genius.md), [Mixes](libro/07-genius-mixes.md).

### A and O — Audio and VoiceOver

**A:** the historical −19.1 → −16.0 LUFS figure was logged for shuffle on December 2. There is no calibrated analog capture with full output/load/settings details; it does not prove volume parity with iTunes. Treating `rths.volume` as arbitrary acoustic gain was later dropped in favor of the `m3` copy engine. Synthetic tests verify codec, gain/peak, untouched originals, and replacements; physical listening of the active recipe remains pending. Classic retains its standard path (`2262aed`) without universally re-measuring every original or ALAC copy.

**O:** the generator builds WAVs for shuffle Tracks/Playlists, with tests for prep, waveforms, and replacements. Historical Spanish message transcriptions confirm intelligible files without testing the firmware's VoiceOver button/menu. Normal generation does not regenerate all system prompts. Nano may have a voice feature in firmware, but no matching writer is integrated here—NC reflects that scope. [Volume](libro/10-volumen.md), [VoiceOver and licenses](libro/11-voiceover.md).

### M — Prepared and Serialized Media

Podcasts and audiobooks have tests for classification, bookmarks, flags, and Classic/nano/shuffle output; physical per-model protocols remain open. Shuffle receives voice/audio and flags, not visual chapters or desktop playback speed. For Classic video, seven files transcoded on December 2 measured peaks from −8.6 to −2.9 dBTP—file verification only, with on-screen playback still pending.

The photo path is gated by `Family::is_classic` in `device_sync/src/ipod_library.rs`; writer tests do not cover other models. Enabled video profiles are video 5/5.5, Classic, and nano 3/4; untested generations remain EX without guaranteeing compatibility with every historical hardware limit. [Media paths](libro/12-medios.md).

### J — Games and Saves

The **November 28** log confirms via the user that six games launched on Classic 7G after restoring existing authorization with an external tool, with at least one save preserved. PF is limited to those games and conditions. Full installation from Sustain, all titles, and the case still asking for reinstallation are not declared solved.

`crates/ipod_games/src/compat.rs` distinguishes package platforms: video 5/5.5, Classic/nano 3, and nano 4/5. EX cells mean recognition/staging without own physical testing on those generations. Neither packages nor keys are distributed, and `IC-Info.sidb` is never generated. Music sync has a regression protecting games, saves, and authorization. [Games](libro/13-juegos.md).

### R — Simulation and Recovery, Not Real USB Pulls

`crates/device_sync/src/tests/ipod_disconnections.rs` injects folder-level faults for Classic **B562**, nano **6G**, and shuffle **4G** across audio copy, catalogs, artwork, and Genius, plus owned temp cleanup. The shared Classic writer supports VP for its mechanism on 7G, not a survived physical disconnect. Real USB pulls and firmware reboots remain pending per model.

Publishing is atomic **per file**, not across all databases at once. Shuffle foreign-catalog ownership has a known limit: `ensure_library_is_ours` checks `iTunesDB` and does not apply the same barrier to a foreign `iTunesSD` when `iTunesDB` is absent. Nor does the "Backing up" progress label create a full backup—that remains a prior external requirement. [Sync](libro/09-sincronizacion.md), [Backups and recovery](libro/15-respaldos.md).

## Maintaining This Matrix

Any new test must record model/generation, firmware when relevant, app version, preparation, operation performed, result, and limits. Moving VP to PF takes more than another byte-level test. Moving NP to supported takes more than another nano or shuffle working. Private logs serve as editorial traceability; their libraries, paths, serial numbers, and authorizations never enter the public book.
