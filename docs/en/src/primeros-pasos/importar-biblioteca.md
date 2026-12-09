# Import a Library or Migrate from iTunes

## Adding Local Folders or Files

- **Folder scan:** set your root folder in **Preferences → Library** and click **Scan Library**.
- **Drag and drop:** drag files or folders onto the **Songs** view. Unreadable files are skipped without aborting the import, and a **Details…** button in the status bar lists any skipped items.

## Migrating from iTunes (`iTunes Music Library.xml`)

1. Export or enable sharing of `iTunes Music Library.xml` in iTunes.
2. Copy your audio files and the XML file to your Linux machine.
3. Set your **Library folder** in **Preferences → Library** first.
4. Open **≡ → Import iTunes Library…** and select `iTunes Music Library.xml`.

![iTunes library import dialog](../assets/capturas/importar-itunes.png)

Local DRM-free tracks, ratings, play/skip counts, manual playlists, and nested smart playlists are imported into SQLite. FairPlay `.m4p` files and Apple Music subscription tracks cannot be played or imported as playable audio.

> **Important:** If your iPod holds songs that are no longer on your computer, back up the iPod and rescue those files **before** syncing.
