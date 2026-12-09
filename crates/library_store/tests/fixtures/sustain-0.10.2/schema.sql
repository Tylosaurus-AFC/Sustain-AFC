-- Sustain v0.10.2, b07f9cca5625700a111db707b492f3b31363b5cb. Esquema vac?o; v?ase docs/MIGRACIONES.md.
BEGIN TRANSACTION;
CREATE TABLE checked_library_root (
    id           INTEGER PRIMARY KEY CHECK (id = 1),
    library_root BLOB NOT NULL
);
CREATE TABLE playlist_entries (
    playlist_id INTEGER NOT NULL,
    track_id INTEGER NOT NULL,
    position INTEGER NOT NULL,
    PRIMARY KEY (playlist_id, position),
    FOREIGN KEY (playlist_id) REFERENCES playlists(id) ON DELETE CASCADE,
    FOREIGN KEY (track_id) REFERENCES tracks(id) ON DELETE CASCADE
);
CREATE TABLE playlist_folders (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    parent_folder_id INTEGER,
    position INTEGER NOT NULL DEFAULT 0,
    FOREIGN KEY (parent_folder_id) REFERENCES playlist_folders(id) ON DELETE CASCADE
);
CREATE TABLE playlists (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    parent_folder_id INTEGER,
    position INTEGER NOT NULL DEFAULT 0,
    FOREIGN KEY (parent_folder_id) REFERENCES playlist_folders(id) ON DELETE CASCADE
);
CREATE TABLE smart_playlist_rules (
    smart_playlist_id INTEGER NOT NULL,
    position INTEGER NOT NULL,
    kind TEXT NOT NULL,
    field TEXT,
    text_operator TEXT,
    text_value TEXT,
    number_operator TEXT,
    number_value INTEGER,
    rating_stars INTEGER,
    days_value INTEGER,
    bool_value INTEGER, calendar_date TEXT,
    PRIMARY KEY (smart_playlist_id, position),
    FOREIGN KEY (smart_playlist_id) REFERENCES smart_playlists(id) ON DELETE CASCADE
);
CREATE TABLE smart_playlists (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    parent_folder_id INTEGER,
    position INTEGER NOT NULL DEFAULT 0,
    match_kind TEXT NOT NULL,
    limit_count INTEGER,
    limit_selection TEXT,
    FOREIGN KEY (parent_folder_id) REFERENCES playlist_folders(id) ON DELETE CASCADE
);
CREATE TABLE smart_shuffle_index (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    index_blob BLOB NOT NULL,
    schema_version INTEGER NOT NULL
);
CREATE TABLE source_fingerprint_cache (
    track_id       INTEGER PRIMARY KEY,
    device         INTEGER NOT NULL,
    inode          INTEGER NOT NULL,
    size_bytes     INTEGER NOT NULL,
    modified_at_ns INTEGER NOT NULL,
    changed_at_ns  INTEGER NOT NULL,
    sha256         TEXT NOT NULL,
    FOREIGN KEY (track_id) REFERENCES tracks(id) ON DELETE CASCADE
);
CREATE TABLE sync_device_artists (
    device_id TEXT NOT NULL,
    artist    TEXT NOT NULL,
    position  INTEGER NOT NULL,
    PRIMARY KEY (device_id, artist),
    FOREIGN KEY (device_id) REFERENCES sync_devices(id) ON DELETE CASCADE
);
CREATE TABLE sync_device_playlists (
    device_id TEXT NOT NULL,
    item_kind INTEGER NOT NULL,
    item_id   INTEGER NOT NULL,
    position  INTEGER NOT NULL,
    PRIMARY KEY (device_id, item_kind, item_id),
    FOREIGN KEY (device_id) REFERENCES sync_devices(id) ON DELETE CASCADE
);
CREATE TABLE sync_devices (
    id                   TEXT PRIMARY KEY,
    label                TEXT NOT NULL,
    kind                 INTEGER NOT NULL,
    layout               INTEGER NOT NULL,
    sub_path             TEXT NOT NULL,
    files_per_folder_cap INTEGER NOT NULL,
    volume_id            TEXT
);
CREATE TABLE sync_manifest (
    device_id      TEXT NOT NULL,
    track_id       INTEGER NOT NULL,
    on_device_path TEXT NOT NULL,
    fingerprint    TEXT NOT NULL, anlz_path TEXT, anlz_digest TEXT
    CHECK ((anlz_digest IS NULL) = (anlz_path IS NULL)),
    PRIMARY KEY (device_id, on_device_path),
    FOREIGN KEY (device_id) REFERENCES sync_devices(id) ON DELETE CASCADE
);
CREATE TABLE sync_pioneer_artwork (
    device_id      TEXT NOT NULL,
    on_device_path TEXT NOT NULL,
    PRIMARY KEY (device_id, on_device_path),
    FOREIGN KEY (device_id) REFERENCES sync_devices(id) ON DELETE CASCADE
);
CREATE TABLE sync_pioneer_databases (
    device_id  TEXT NOT NULL,
    size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0),
    sha256     TEXT NOT NULL,
    PRIMARY KEY (device_id, size_bytes, sha256),
    FOREIGN KEY (device_id) REFERENCES sync_devices(id) ON DELETE CASCADE
);
CREATE TABLE sync_playlist_files (
    device_id      TEXT NOT NULL,
    on_device_path TEXT NOT NULL,
    PRIMARY KEY (device_id, on_device_path),
    FOREIGN KEY (device_id) REFERENCES sync_devices(id) ON DELETE CASCADE
);
CREATE TABLE "tag_mirror_outbox" (
    track_id                   INTEGER PRIMARY KEY
                                 REFERENCES tracks(id) ON DELETE CASCADE,
    fields                     INTEGER NOT NULL DEFAULT 0,
    artwork_action             INTEGER NOT NULL DEFAULT 0,
    artwork_digest             TEXT,
    artwork_size_bytes         INTEGER,
    generation                 INTEGER NOT NULL,
    attempt_count              INTEGER NOT NULL DEFAULT 0,
    next_attempt_at_unix       INTEGER NOT NULL DEFAULT 0,
    last_error                 TEXT,
    CHECK (fields BETWEEN 0 AND 8388607),
    CHECK (artwork_action IN (0, 1, 2)),
    CHECK (fields <> 0 OR artwork_action <> 0),
    CHECK (generation > 0),
    CHECK (attempt_count >= 0),
    CHECK (next_attempt_at_unix >= 0),
    CHECK (
        (artwork_action = 2 AND artwork_digest IS NOT NULL
                            AND artwork_size_bytes BETWEEN 1 AND 16777216)
        OR
        (artwork_action <> 2 AND artwork_digest IS NULL AND artwork_size_bytes IS NULL)
    )
);
CREATE TABLE track_acoustics (
    track_id             INTEGER PRIMARY KEY
                           REFERENCES tracks(id) ON DELETE CASCADE,
    integrated_lufs      REAL NOT NULL,
    short_term_lufs_max  REAL NOT NULL,
    loudness_range_lu    REAL NOT NULL,
    onset_rate_hz        REAL NOT NULL,
    low_band_ratio       REAL NOT NULL,
    mid_band_ratio       REAL NOT NULL,
    high_band_ratio      REAL NOT NULL,
    low_band_variation   REAL NOT NULL,
    tonalness            REAL NOT NULL
);
CREATE TABLE track_analysis (
    track_id                  INTEGER PRIMARY KEY
                                REFERENCES tracks(id) ON DELETE CASCADE,
    bpm_attempted_at_unix     INTEGER,
    key_attempted_at_unix     INTEGER,
    audio_attempted_at_unix   INTEGER,
    audio_attempt_token INTEGER, bpm_analyzer_version INTEGER, key_analyzer_version INTEGER, audio_analyzer_version INTEGER);
CREATE TABLE track_beat_grid (
    track_id           INTEGER PRIMARY KEY
                         REFERENCES tracks(id) ON DELETE CASCADE,
    tempo_hundredths   INTEGER NOT NULL CHECK (tempo_hundredths BETWEEN 1 AND 65500),
    first_beat_micros  INTEGER NOT NULL CHECK (first_beat_micros >= 0),
    first_beat_number  INTEGER NOT NULL CHECK (first_beat_number BETWEEN 1 AND 4)
);
CREATE TABLE track_column_layout_default (
    column_id TEXT PRIMARY KEY,
    position  INTEGER NOT NULL,
    visible   INTEGER NOT NULL,
    width_px  INTEGER NOT NULL
);
CREATE TABLE track_column_layout_playlist_override (
    playlist_id INTEGER NOT NULL,
    column_id   TEXT    NOT NULL,
    position    INTEGER NOT NULL,
    visible     INTEGER NOT NULL,
    width_px    INTEGER NOT NULL,
    PRIMARY KEY (playlist_id, column_id),
    FOREIGN KEY (playlist_id) REFERENCES playlists(id) ON DELETE CASCADE
);
CREATE TABLE track_column_layout_smart_playlist_override (
    smart_playlist_id INTEGER NOT NULL,
    column_id         TEXT    NOT NULL,
    position          INTEGER NOT NULL,
    visible           INTEGER NOT NULL,
    width_px          INTEGER NOT NULL,
    PRIMARY KEY (smart_playlist_id, column_id),
    FOREIGN KEY (smart_playlist_id) REFERENCES smart_playlists(id) ON DELETE CASCADE
);
CREATE TABLE track_column_sort_default (
    id        INTEGER PRIMARY KEY CHECK (id = 0),
    column_id TEXT    NOT NULL,
    ascending INTEGER NOT NULL
);
CREATE TABLE track_column_sort_playlist_override (
    playlist_id INTEGER PRIMARY KEY REFERENCES playlists(id) ON DELETE CASCADE,
    column_id   TEXT    NOT NULL,
    ascending   INTEGER NOT NULL
);
CREATE TABLE track_column_sort_smart_playlist_override (
    smart_playlist_id INTEGER PRIMARY KEY REFERENCES smart_playlists(id) ON DELETE CASCADE,
    column_id         TEXT    NOT NULL,
    ascending         INTEGER NOT NULL
);
CREATE TABLE track_online_status (
    track_id                    INTEGER PRIMARY KEY
                                  REFERENCES tracks(id) ON DELETE CASCADE,
    artwork_attempted_at_unix   INTEGER,
    tags_attempted_at_unix      INTEGER,
    lyrics_attempted_at_unix    INTEGER,
    artwork_provider_version INTEGER, tags_provider_version INTEGER, lyrics_provider_version INTEGER);
CREATE TABLE track_synced_lyrics (
    track_id INTEGER PRIMARY KEY
                  REFERENCES tracks(id) ON DELETE CASCADE,
    lines_json TEXT NOT NULL,
    source     TEXT NOT NULL
);
CREATE TABLE tracks (
    id INTEGER PRIMARY KEY,
    -- Stored as the raw bytes of the Unix `OsStr`, not TEXT. Linux
    -- filenames are arbitrary byte sequences and need not be UTF-8;
    -- coercing them through `to_string_lossy` would replace invalid
    -- bytes with U+FFFD, making the file unreachable after restart and
    -- letting two distinct byte paths collapse onto one UNIQUE row. The
    -- store-layer codec round-trips this BLOB to a `PathBuf` exactly.
    relative_path BLOB NOT NULL UNIQUE,
    title TEXT,
    artist TEXT,
    album TEXT,
    album_artist TEXT,
    composer TEXT,
    genre TEXT,
    track_number INTEGER,
    disc_number INTEGER,
    year INTEGER,
    duration_seconds INTEGER,
    bitrate_kbps INTEGER,
    rating INTEGER NOT NULL DEFAULT 0,
    play_count INTEGER NOT NULL DEFAULT 0,
    skip_count INTEGER NOT NULL DEFAULT 0,
    last_played_at_unix INTEGER,
    last_skipped_at_unix INTEGER,
    date_added_at_unix INTEGER,
    is_missing INTEGER NOT NULL DEFAULT 0,
    grouping TEXT,
    track_total INTEGER,
    disc_total INTEGER,
    compilation INTEGER,
    musical_key TEXT,
    comments TEXT,
    sample_rate_hz INTEGER,
    channels INTEGER,
    lyrics TEXT,
    -- No content_hash column: a stored SHA-256 went stale on every
    -- in-place tag/rating/artwork/enrichment write and was never set for
    -- scan-imported tracks, so dedup could not trust it. Import hashes
    -- bytes on disk transiently instead and persists nothing (#72).
    file_size_bytes INTEGER,
    -- Scan-time "does the file carry an embedded picture?" bit.
    -- NULL means the scanner has not observed this file yet (a row
    -- imported from an external source before any scan); 0/1 reflect
    -- the most recent scan. The online artwork scheduler reads this
    -- column directly in its candidate query and never re-probes the
    -- file at attempt time.
    has_embedded_artwork INTEGER,
    -- "Sort as" names (issue #13). Captured from file tags at import or
    -- generated by Sustain for leading articles, used for ordering, and
    -- preserved by full metadata mirrors where the active backend can
    -- round-trip the standard tag key. NULL when no alternate sort value is
    -- needed.
    title_sort TEXT,
    artist_sort TEXT,
    album_sort TEXT,
    album_artist_sort TEXT,
    composer_sort TEXT,
    -- File mtime in Unix seconds, captured at the most recent scan.
    -- Paired with file_size_bytes as a change-detection fingerprint:
    -- when both still match on a rescan the scanner skips re-parsing the
    -- file's tags (#71). NULL until a scan has fingerprinted the file,
    -- which forces a parse on the next scan and self-heals.
    file_modified_at_unix INTEGER
, bpm_hundredths INTEGER, bit_depth INTEGER CHECK (bit_depth BETWEEN 1 AND 255), bpm_set_by_user INTEGER NOT NULL DEFAULT 0
    CHECK (bpm_set_by_user IN (0, 1)), key_origin INTEGER NOT NULL DEFAULT 0
    CHECK (key_origin IN (0, 1, 2)));
CREATE INDEX playlist_entries_by_track ON playlist_entries (track_id);
COMMIT;
PRAGMA user_version=26;
