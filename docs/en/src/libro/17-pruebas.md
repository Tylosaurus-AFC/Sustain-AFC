# What a Test Actually Proves

"All tests passed" can mean many different things: a function returned the expected value, GTK drew a virtual window, or an iPod played a synced copy. For a manager entrusted with music and listening history, blurring those categories is dangerous. Tests need a scope as clear as their assertions.

Sustain already had tests for domain logic, services, SQLite, analysis, widgets, and fuzzing. The Sustain300e evolution added regressions for migrations, media kinds, transitions, and devices, among others. This chapter uses tree `ebbc307`; historical results keep their dates and are not presented as runs against this revision.

## A Verifiable Inventory

A static count on December 8, 2026 found **2,731 test declarations** across all 28 workspace members. Every `.rs` file under `crates/` and `xtask/` (excluding `target`) was scanned for line attributes `#[test]`, `#[tokio::test]`, `#[gtk::test]`, and `#[rstest]`, with optional parameters. In this tree, the count consists of `#[test]` attributes. Twelve `#[ignore...]` attributes were also found.

This is a source census, **not 2,731 passing runs**. It excludes doctests and the two targets in the separate `fuzz/` workspace; compilation flags, runtime skips, and the harness determine what actually executes. A helper looping over every schema version is one declared test covering many cases, not 47 separate tests.

| Member | Declarations | Ignore attributes |
|---|---:|---:|
| analysis | 104 | 0 |
| analysis_bench | 73 | 0 |
| app | 41 | 0 |
| app_runtime | 651 | 1 |
| artwork | 12 | 0 |
| cd_import | 11 | 0 |
| chromecast | 9 | 0 |
| desktop | 18 | 2 |
| device_mtp | 7 | 3 |
| device_sync | 142 | 0 |
| domain | 316 | 0 |
| dsp | 66 | 0 |
| genius | 16 | 0 |
| hashab | 1 | 0 |
| i18n | 3 | 0 |
| ipod | 85 | 1 |
| ipod_games | 24 | 3 |
| library_store | 188 | 0 |
| metadata | 141 | 0 |
| metadata_remote | 91 | 0 |
| pioneer | 61 | 0 |
| playback | 22 | 1 |
| profiler | 4 | 0 |
| search | 18 | 0 |
| settings | 32 | 0 |
| smart_shuffle | 39 | 0 |
| ui_gtk | 548 | 1 |
| xtask | 8 | 0 |
| **Total** | **2,731** | **12** |

To reproduce the census with Python 3.11 or newer from the repository root:

```python
import pathlib, re, tomllib

root = pathlib.Path('.')
workspace = tomllib.loads((root / 'Cargo.toml').read_text())['workspace']
pattern = re.compile(
    r'^\s*#\[(?:test|tokio::test|gtk::test|rstest)(?:\([^\r\n]*\))?\]',
    re.M,
)
total = 0
for member in workspace['members']:
    count = sum(len(pattern.findall(p.read_text(encoding='utf-8')))
                for p in (root / member).rglob('*.rs')
                if 'target' not in p.parts)
    print(member, count)
    total += count
print('Declarations:', total)
```

The harness listing (`cargo test --workspace --locked -- --list`) answers a different question: which tests and doctests that build registers. Running it in the Debian environment with its system dependencies avoids counting a link failure on another platform as a missing test.

## A Pyramid with Explicit Boundaries

| Layer | What it proves | What stays outside |
|---|---|---|
| Domain | Rules, limits, queue, statistics, and validations on controlled inputs | Widgets, disk, and firmware |
| SQLite | Persistence, transactions, foreign keys, and migrations of seeded cases | Unrepresented real states and physical media faults |
| Integrated services | Contracts between runtime, store, temp files, and backends | Behavior of all external services |
| Synthetic audio | Measurable decoding and processing with simulated output | Listening, analog output, and every codec |
| GTK/Xvfb | Widget state, geometry, and events under virtual X11 | Real Wayland, touch, scaling, and visual perception |
| Simulated iPod DBs | Records, references, and recovery under injected errors | Firmware and real USB disconnect |
| Physical test | Behavior observed on a specific device and set of conditions | Untested models and scenarios |

So-called unit tests may open in-memory SQLite or build a GStreamer pipeline. The label matters less than stating dependencies and observations clearly. An integration test against a mock provider validates the protocol we believe it uses; it does not confirm the public service still replies the same way tomorrow.

## Synthetic Libraries and Simulated Databases

A fictional library lets us vary IDs, Unicode, non-UTF-8 paths, duplicate playlist entries, empty dates, and ratings without publishing anyone's collection. `test_store.rs`, in-memory backends, and injected clocks make situations reproducible that would be awkward with real music. Audio is generated with tones or test sources and written into temporary directories.

`migration_regression_tests.rs` creates a database per version using a prefix of the migration registry, inserts only fields available in that version, and checks state after upgrading. Current version is 46: empty creation plus origins 1…46 form the matrix range. Checks cover `user_version`, integrity, foreign keys, and idempotency when reopening or reapplying steps.

The matrix does not stop at "opens without crashing": it preserves representative rows, playlists, options, and statistics. Intentional transformations—BPM, dates, cache invalidation—have dedicated tests. An independent fixture of the Sustain 0.10.2 schema (version 26) ensures verification does not rely solely on generating the past from today's registry.

Fingerprints of published migrations and Rust steps catch retroactive edits. Regenerating a fingerprint after editing an old step would silence the alarm without fixing databases that already ran it. You add a new migration and test the upgrade.

Fictional example: seed id 17 with four stars, twenty plays, and two appearances in a playlist; upgrade; require the exact same values and positions; run again and require the same result. That proves preservation for that case. It does not prove an arbitrarily corrupted database will heal itself.

## GTK: Wait for a Condition, Not a Hunch

GTK must be initialized once and used from its own thread. `test_support::with_gtk` maintains a dedicated thread and dispatches work over a channel; widget cases run there while non-GTK tests keep parallelism. If GTK fails to initialize, some helpers skip widget assertions. Running headless and seeing green can therefore be weak evidence.

Xvfb is used with an explicit X11 backend and Cairo renderer:

```bash
GDK_BACKEND=x11 GDK_DISABLE=gl GSK_RENDERER=cairo \
  xvfb-run -a cargo test --workspace --locked --no-fail-fast
```

Draining a GLib main loop does not guarantee a frame occurred. A resize test used to sleep 200 ms and could still observe incomplete geometry. `wait_until` sets a ten-second deadlock ceiling; `wait_for_layout` requires valid, identical geometry across three distinct frames. It does not wait ten seconds once the condition is met.

The historical report for that fix recorded **0/20 failing suites before and 0/20 after**, under load with independent Xvfb instances; each final suite had 496 passed and one ignored in that revision. Because the original flake did not reproduce, no statistical reduction was claimed. Two rustdoc errors also appeared when packaging collided on shared artifacts; rerunning without that collision separated them from GTK assertions. This book preserves that distinction.

## A Race Rust Alone Could Not Prevent

On November 29, a synthetic playback campaign under load finished with **28 passing suites and two abnormal exits out of 30**. One log showed duplicate registration of `GstIirEqualizerBand`; another reported a native crash without enough backtrace to assign a single cause with certainty. No assertion failed cleanly—the process died.

Concurrent creation of `equalizer-nbands` could race inside the GStreamer plugin's type registration. The fix serializes only that construction. `concurrent_services_construct_all_equalizer_bands` launches eight threads behind a barrier with their own GLib contexts, creates backends, and checks bands and frequencies.

The follow-up log records **30/30 passing suites**, 19 passing tests per suite in that revision—570 passing runs total. That supports the fix under those conditions; it does not mathematically prove no native crash can ever occur. The current tree has more tests, and the historical number should not replace this edition's census.

## Device Regressions Without Writing a Real Unit

`DisconnectingIpod` injects `BrokenPipe` into transports over temporary directories and leaves partial files behind. Cases cover audio copying and catalog publishing for Classic, nano, and shuffle, plus cover art and Genius where applicable. Checks verify recovery, owned temporary files, and untouched foreign files. Game regressions guard paths and authorization files.

These simulations reproduce errors in concrete operations; they do not faithfully emulate an electrical USB pull, controller caches, or every firmware quirk. A structurally valid database can still fail to appear properly in a device's menu. Physical validation keeps its own log and is never closed just because simulation passed.

## Formatting, Lints, Docs, and Fuzzing

`cargo fmt --all -- --check` checks formatting; Clippy looks for bugs and suspicious patterns; neither plays music. The documented gate includes:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
GDK_BACKEND=x11 GDK_DISABLE=gl GSK_RENDERER=cairo \
  xvfb-run -a cargo test --workspace --locked --no-fail-fast
RUSTDOCFLAGS="-D warnings" \
  cargo doc --workspace --locked --no-deps --document-private-items
```

Gettext catalogs have extraction/translation checks; interface changes must pass them. Code formatting and book generation are separate verifications. A pre-existing Clippy issue is recorded rather than disguised as "clean" just because only Markdown was edited.

`fuzz/` is a separate workspace with two targets: `managed_path_plan` feeds hostile inputs to the path planner, and `sqlite_track_roundtrip` checks metadata/path round-trips. They build and run under nightly with `cargo-fuzz`, outside `cargo test --workspace`.

```bash
cargo +nightly fuzz run managed_path_plan -- \
  -max_total_time=1800 -timeout=5 -max_len=65536
cargo +nightly fuzz run sqlite_track_roundtrip -- \
  -max_total_time=1800 -timeout=5 -max_len=131072
```

These are examples of bounded campaigns, not runs executed for this book. Any finding must be reproduced and minimized before becoming a deterministic regression test. No finite campaign proves the absence of bugs across all possible inputs.

## Verification Status of This Edition

<!-- verificacion-edicion -->

No user music, user databases, or physical devices were accessed to write these chapters. Historical figures for the two incidents come from internal GTK-load and intermittent-playback reports; results and conditions were extracted without copying private paths. Physical resource measurements are detailed in [performance](16-rendimiento.md). A per-minute observation is not considered proof against brief audio dropouts between samples.

## Code References

- `crates/domain/src/*_tests.rs` and test modules: rules and states.
- `crates/app_runtime/src/{test_store,test_artwork,test_waveforms}.rs`: test services and fixtures.
- `crates/library_store/src/{migrations,migration_regression_tests}.rs` and `crates/library_store/tests/fixtures/`: upgrades and independent references.
- `crates/ui_gtk/src/{test_support,track_table}.rs`: `with_gtk`, `wait_until`, `wait_for_layout`.
- `crates/playback/src/{lib,transitions,visualizer}.rs`: synthetic audio and concurrency.
- `crates/device_sync/src/tests/{ipod,ipod_disconnections}.rs`: serialization, games, and transport errors.
- `fuzz/fuzz_targets/{managed_path_plan,sqlite_track_roundtrip}.rs`: adversarial inputs outside the normal suite.
