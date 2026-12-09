# Add Music and Import iTunes Playlists

## Add files to the library

1. Open **Preferences** with `Ctrl+,` and select **Advanced**.
2. Choose your music folder under **Library path**, then click **Scan**.
3. You can drag files or folders into the window. With organization disabled, only files already inside the library root are indexed. With **Organize my library** enabled, new files are copied into the managed root.

The incoming folder detects files for **review before you confirm import**. Configure it in **Preferences → Advanced**. Detection does not authorize deleting source files.

## Import playlists from iTunes XML

<<<<<<< HEAD
Choose the iTunes XML in the file selector. After importing, review the summary of imported tracks and playlists and any missing files.
=======
The public interface **does not provide a full iTunes database migration**. It imports M3U, M3U8, or XML playlists and matches them to tracks already indexed in Sustain-AFC.
>>>>>>> afc/editorial

1. Keep a backup of your iTunes library and XML.
2. Copy the music you want to Linux and scan it as described above.
3. Choose **Import Playlist…** from the main menu and select the XML.
4. Review the imported playlist and missing track counts.

Matched items keep their order. Playlist folders are skipped and ordinary playlists are created: **smart rules, ratings, play/skip counts, and dates are not imported from XML**. Use Sustain-AFC's JSON import/export for its own smart playlist rules.

DRM files cannot be played. If music exists only on your iPod, back it up and recover those files before enabling writes or syncing.
