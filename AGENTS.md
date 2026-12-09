# AGENTS.md — Contributor & AI Agent Guide for Sustain-AFC

This guide describes how to work safely and consistently in the **Sustain-AFC** repository.

## Project Overview

Sustain-AFC is a Linux-native music library manager, player, and iPod synchronization suite built in Rust + GTK4 + GStreamer (derived from `open-sustain/sustain`, licensed under `GPL-3.0-or-later`). Target reference platform: **Debian 13 (Trixie) `amd64`**. Windows and macOS are out of scope.

## Workspace Layout

- `crates/domain` — Core domain types (tracks, playlists, smart rules, ratings, media kinds).
- `crates/library_store` — SQLite persistence (WAL mode, migrations).
- `crates/app_runtime` — Background tasks, library scanning, Last.fm queue, sync orchestration.
- `crates/playback` & `crates/dsp` — GStreamer playback, gapless, ReplayGain/Sound Check, equalizer.
- `crates/ipod`, `crates/device_sync`, `crates/hashab`, `crates/ipod_games` — iPod databases, transcoding, VoiceOver, sync planning, and backups.
- `crates/genius` — Local Genius similarity engine and Genius Mixes.
- `crates/ui_gtk` — GTK4 user interface and CSS (`crates/ui_gtk/src/app.css`).
- `crates/settings` — TOML preferences persistence.
- `po/` — Gettext translations (`es.po`, etc.).
- `docs/es/` & `docs/en/` — mdBook User Manual and Technical Book.
- `website/` — Static project website (no trackers, no external fonts/scripts).

## Build & Test (Debian 13 / Linux)

```bash
cargo test --workspace
cargo clippy --workspace --all-targets
cargo build --release -p sustain-app
```

For faster iteration, test only the crate you modified:

```bash
cargo test -p sustain-ipod
cargo clippy -p sustain-ui-gtk --all-targets
```

## Coding Rules

1. **No `unsafe`:** Workspace lint sets `unsafe_code = "deny"`. Do not add new `unsafe` blocks.
2. **Clean Clippy:** Fix all Clippy warnings rather than silencing them blindly.
3. **Conservative defaults:** Never make destructive actions (rewriting an iPod, deleting files, clearing incoming folders) automatic without explicit user confirmation.
4. **Internationalization:** Wrap all user-facing English strings in `gettext(...)` or `tr_format!(gettext("..."), ...)`. Update `po/es.po` without duplicate `msgid` entries (`msgfmt` must pass).
5. **UI ergonomics:** Keep views usable at 1366×768 and with touch input. Use theme color variables (`@window_bg_color`, etc.) in `app.css` so both light and dark modes work cleanly.
6. **Privacy & legal:** Never commit personal data, credentials, copyrighted media, DRM tools, or Apple firmware/keys.
7. **Tests:** Add unit or integration tests for new logic and bug fixes.
