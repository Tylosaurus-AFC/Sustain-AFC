# Genius Mixes: One Identity, Many Runs

In the public distribution, mixes consume the same `genius-datos.json` prepared by `tools/genius/`. Run `bash /usr/lib/sustain-afc/genius/genius_actualizar.sh --offline` to regenerate it from SQLite and the local cache; omit `--offline` for optional Last.fm enrichment using your own key. [Chapter 6](06-genius.md) and the [manual](../manual/genius.md) describe XDG paths, credentials and tests. The helper also prepares `genius-sustain/`, preserving existing `activo` and `mixes-activo` markers without creating them or writing an iPod. Historical evaluation tools mentioned below are not part of the public package.

A song-seeded playlist has a clear starting point. A mix has to preserve a broader identity: a scene, an era, or a forgotten corner of the library. Picking twenty songs with the same genre does not answer how often artists may repeat, how to choose twelve distinct mixes, or what happens when an iPod keeps playing on its own.

Sustain-AFC tracks three separate objects: **definition** (who belongs), **seeds** (where to start), and **sequence** (what to play right here). The Genius graph from [chapter 6](06-genius.md) supplies relationships; the mix supplies intent. Device selection adds a fourth decision: which mixes fit and still make sense with the songs actually on the player.

This chapter reflects `master` through `ebbc307`, reviewed on December 8, 2026. The historical label "mixes v2.1" does not freeze the engine: `Motor::candidatas` applies whatever configuration is loaded, defaulting to v2 final improved.

## What an iTunes Database Revealed

An investigation on November 27 found twelve `distinguished_kind=32` containers in a nano 6G database written by iTunes. Members lived in `item_to_container`, up to 100 songs per mix; `container_seed` was empty. That is evidence of the format in **that sample**, not proof of every firmware's runtime behavior.

Two hypotheses followed: **H1**, play within the container's members; **H2**, use them as seeds and walk outward along the graph. Project simulations track both readings. Desktop playback in Sustain uses an anchored sequence; for the device, both members and graph are prepared. A valid SQLite file alone cannot settle H1 vs. H2: you have to watch real songs on screen and listen.

```mermaid
flowchart LR
    D[Definitions and membership] --> S[Up to 30 seeds]
    H[Local history] --> S
    G[Genius graph] --> S
    S --> F[Free simulation H2]
    S --> A[Anchored simulation H1]
    F --> E[Greedy pick of up to 12]
    A --> Q[Local sequence of up to 50]
    E --> C[Up to 100 members, pruned to device]
    C --> V[Validate structure, then firmware]
```

## Generating Definitions Without Inventing Empty Groups

`Contexto::definiciones(minimo)` uses IDs present in the engine, available listening history, and an explicit clock. The UI calls it with **minimum 20 members** and then requires at least two seeds. There is no global minimum like "1,000 songs"; a small library may yield no usable definitions or lack variety for spacing.

| Kind and key | Membership and effective bounds |
|---|---|
| Scene, `escena:<tag>` | Top 3 tags per track; weight divided by that track's max. Up to 24 candidate scenes, prioritized by member count, excluding geographic, language, and vague tags. |
| Genre, `genero:<genre>` | Exact match on prepared genre, membership 1. |
| Language, `idioma:<lang>` | Known language, membership 1. |
| Era, `epoca:<decade>:<lang>` | Year > 1900 grouped by decade **within one language**. |
| Energy, `energia:alta/baja` | Top or bottom sixth of tracks with computable energy, membership 1. |
| Artist, `artista:<primary>` | Own artist 1; Last.fm similars at least `.25`, membership capped at `.9`. Up to ten artists chosen by cumulative affinity, with at least five own tracks. |
| Favorites (`Favoritas`) | Positive affinity from the top-10% cutoff (ties included); membership equals affinity. |
| Out of your routine (`Fuera de tu rutina`) | `1 <= plays <= max(p30, 2)`, `skips <= plays`, proximity to favorites at least `1.5`; membership `min(proximity/6, 1)`. |
| Forgotten (`En el olvido`) | `plays >= max(p90, 3)`, last played at least 120 days ago; membership `min(plays/(3×p90), 1)` using the clamped p90. |
| Give another chance (`Dale otra oportunidad`) | At most one play, zero skips, proximity at least `1`; membership `min(proximity/4, 1)`. |
| Newly added (`Recién llegadas`) | Added within 21 days; if below minimum, **replaces** the set with the `minimo` most recent tracks with a known date. |
| Your music week (`Tu semana musical`) | Weight by artist and its top two tags from weekly plays and last-played within seven days; membership `max(norm_artist, .6×norm_scene)`, accepted from `.3`. |
| Eras/stages (`Etapas`) | Cohorts of listened tracks by date added, accumulated over approximate years; targets at least `max(minimo, 60)` and excludes any group exceeding a quarter of the library. The last group still passes the general minimum. |

Timestamps are Unix seconds. Cohort years approximate a year as `365.25` days since 1970, not a civil calendar. A bulk import can create recent dates that do not reflect musical discoveries, and skewed clocks shift windows. The current UI sets `semana=0` when building history, so "Your music week" relies mainly on last-played there; the history exporter can supply richer data.

Energy uses dimensions of `z`:

```text
energy = (z0 + z2 + .5×z5 + z8 - .5×z7) / 4
```

The denominator `4` applies when all five dimensions are present; otherwise it divides by the sum of absolute values of available weights. These are loudness, onsets, highs, log-tempo, and tonalness—not a trained emotion classifier. High energy does not mean a song is happy.

### Stable Names and Concept Deduplication

Each key hashes to a 64-bit FNV-1a ID (`id_estable`); genre and scene names are translated via a lookup table and capitalization rules. "Regenerate" increments the variant, not the key, ID, or name. Artist names are chosen by display-text frequency, avoiding collaboration variants when possible.

A scene is dropped if its name matches a genre or if:

```text
2 × |scene ∩ genre| / (|scene| + |genre|) > 0.6
```

This is the **Dice** coefficient, even though an older note called it Jaccard. True Jaccard is used later when comparing tracks reached by mixes. Telling the two apart matters: they return different values on the same sets.

## Personal Affinity and Seed Selection

The per-song engine does not reward high play counts; personal mixes do need a notion of taste. `afinidad` computes:

```text
E = min(stars, 5) / 5
P = ln(1 + max(plays, 0)) / ln(2 + max_plays)
S = max(skips, 0) / max(plays + skips, 1)
R = exp(-max(now - last_played, 0) / (180 × 86400)), or 0 if missing
base = .4×E + .35×P if rated; otherwise .75×P
affinity = clamp(base + .25×R - .3×S, 0, 1)
```

Here `max_plays` comes from the history loaded into the context. Without history, affinity is zero, not guessed taste. Proximity to favorites sums `1 / (1 + rank/8)` for each appearance in the candidates of top-decile tracks. Centrality counts incoming graph edges per track.

For each member with at least two candidates, `semillas` scores:

```text
weight = membership × taste × (0.05 + interior)^2 × (0.6 + 0.4×centrality)
interior = candidates in group / total candidates
centrality = in_degree / max in_degree among members (at least 1)
taste = 0.5 + affinity for identity and stage mixes; 1 for others
```

Results sort descending (ascending ID on ties), taking up to **30 seeds** with at most **3 per primary artist**; an artist's own mix allows **10** from that primary artist. Counting by primary artist differs from the all-collaborators cap in the per-song engine.

With a positive variant, the selector resamples without replacement from up to `3×n` candidates weighted by those scores with floor `1e-6`. That shifts seeds while keeping identity. A small mix may change little or not at all; regenerating never promises music absent from the library.

### Fictional Example: Why an Interior Seed Wins

In a "Crystal Rock" definition, two candidates both have membership `1`, affinity `.4`, and normalized centrality `.5`. One has eight of ten links inside the group; the other only two. As an identity mix, `taste = .9`:

```text
interior seed: 1 × .9 × (.05 + .8)^2 × (.6 + .4×.5) = .5202
edge seed:     1 × .9 × (.05 + .2)^2 × (.6 + .4×.5) = .045
```

The first weighs `11.56` times as much. Belonging to the group is not enough: you want its neighbors to stay inside the scene too. That is one of the few levers available when firmware walks the graph without knowing our membership rule.

## Simulate, Listen, and Choose Twelve

`construir` simulates **40 runs of 10** both free and anchored. It measures post-seed retention, mean neighbor score, affinity, unique track reach, and mean length. For the local sequence it tries to reach **50** songs via anchored runs without repeating IDs across runs, up to `length × 2` attempts; it can stop short. The cover mosaic picks up to four seeds from distinct albums.

A mix qualifies for the iPod if it has at least two seeds and, for the six identity kinds, free retention of at least **`.30`**. Behavioral kinds are judged by seeds and coherence without requiring that thematic retention. Pinning a mix does not bypass this gate.

`elegir` drops removed keys, adds qualifying pinned mixes first, and greedily fills up to `12`. It normalizes coherence, retention, and affinity across candidates (defaulting to `.5` when the range is zero) and scores:

```text
objective = .25×new_coverage
          + .25×quality
          + .25×normalized_affinity
          + .75×(1 - max_Jaccard_with_chosen - .3×chosen_of_same_kind)
```

`new_coverage` divides newly reached tracks by the largest reach among candidates. For identity kinds, `quality` averages normalized retention and coherence; for behavioral kinds it uses coherence. Jaccard compares the sets of tracks **played in free simulation**, not merely seeds or definitions. Ties break by key. The weights need not sum to one: they define a selection objective, not probabilities.

Fictional played sets `{1,2,3,4}` and `{3,4,5,6}` have Jaccard `2/6 = 1/3`; if their kinds differ, diversity contributes `.75 × (1 - 1/3) = .5`. If another mix of the same kind is already chosen, it drops to `.75 × (1 - 1/3 - .3) = .275`. It can still win if it brings enough new tracks or coherence; there is no hard ban on overlap among the final twelve.

## Pinning, Removing, Regenerating, and Caching

The grid shows mosaic, name, kind, and iPod-selection badge. Play uses the anchored sequence; pin prioritizes the key; remove excludes it from selection; regenerate bumps its variant. Preferences persist in `genius-mixes.json`.

`genius_mixes_dialog.rs` keeps a seven-day cache keyed on `genius-datos.json` size/mtime, track count, and preferences. It does not fold every star-rating or last-played edit into that signature, so a stat tweak can lag until invalidation occurs. Finishing a Genius update invalidates the in-memory cache. Mix calculation runs off the GTK thread; caching speeds up subsequent opens without making the first pass free.

The chosen set is written to `genius-mixes-seleccion.json`: key, hex ID, name, description of up to three artists joined by `,,,`, seeds, and members. Members are the ordered, deduplicated union of seeds plus sequence, capped at **100**. With current caps of 30 seeds and 50 sequence tracks, there are usually at most 80 before overlap; 100 is an export ceiling, not a guaranteed size.

## Preparing the iPod: Presence, Caps, and Affinity

`ipod_genius::load_from` only loads the graph if the `activo` guard file, tables, IDs, and valid CUIDs exist. `mixes-activo` enables mixes on top of that. Simply opening the desktop grid is not enough. The adapter prefers members and falls back to seeds for older selection files.

`app_runtime/src/device_sync.rs::build_worker_sync_request` strips Genius IDs and mix members belonging to audiobooks. Then `device_sync::ipod_library` intersects members with tracks actually being published, requires a Genius ID, deduplicates, caps at 100, and requires **10 present members** per mix—a different threshold from the 20-member desktop minimum and the 2-seed selection floor. Classic writes `mhyp` with distinguished kind `32` plus name and description MHODs; nano adds Kind-32 containers and links in SQLite. The shuffle does not run native Genius: a sequence saved as a normal playlist can travel there frozen.

The graph must shrink too. Truncating to 32 on the full library first can starve a nano holding a small subset. Therefore the exporter keeps a deep reserve and ships `sustain_cupos` and `sustain_afines`; pruning **filters for present tracks before cutting**.

In `genius_poda::podar`, a partial library means literally:

```text
missing × 10 > total_genius_metadata
```

That is, **more than 10%** missing; a single absent song does not automatically trigger partial mode. This code condition overrides the stricter phrasing in an older note.

In partial mode, every link must certify a known compatible genre, scene (including collaborators) of at least `max(.06, compat)`, and minimum score `.45`. Last.fm or sharing an artist does not bypass those checks. Caps then apply, keeping **15 to 25** present candidates per seed. With 14 or fewer, the similarity row is dropped and the native minimum is raised to `15`, rather than padding with unrelated tracks. An older export lacking certified affinities must be regenerated.

Full mode keeps up to `32` and the previous minimum `10`. Helper tables are dropped before publishing. Keeping a Genius ID in metadata does not imply keeping a usable similarity row, which explains why a track may not offer Genius after valid pruning.

These rules improve candidate quality, but **they do not re-select the twelve definitions on the device's subset**: sync filters an already-computed selection. A mix can disappear if it drops below ten members. Nor does firmware receive our energy, recency, or taste formulas to re-evaluate on its own.

## Importing Playlists Saved by the Device

`herramientas-ipod/genius_listas_ipod.py::leer` parses `GeniusPlaylist_*.plist`: name, `seedTrackPersistentID`, and `trackPersistentIDs`. On catalogs written by this project, those persistent IDs matched local track IDs; do not assume that mapping for arbitrary third-party libraries.

`--comparar` reads playlists and computes overlap against engine variants. `--importar` requires Sustain to be closed, backs up the database, and creates or replaces static playlists under **Genius del iPod**, preserving order and reporting missing tracks. It does not write to the iPod. It is neither an automatic sync of every firmware change nor a way to turn a saved list into a regenerable mix.

## What Was Measured and What Remains Open

The initial November 27 evaluation (4,688 tracks in the engine, 40 runs of ten per mix) swept 624 weight combinations. Selection `.25/.25/.25/.75` reached `26.9%` coverage, `0.92` retention, and `0.96` distinction in that experiment. Those are results from one library and a proxy objective, not an independent human study or universal comparison with iTunes.

Later experiments showed that freezing old seeds across graph changes distorts retention. Recomputing seeds and containers on Step A data gave H2 `0.411` for v2 final versus `0.371` for the v3 prototype; adoption of v2 final improved recorded `0.396`. Do not mix those numbers with the initial `0.92`: data, selection, and metric definition all changed.

Tests on real Classic and nano databases verified containers, members, IDs, and present similars. Fixes eliminated links to absent tracks that previously could yield `0:00` rows. The December 2 log reports twelve written mixes and updated reserves; December 3 confirms per-song Genius playlists saved on the devices. Neither completes **visual and audio playback testing of all mixes**, nor settles H1/H2 for every updated firmware.

The proposed physical test requires, with backup and prepared data: open Music → Genius Mixes; count expected mixes; check mosaics; play several; log ten tracks per mix, empty entries, consecutive artists, and membership; leave, return, and reboot. On reconnect, read counters and new playlists before syncing. A clean `integrity_check` and 100 valid members cannot answer those questions from a desktop.

Automated tests in `mixes.rs` cover stable keys, deterministic definitions, fallback to recent additions, anchored retention, regeneration, selection, and exclusions. `ipod/src/genius_poda.rs` covers `14/15/25/30` thresholds, compression, caps, reserves, and helper-table removal. Sync tests inspect published output. These are distinct evidence tiers and stay separated in the [compatibility matrix](../compatibilidad.md).

## Implementation and Evidence References

- `crates/genius/src/mixes.rs`: `Definicion`, `Historial`, `Contexto::{new,definiciones,semillas,simular,secuencia,construir}`, `afinidad`, `elegir`, `apto_classic`.
- `crates/ui_gtk/src/genius_mixes_dialog.rs`: `historial`, `firma`, `calcular`, preferences, and grid.
- `crates/app_runtime/src/ipod_genius.rs`: `load_from`, `load_mixes`; `crates/device_sync/src/ipod_library.rs`: `genius_presente`, `MIN_MIX_TRACKS`, and catalog prep.
- `crates/ipod/src/genius_poda.rs`: `podar`; `crates/ipod/src/itunesdb.rs`: `write_genius_mix`; `crates/ipod/src/nano.rs`: `databases`.
- `herramientas-ipod/genius_exportar.py`, `genius_listas_ipod.py`, `genius_mixes_aparato.py`, `genius_historial.py`, `genius_evaluar_v3.py`; `crates/genius/examples/mixes_experimento.rs`.

Historical evidence comes from `GENIUS-MIXES.md`, `GENIUS-NOTAS-PARA-V3.md`, `GENIUS-V3-PROPUESTA.md`, `PRUEBA-GENIUS-CLASSIC.md`, `GENIUS-LISTAS-3dic.md`, and the caps/adoption logs. Technical conditions and outcomes were extracted without publishing personal libraries or identifiers.
