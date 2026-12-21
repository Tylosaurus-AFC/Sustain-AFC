# Genius and Genius Mixes

**Genius** builds playlists from a seed track, and **Genius Mixes** generates stations by musical affinity. Both selection and playback use prepared local data. Optional Last.fm updates send artist names and track titles, but you can skip them completely.

## Prepare the data

After importing your music, run the helper included in the Debian package:

```bash
bash /usr/lib/sustain-afc/genius/genius_actualizar.sh
# With no network requests, even on the first run:
bash /usr/lib/sustain-afc/genius/genius_actualizar.sh --offline
```

The script reads `library.sqlite` from `~/.local/share/sustain-afc` (or `$XDG_DATA_HOME/sustain-afc`) and generates `genius-datos.json` along with the local graph `genius-sustain/`. It does not modify the library, music files, or the iPod. It is best to complete acoustic analysis from the app first, although it also supports unanalyzed songs and empty libraries.

If you want to enrich affinities, the helper uses the `api_key` from your `lastfm.json` file (in `~/.config/sustain-afc` or `$XDG_CONFIG_HOME/sustain-afc`, the same configuration as the app) or the `LASTFM_API_KEY` variable. It does not need an active session and does not send scrobbles. If credentials are missing or the request fails, it falls back to the local cache `~/.cache/sustain-afc/lastfm-similares.json` (or its XDG root). Without a Last.fm cache, only local metadata and acoustics are used, which may reduce coverage.

For another library or a `--local-scope` session, pass explicit paths:

```bash
bash /usr/lib/sustain-afc/genius/genius_actualizar.sh --offline \
  --database /path/sustain.sqlite --data-dir /path/auxiliary \
  --config-dir /path/config --cache-dir /path/cache
```

The app automatically passes its effective paths when updating after adding songs. Backups and `genius-actualizar.log` stay in the chosen data root. See `/usr/share/doc/sustain-afc/genius.md` for the inventory, variables, and tests. Preparing the graph does not enable iPod writes: safeguards and preview still apply.

## How to use a Genius playlist

![Genius sidebar with songs similar to a fictitious seed track](../assets/capturas/genius-panel.png)

1. Select a song in your library.
2. Right-click and choose **Start Genius** (or open the Genius sidebar).
3. Sustain-AFC combines acoustic attributes and local metadata (genre, genre family, tempo, energy, era, and artist affinity) to build a compatible playlist, with per-artist caps to avoid repetition.
4. You can save the result as a regular playlist or refresh it to vary the selection.

## Genius Mixes

**Genius Mixes** automatically group your collection into themed mixes ready for endless playback, like radio stations made only from your own music.

- Open **Genius Mixes** from the sidebar or the corresponding menu.
- Each mix shows a mosaic of representative covers; click to start listening.

## Genius on your iPod

If you sync a compatible iPod (such as iPod Classic or iPod nano 6G), Sustain-AFC can export Genius tables tailored to the songs present on that device. It applies per-artist caps over the iPod's actual subset to reduce repetitions and short lists; the final result depends on the catalogue and firmware.

> To see which iPod models support Genius and their verification level, see the [Compatibility matrix](../compatibilidad.md).
