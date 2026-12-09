<p align="center">
  <img src="data/icons/io.github.tylosaurus_afc.SustainAFC.svg" alt="Sustain-AFC icon" width="112" height="112" />
</p>

<h1 align="center">Sustain-AFC</h1>

<p align="center">
  <strong>Your music. Your library. Your iPod.</strong>
</p>

<p align="center">
  <em>English</em> · <a href="README.es.md">Español</a> · <a href="https://tylosaurus-afc.github.io/Sustain-AFC/">Website</a> · <a href="https://tylosaurus-afc.github.io/Sustain-AFC/libro/en/">Manual &amp; Technical Book</a>
</p>

---

**Sustain-AFC** is a native Linux desktop music library manager, player, and iPod synchronization suite written in Rust with GTK4 and GStreamer. It is designed for people who own their local music files, care about play counts, ratings, and smart playlists, and still want to sync classic iPods without cloud subscriptions, telemetry, or account walls.

## Provenance

Sustain-AFC is an independent derivative of [Sustain](https://github.com/open-sustain/sustain) (`open-sustain/sustain`), created by **AnnoyingTechnology** and its contributors.

```text
open-sustain/sustain (commit b3a41491b0eb2cf8845c718fce49b2284da2032a, Nov 25, 2026)
   │
   ▼
Sustain300e (private development repository)
   │
   ▼
Sustain-AFC (public release repository)
```

Full attribution and the exact boundary between upstream Sustain and our additions are documented in [ORIGIN.md](ORIGIN.md).

## Philosophy

- **Local-first:** SQLite is the source of truth for your library, ratings, playlists, and listening statistics. Your files stay yours.
- **No lock-in, no tracking:** Offline by default. No ads, no mandatory accounts, no telemetry. Online integrations (Last.fm, MusicBrainz, AcoustID, LRClib) are strictly opt-in.
- **Conservative defaults:** Sustain-AFC does not rewrite your iPod, reorganize your folders, or delete duplicates unless you explicitly ask it to.
- **Honest compatibility:** We document what has been physically tested, what is verified only in code/structure, and what is unsupported.

## Key Features

- **Classic library views:** Dense sortable Songs table, Albums grid and **Cover Flow**, Artists / Genres / Composers discography views, Column Browser, and inline star ratings (including album ratings).
- **Playlists & Smart Playlists:** Manual playlists, folders, iTunes XML playlist import (matched to already indexed tracks), nested rules (all/any groups), relative dates, live updates, and JSON import/export.
- **Playback & DSP:** Native GStreamer playback (FLAC, ALAC, AAC, MP3, Ogg, Opus, WAV), gapless playback, ReplayGain / Sound Check, 10-band equalizer, fullscreen Visualizer, and Google Cast output.
- **Genius & Genius Mixes:** Local similarity engine and continuous mixes that work offline on your desktop and export to compatible iPods.
- **iPod synchronization:** Import of play/skip counts and supported ratings during sync (shuffle has no star ratings); on-the-fly transcoding with cache (e.g., FLAC/ALAC to AAC); Sound Check projection; VoiceOver generation (shuffle 4G); previews and automatic backups before writing.
- **Beyond music:** Podcasts, Audiobooks, Music Videos, Voice Memos (excluded from Last.fm/iPod sync), CD import/burning, built-in Last.fm scrobbling, and local network library sharing (DAAP).

## Supported Platform & iPods

- **Operating System:** Linux only. Reference target is **Debian 13 (Trixie) `amd64`** with GNOME / GTK4. Windows and macOS are out of scope.
- **Supported iPods:** Hardware support varies strictly by model and firmware (iPod Classic, iPod nano 6G, iPod shuffle 4G have different levels of verification). **Do not assume your model is supported without checking the [Compatibility Matrix](docs/en/src/compatibilidad.md) first.**

## Download & Installation (Debian 13 `amd64`)

Documented version: **1.0.0-beta.1** (beta). Install only the desired package file; avoid having the wildcard match several versions.

Download the latest `.deb` package from [GitHub Releases](https://github.com/Tylosaurus-AFC/Sustain-AFC/releases) and install it with `apt` so required runtime dependencies (GTK4, GStreamer, etc.) are resolved automatically:

```bash
sudo apt install ./sustain-afc_*.deb
```

To upgrade, install the newer `.deb` the same way. To uninstall:

```bash
sudo apt remove sustain-afc
```

Avahi and Last.fm keyring tools are optional packages; see the installation guide. iPod writing is disabled by default and must be enabled in the device Summary.

See the [Getting Started guide](docs/en/src/primeros-pasos/instalacion.md) for first-run setup, importing iTunes playlists, or [building from source](docs/en/src/desarrollo.md).

## Documentation

- **Website:** [tylosaurus-afc.github.io/Sustain-AFC](https://tylosaurus-afc.github.io/Sustain-AFC/)
- **User Manual & Technical Book:**
  - [English edition](docs/en/src/SUMMARY.md) ([web](https://tylosaurus-afc.github.io/Sustain-AFC/libro/en/))
  - [Edición en español](docs/es/src/SUMMARY.md) ([web](https://tylosaurus-afc.github.io/Sustain-AFC/libro/es/))
- **Compatibility Matrix:** [English](docs/en/src/compatibilidad.md) · [Español](docs/es/src/compatibilidad.md)

## Known Limitations

- **No DRM support:** FairPlay `.m4p` files, Apple Music streaming tracks, and DRM-protected audiobooks cannot be played or synced.
- **No iOS devices:** iPhone, iPad, and iPod touch are not supported.
- **No firmware or games distributed:** Sustain-AFC never distributes Apple firmware, encryption keys, or copyrighted iPod Click Wheel games.
- **Beta status:** Always keep an external backup of your music and iPod before syncing.

## Contributing & Governance

Contributions, bug reports, and documentation fixes are welcome. Please read:

- [CONTRIBUTING.md](CONTRIBUTING.md) — How issues, pull requests, and upstream/private sync work while preserving your authorship.
- [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) — Community standards.
- [SECURITY.md](SECURITY.md) — Responsible vulnerability reporting.
- [ROADMAP.md](ROADMAP.md) & [CHANGELOG.md](CHANGELOG.md) — Project direction and release history.

## License & Legal

Sustain-AFC is licensed under the **GNU General Public License v3.0 or later** (`GPL-3.0-or-later`). See [LICENSE](LICENSE) for the full text and [NOTICE.md](NOTICE.md) for trademark disclaimers.

Apple, iTunes, iPod, and Cover Flow are trademarks of Apple Inc., registered in the U.S. and other countries. Sustain-AFC is an independent open-source project and is not affiliated with, endorsed by, or sponsored by Apple Inc.
