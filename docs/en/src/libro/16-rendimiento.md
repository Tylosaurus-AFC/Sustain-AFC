# Performance: Measure Before Telling the Story

A music manager can play a song flawlessly and still feel sluggish when opening a collection. It can also show a window quickly while still loading data for several seconds. You do not solve that by cherry-picking one flattering number: you define what was measured and what work was actually running.

This chapter collects real historical measurements available when reviewing tree `ebbc307`. They are not a fresh Sustain-AFC benchmark or a controlled comparison against other players. The historical reference machine is a Lenovo 300e with a Celeron N5100 and 8 GB of RAM, running Debian 13 and GNOME. Private collection details and local paths are omitted.

## Three Different Clocks

The inherited Sustain startup profiler marks milestones with `--profile`: entering `main`, window presentation, and first idle. The historical 225 ms budget was set for the original development machines—release build, warm page cache, plugged into AC power, `balanced` profile. It is a target under specific conditions, not a measurement achieved on the reference laptop or this edition.

`LibraryHydrationWorker` can keep loading the catalog after first idle. A "window visible" measurement does not necessarily include catalog availability. Meanwhile, `medir-rendimiento.sh` waits for the process to settle: CPU below 2% of one core for three consecutive one-second samples. Its settle seconds **are not** the milliseconds of the first-idle milestone.

Finally, cumulative CPU measures process work, not wall-clock time. Two core-seconds can be burned in under two wall seconds across multiple cores. A network wait can last a long time while consuming almost no CPU.

## How the Instrumentation Measures

`packaging/medir-rendimiento.sh` reads `/proc/<pid>/stat`, splitting off the parenthesized process name properly before indexing fields. It computes:

```text
Cumulative CPU = (utime + stime) / CLK_TCK
CPU % of one core = 100 × ΔCPU / Δtime
RSS MiB = resident_pages × page_size / 1,048,576
```

On a four-core machine, 100% means one core busy, not the whole processor. RSS is process resident memory, not exclusive memory or the sum of all system caches. The historical table header says "MB", even though the script calculates MiB; here we state the actual computed unit.

The script flags a warning if idle exceeds 1%, if a view burns more than one core-second, or if its RSS growth exceeds 100 MiB. Those are diagnostic thresholds in the script, not measurements or universal product budgets. It switches views through the UI and watches the process, so you must verify that each interaction actually opened the intended view.

## Measurements That Actually Exist

Four runs recorded on November 28, 2026 show the following. The log did not record the binary's commit hash; that gap limits causal attribution.

| Run | Settle time | Startup CPU, core·s | RSS at settle, MiB | 30 s idle, % of one core |
|---|---:|---:|---:|---:|
| 06:54 | 6.1 s | 2.69 | 252.0 | 2.53 |
| 07:05 | 8.1 s | 2.62 | 252.7 | 2.27 |
| 08:47 | 7.1 s | 2.47 | 245.8 | 2.37 |
| 09:33 | 8.1 s | 2.48 | 243.2 | 2.03 |

The first run logged 32.19 core·s and +81.3 MiB when opening Genius Mixes; the third logged 0.55 core·s and +26.6 MiB; the fourth logged 0.04 core·s and 0 MiB. The 07:05 log lists almost every view at 0.00–0.02 core·s. That row was not treated as proof that every view was practically free: without confirming activation, cache state, and pending background work, the number is ambiguous.

The implementation includes lazy loading, background thumbnails, and caches. Those mechanisms can explain differences, but these runs do not isolate their individual effects. Nor do they justify claiming a "percent speedup" tied to an unknown commit.

### One Hour of Playback, November 29

The historical log from 07:28–08:28 describes muted audio on AC power. Observed state was `Playing` in 60 of 60 per-minute samples. Mean CPU: 8.7% of one core; roughly 4–5% during plain playback; 11–18% while switching views; 79% during the minute with the visualizer open.

RSS started at 293 MB according to the log, climbed to roughly 470 while browsing views, and ended at 482. The last fifteen minutes moved from 470 to 482—not enough evidence to prove general leak freedom. A separate idle note after 3 h 45 min reports 0.05% CPU and 248 MB. Units from these narrative notes are kept as recorded rather than invented to byte-level precision.

The same note cites a visualizer drop from 187% to 28% under Xvfb. That is a different environment and measurement: it cannot replace the 79% observed on the laptop or advertise the same physical savings. The current backend uses 32 bands at 25 Hz and detaches the branch on close; exact attribution requires comparing revisions under matching conditions.

### One Controlled Hour, December 3

The full 01:09 report used an isolated copy of the library and cache, no Last.fm account, playback at volume 0.02, and AC power. There were thirty intervals per phase:

| Screen | Intervals | Weighted CPU, % of one core | Mean RSS, MiB | 1-min load average |
|---|---:|---:|---:|---:|
| On | 30 | 4.85 | 314.35 | 0.24 |
| Off | 30 | 4.71 | 324.09 | 0.20 |

The battery was charging at 76% and `power_now` / `energy_now` fields were unavailable. **There is no battery-life estimate.** Higher mean RSS in the second phase does not prove that turning the screen off increases memory usage: phases ran back-to-back and cache state had already shifted.

An earlier uncached attempt was discarded because background audio analysis was running and CPU hovered around 109%. That discard was documented due to mismatched conditions rather than quietly hidden to show only the prettier chart. A warm-cache playback test answers a different question than "what does it cost to import and analyze while music plays?"

## How to Repeat Without Faking a Battery

`packaging/medir-reproduccion.sh` can query playlists over MPRIS and play a selected one for an hour. It logs per-minute samples, splits screen-on and screen-off phases, and restores screen and idle settings on exit. It pauses the player when done; it does not restore the previous queue. It should run in a test graphical session with a playlist long enough to cover the requested duration.

```bash
# Check available options and MPRIS objects first.
bash packaging/medir-reproduccion.sh --help

# Fictional object path: replace with the one returned by the query.
bash packaging/medir-reproduccion.sh --lista /objeto/de/ejemplo --minutos 60
```

If it stops observing `Playing`, the script exits with an error and keeps an interrupted report. Polling is periodic, so it will not necessarily catch brief stalls between samples. For battery autonomy it requires discharging state and decreasing energy; `capacity` alone does not yield watts. It estimates remaining runtime under that load, not a universal full-battery figure.

The following mode checks the tool itself with synthetic data:

```bash
bash packaging/medir-reproduccion.sh --simular --salida /tmp/reproduccion-simulada.md
```

It generates four synthetic minutes at 2% CPU, 256 MiB, and 6 W draw. Those numbers **are not hardware results** and are never mixed into the tables above. They verify math, phases, and simulation labeling.

## From a Number to a Decision

A useful hypothesis is "the FFT stays active after closing the visualizer". Measure before, close it, measure again, and inspect code to verify the branch detaches. Another is "the view retains every thumbnail". Record RSS and cache sizes across repeated cycles, not just two process snapshots.

For a fresh comparison, pin revision, version, build flags, plugins, track count, analysis/cache state, power source, power profile, audio output, and action sequence. Run both baseline and change under identical conditions. This book does not publish personal library titles or paths to make that reproducible; a synthetic catalog at matching scale serves the same purpose.

Optimizing on gut feel is cheap until hardware changes. Replacing desktop measurements with microbenchmarks of a single function is also insufficient: warm SQLite, audio decoding, and UI drawing do not share the same cost profile.

## Evidence and Limitations

The tables in this chapter were transcribed from private logs with environment identifiers stripped. Their historical source is `docs/RENDIMIENTO.md`: runs from November 28, the narrative log from November 29, and the per-minute table from December 3, 2026. That document is not shipped in the public edition. The required figures and conditions are included here; the book avoids dead links to private paths.

No new physical measurements were run to write this chapter. Older runs with unknown commits do not automatically represent the current tree. There is no controlled comparison against iTunes, other players, or real discharging battery life. Pending items in an older checklist may have been superseded by a later report, which is why date and evidence type accompany every conclusion.

## Code References

- `packaging/medir-rendimiento.sh`: `/proc` reading, settling, and thresholds.
- `packaging/medir-reproduccion.sh`: MPRIS, phases, sampling, and simulation.
- `crates/profiler/src/lib.rs`, `crates/app/src/main.rs`, `crates/ui_gtk/src/lib.rs`: startup milestones.
- `crates/app_runtime/src/library_hydration.rs`: catalog availability after first idle.
- `crates/playback/src/visualizer.rs`: 32 bands, interval, and analyzer teardown.

Measurement scripts are private development tooling: whether they ship publicly depends on exporter selection. References identify where the numbers came from; they do not guarantee every installed package includes them.
