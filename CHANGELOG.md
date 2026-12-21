# Changelog

All notable changes to **Sustain-AFC** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [1.0.0-beta.1] — Unreleased (First Public Release Draft)

*Note: Version tag `1.0.0-beta.1` is provisional until the final release is cut.*

### Lineage
- Based on upstream `open-sustain/sustain` commit `b3a41491b0eb2cf8845c718fce49b2284da2032a` (November 25, 2026), preserving all 829 upstream commits.

### Added
- **Two-way iPod synchronization:** Read play/skip counts from Classic, nano 6G, and shuffle 4G, and ratings where supported (not shuffle). See the [Compatibility Matrix](docs/en/src/compatibilidad.md) for verification limits.
- **Modular iPod audio/video pipeline:** On-the-fly transcoding with cache, Sound Check projection without double attenuation, peak-measured AAC-LC video audio, and VoiceOver generation for iPod shuffle 4G.
- **iPod nano 6G support:** Safe Rust wrapper (`crates/hashab`) for HashAB signing and space-aware substitution journal for tight storage.
- **Safe sync workflow:** Dry-run preview before writing, automatic pre-sync backups, and explicit warnings before track removal.
- **Offline Genius & Genius Mixes (`crates/genius`):** Local similarity engine, per-device artist caps, and export to compatible iPods.
- **Public Genius data tools:** Packaged SQLite-to-JSON and iPod graph preparation, XDG paths, user-owned Last.fm credentials, and an explicit offline mode with synthetic integration tests.
- **Classic iTunes views:** Cover Flow in Albums, album star ratings, Artists / Genres / Composers discographies, smart playlist rules (all/any) with JSON import/export (equivalent nested groups are flattened), and fullscreen 64-band Visualizer.
- **Media types & integrations:** Voice Memos media type (excluded from Last.fm and iPod), built-in Last.fm scrobbling with offline SQLite queue (local + iPod plays), DAAP local library sharing via Avahi, Google Cast output (`crates/chromecast`), and iPod Info (contacts, calendars, notes).
- **Localization & ergonomics:** Spanish (`es`) UI translation, touch-friendly 1366×768 layout, MPRIS lyrics/position/seek support, and Debian 13 (`amd64`) `.deb` packaging.
- **Wrapped:** local listening story built from the dated play history (year / month / range filters, album-cover emblems, noise filtering), served only on `127.0.0.1`; shown in an embedded WebKitGTK view when built with the `webview` feature, otherwise opened in the default browser (`sustain --wrapped`).
- **Documentation:** Bilingual User Manual, Technical Book (*Sustain-AFC: Anatomía de un gestor musical*), Compatibility Matrix, and project website.
