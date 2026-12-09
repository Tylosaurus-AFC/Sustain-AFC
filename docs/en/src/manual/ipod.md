# iPod Synchronization

Writing is **disabled by default**. Connecting an iPod does not authorize changes. Check the [Compatibility Matrix](../compatibilidad.md) first: each model and feature has its own evidence level; writing a database does not verify the whole playback experience.

## Connect and configure

1. Connect by USB and let Linux mount the iPod as a storage volume.
2. Select it under **Devices** in the sidebar.
3. Review the tabs available for your model and select music or playlists. Podcasts, audiobooks, videos, photos, and Info depend on the model and have separate verification status.
4. Keep an external backup and recover any device-only tracks before allowing changes.
5. In **Summary**, enable **Allow changes to iPods (a complete backup is required)** when you decide to write. This permission persists; disable it afterward to return to operation without writes.

<<<<<<< HEAD
The device panel brings together capacity, music selection and synchronization options. Review the summary and preview before applying changes.
=======
Shuffle has neither star ratings nor native Genius. Smart playlists are copied as evaluated ordinary playlists. Classic and nano use different audio profiles; conversion controls are not identical. Transcoding caches preserve originals.

## Confirm and sync

Click **Sync** (**Apply** in manual mode). Confirmation lists files to add, replace, and remove; there is no separate general **Preview** button.

After confirmation, Sustain-AFC saves a **complete, verified volume backup**, outside the iPod, before applying changes. Its default location is `~/.local/share/sustain-afc/ipod-backups/` (respecting `XDG_DATA_HOME`). Allow enough space for the copy, including music. Backup failure stops synchronization.

During synchronization, available device statistics are read into SQLite before replacing the catalogue. This flow can write read markers on the iPod: it is not a separate read-only import. Play and skip counts depend on the device format; shuffle has no star ratings.

Sync preserves games, saved games, and authorizations. The backup is not a firmware restorer, and there is no general button to undo an entire sync: do not copy an old database over changed files without checking consistency.

Click **Eject** before unplugging.
>>>>>>> afc/editorial
