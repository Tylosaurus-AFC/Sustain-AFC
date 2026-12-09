# Library and Views

SQLite is the canonical source of truth for your library. File tags are read on import and mirrored back on edits only if tag writing is explicitly enabled (see [Preferences](preferencias.md)); listening statistics (play counts, skip counts, dates) live exclusively in SQLite.

- **Songs:** full-width sortable table with multi-select, inline star ratings, in-place editing, and customizable columns.
- **Albums:** toggle between **Grid** and **Cover Flow** (large centered cover with reflection, up to 8 tilted covers per side, touch inertia, keyboard arrows, and album track table below).
- **Artists:** switch between **Artists**, **Genres** (4-cover mosaics), and **Composers** discography views.
- **Ratings:** rate both individual tracks and whole albums (albums without an explicit rating show the dimmed half-star average of their rated tracks).
- **Get Info (`Ctrl+I`):** edit tags, lyrics, and artwork for one or multiple tracks.
- **Excluded folders:** manage ignored folders in **Preferences → Advanced → Excluded Folders**.

![Albums view with Cover Flow active](../assets/capturas/cover-flow.png)
