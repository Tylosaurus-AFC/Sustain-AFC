# Genius: From One Song to Reasonable Company

Picking a single song is easy. Finding twenty-four companions for it without the third track feeling like it wandered in from a different party takes more than sorting by genre. That was the starting problem: recovering the **Start Genius** experience—refreshing the selection and saving it—both on Linux and on an offline iPod.

Sustain-AFC separates three jobs: preparing musical knowledge, scoring relationships, and walking those relationships. The engine does not call remote servers while building a playlist. Its knowledge base can include previously cached Last.fm data, but the decision happens locally. Generating the data may require a network connection; "offline" describes the query step afterward, not a library that magically knows every artist.

This chapter describes the tree integrated into `master` through `ebbc307`, reviewed on December 8, 2026. The default generated configuration is **v2 final improved** (`v2 final mejorado`). A few older comments still say "v2.1": comment labels do not override `Config` loaded from JSON.

## What We Know About Apple and What We Built Ourselves

Apple describes Genius as a feature that uses anonymous library information to build playlists and mixes; it does not publish its weights or a reproducible algorithm there. Its documentation requires enabling the service, an internet connection, and an account to prepare Genius. That does not mean an iPod needs internet access to walk the graph it already received. Primary source: [Genius in iTunes](https://support.apple.com/en-lamr/guide/itunes/itns22073/windows).

The evaluation by Barrington, Oda, and Lanckriet, *Smarter than Genius?* (ISMIR 2009), compared recommendation systems across 185 participants. Genius achieved the best overall result among the evaluated systems; when titles and artists were shown, artist similarity accounted for its performance. That paper does not prove our engine matches Apple's, nor that any metadata-and-audio hybrid does. [Original paper](https://archives.ismir.net/ismir2009/paper/000014.pdf).

Historical project notes also examined patents and collaborative-filtering proposals. A patent describes possible mechanisms; it does not prove what version a live service actually ran. Accordingly, we do not attribute our formula to Apple or present speculated server algorithms as observed fact.

Another source of knowledge was reverse engineering of the **device side**: iOpenPod, Chikuma, and Genius-Mix-Research document the tables and rules consumed by the firmware. This project implements its own traversal based on those descriptions. Equivalence between Rust and our Python simulator can be tested; universal equivalence across all Apple firmwares cannot. [iOpenPod](https://github.com/TheRealSavi/iOpenPod), [Chikuma](https://chikuma.ringum.net/architecture/genius/).

## The Full Pipeline

The public distribution includes the required modules in `tools/genius/`, installed in `/usr/lib/sustain-afc/genius/`. `genius_actualizar.sh` coordinates two incremental Last.fm collectors, `genius_datos.py` and `genius_exportar.py`. They import `genius_motor2.py`, `genius_motor_v1.py` and `genius_config.py`; no private tools or personal CSV files are required. The inventory ships with the code in `tools/genius/README.md`.

```bash
bash /usr/lib/sustain-afc/genius/genius_actualizar.sh --offline
python3 -m unittest discover -s tools/genius/tests -v
cargo test -p sustain-genius --test cadena_publica --locked
```

Without `--offline`, Last.fm receives artist names and titles over HTTPS using your own key from `lastfm.json` or `LASTFM_API_KEY`. The cache avoids repeating resolved requests. With `--offline`, no requests or credentials are needed; an empty cache and unanalyzed songs are supported. Roots follow XDG and the configured identity. `--database`, `--data-dir`, `--config-dir` and `--cache-dir` select another library and isolated locations; the app passes its effective paths to the worker. SQLite is read-only. Results are prepared in a temporary directory and each file is published by rename after backing up previous outputs.

The automated integration creates fictional SQLite data and compares twelve Python references against the Rust reader and decisions. This is not a physical firmware test. Preparation preserves activation markers and never writes devices. See the [manual](../manual/genius.md) for user commands.

```mermaid
flowchart TD
    B[Library SQLite: tags, counters, and analysis] --> P[Python preparation]
    L[Last.fm similarity and tag cache] --> P
    P --> J[genius-datos.json: config and features]
    J --> R[Rust engine]
    R --> C[Ranked candidates per seed]
    C --> S[Walk with diversity and reproducible randomness]
    S --> U[Dialog, sidebar, and saved playlists]
    P --> E[Native graph exporter]
    E --> D[Pruning to songs present on the iPod]
    D --> I[Extras.itdb or Genius.itdb + catalog]
```

This separation keeps "sounds similar" apart from "knows how to write the binary format". `crates/genius` opens neither the library database nor GTK: it takes prepared data. The Python exporter turns relationships into native tables; sync decides which ones remain valid on each device.

### What Data Actually Goes In

`tools/genius/genius_motor_v1.py::cargar` reads non-missing tracks, excludes paths ending in `.m4v`, and joins `tracks` with `track_acoustics`. It is not a general filter over all media kinds. Layers that display or export results must apply their own exclusions: for instance, the dialog drops audiobooks and mix export excludes them again.

`tools/genius/genius_datos.py::main` exports per track:

| Field | Actual use |
|---|---|
| `id` | Local identifier to map back to the track. |
| `arts` | Normalized participants; diversity and collaborations. |
| `pa`, `n_artist`, `nt` | Normalized primary artist, full artist name, and title; lookup in Last.fm relations. |
| `alb` | Normalized album and album-artist identity; spacing. |
| `obra`, `vtipo` | Duplicate recordings of a work and version type. |
| `idioma`, `genre`, `year` | Language penalty, genre family, and era proximity. |
| `z` | Standardized acoustic vector, with optional components. |
| `tagv` | Musical scene of the track, as a tag vector. |
| `simart`, `lf_can` | Directional artist and track similarities from the seed. |
| `plays`, `skips` | Skip-penalty condition; not a popularity bonus. |

The file also carries `familias`, `art_tags`, and `config`. Genre families are explicit sets, not a learned taxonomy: for example, rock and metal belong to the same family. A genre can belong to more than one set. Rust compares the prepared strings as-is, without translating or spell-checking them.

### Identity Before Arithmetic

Splitting on `&` or `feat.` helps count collaborators, but can also mistake a band name for multiple artists. `MotorV21` queries the full cached artist name first, falling back to the primary artist. It cross-checks artist tags against track tags: a cosine below `0.15` signals dubious identity and replaces the artist scene with the track scene while discarding that artist's similar-artist links. If only artist tags exist, it checks compatibility against the dominant family of local genres.

For a track with at least two own tags, its own vector is preferred; otherwise the verified artist scene is used. Scene inheritance also draws from up to eight similar artists and, in **Step A** (`Paso A`), across tracks by the same primary artist. The latter averages available vectors and renormalizes them, excluding empty artists and `variousartists`. An eclectic artist can inherit an ill-fitting scene: filling gaps improves coverage, not musical truth.

Non-generic tags are weighted with:

```text
weight(t) = (count(t) / 100) × ln(1 + N / (1 + df(t)))
tagv = weights / L2_norm(weights)
```

`N` and `df` come from the tag cache used by the preparer. The subsequent dot product equals cosine similarity **because vectors are already normalized**; Rust does not renormalize an arbitrary JSON input.

`version_limpia` avoids treating ordinary title words or commercial editions as proof of a live recording or remix. It then recomputes works (`obra`): base title, shared participant, same version class, and duration difference within three seconds. This is a metadata heuristic, not acoustic recording identification. The Rust engine consumes `obra` directly without re-deriving it.

## The Six Signals and Their Exact Weights

In `Motor::senales` and `puntuar_con`, the current configuration uses:

| Signal | Weight | Formula |
|---|---:|---|
| Acoustic | `0.22` | `exp(-sqrt(sum((za-zb)^2)/n))` across dimensions present in both tracks. |
| Last.fm track | `0.25` | Relation value from the seed to `pa + U+001F + nt` of the candidate. |
| Last.fm artist | `0.18` | `0.8` if they share a participant; otherwise the max of relations to the candidate's full name and primary artist. |
| Scene | `0.25` | Dot product of `tagv`. |
| Genre | `0.05` | `1` if equal, `0.5` if same family, `0` otherwise. |
| Era | `0.05` | `exp(-((seed_year - candidate_year)/8)^2)`. |

With `dinamico=true`, only present signals with positive weight vote:

```text
base(s, c) = sum(wj × signal_j) / sum(wj of available signals)
score = base - version - language - skips
```

A missing entry in a map **does not always mean an absent signal**. If the seed has a non-empty Last.fm map, a candidate absent from it gets `0`, with the weight kept in the denominator. If the entire map is empty, the signal is omitted. Sharing an artist yields `0.8` even without a map. An empty genre or missing/zero year omits its signal. Without common acoustic dimensions, acoustic is `None`.

The non-dynamic configuration, kept for experiments, sums weights without renormalizing and substitutes `0.4` for missing acoustics; other absences become zero. It is not the default recipe.

Active penalties are:

- **Version:** `0.15` if the candidate is not studio and its version type differs from the seed's. From a live track, studio is allowed without this penalty; from studio to live, it is penalized. It is not a hard ban.
- **Language:** `0.10` if both languages are known, distinct, and `idioma="castigo"`. It does not force the first ten tracks to share a language.
- **Skips:** `0.08` if `skips > plays && skips >= 2`. A new song with zero plays and zero skips is not penalized.

The final score can be negative; it is neither converted to a probability nor clamped to `[0, 1]`. Star ratings and play counts grant no bonus in this formula. Ratings do participate in **personal mixes**, covered in the next chapter.

### The Exact Role of BPM and Key

Vector `z` has nine dimensions: integrated LUFS, loudness range, onsets per second, low/mid/high band ratios, low-band variance, `tonalness`, and natural log of BPM. Each dimension is standardized using the population mean and standard deviation of available values; zero standard deviation is replaced by one. BPM comes from `bpm_hundredths / 100` before taking the logarithm.

`tonalness` measures tonal character; it is **not** musical key or the Camelot wheel. Musical key does not participate in v2. BPM is part of acoustic distance, with no separate harmonic-compatibility or double/half-tempo rule. DSP also serves loudness analysis, but measuring LUFS for Sound Check is not a recommendation engine. Ablations in the v3 proposal did not justify turning BPM or musical key into dominant affinity criteria.

## From Scores to Candidates

`puntajes_internos` scans the engine's catalog and removes the seed, any other track sharing normalized title and a participant, and the same work when `obra=true`. It sorts by descending score and, on ties, **descending ID**.

For collaborations, `escena_colaboracion` computes, for each candidate collaborator with data, its best match against the seed's participants, then takes the minimum of those best values. The filter uses the smaller of that collaboration scene and the track scene. With `colab_estricta=true`, a collaboration scene below `compat=0.06` is rejected unless there is a positive **track-level** Last.fm relation. An artist relation does not rescue that case. Collaborators without a vector cannot be evaluated, nor is incompatibility invented for them.

Next, `candidatas_con` enforces compatibility: a known scene below `0.06` is excluded unless there is a direct relation (`lf_cancion > 0` or `lf_artista > 0.05`). An unknown scene is not treated as zero and bypasses that filter—an important limitation.

Only one track per work is kept, and **all** participants are counted. Each foreign artist has a cap of `2`. The seed's own artist gets up to `5` candidates if the genre is known and in the same family and the scene is not incompatible; otherwise `1`. The seed itself does not consume those slots. Collection stops at `k=32` or when candidates run out.

One reproducible quirk: the code records the work before checking the artist cap. If a candidate exceeds the cap, a later copy of the same work will not enter either. This is a greedy pass, not a global combinatorial search.

## Listening Order Is Not Score Order

`lista_variante_con` builds the graph for the seed and its top candidates. `simular` starts at the seed, scans the pool in order, skips already-seen IDs and works, and initially forbids repeating any participant within the last `6` songs or any album within the last `10`.

`PyRandom` reproduces Python's PRNG. It seeds with `abs(seed_id) + variant × 1_000_003`, using the code's wrapping arithmetic. Initially it skips a viable candidate if `random() < 0.3`. If no track can be picked, it disables that random skip and relaxes both distances one step at a time down to `1`. Once relaxed, they are not reset after each pick. If still stuck, it ends with a shorter playlist.

Each chosen track appends its own candidates to the pool. There is no global rescoring against the whole playlist or per-transition acoustic optimization. `lista` uses variant zero; **Refresh** increments the variant. `tanda`, used by mixes, can receive a full graph. Missing albums count too: in Rust two `None` album values compare equal, which can trigger early relaxation.

## Complete, Hand-Checkable Example

All names below are fictional. To keep the math verifiable by hand we use **a single already-standardized acoustic dimension** (supported by the format) instead of nine. Formula, weights, and filters are the real ones. All works, artists, and albums are distinct; the seed has id `1`.

| ID | Song / artist | `z` | `tagv` | Genre / year | Language / version | Plays / skips |
|---|---|---:|---|---|---|---|
| 1 | Faro / Group A | `0` | rock:1 | rock / 2000 | es / studio | 5 / 0 |
| 2 | Puente / Group B | `0` | rock:1 | rock / 2000 | es / studio | 2 / 0 |
| 3 | Órbita / Group C | `ln(2)` | rock:0.8, alternativo:0.6 | metal / 2008 | en / studio | 2 / 0 |
| 4 | Ciudad / Group D | `1` | rock:1 | rock / 2000 | es / remix | 0 / 2 |
| 5 | Duna / Group E | `0` | pop:1 | rock / 2000 | es / studio | 0 / 0 |

`familias=[["rock","metal"]]`. Outgoing seed maps are `simart={b:0.4,c:0.2,d:0.1,e:0.05}` and `lf_can={b␟puente:0.6,c␟orbita:0.3}`, where `␟` stands for U+001F. Other tracks have empty maps; normalized artist names are `a` through `e`. Available weights for each pair sum to `1`.

| Candidate | Acoustic | LF track | LF artist | Scene | Genre | Era | Weighted base | Penalties | Total |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 2 | 1 | 0.6 | 0.4 | 1 | 1 | 1 | 0.792000 | 0 | **0.792000** |
| 3 | 0.5 | 0.3 | 0.2 | 0.8 | 0.5 | 0.367879 | 0.464394 | language:0.10 | **0.364394** |
| 4 | 0.367879 | 0 | 0.1 | 1 | 1 | 1 | 0.448933 | version:0.15 + skips:0.08 | **0.218933** |
| 5 | 1 | 0 | 0.05 | 0 | 1 | 1 | 0.329000 | 0 | **0.329000** |

For track 3:

```text
distance = sqrt((0 - ln(2))²) = ln(2)
acoustic = exp(-ln(2)) = 0.5
era      = exp(-((2000 - 2008)/8)²) = exp(-1)
base     = .22×.5 + .25×.3 + .18×.2 + .25×.8 + .05×.5 + .05×exp(-1)
total    = 0.464393972… - .10 = 0.364393972…
```

Raw score order is `2, 3, 5, 4`, but track 5 has scene `0` and no direct relation: `0.05` **does not exceed** `0.05`. It is dropped. Final candidates for the seed are `[2, 3, 4]`.

With variant `0`, `PyRandom(1)` first yields `0.134364…`, `0.847434…`, and `0.763775…`. The first value temporarily skips track 2; the second picks 3; on the next pass the third picks 2. Expansions have appended additional entries of 4 to the pool: `0.255069…` skips its first viable appearance, then `0.495435…` accepts the next one in the same pass. No distance relaxation was needed. The pool can contain repeated IDs, though `vistos` prevents playing any track twice. Expansions never admit track 5 because its scene remains incompatible with no direct link. Asking for 25 songs returns:

```text
[1, 3, 2, 4] = Faro → Órbita → Puente → Ciudad
```

Returning four songs is the right answer for this tiny library. It does not pad with Duna just to pretend it hit the requested size. Adding a duplicate copy of Faro with the same normalized title and participant causes the initial filter to exclude it—no file deletion required.

## How It Works in the Interface

A track's context menu opens **Start Genius**. The dialog offers `25/50/75/100`, Refresh, Play, and Save. `with_motor` loads the JSON on a background thread and keeps it in memory. `describe` maps IDs against the current library, dropping missing tracks and audiobooks. Availability requires a usable seed and more than one track in the initial result. It does not promise to backfill gaps removed by that filter.

Play sets an ordered queue and turns shuffle off. Save creates a **regular playlist** with a unique seed-based name: it preserves those songs in that order, not a live self-refreshing query. It syncs like any static playlist. Do not confuse that saved list with the native data enabling Genius on iPod firmware.

The **Similar to This** sidebar prioritizes the playing track and falls back to the current selection. It asks for a list of `40`, splitting out up to `5` from the same artist and up to `20` from others. "More from this artist" compares exact display text and may pad with other library tracks that did not come from the engine. Thus the full sidebar is neither a raw top-score list nor proof that every row passed every Genius filter. It recomputes in the background and discards stale generations.

Updating data after real additions batches changes for `45 s`, avoids overlapping runs, and works at low priority. It defers during sync, library tasks, DSP, or high load; the exporter cooperates with pause. On completion it invalidates engine and mix caches. The new file is published via atomic replace; that does not turn multiple independent files into one transaction.

## Evolution, Integration, and Proposals

Checking `git branch --merged master` includes `codex/genius-propio`, `gemini/genius-v3`, `gemini/genius-v3-paso-a`, `codex/genius-cupos-poda`, `codex/genius-afines`, and `codex/genius-dbus`. **A merged branch does not mean a feature enabled by default.**

| Stage | What changed | Verifiable state |
|---|---|---|
| v1 | Fixed weights: acoustic `.28`, LF track `.28`, LF artist `.21`, genre `.17`, era `.06`; missing-data substitutes and custom penalties. | Python prototype retained to reproduce comparisons. |
| v2 chosen | Tag-based scene, dynamic weights, language penalty across the whole list. | Second-round evaluations; replaced the strict first-ten language rule. |
| v2 final | Works, strict collaborations, asymmetric version penalties. | Evaluated on 38 new seeds and problem cases. |
| v2.1 | Verified full artist identity and per-track tags; Rust port and matching PRNG. | `704c1fb`; more than a version bump. |
| v3 proposal | Last.fm symmetry, two-hop links, hub correction, and MMR selection. | Prototype merged via `ee48ceb`, callable from code/examples; current GTK callers use the v2 engine. |
| Step A (`Paso A`) | Version cleanup, work recalculation, intra-artist scene inheritance, skip export. | Merged via `7e4c931`. |
| v2 final improved | Step A + collaborations + `.08` skip penalty + auto-update. | Adopted via `2ad9106`; default generated recipe. |
| Caps and partial affinity | Up to five same-artist tracks under conditions and per-device reserve; later strict certification for partial libraries. | Merged via `b28c7f4` and `1049a32`; details in chapter 7. |

`v3.rs::OpcionesV3` keeps weights `.20/.24/.16/.24/.06/.05/.05` for acoustic/track/artist/scene/two-hop/genre/era. Its defaults include reverse track link `.70`, reverse artist link `.85`, CSLS `alpha=.12, k=20`, and MMR seed `.72`, previous `.28`, diversity `.14`, window `6`. These are not the production weights from the earlier table. There is no GTK preference turning this prototype on globally.

The proposal uncovered untagged candidates being recommended too often, one-way Last.fm links, and version-classification bugs. It also uncovered an evaluation limit: a track's last-played timestamp does not reconstruct full listening sessions; using it as co-listening ground truth yielded weak conclusions.

On Step A data and the same 140 seeds, the adoption report records mean scene `0.510`, roughly `0.07` heavily skipped tracks per playlist versus `0.41` without penalty, and mix H2 retention `0.396`. These are simulations on an evaluation corpus, not universal satisfaction probabilities. Full v3 improved some hub and continuity indicators while losing on scene and overlap, which is why it stayed experimental.

## Evidence and Limits

Second- and third-round reports measured scene, language switches, versions, and diversity across comparison and new seeds. Part of those metrics reuses the engine's own tags, favoring a system that optimizes for them and never replacing independent listening. Overlap percentage with a historical iTunes playlist does not measure quality on its own either: the device's graph and clock may be unknown.

Tests in `crates/genius/src/lib.rs` cover same-artist caps, scene filtering, incompatible collaborations rescued only by a track relation, skip penalty, and determinism. `equivalencia_con_python` **returns without checking** if its reference-file environment variable is unset; a green suite without that file does not certify fresh parity. The initial log documented twelve identical references, PRNG included.

Evidence from December 3 records four fresh Classic playlists matching `24/25`, `24/25`, `23/25`, and `23/25` against the compared "v2 final" variant; the nano had lower overlap because it carried a subset. This confirms generation and saving on those devices under those conditions, without proving every menu, every mix, or behavior after subsequent pruning changes.

Known limits remain: missing or noisy Last.fm data; inferred languages; heuristic works; drift between prepared graph and current library; expansion drift; variety bounded by catalog size; and simulation that cannot certify every firmware. The [compatibility matrix](../compatibilidad.md) tracks those boundaries.

## Code References

- `crates/genius/src/lib.rs`: `Config`, `Motor::senales`, `puntuar_con`, `puntajes_internos`, `candidatas_con`, `simular`, `afines_reserva`.
- `crates/genius/src/azar.rs`: `PyRandom`; `crates/genius/src/v3.rs`: `OpcionesV3`, `preparar_v3`, `lista_v3`.
- `crates/ui_gtk/src/genius_dialog.rs`: `with_motor`, `describe`, `can_start`, `open_genius_dialog`; `genius_sidebar.rs`: `compute`, `show`.
- `crates/app_runtime/src/genius_updater.rs` and `crates/ui_gtk/src/genius_updater.rs`: scheduling and invalidation.
- `tools/genius/genius_motor_v1.py`, `genius_motor2.py::MotorV21`, `genius_datos.py`, `genius_exportar.py`, and `tools/genius/tests/test_cadena.py`.

Editorial traceability comes from `GENIUS.md`, `genius-evaluacion*.md`, `GENIUS-V3-PROPUESTA.md`, `GENIUS-NOTAS-PARA-V3.md`, the v2-final-improved adoption report, and `GENIUS-LISTAS-3dic.md`. These are internal evidence logs; readers need none of their personal data to reproduce the formulas above.
