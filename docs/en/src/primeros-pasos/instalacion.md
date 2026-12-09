# Install, Upgrade, and Uninstall

Sustain-AFC is officially distributed as a `.deb` package for **Debian 13 (Trixie) `amd64`**.

## Install from `.deb`

1. Download the latest `sustain-afc_*.deb` from [GitHub Releases](https://github.com/Tylosaurus-AFC/Sustain-AFC/releases).
2. Open a terminal in your download folder and run:

```bash
sudo apt install ./sustain-afc_*.deb
```

Using `apt install ./file.deb` (rather than `dpkg -i`) automatically resolves runtime dependencies: GTK4 and GStreamer plugins. For DAAP discovery, install `avahi-daemon avahi-utils`; for Last.fm, install `libsecret-tools` and a keyring such as `gnome-keyring`. These integration tools are optional, not mandatory package dependencies.

Launch Sustain-AFC from your desktop application menu or run `sustain-afc` from a terminal.

## Upgrade

Install the newer `.deb` with the same command:

```bash
sudo apt install ./sustain-afc_*.deb
```

Your SQLite database, `settings.toml` preferences, and backups are preserved across upgrades. Database migrations run automatically on startup.

The public package uses `~/.local/share/sustain-afc/` for data, `~/.config/sustain-afc/settings.toml` for settings, and `~/.cache/sustain-afc/` for caches. Absolute `XDG_DATA_HOME`, `XDG_CONFIG_HOME`, and `XDG_CACHE_HOME` override those base directories. Keep a backup before major upgrades.

## Uninstall

```bash
sudo apt remove sustain-afc
```

Uninstalling never deletes your music files or your personal library data.
