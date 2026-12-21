# Playback, equalizer, and visualizer

Sustain-AFC plays music natively with **GStreamer**. It supports standard DRM-free formats: FLAC, ALAC, AAC (`.m4a`), MP3, Ogg Vorbis, Opus, WAV, and AIFF.

## Basic controls

In the top bar you will find:

- **Previous**, **Play / Pause**, and **Next** buttons, sized to work comfortably with a mouse or touchscreen.
- Center display (*LCD*) with cover art, title, artist, album, progress bar, and elapsed/remaining time.
- **Shuffle**, **Repeat** (off, repeat all, repeat one), and **Volume** slider controls.
- **Playback queue (*Up Next*):** shows upcoming songs and lets you reorder or remove them without altering the original playlist.

Sustain-AFC integrates with desktop media controls (**MPRIS**). You can pause, change tracks, or view synchronized lyrics from compatible MPRIS clients (lyrics display depends on each client).

## Gapless playback and crossfade

- **Gapless:** live or concept albums transition from one track to the next without artificial silence.
- **Crossfade:** optional from **Preferences → Playback**, with adjustable duration.
- **System suspend:** if you close your laptop lid or suspend the computer, playback pauses and audio recovers cleanly on resume.

## Equalizer and volume leveling

- **10-band equalizer:** open it from the main menu (**≡ → Equalizer**). It includes classic presets and lets you save your own.
- **Volume leveling (Sound Check / ReplayGain):** levels perceived loudness between albums mastered at different intensities so you do not have to adjust the volume between songs.

## Fullscreen visualizer

Open the main menu (**≡ → Visualizer**) or press `Ctrl+T`.

![Fullscreen visualizer in Sustain-AFC](../assets/capturas/visualizador.png)

- Displays 64 spectrum bands and a decorative wave colored from the current cover art (or the system theme if there is no cover).
- Frame rate is capped at 25 fps and resource usage depends on the hardware. When you close it (`Esc` or the **Close visualizer** button), spectral analysis is disconnected completely.
