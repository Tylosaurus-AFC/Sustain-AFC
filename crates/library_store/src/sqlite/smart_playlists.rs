// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! SQLite `LibraryStore` operations for smart playlists.

use super::*;

pub(super) fn save_smart_playlist(
    connection: &mut Connection,
    smart_playlist: SmartPlaylist,
) -> StoreResult<()> {
    let transaction = connection.transaction().map_err(StoreError::from)?;
    write_smart_playlist(&transaction, smart_playlist)?;
    transaction.commit().map_err(StoreError::from)
}

/// Write `smart_playlist` and its rules, inside a transaction the caller
/// holds and commits.
pub(super) fn write_smart_playlist(
    transaction: &Connection,
    smart_playlist: SmartPlaylist,
) -> StoreResult<()> {
    let (limit_count, limit_selection) = match smart_playlist.rules.limit {
        Some(limit) => (
            Some(i64::from(limit.count.get())),
            Some(limit_selection_name(limit.selection).to_owned()),
        ),
        None => (None, None),
    };
    transaction
        .execute(
            r#"
                INSERT INTO smart_playlists (
                    id, name, parent_folder_id, position, match_kind, limit_count, limit_selection, checked_only, live_updating
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    parent_folder_id = excluded.parent_folder_id,
                    position = excluded.position,
                    match_kind = excluded.match_kind,
                    limit_count = excluded.limit_count,
                    limit_selection = excluded.limit_selection,
                    checked_only = excluded.checked_only,
                    live_updating = excluded.live_updating
                "#,
            params![
                smart_playlist.id.get(),
                smart_playlist.name,
                smart_playlist.parent_folder_id.map(PlaylistFolderId::get),
                i64::from(smart_playlist.position),
                match_kind_name(smart_playlist.rules.match_kind),
                limit_count,
                limit_selection,
                smart_playlist.rules.checked_only,
                smart_playlist.rules.frozen_track_ids.is_none(),
            ],
        )
        .map_err(StoreError::from)?;

    transaction
        .execute(
            "DELETE FROM smart_playlist_rules WHERE smart_playlist_id = ?1",
            params![smart_playlist.id.get()],
        )
        .map_err(StoreError::from)?;

    // Sustain300e: las claves foraneas retiran miembros al borrar pistas, sin reutilizar ids.
    transaction
        .execute(
            "DELETE FROM smart_playlist_frozen_tracks WHERE smart_playlist_id = ?1",
            params![smart_playlist.id.get()],
        )
        .map_err(StoreError::from)?;
    if let Some(ids) = &smart_playlist.rules.frozen_track_ids {
        for (position, id) in ids.iter().enumerate() {
            transaction.execute(
                "INSERT INTO smart_playlist_frozen_tracks(smart_playlist_id, track_id, position) VALUES(?1, ?2, ?3)",
                params![smart_playlist.id.get(), id.get(), position as i64],
            ).map_err(StoreError::from)?;
        }
    }

    for (position, rule) in smart_playlist.rules.rules.iter().enumerate() {
        let row = rule_to_columns(rule);
        transaction
            .execute(
                r#"
                    INSERT INTO smart_playlist_rules (
                        smart_playlist_id, position, kind, field, text_operator, text_value,
                        number_operator, number_value, rating_stars, calendar_date, days_value,
                        bool_value
                    )
                    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                    "#,
                params![
                    smart_playlist.id.get(),
                    position as i64,
                    row.kind,
                    row.field,
                    row.text_operator,
                    row.text_value,
                    row.number_operator,
                    row.number_value,
                    row.rating_stars,
                    row.calendar_date,
                    row.days_value,
                    row.bool_value,
                ],
            )
            .map_err(StoreError::from)?;
    }
    Ok(())
}

pub(super) fn smart_playlist(
    connection: &Connection,
    smart_playlist_id: SmartPlaylistId,
) -> StoreResult<Option<SmartPlaylist>> {
    let mut statement = connection
            .prepare(
                r#"
                SELECT id, name, parent_folder_id, position, match_kind, limit_count, limit_selection, checked_only, live_updating
                FROM smart_playlists
                WHERE id = ?1
                "#,
            )
            .map_err(StoreError::from)?;
    let mut rows = statement
        .query(params![smart_playlist_id.get()])
        .map_err(StoreError::from)?;

    let Some(row) = rows.next().map_err(StoreError::from)? else {
        return Ok(None);
    };
    let id = smart_playlist_id_from_db(row.get(0).map_err(StoreError::from)?)?;
    let name = row.get(1).map_err(StoreError::from)?;
    let parent_folder_id = optional_playlist_folder_id_from_row(row, 2)?;
    let position = u32_from_row(row, 3)?;
    let match_kind = match_kind_from_name(&row.get::<_, String>(4).map_err(StoreError::from)?)?;
    let limit_count = optional_i64(row, 5)?;
    let limit_selection_name = optional_string(row, 6)?;
    let limit = build_limit(limit_count, limit_selection_name.as_deref())?;
    let rules = load_smart_playlist_rules(connection, id)?;

    Ok(Some(SmartPlaylist {
        id,
        name,
        parent_folder_id,
        position,
        rules: SmartPlaylistRuleSet {
            frozen_track_ids: load_frozen_ids(connection, row, id)?,
            checked_only: row.get(7).map_err(StoreError::from)?,
            match_kind,
            rules,
            limit,
        },
    }))
}

pub(super) fn smart_playlists(connection: &Connection) -> StoreResult<Vec<SmartPlaylist>> {
    let mut statement = connection
            .prepare(
                r#"
                SELECT id, name, parent_folder_id, position, match_kind, limit_count, limit_selection, checked_only, live_updating
                FROM smart_playlists
                ORDER BY id
                "#,
            )
            .map_err(StoreError::from)?;
    let mut rows = statement.query([]).map_err(StoreError::from)?;
    let mut smart_playlists = Vec::new();

    while let Some(row) = rows.next().map_err(StoreError::from)? {
        let id = smart_playlist_id_from_db(row.get(0).map_err(StoreError::from)?)?;
        let name = row.get(1).map_err(StoreError::from)?;
        let parent_folder_id = optional_playlist_folder_id_from_row(row, 2)?;
        let position = u32_from_row(row, 3)?;
        let match_kind = match_kind_from_name(&row.get::<_, String>(4).map_err(StoreError::from)?)?;
        let limit_count = optional_i64(row, 5)?;
        let limit_selection_name = optional_string(row, 6)?;
        let limit = build_limit(limit_count, limit_selection_name.as_deref())?;
        let rules = load_smart_playlist_rules(connection, id)?;
        smart_playlists.push(SmartPlaylist {
            id,
            name,
            parent_folder_id,
            position,
            rules: SmartPlaylistRuleSet {
                frozen_track_ids: load_frozen_ids(connection, row, id)?,
                checked_only: row.get(7).map_err(StoreError::from)?,
                match_kind,
                rules,
                limit,
            },
        });
    }

    Ok(smart_playlists)
}

pub(super) fn delete_smart_playlist(
    connection: &Connection,
    smart_playlist_id: SmartPlaylistId,
) -> StoreResult<()> {
    connection
        .execute(
            "DELETE FROM smart_playlists WHERE id = ?1",
            params![smart_playlist_id.get()],
        )
        .map(|_| ())
        .map_err(StoreError::from)
}

// Sustain300e: las bibliotecas anteriores siguen actualizando sus listas en vivo.
fn load_frozen_ids(
    connection: &Connection,
    row: &rusqlite::Row<'_>,
    id: SmartPlaylistId,
) -> StoreResult<Option<Vec<TrackId>>> {
    if row.get::<_, bool>(8).map_err(StoreError::from)? {
        return Ok(None);
    }
    let mut statement = connection.prepare(
        "SELECT track_id FROM smart_playlist_frozen_tracks WHERE smart_playlist_id = ?1 ORDER BY position",
    ).map_err(StoreError::from)?;
    let rows = statement
        .query_map(params![id.get()], |row| row.get::<_, i64>(0))
        .map_err(StoreError::from)?;
    let ids = rows
        .map(|id| {
            let id = id.map_err(StoreError::from)?;
            TrackId::new(id).ok_or(StoreError::InvalidStoredId(id))
        })
        .collect::<StoreResult<Vec<_>>>()?;
    Ok(Some(ids))
}
