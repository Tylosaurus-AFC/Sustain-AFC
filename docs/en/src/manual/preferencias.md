# Preferences

Open **Preferences** with the settings button or `Ctrl+,`. The public package stores settings in `~/.config/sustain-afc/settings.toml`, or under `$XDG_CONFIG_HOME/sustain-afc/` if that variable contains an absolute path.

![Preferences window in Sustain-AFC](../assets/capturas/preferencias.png)

There are six tabs:

- **General:** visibility of Duplicates, Statistics, and playback waveform; CD import settings.
- **Playback:** audio output, gapless, crossfade, volume leveling, and smart shuffle.
- **Sharing:** local DAAP library sharing; confirm with **Apply sharing settings**.
- **Online:** optional artwork, tag, and lyric downloads, and Last.fm connection.
- **Devices:** general device information; each iPod's options are in its sidebar panel.
- **Advanced:** library path, organization, **Scan**, excluded folders, incoming folder, audio analysis, and version/license information.

The application follows the system theme; there is no application theme selector. Tag writing is disabled by default. To enable it, close the application and set `write_file_tags = true` in the `[safety]` section of `settings.toml`, editing the existing section if present. `--no-tocar-archivos` forces edits to stay in SQLite. Enabling iPod writes is a separate option in the device **Summary**.
