# Library and views

The library is the heart of Sustain-AFC. All of your information (tags, star ratings, play counts, skips, and playlists) lives in a local SQLite database. File tags are only read on import and, if you authorize it, updated when you edit a field.

## Main views

In the left sidebar you will find the classic views:

- **Songs:** full-width dense table, sortable by any column, with multi-select, checkboxes, inline star ratings, and in-place editing. Right-click the column header to show or hide fields (such as *BPM*, *Plays*, *Album Rating*, or *Last Played*).
- **Albums:** includes a **Grid | Cover Flow** toggle that remembers your choice.
  - **Grid:** wall of album covers. Click an album to view its tracks or play it.
  - **Cover Flow:** large centered cover with reflection and up to eight tilted side covers on each side. Works with touch drag with inertia, mouse wheel, keyboard arrows, and the bottom slider. Below it appears the track table for the selected album.
- **Artists:** offers three discography modes —**Artists**, **Genres**, and **Composers**. On the left you see the list (or 4-cover mosaics by genre) and on the right the full albums with their tracks.

![Albums view with Cover Flow active](../assets/capturas/cover-flow.png)

## Track and album ratings

- **Songs:** click or tap the five stars in the table to assign 1 to 5 stars. Tap the last active star again to clear the rating.
- **Albums:** in the headers of **Albums**, **Artists**, and in the central title of **Cover Flow**, you will see five touch-friendly stars. If you do not rate the album manually, Sustain-AFC shows a dimmed (half-star) average of its rated tracks.

## Editing info and cover art

Select one or more songs and press `Ctrl+I` (or right-click → **Get Info**) to open the metadata editor. From there you can change title, artist, album, year, genre, composer, comments, lyrics, and cover art.

- By default, changes are saved only in SQLite. To also write them to the file tags, enable the corresponding option in [Preferences](preferencias.md); this window does not include a toggle for it.
- Listening statistics (play counts, skips, dates) are **never** written to audio files.

## Search and column browser

- Use the top search box to filter instantly by title, artist, album, or genre.
- Enable the **Column Browser** to filter in cascade by Genre → Artist → Album over the songs table.

## Duplicates and excluded folders

- In **Preferences → Advanced → Excluded folders** you can add folders with **+** or remove them with **−** so scanning ignores them (without deleting already indexed tracks).
- The duplicates tool lets you review repeated tracks before deciding what to keep; it never deletes files without your confirmation.
