# Wrapped (your listening story)

**Wrapped** turns your own play history into a set of vertical story pages (totals, top artists and songs, busiest hours, streaks, a heat map…), computed entirely on your computer.

- **Where it comes from:** the dated plays Sustain records itself (the *History* data: plays from this computer and plays read back from a synced iPod). Play counts imported from other programs have no date, so they are **not** invented into the story: a library with a short history gives a short Wrapped.
- **Filters:** *All*, *Year*, *Month* or a custom *Range*; every page recalculates instantly.
- **Covers:** the artist emblems use the cover of that artist's most-played album from your own files. No photos are downloaded.
- **Private by design:** a small server listens only on `127.0.0.1` (a random port) while the view is open. Nothing is uploaded and no account is needed. Sustain never writes to your library or files for this feature; the database is opened read-only.
- **Noise filtering:** bursts of many plays within seconds, machine-regular loops and ambient tracks repeated 30+ times in a day (typical of bulk imports or sleep sounds) are left out of the statistics.

## Opening it
- **Wrapped** row in the sidebar (Library section), or **☰ → Wrapped**, or `sustain-afc --wrapped` from a terminal.
- If your build includes the embedded web view (WebKitGTK), the story opens inside the window. Builds without it (for example the default public `.deb`) open it in your default web browser; the page closes its server about a minute after you close the tab.

![Wrapped row in the sidebar of the public package, with the “Open in browser” button](../assets/capturas/wrapped-fila.png)

![Wrapped cover page in the browser, with a fictitious history](../assets/capturas/wrapped-web.png)

![Wrapped “Heat map” page, with a fictitious history](../assets/capturas/wrapped-web-5.png)

## Known limits
- The story pages follow the language of the app (English or Spanish; any other language falls back to English), with dates shown in your browser's time zone.
- The durations come from your library; tracks without a duration count as 3.5 minutes when staggering repeated plays of the same event.
