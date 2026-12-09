# 01. The Foundations: Sustain

On November 26, 2026, the first engineering decision was straightforward: build from scratch or build on an existing open-source foundation?

Starting from zero meant years of work before even touching an iPod. Fortunately, **[Sustain](https://github.com/open-sustain/sustain)** (`open-sustain/sustain`), created by **AnnoyingTechnology** and its contributors under `GPL-3.0-or-later`, already existed.

## What Sustain Provided at Commit `b3a4149`

Sustain-AFC starts from upstream commit `b3a41491b0eb2cf8845c718fce49b2284da2032a` (November 25, 2026), preserving all 829 upstream commits and their original authors.

At that commit, Sustain already offered roughly 190,000 lines of clean Rust:

- Native **Rust + GTK4 + GStreamer** desktop architecture.
- **SQLite as the source of truth**, with WAL mode, background scanning, and safe hard-link file organization.
- Clean workspace separation across `crates/` (`domain`, `library_store`, `app_runtime`, `playback`, `dsp`, `metadata`, `search`, `ui_gtk`, `ipod`, etc.).
- Strict lint discipline (`unsafe_code = "deny"`, Clippy pedantic and restriction ratchets).
- Mature Songs table, Albums grid, basic Smart Playlists, gapless playback, ReplayGain, CD import, and an initial beta iPod Classic writer.

## Why We Diverged

Real-world daily use with three iPod families required deep changes: two-way statistics sync, on-the-fly transcoding with cache, nano 6G HashAB signing and tight-space substitution, shuffle 4G VoiceOver, nested smart playlist groups, offline Genius & Genius Mixes, Cover Flow, built-in Last.fm, and Spanish localization.

Rather than maintaining fragile floating patches against a fast-moving upstream, we diverged cleanly from `b3a4149` — developed privately as **Sustain300e** and published as **Sustain-AFC** under the same `GPL-3.0-or-later` license, with full credit to AnnoyingTechnology and the Sustain contributors.
