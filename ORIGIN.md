# Origin and Provenance

**Sustain-AFC** is an independent derivative project built on top of **[Sustain](https://github.com/open-sustain/sustain)** (`open-sustain/sustain`), created by **AnnoyingTechnology** and its contributors under the GNU General Public License v3.0 or later (`GPL-3.0-or-later`).

## Exact Base Commit

- **Upstream repository:** `https://github.com/open-sustain/sustain`
- **Base commit:** `b3a41491b0eb2cf8845c718fce49b2284da2032a` (November 25, 2026)
- **Upstream history preserved:** All 829 commits from upstream Sustain up to `b3a41491b0eb2cf8845c718fce49b2284da2032a` remain intact in this repository's Git history with their original authors and commit messages.

## Lineage

```text
open-sustain/sustain (commit b3a41491b0eb2cf8845c718fce49b2284da2032a, Nov 25, 2026)
   │
   ▼
Sustain300e (private development repository)
   │
   ▼
Sustain-AFC (public release repository)
```

Sustain-AFC is **not** a GitHub fork intended to merge back wholesale; it diverged deliberately to pursue deep iPod hardware synchronization, offline Genius/Genius Mixes, touch-friendly desktop ergonomics, and Debian 13 packaging tailored to real daily use.

## What Comes from Upstream Sustain

The architectural foundation belongs to AnnoyingTechnology and the Sustain contributors:

- Rust workspace layout (`crates/domain`, `crates/library_store`, `crates/app_runtime`, `crates/playback`, `crates/ui_gtk`, `crates/metadata`, `crates/search`, `crates/settings`, `crates/artwork`, `crates/i18n`, `crates/desktop`, etc.).
- SQLite-canonical library model with WAL mode, background scanning, and safe hard-link file organization.
- GTK4 dense Songs table, Albums grid, Smart Playlists foundation, GStreamer gapless playback, DSP/ReplayGain, CD import, and initial iPod Classic database writer.
- Strict workspace lint hygiene (`unsafe_code = "deny"`, Clippy pedantic/restriction ratchets).

## What Sustain-AFC Adds

Built on top of commit `b3a41491b0eb2cf8845c718fce49b2284da2032a`:

- **Two-way iPod synchronization:** Reading play and skip counts from Classic, nano 6G, and shuffle 4G, and ratings where supported (not shuffle). See the [Compatibility Matrix](docs/en/src/compatibilidad.md) for verification limits.
- **Modular iPod audio & video pipeline:** On-the-fly transcoding with cache, Sound Check volume projection without double attenuation, peak-measured video audio (AAC-LC), and VoiceOver generation for iPod shuffle 4G.
- **iPod nano 6G & HashAB support:** `crates/hashab` (wrapping public-domain HashAB C code behind a safe Rust boundary) and space-aware substitution journal for constrained storage.
- **Safety-first sync workflow:** Dry-run preview before writing, automatic pre-sync backups, and explicit warnings before removing tracks.
- **Offline Genius & Genius Mixes (`crates/genius`):** Local acoustic/metadata similarity engine, per-device artist caps, and export to compatible iPods.
- **Classic iTunes ergonomics:** Cover Flow view, album star ratings, nested smart playlist groups (all/any) with JSON import/export, discography views (Artists, Genres, Composers), fullscreen Visualizer, Voice Memos media type, and touch-friendly 1366×768 layout.
- **Connected & home features:** Built-in Last.fm scrobbling with offline SQLite queue (local + iPod plays), DAAP local library sharing with Avahi, Google Cast output (`crates/chromecast`), iPod Info (contacts, calendars, notes), and Spanish (`es`) translation.
- **Documentation & technical book:** Bilingual user manual and technical book (*Sustain-AFC: Anatomía de un gestor musical*).

## License Continuity

Both upstream Sustain and Sustain-AFC are licensed under **GPL-3.0-or-later**. All copyright notices and license headers from upstream are preserved.
