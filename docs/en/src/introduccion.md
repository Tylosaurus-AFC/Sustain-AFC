# Introduction

**Sustain-AFC** is a Linux-native music library manager, desktop player, and iPod synchronization suite. Its motto sums up the entire project in six words: **Your music. Your library. Your iPod.**

This book serves two purposes at once:

1. **User Manual:** a step-by-step guide to installing Sustain-AFC, importing your music (or migrating an existing iTunes library), playing and organizing tracks, and syncing classic iPods safely. It does not assume prior knowledge of iTunes, advanced Linux, Rust, or SQLite.
2. **Technical Book (*Anatomy of a Music Manager*):** an honest look inside every subsystem — the architecture, design trade-offs, hardware bugs found on real iPods, and the evidence behind every feature.

![Main window of Sustain-AFC with a synthetic sample library](assets/capturas/ventana-principal.png)

## What It Is — and What It Isn't

- **It is** free software (`GPL-3.0-or-later`), native to Linux (Rust, GTK4, GStreamer), backed by a local SQLite database, and offline by default.
- **It is** an independent derivative of [Sustain](https://github.com/open-sustain/sustain) (`open-sustain/sustain`, created by AnnoyingTechnology and contributors), extended with deep iPod hardware synchronization, offline Genius/Mixes, Cover Flow, built-in Last.fm, and touch-friendly ergonomics.
- **It is not** iTunes or an Apple product. It does not play DRM-protected files (FairPlay `.m4p` or Apple Music subscriptions) and never distributes Apple firmware or commercial games.
- **It is not** cross-platform: the reference target is **Debian 13 (Trixie) `amd64`**. Windows and macOS are out of scope.
