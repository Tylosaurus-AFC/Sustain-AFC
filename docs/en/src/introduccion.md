# Introduction

**Sustain-AFC** is a music library manager, desktop player, and iPod synchronization tool built for Linux. Its motto sums up the project in six words: **Your music. Your library. Your iPod.**

This book serves two purposes:

1. **User manual:** explains step by step how to install Sustain-AFC, add your music, import iTunes playlists, create smart playlists, and sync your iPods safely. You do not need prior experience with iTunes, advanced Linux, Rust, or SQLite.
2. **Technical book (*Anatomy of a Music Manager*):** explains how each subsystem works under the hood, what decisions were made, what failed on real hardware, and what evidence backs each feature.

![Main window of Sustain-AFC with a sample library](assets/capturas/ventana-principal.png)

## What it is and what it is not

- **It is** free software (`GPL-3.0-or-later`), native to Linux (Rust, GTK4, GStreamer). It stores your library in a local SQLite database and works offline by default.
- **It is** an independent derivative of [Sustain](https://github.com/open-sustain/sustain) (`open-sustain/sustain`, created by AnnoyingTechnology and contributors). On top of that foundation, it adds deep iPod support, offline Genius, Cover Flow, built-in Last.fm, and touch-friendly ergonomics.
- **It is not** iTunes or an Apple product. It does not play DRM-protected files (FairPlay `.m4p` or Apple Music subscription tracks) and does not distribute firmware or commercial games.
- **It is not** cross-platform: its reference platform is **Debian 13 (Trixie) `amd64`**. Windows and macOS are out of scope.

## Where to start

- To install it today: go to [Installation, updates, and uninstallation](primeros-pasos/instalacion.md).
- If you are coming from iTunes: see [Adding music and importing iTunes playlists](primeros-pasos/importar-biblioteca.md).
- If you want to check whether your iPod is supported before plugging it in: see the [Compatibility matrix](compatibilidad.md).
- If you are interested in the engineering behind the project: jump straight to the [Technical book prologue](libro/00-prologo.md).
