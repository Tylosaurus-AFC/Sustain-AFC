# Playlists That Compute Themselves

A regular playlist stores members and positions. A smart playlist stores a question: "which songs match these conditions right now?" The difference looks small until a song gains a star, a day passes, or it gets played on an iPod. Then the question can return a different answer without anyone dragging a single row.

Sustain already had typed rules and an evaluator. Sustain300e added JSON exchange, checkboxes, frozen selections, media kinds, and translation into native iPod rules. The reference tree for this chapter is `ebbc307`. There is one central limitation: **the current internal model is flat**. Supporting native iPod rules does not imply arbitrary nested rule groups in the editor.

## From a Question to Concrete Types

`SmartPlaylist` holds an ID, name, folder, position, and a `SmartPlaylistRuleSet`. The rule set has a match kind (`All` or `Any`), a vector of rules, an optional limit, a `checked_only` filter, and optional frozen members. `All` means every rule must match; `Any` means at least one. An empty rule set selects no songs; the runtime rejects saving one through the normal flow.

| Family | Fields and operations |
|---|---|
| Text | Title, artist, album, album artist, composer, genre, filename, key, comment; contains, does not contain, is, is not, starts with, ends with |
| Number | Plays, skips, track, disc, year, duration in seconds, kbps, and BPM; `=`, `!=`, `>`, `>=`, `<`, `<=` |
| Rating | Numeric comparators over stars validated by `Rating` |
| Date | Date added, last played, and last skipped; before/after date, in/not in last N days, present/absent |
| Other | Checkbox, lyrics, file present/missing, and media-kind bitmask |

Text, numbers, and dates also distinguish missing from present values. An unknown duration is not zero seconds. A missing last-played timestamp must not quietly turn into "played yesterday". Text normalization comes from the search rules, not from how capitalization happens to look in the table.

`SmartPlaylistMatcher` reads the clock once per evaluation and prepares per-rule constants: normalized text, time windows, and calendar dates. That way every song is compared against the same "now" without repeating that work on every row.

## Limit, Ordering, and Updates

Conditions are evaluated first, including `checked_only`; the limit is applied afterward. `SmartPlaylistLimit` requires a positive count and a selection method: album, artist, genre, or title; highest/lowest rating; most/least recently played; most/least often played; most/least recently added; and random. The model expresses a **song** count limit, not a budget in minutes or gigabytes. The table may have its own display sort order; that should not be confused with the criterion deciding which tracks make the cut.

Live playlists query the current catalog. Library and statistics changes can alter their results; the evaluator also computes `selection_changes_at` for relative time-window expirations. Calendar dates use the clock's calendar, while day windows use 86,400-second intervals.

For `live: false`, the parser marks a selection to be frozen. On create or edit, `freeze_smart_playlist_selection` computes the IDs once and preserves their order. `None` means dynamic; `Some([])` means a frozen empty playlist. Querying a frozen playlist resolves the stored IDs and skips deleted tracks—it does not re-evaluate membership against current rules. Renaming it without editing rules preserves even a frozen empty selection.

## Reproducible Example with Fictional Data

We want up to two songs with four or more stars, played within the last 30 days, picking the least often played:

```json
{
  "nombre": "Play Again",
  "match": "all",
  "rules": [
    {"field": "Valoración", "op": "mayor o igual", "value": 4},
    {"field": "Última reproducción", "op": "menor que", "value": "30 días"}
  ],
  "limit": 2,
  "sort": "Menos reproducidas",
  "live": true
}
```

(The JSON dialect accepts Spanish field and operator names as shown above alongside English equivalents.)

The representation below is pseudocode faithful to the Rust types, omitting `Rating` and `NonZeroU32` constructors:

```text
SmartPlaylistRuleSet {
    checked_only: false,
    frozen_track_ids: None,
    match_kind: All,
    rules: [Rating(GreaterThanOrEqual, 4), DateInLast(LastPlayed, 30)],
    limit: Some(count = 2, selection = LeastOftenPlayed)
}
```

| ID | Song | Stars | Last played | Plays | Matches |
|---|---|---:|---|---:|---|
| 17 | Faro de papel | 4 | 2 days ago | 20 | Yes |
| 18 | Patio orbital | 5 | 10 days ago | 3 | Yes |
| 19 | Lluvia de cobre | 3 | 1 day ago | 1 | No |
| 20 | Mapa de espuma | 5 | 40 days ago | 2 | No |
| 21 | Tren de semillas | 4 | 5 days ago | 8 | Yes |

The result is **18, 21**. ID 17 matches, but falls outside the limit. If 18 accumulates more plays, the selection can change. With `live: false`, the IDs computed at save time would stay fixed.

In this JSON dialect, "less than 30 days" compares age and becomes `DateInLast`. "Less than yesterday" becomes `DateNotInLast(DateAdded, 1)` when the field is date added; it is not a general synonym for absolute date comparisons. Months and years in relative durations are approximations of 30 and 365 days. Explicit dates accept ISO `YYYY-MM-DD`.

## Nested Groups: What Gets Flattened and What Gets Rejected

`SmartPlaylistRule` has no `Group` variant. `rules_from_json` traverses JSON groups and flattens equivalent ones: `All(A, All(B, C))` becomes `All(A, B, C)`. A single-rule group can be merged even if its match kind differs. A multi-rule group whose match kind differs from its parent returns an error.

```mermaid
flowchart TD
    A[all] --> B[rating >= 4]
    A --> C[any]
    C --> D[genre is Rock]
    C --> E[genre is Jazz]
```

This question—"four stars and either Rock or Jazz"—**cannot be imported as that tree** in the described version. Flattening it to `all` would require two genres at once; flattening it to `any` would accept songs without four stars. Rejecting it prevents a silent semantic lie. Building a recursive tree across domain, storage, editor, and iPod writer is a future extension, not something you get by adding a brace in JSON.

The importer accepts either a single object or an array of playlists, validates rules and sort keys, and returns errors instead of guessing unknown fields. Export preserves rules and options; it does not export SQLite IDs of a frozen selection as a portable contract. Importing `live: false` into another library computes a fresh selection there on save. The GTK JSON dialog wires this exchange to runtime commands.

## iTunes XML: Exchanging Members

The XML plist carries IDs, metadata, and member lists. `library_exchange::itunes_xml` derives persistent IDs from the SQLite ID; star ratings are multiplied by 20. The window also resolves IDs for smart playlists and passes them as `ExchangePlaylist`.

That allows exporting a smart playlist's result as a regular list, but **does not guarantee a round-trip of its definition**. This module does not serialize `Smart Info` and `Smart Criteria` as an equivalent iTunes tree. The XML/M3U playlist reader resolves files and reports missing tracks. Historical iTunes-specific importers should not be mistaken for a universal editor of every Apple criterion.

## From Domain to Firmware: MHOD 50 and 51

The iPod can evaluate certain playlists on its own without the desktop app open. `device_sync::ipod_library::smart_rules` tries to translate each rule into native format fields and actions. If any rule has no equivalent, it returns `None` and falls back to sending the pre-evaluated members as a static list. Lyrics, missing-file flags, and some text fields should not be advertised as universal native criteria.

Translation scales duration to milliseconds and star ratings to 0–100. Because the native integer comparator does not directly expose every domain operator, `Rating >= 4` is encoded as `rating > 79`: field `0x19`, action `0x10`. Using `> 4` would not be equivalent. Absolute dates use the Mac epoch offset of 2,082,844,800 seconds; relative dates carry the sentinel `0x2dae2dae2dae2dae`, negative day counts, and 86,400-second units.

The writer in `itunesdb.rs` emits:

- **MHOD 50**, preferences: live updating, rule checking, limit, sort method, checkboxes, and reverse order. The record is 0x60 bytes; `checked_only` sits at +0x24 and reverse order at +0x25.
- **MHOD 51**, criteria: `SLst` header, rule count, and `all`/`any` match mode; the body is big-endian. Strings are UTF-16 big-endian, and numeric values carry their structured payload.

The outer MHOD header follows its own endianness conventions; you cannot dump the whole record as a native Rust struct. `SmartRules` and `SmartValue` separate logical values from binary serialization.

### Why Not Write Through libgpod

Historical testing showed that rewriting via `libgpod` truncated iTunes playlists with nested rules. The project adopted a rule not to use it for writing the database. It remains a reference for flat records, not a guarantee of preserving every Apple extension. The `libgpod_spl.hex` fixture lets us compare bytes produced by our own writer.

There are two separate limits: avoiding `libgpod` truncation and representing nested queries in our own model. Our writer eliminates the first risk for records it builds; the flat model still leaves the second unsolved. Nor do we promise to preserve every unknown record when rebuilding a foreign database.

## What Has Been Proven

Tests in `smart_json.rs` cover parsing, export, and rejection of incompatible groups. Evaluator tests use controlled clocks for limits, dates, missing values, and selection. SQLite has regression tests for frozen playlists and member migrations. `device_sync/src/tests/ipod.rs` checks translation of comparators, dates, checkboxes, and media kinds; `ipod/src/itunesdb/tests.rs` inspects the serialized records.

Comparing bytes proves structure and encoded semantics for covered cases. It does not prove that every firmware displays, sorts, or updates the playlist identically to the desktop evaluator. Historical validations of written databases and pending physical checks are distinct categories. No new iPod write was performed to draft this chapter.

## Code References

- `crates/domain/src/{smart_playlist,smart_playlist_evaluation,smart_playlist_evaluation_tests,smart_json}.rs`: model, clock, selection, and JSON dialect.
- `crates/app_runtime/src/smart_playlists.rs`: `freeze_smart_playlist_selection`, creation, and editing.
- `crates/library_store/src/sqlite/smart_playlists.rs`: persistence of rules and members.
- `crates/ui_gtk/src/{smart_json_dialog,smart_playlist_editor,library_exchange}.rs`: editor and exchange.
- `crates/app_runtime/src/library_exchange.rs`: `itunes_xml`, `import_playlists`.
- `crates/device_sync/src/ipod_library.rs`: `smart_rules` and fallback to static playlists.
- `crates/ipod/src/{model,itunesdb}.rs`: `SmartRules`, `SmartValue`, `smart_preferences`, `smart_rules`.
