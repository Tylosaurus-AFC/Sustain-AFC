# Playback, Equalizer, and Visualizer

Sustain-AFC uses **GStreamer** for native playback of FLAC, ALAC, AAC (`.m4a`), MP3, Ogg Vorbis, Opus, WAV, and AIFF.

- **Gapless & Crossfade:** seamless album playback out of the box, with optional crossfade in **Preferences → Playback**.
- **MPRIS integration:** desktop media controls, seek events, and synchronized lyrics export.
- **Suspend recovery:** automatically pauses on laptop suspend and recovers audio cleanly on resume.
- **10-band Equalizer & Sound Check / ReplayGain:** available from **≡ → Equalizer** and **Preferences → Playback**.
- **Fullscreen Visualizer (`Ctrl+T` or ≡ → Visualizer):** 64-band spectrum and energy-modulated wave colored from the current album art, capped at 30 fps. Closing (`Esc`) removes the GStreamer spectrum branch completely so no background CPU is spent.

![Fullscreen Visualizer in Sustain-AFC](../assets/capturas/visualizador.png)
