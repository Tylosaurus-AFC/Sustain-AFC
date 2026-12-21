# Installation, updates, and uninstallation

Sustain-AFC is officially distributed as a `.deb` package for **Debian 13 (Trixie) on `amd64`**. It may work on close derivatives with compatible GTK4 and GStreamer versions, but Debian 13 is the tested platform.

## Prerequisites

- Linux with a desktop environment (tested on GNOME on Debian 13).
- Disk space for your library, cover art cache, and iPod backups if you plan to sync devices.
- If you plan to use an iPod: your system must mount its USB storage as a regular folder (on GNOME this happens automatically when you plug it in).

## Install from the `.deb` package

1. Download the latest `sustain-afc_*.deb` file from the [GitHub Releases](https://github.com/Tylosaurus-AFC/Sustain-AFC/releases) page.
2. Open a terminal in the folder where you saved the file (for example, `~/Downloads`).
3. Run:

```bash
sudo apt install ./sustain-afc_*.deb
```

Use `apt install ./file.deb` instead of `dpkg -i`: this way `apt` automatically installs GTK4, GStreamer, its audio plugins, and all other required dependencies.

There are two optional components that are not installed by default:

- For library sharing with mDNS discovery: install `avahi-daemon avahi-utils`.
- To use Last.fm: install `libsecret-tools` and a keyring such as `gnome-keyring`.

When it finishes, Sustain-AFC will appear in your desktop's application menu. You can also launch it from the terminal with:

```bash
sustain-afc
```

## Update to a new version

When a new version is released, download the `.deb` and run the same command:

```bash
sudo apt install ./sustain-afc_*.deb
```

Your library (SQLite database), your preferences (`settings.toml`), and your backups **are not deleted** when updating. If the new version changes the database schema, migrations run automatically when you open the app.

> **Tip:** before a major update, keep a recent backup of `~/.local/share/sustain-afc/` and `~/.config/sustain-afc/`.

## Uninstall

To remove the application while keeping your library and preferences:

```bash
sudo apt remove sustain-afc
```

If you also want to remove the package's system configuration files:

```bash
sudo apt purge sustain-afc
```

The public package stores data in `~/.local/share/sustain-afc/`, preferences in `~/.config/sustain-afc/settings.toml`, and caches in `~/.cache/sustain-afc/`. If you set the corresponding XDG variables (`XDG_DATA_HOME`, `XDG_CONFIG_HOME`, `XDG_CACHE_HOME`) with absolute paths, the base folder changes.

None of these commands delete your music files or the folders where you keep your songs.
