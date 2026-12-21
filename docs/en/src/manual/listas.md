# Playlists and smart playlists

Playlists appear in the left sidebar, below the library, and can be grouped into **playlist folders** to keep things tidy.

## Manual playlists

1. Right-click the sidebar background and choose **New Playlist**.
2. Type a name and drag songs or full albums from any view onto the playlist.
3. Inside the playlist you can reorder songs by dragging them or remove them with `Delete`. Removing a song from a playlist does **not** delete it from your library or disk.

## Smart playlists

A smart playlist is a live rule: it updates automatically as you listen to music, assign stars, or add new albums.

![Smart playlist editor](../assets/capturas/editor-lista-inteligente.png)

### Create a smart playlist

1. Right-click the sidebar background and choose **New Smart Playlist…**.
2. Choose whether **All** rules (AND) or **Any** of them (OR) must match.
3. Add conditions by field: artist, album, genre, year, rating, play count, skip count, media kind (music, music video, podcast, audiobook), last played, date added, among others.
4. **No subgroups:** all rules in a playlist use the same criterion (*all* or *any*). A condition like *Music* **AND** (*4 stars* **OR** *more than 20 plays*) cannot be expressed yet. When importing JSON, equivalent groups are flattened and those that would change the result are rejected with a warning.
5. **Optional limit:** limit the result by number of songs, minutes, or megabytes, and choose the selection criterion (such as *least often played*, *most recently added*, or *random*).
6. Enable **Live updating** if you want the playlist to update immediately.

### Import and export smart playlists in JSON

You can export a smart playlist definition to a human-readable JSON file and import it into another installation. This is useful for backing up complex rules or sharing playlist recipes without sharing audio files.
