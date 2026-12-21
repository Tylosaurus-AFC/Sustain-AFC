// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: matriz de actualizaciones sin datos ni dispositivos reales.

use super::*;
use rusqlite::types::Value;
use sha2::{Digest, Sha256};

fn seed(connection: &Connection, version: u32) {
    connection.execute_batch(
        "INSERT INTO tracks(id,relative_path,title,artist,album,rating,play_count,skip_count,last_played_at_unix,lyrics)
         VALUES(1,X'ff612e666c6163','Canción ñ','Artista','Álbum',4,42,3,1700000000,'Letra');
         INSERT INTO tracks(id,relative_path,title) VALUES(2,X'622e6d3462','Capítulo'),(3,X'632e6d7034','Episodio');
         INSERT INTO playlist_folders(id,name) VALUES(1,'Carpeta');
         INSERT INTO playlists(id,name,parent_folder_id) VALUES(1,'Lista',1);
         INSERT INTO playlist_entries VALUES(1,2,0),(1,1,1),(1,2,2);
         INSERT INTO smart_playlists(id,name,parent_folder_id,match_kind,limit_count) VALUES(1,'Inteligente',1,'all',25);
         INSERT INTO smart_playlist_rules(smart_playlist_id,position,kind,rating_stars) VALUES(1,0,'RatingAtLeast',4);
         INSERT INTO sync_devices(id,label,kind,layout,sub_path,files_per_folder_cap) VALUES('test','Dispositivo',0,0,'Music',100);
         INSERT INTO sync_manifest(device_id,track_id,on_device_path,fingerprint) VALUES('test',1,'Music/test.flac','synthetic');
         INSERT INTO sync_device_playlists VALUES('test',0,1,0),('test',1,1,1);
         INSERT INTO track_column_layout_default VALUES('title',0,1,240);"
    ).expect("biblioteca sintética");
    let additions = [
        (
            4,
            "INSERT INTO sync_device_artists VALUES('test','Artista',0);",
        ),
        (28, "INSERT INTO track_equalizer VALUES(1,'Rock');"),
        (
            29,
            "UPDATE tracks SET checked=0 WHERE id=1; UPDATE sync_devices SET checked_only=1; UPDATE smart_playlists SET checked_only=1;",
        ),
        (
            30,
            "INSERT INTO podcast_subscriptions(id,feed_url,title,auto_download,delete_after_days) VALUES(1,'https://example.org/feed','Programa',5,7); INSERT INTO podcast_episodes(id,subscription_id,guid,title,media_url,published,position_seconds,listened,downloaded_path,feed_order) VALUES(1,1,'ep','Episodio','https://example.org/ep.mp3','2026-01-01',42,1,'/tmp/synthetic.mp3',0); INSERT INTO podcast_device_policy VALUES('test',3);",
        ),
        (
            31,
            "UPDATE podcast_subscriptions SET author='Autor',description='Descripción';",
        ),
        (
            32,
            "UPDATE podcast_subscriptions SET oldest_first=1; UPDATE podcast_episodes SET description='Resumen';",
        ),
        (
            33,
            "UPDATE podcast_subscriptions SET keep_limit=5; UPDATE podcast_episodes SET checked=0,explicit=1;",
        ),
        (
            34,
            "INSERT INTO song_options(track_id,start_ms,stop_ms,remember_position,skip_shuffle,gapless_album,volume_percent,bookmark_ms) VALUES(2,1000,90000,1,1,1,-20,42000); INSERT INTO song_options(track_id) VALUES(3);",
        ),
        (35, "INSERT INTO album_ratings VALUES('Artista','Álbum',5);"),
        (36, "UPDATE song_options SET audiobook=1 WHERE track_id=2;"),
        (
            37,
            "UPDATE song_options SET media_type='tv_show',tv_show='Serie',season_number=2,episode_number=3 WHERE track_id=3;",
        ),
        (
            38,
            "INSERT INTO play_events(track_id,played_at_unix,source,play_count) VALUES(1,1700000000,'ipod',2);",
        ),
        (
            40,
            "UPDATE sync_manifest SET source_size_bytes=123456,source_modified_at_ns=1700000000123456789,options_hash='synthetic-options';",
        ),
        (
            41,
            if version == 41 {
                "UPDATE smart_playlists SET frozen_track_ids='[2,1]' WHERE id=1;"
            } else {
                "UPDATE smart_playlists SET live_updating=0 WHERE id=1; INSERT INTO smart_playlist_frozen_tracks VALUES(1,2,0),(1,1,1);"
            },
        ),
        (
            43,
            "UPDATE podcast_episodes SET artwork_url='https://example.org/ep.jpg' WHERE id=1;",
        ),
        (44, "UPDATE tracks SET content_advisory=1 WHERE id=1;"),
    ];
    for (introduced, sql) in additions {
        if version >= introduced {
            connection.execute_batch(sql).expect("datos de la versión");
        }
    }
}

// Conserva los nombres de columnas de origen: las columnas nuevas se verifican
// por separado en las pruebas específicas de cada migración.
fn snapshot(connection: &Connection) -> Vec<(String, Vec<Vec<Value>>)> {
    let tables: Vec<String> = connection.prepare(
        "SELECT name FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name"
    ).expect("operación sobre la base sintética").query_map([], |r| r.get(0)).expect("operación sobre la base sintética").collect::<rusqlite::Result<_>>().expect("operación sobre la base sintética");
    tables
        .into_iter()
        .filter_map(|table| {
            let statement = connection
                .prepare(&format!("SELECT * FROM \"{table}\" ORDER BY rowid"))
                .expect("operación sobre la base sintética");
            let columns = statement
                .column_names()
                .filter(|c| *c != "bpm" && *c != "date_unix" && *c != "frozen_track_ids")
                .map(|c| format!("\"{c}\""))
                .collect::<Vec<_>>()
                .join(",");
            let mut statement = connection
                .prepare(&format!("SELECT {columns} FROM \"{table}\" ORDER BY rowid"))
                .expect("operación sobre la base sintética");
            let count = statement.column_count();
            let rows: Vec<Vec<Value>> = statement
                .query_map([], |r| (0..count).map(|i| r.get(i)).collect())
                .expect("operación sobre la base sintética")
                .collect::<rusqlite::Result<_>>()
                .expect("operación sobre la base sintética");
            // Las tablas vacías pueden cambiar de forma o desaparecer (caché de ondas).
            (!rows.is_empty()).then(|| {
                (
                    format!("SELECT {columns} FROM \"{table}\" ORDER BY rowid"),
                    rows,
                )
            })
        })
        .collect()
}

fn verify_upgrade(connection: &Connection) {
    let before = snapshot(connection);
    apply_pending(connection).expect("actualizar biblioteca");
    assert_eq!(
        user_version(connection).expect("operación sobre la base sintética"),
        CURRENT_SCHEMA_VERSION
    );
    for (sql, expected) in before {
        let mut statement = connection
            .prepare(&sql)
            .expect("operación sobre la base sintética");
        let count = statement.column_count();
        let actual: Vec<Vec<Value>> = statement
            .query_map([], |r| (0..count).map(|i| r.get(i)).collect())
            .expect("operación sobre la base sintética")
            .collect::<rusqlite::Result<_>>()
            .expect("operación sobre la base sintética");
        assert_eq!(actual, expected, "{sql}");
    }
    assert_eq!(
        connection
            .query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
            .expect("operación sobre la base sintética"),
        "ok"
    );
    assert!(
        !connection
            .prepare("PRAGMA foreign_key_check")
            .expect("operación sobre la base sintética")
            .exists([])
            .expect("operación sobre la base sintética")
    );
    let upgraded = snapshot(connection);
    let schema: String = connection
        .query_row(
            "SELECT group_concat(sql, char(10)) FROM (SELECT sql FROM sqlite_schema ORDER BY name)",
            [],
            |r| r.get(0),
        )
        .expect("operación sobre la base sintética");
    apply_pending(connection).expect("segunda apertura");
    assert_eq!(
        user_version(connection).expect("operación sobre la base sintética"),
        CURRENT_SCHEMA_VERSION
    );
    assert_eq!(snapshot(connection), upgraded);
    assert_eq!(connection.query_row("SELECT group_concat(sql, char(10)) FROM (SELECT sql FROM sqlite_schema ORDER BY name)", [], |r| r.get::<_, String>(0)).expect("operación sobre la base sintética"), schema);
}

#[test]
fn every_schema_version_preserves_representative_library_and_is_idempotent() {
    for version in 1..=CURRENT_SCHEMA_VERSION {
        let connection = Connection::open_in_memory().expect("operación sobre la base sintética");
        connection
            .execute_batch("PRAGMA foreign_keys=ON")
            .expect("operación sobre la base sintética");
        apply_pending_from_registry(&connection, &MIGRATIONS[..version as usize])
            .expect("operación sobre la base sintética");
        seed(&connection, version);
        verify_upgrade(&connection);
        if version >= 41 {
            let ids: Vec<i64> = connection.prepare(
                "SELECT track_id FROM smart_playlist_frozen_tracks WHERE smart_playlist_id=1 ORDER BY position"
            ).expect("miembros convertidos").query_map([], |row| row.get(0))
                .expect("leer miembros").collect::<rusqlite::Result<_>>().expect("ids");
            assert_eq!(ids, vec![2, 1]);
            assert!(
                !connection
                    .query_row(
                        "SELECT live_updating FROM smart_playlists WHERE id=1",
                        [],
                        |row| row.get::<_, bool>(0)
                    )
                    .expect("opcion")
            );
        }
    }
    let empty = Connection::open_in_memory().expect("operación sobre la base sintética");
    empty
        .execute_batch("PRAGMA foreign_keys=ON")
        .expect("operación sobre la base sintética");
    verify_upgrade(&empty);
}

#[test]
fn original_sustain_0_10_2_upgrades_without_losing_data() {
    let connection = Connection::open_in_memory().expect("operación sobre la base sintética");
    connection
        .execute_batch("PRAGMA foreign_keys=ON")
        .expect("operación sobre la base sintética");
    connection
        .execute_batch(include_str!("../tests/fixtures/sustain-0.10.2/schema.sql"))
        .expect("operación sobre la base sintética");
    assert_eq!(
        user_version(&connection).expect("operación sobre la base sintética"),
        26
    );
    seed(&connection, 26);
    verify_upgrade(&connection);
}

// Complementa shipped_migrations_are_never_edited, que ya fija SQL y registro.
#[test]
fn published_rust_migrations_have_not_been_edited() {
    let expected = include_str!("../tests/fixtures/published-rust-migrations.sha256");
    let source = include_str!("migrations.rs").replace("\r\n", "\n");
    let names = [
        "normalize_musical_keys",
        "repair_withdrawn_key_origin_draft",
        "fill_missing_generated_sort_fields",
    ];
    assert_eq!(
        expected.lines().count(),
        names.len(),
        "huellas Rust incompletas"
    );
    for (name, expected) in names.into_iter().zip(expected.lines()) {
        let start = source
            .find(&format!("fn {name}("))
            .expect("operación sobre la base sintética");
        let end = source[start + 1..]
            .find("\nfn ")
            .expect("operación sobre la base sintética")
            + start
            + 1;
        let text = source[start..end].trim_end();
        let actual = Sha256::digest(text.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        assert_eq!(
            actual, expected,
            "migracion Rust publicada {name} modificada"
        );
    }
}

// Sustain300e: la unica migracion nueva convierte el esquema publicado v41.
#[test]
fn v41_selection_becomes_one_ordered_format_with_foreign_keys() {
    let connection = Connection::open_in_memory().expect("base sintetica");
    connection
        .execute_batch("PRAGMA foreign_keys=ON")
        .expect("claves foraneas");
    apply_pending_from_registry(&connection, &MIGRATIONS[..41]).expect("esquema anterior");
    seed(&connection, 41);
    connection.execute_batch(
        "INSERT INTO smart_playlists(id,name,match_kind,frozen_track_ids) VALUES(2,'Live','all',NULL),(3,'Empty','all','[]'),(4,'Ordered','all','[3,999,3,2]');"
    ).expect("listas sinteticas");
    apply_pending(&connection).expect("actualizar a esquema unificado");
    for (id, live, expected) in [
        (1, false, vec![2, 1]),
        (2, true, vec![]),
        (3, false, vec![]),
        (4, false, vec![3, 2]),
    ] {
        let actual_live: bool = connection
            .query_row(
                "SELECT live_updating FROM smart_playlists WHERE id=?1",
                [id],
                |row| row.get(0),
            )
            .expect("opcion");
        assert_eq!(actual_live, live);
        let actual: Vec<i64> = connection.prepare("SELECT track_id FROM smart_playlist_frozen_tracks WHERE smart_playlist_id=?1 ORDER BY position")
            .expect("consulta").query_map([id], |row| row.get(0)).expect("miembros")
            .collect::<rusqlite::Result<_>>().expect("ids");
        assert_eq!(actual, expected);
    }
    let old_column: i64 = connection.query_row("SELECT count(*) FROM pragma_table_info('smart_playlists') WHERE name='frozen_track_ids'", [], |row| row.get(0)).expect("columnas");
    assert_eq!(old_column, 0);
    connection
        .execute("DELETE FROM tracks WHERE id=2", [])
        .expect("eliminar pista");
    let remaining: i64 = connection
        .query_row(
            "SELECT count(*) FROM smart_playlist_frozen_tracks WHERE track_id=2",
            [],
            |row| row.get(0),
        )
        .expect("miembros retirados");
    assert_eq!(remaining, 0);
}

// Sustain300e: solo archivos y datos sinteticos, incluido el diario WAL.
#[test]
fn backup_and_failed_migration_preserve_data() {
    let root = std::env::temp_dir().join(format!("sustain-migration-{}", std::process::id()));
    std::fs::create_dir(&root).expect("directorio exclusivo");
    let connection = Connection::open(root.join("library.sqlite")).expect("base");
    let prev = CURRENT_SCHEMA_VERSION - 1;
    apply_pending_from_registry(&connection, &MIGRATIONS[..prev as usize]).expect("prev");
    connection
        .execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;")
        .expect("WAL");
    seed(&connection, prev);
    let before = snapshot(&connection);
    let backup_path = root.join(format!(
        "library.sqlite.antes-migracion-v{CURRENT_SCHEMA_VERSION}"
    ));
    std::fs::create_dir(&backup_path).expect("bloquear respaldo");
    assert!(
        apply_pending(&connection)
            .expect_err("sin respaldo")
            .to_string()
            .contains("no se aplicaron migraciones")
    );
    assert_eq!(snapshot(&connection), before);
    assert_eq!(user_version(&connection).expect("version"), prev);
    std::fs::remove_dir(&backup_path).expect("desbloquear");
    let mut registry = MIGRATIONS.to_vec();
    registry[prev as usize] = Migration {
        version: CURRENT_SCHEMA_VERSION,
        description: "fallo sintetico",
        step: MigrationStep::Sql(
            "UPDATE tracks SET rating=1; CREATE TABLE partial(id); SELECT * FROM missing_table;",
        ),
    };
    assert!(matches!(
        apply_pending_from_registry(&connection, &registry),
        Err(StoreError::MigrationFailed { version, .. }) if version == CURRENT_SCHEMA_VERSION
    ));
    assert_eq!(user_version(&connection).expect("version"), prev);
    assert_eq!(snapshot(&connection), before);
    let bytes = std::fs::read(&backup_path).expect("copia");
    let backup = Connection::open(&backup_path).expect("abrir copia");
    assert_eq!(user_version(&backup).expect("version copia"), prev);
    assert_eq!(snapshot(&backup), before);
    drop(backup);
    apply_pending(&connection).expect("reintentar");
    apply_pending(&connection).expect("idempotencia");
    assert_eq!(
        std::fs::read(&backup_path).expect("copia conservada"),
        bytes
    );
    assert!(
        std::fs::read_dir(&root)
            .expect("archivos")
            .filter_map(Result::ok)
            .all(|entry| !entry.file_name().to_string_lossy().contains(".tmp-"))
    );
    drop(connection);
    std::fs::remove_dir_all(root).expect("limpiar datos sinteticos");
}

#[test]
fn migration_numbers_are_unique_and_contiguous() {
    let versions: std::collections::BTreeSet<_> = MIGRATIONS.iter().map(|m| m.version).collect();
    assert_eq!(versions.len(), MIGRATIONS.len(), "numeros repetidos");
    assert_eq!(
        versions.into_iter().collect::<Vec<_>>(),
        (1..=CURRENT_SCHEMA_VERSION).collect::<Vec<_>>()
    );
}

#[test]
fn lastfm_migration_preserves_history_and_only_queues_new_events() {
    let connection = Connection::open_in_memory().expect("base sintética");
    apply_pending_from_registry(&connection, &MIGRATIONS[..44]).expect("v44");
    connection.execute_batch("INSERT INTO tracks(id,relative_path) VALUES(1,X'612e666c6163'); INSERT INTO play_events(track_id,played_at_unix,source,play_count) VALUES(1,1700000000,'ipod',3);").expect("historial ficticio");
    apply_pending(&connection).expect("v45");
    let old: (String, i64) = connection
        .query_row(
            "SELECT lastfm_state,lastfm_sent_count FROM play_events",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("historial");
    assert_eq!(old, ("sent".into(), 3));
    connection.execute_batch("INSERT INTO play_events(track_id,played_at_unix,source) VALUES(1,1700000001,'laptop');").expect("evento nuevo");
    apply_pending(&connection).expect("idempotencia");
    let new: (String, i64) = connection
        .query_row(
            "SELECT lastfm_state,lastfm_sent_count FROM play_events WHERE id=2",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("nuevo");
    assert_eq!(new, ("pending".into(), 0));
    assert_eq!(
        connection
            .query_row("SELECT SUM(play_count) FROM play_events", [], |r| r
                .get::<_, i64>(0))
            .expect("conservar"),
        4
    );
}

#[test]
fn upgrade_from_v43_adds_content_advisory_default_zero_and_round_trips() {
    let connection = Connection::open_in_memory().expect("base en memoria");
    apply_pending_from_registry(&connection, &MIGRATIONS[..43]).expect("v43");
    connection
        .execute(
            "INSERT INTO tracks (id, relative_path, title) VALUES (1, X'612e6d7033', 'Song')",
            [],
        )
        .expect("pista v43");

    apply_pending(&connection).expect("migrar a v44");
    assert_eq!(
        user_version(&connection).expect("version"),
        CURRENT_SCHEMA_VERSION
    );

    let initial: i64 = connection
        .query_row(
            "SELECT content_advisory FROM tracks WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .expect("leer valor por defecto");
    assert_eq!(initial, 0);

    connection
        .execute("UPDATE tracks SET content_advisory = 1 WHERE id = 1", [])
        .expect("marcar explicito");
    let explicit: i64 = connection
        .query_row(
            "SELECT content_advisory FROM tracks WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .expect("leer explicito");
    assert_eq!(explicit, 1);

    assert!(
        connection
            .execute("UPDATE tracks SET content_advisory = 9 WHERE id = 1", [])
            .is_err(),
        "CHECK debe rechazar valores fuera de 0, 1, 2"
    );
}

#[test]
fn upgrade_from_v46_adds_play_events_cleared_default_zero_and_preserves_pending() {
    let connection = Connection::open_in_memory().expect("base en memoria");
    apply_pending_from_registry(&connection, &MIGRATIONS[..46]).expect("v46");
    connection
        .execute_batch(
            "INSERT INTO tracks (id, relative_path, title, play_count, rating) VALUES (1, X'612e6d7033', 'Song', 3, 4);
             INSERT INTO play_events (track_id, played_at_unix, source, play_count, lastfm_state) VALUES (1, 1700000000, 'laptop', 1, 'pending');",
        )
        .expect("evento previo");

    apply_pending(&connection).expect("migrar a v47");
    assert_eq!(
        user_version(&connection).expect("version"),
        CURRENT_SCHEMA_VERSION
    );

    let (cleared, lastfm_state): (i64, String) = connection
        .query_row(
            "SELECT cleared, lastfm_state FROM play_events WHERE track_id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("leer evento migrado");
    assert_eq!(cleared, 0);
    assert_eq!(lastfm_state, "pending");
}
