# Preferences

Open **Preferences** with the settings button or `Ctrl+,`. In the public package, changes are stored in `~/.config/sustain-afc/settings.toml`, or under `$XDG_CONFIG_HOME/sustain-afc/` if you set that variable with an absolute path.

![Preferences window in Sustain-AFC](../assets/capturas/preferencias.png)

The six tabs are:

- **General:** **Appearance** (**Follow System**, **Light**, or **Dark**); visibility of Duplicates, Statistics, and playback waveform; CD import settings.
- **Playback:** audio output, gapless playback, crossfade, volume leveling, and smart shuffle.
- **Sharing:** local network DAAP library; confirm changes with **Apply sharing settings**.
- **Online:** optional cover art, tag, and lyrics downloads, plus the Last.fm connection.
- **Devices:** general device information; each iPod's options are in its sidebar panel.
- **Advanced:** library path, organization, **Scan**, excluded folders, incoming folder, audio analysis, and version and license information.

## Options outside the window

- **Tag writing:** disabled by default. To enable it, close the application and set `write_file_tags = true` in the `[safety]` section of `settings.toml` (edit the existing section if it is already there). The `--no-tocar-archivos` flag forces edits to stay in SQLite only.
- **Writing to iPods:** this is a separate permission and is enabled in the device's **Summary** tab.
