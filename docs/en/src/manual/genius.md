# Genius and Genius Mixes

**Genius** builds playlists from a seed track, and **Genius Mixes** generates stations from your collection. Selection and playback use prepared local data. Optional Last.fm updates send artist names and track titles; you can disable these requests entirely.

## Prepare the data

After importing music, run the helper included in the Debian package:

```bash
bash /usr/lib/sustain-afc/genius/genius_actualizar.sh
# No network requests, including on the first run:
bash /usr/lib/sustain-afc/genius/genius_actualizar.sh --offline
```

It reads `library.sqlite` in `~/.local/share/sustain-afc` (or `$XDG_DATA_HOME/sustain-afc`) and generates `genius-datos.json` plus the local graph in `genius-sustain/`. It does not write the library, music files or an iPod. Complete acoustic analysis first for better coverage; unanalyzed songs and empty libraries are also supported.

Optional enrichment uses your own `api_key` from the app's `lastfm.json`, in `~/.config/sustain-afc` or `$XDG_CONFIG_HOME/sustain-afc`, or `LASTFM_API_KEY`. No session or scrobbling is required. Missing credentials or failed requests fall back to `~/.cache/sustain-afc/lastfm-similares.json` (or the XDG cache root). Without a Last.fm cache, only metadata and available acoustic features contribute, so coverage may be lower.

For another library or a `--local-scope` session, pass explicit locations:

```bash
bash /usr/lib/sustain-afc/genius/genius_actualizar.sh --offline \
  --database /path/sustain.sqlite --data-dir /path/auxiliary \
  --config-dir /path/config --cache-dir /path/cache
```

The app passes its effective paths automatically when updating after songs are added. Backups and `genius-actualizar.log` are kept in the chosen data directory. See `/usr/share/doc/sustain-afc/genius.md` for the inventory, environment variables and tests. Generating the graph does not enable iPod writes; synchronization safeguards and preview still apply.

- Right-click any song and choose **Start Genius** to generate a playlist with per-artist caps to avoid repetition.
- Open **Genius Mixes** from the sidebar for endless themed mixes.
- Compatible iPods (such as iPod Classic and iPod nano 6G) can receive Genius tables tailored specifically to the subset of tracks synced to that device.
