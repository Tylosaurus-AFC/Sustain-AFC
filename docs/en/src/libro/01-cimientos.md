# 01. The foundations: Sustain

Before writing a single line of our own, on November 26, 2026, we had to answer a basic engineering question: build a music manager from scratch or start from an existing project?

Writing a serious Linux player from scratch—with a dense interface, gapless audio engine, tag indexer, transactional database, smart playlists, and iPod reader/writer—is not a weekend project; it is years of work. Fortunately, **[Sustain](https://github.com/open-sustain/sustain)** (`open-sustain/sustain`), created by **AnnoyingTechnology** and contributors under the `GPL-3.0-or-later` license, already existed.

## What Sustain was at commit `b3a4149`

The exact starting point of Sustain-AFC is commit `b3a41491b0eb2cf8845c718fce49b2284da2032a` from **November 25, 2026** (829 commits of original history preserved intact in this repository with their original authors).

At that point, Sustain already had a Rust foundation with these design decisions:

- **Rust + GTK4 + GStreamer:** native to Linux, fast, with no Electron or embedded browsers.
- **SQLite as the source of truth:** once a song is imported, the local database is in charge. File tags are read on import and written back only as a courtesy; listening statistics (play counts, skips, dates) live only in SQLite.
- **Modular architecture in `crates/`:** clean separation between domain (`crates/domain`), persistence (`crates/library_store`), background execution (`crates/app_runtime`), audio (`crates/playback`, `crates/dsp`), metadata (`crates/metadata`, `crates/metadata_remote`), search (`crates/search`), interface (`crates/ui_gtk`), and iPod (`crates/ipod`).
- **Strict workspace hygiene:** `unsafe_code = "deny"` across all crates, with two audited exceptions that wrap C APIs behind safe functions: process priority (`setpriority` / `ioprio_set` in `app_runtime::priority`) and `sustain_i18n`'s `setlocale` call. The main binary also declares `forbid(unsafe_code)`. Sustain300e later added a third exception, nano 6G/7G HashAB signing (`crates/hashab`; see [chapter 8](08-interior-ipod.md)). Also Clippy pedantic and active restriction rules (`unwrap_used`, `panic`, `todo`), plus safe file operations using hard links without destructive overwrites.
- **Existing features:** dense songs table, album grid, two library modes (*Don't touch my files* and *Organize my library*), basic smart playlists, gapless playback, ReplayGain, CD import, and a beta iPod Classic writer.

## What was missing for our use case

Sustain was an excellent foundation, but it was still evolving. When comparing it against what a real migration from iTunes with several iPod models demanded, major gaps appeared:

1. **One-way iPod:** the iPod Classic writer was in beta and only worked on an empty iPod or one written by itself; it did not read play counts, skips, or star ratings back into the library.
2. **No on-the-fly transcoding:** it skipped files the iPod did not understand (such as FLAC) instead of converting them to AAC with a cache.
3. **Missing iPod models:** there was no full support for iPod nano 6G (HashAB signing and tight-space management) or iPod shuffle 4G (VoiceOver and manual volume).
4. **Flat smart playlists:** it supported *all* or *any*, but not nested groups or faithful translation of complex iTunes libraries. **Current status:** the model is still flat. Sustain300e added JSON import and export that flattens equivalent groups and rejects those that would change the result, and its own iPod rule writer that avoids libgpod's truncation. The editor has no subgroups; [chapter 4](04-listas-inteligentes.md) explains the limit.
5. **No local Genius, no built-in Last.fm, no Cover Flow, and no Spanish translation.**

## Why diverge as an independent project

Sustain moved fast and our goal required very specific decisions: deep support for three different iPod families, a comfortable touch interface at 1366×768, a local Genius engine, and Debian 13 packaging. Maintaining all of that as floating patches would have been unworkable.

That is why we decided to branch from `b3a4149` as an independent project (**Sustain300e** in private development, published as **Sustain-AFC**), keeping intact the `GPL-3.0-or-later` license, the full history of the 829 original commits, and explicit credit to AnnoyingTechnology and all Sustain contributors. Without their foundations, this book would not exist.
