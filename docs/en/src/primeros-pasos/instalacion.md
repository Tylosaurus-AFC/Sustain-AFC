# Install, Upgrade, and Uninstall

Sustain-AFC is officially distributed as a `.deb` package for **Debian 13 (Trixie) `amd64`**.

## Install from `.deb`

1. Download the latest `sustain-afc_*.deb` from [GitHub Releases](https://github.com/Tylosaurus-AFC/Sustain-AFC/releases).
2. Open a terminal in your download folder and run:

```bash
sudo apt install ./sustain-afc_*.deb
```

Using `apt install ./file.deb` (rather than `dpkg -i`) automatically resolves runtime dependencies: GTK4, GStreamer plugins, Avahi (for local DAAP sharing), and `libsecret` / `secret-tool` (for Last.fm session storage).

Launch Sustain-AFC from your desktop application menu or run `sustain-afc` from a terminal.

## Upgrade

Install the newer `.deb` with the same command:

```bash
sudo apt install ./sustain-afc_*.deb
```

Your SQLite database, `sustain.toml` preferences, and backups are preserved across upgrades. Database migrations run automatically on startup.

## Uninstall

```bash
sudo apt remove sustain-afc
```

Uninstalling never deletes your music files or your personal library data.
