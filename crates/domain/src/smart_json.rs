// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Sustain300e: listas inteligentes en JSON con nombres de campos en español:
//!
//! ```json
//! { "nombre": "…", "match": "all", "rules": [{"field": "Valoración", "op": "mayor o igual", "value": 4}],
//!   "limit": 100, "sort": "Menos reproducidas", "live": true }
//! ```
//!
//! Fechas: con una duración ("30 días", "2 semanas") se compara la
//! antigüedad ("menor que 30 días" = en los últimos 30 días); con un punto en
//! el tiempo ("hoy", "ayer", "2026-01-31") se compara la fecha ("menor que
//! ayer" = antes de ayer). Misma semántica que `herramientas-ipod/listas_json.py`.

use std::num::NonZeroU32;

use serde_json::{Value, json};

use crate::{
    CalendarDate, Rating, SmartPlaylistDateField as D, SmartPlaylistLimit,
    SmartPlaylistLimitSelection as L, SmartPlaylistMatchKind, SmartPlaylistNumberField as N,
    SmartPlaylistNumberOperator as O, SmartPlaylistRule as R, SmartPlaylistRuleSet,
    SmartPlaylistTextField as T, SmartPlaylistTextOperator as TO,
};

/// Una lista leída del JSON.
#[derive(Clone, Debug, PartialEq)]
pub struct JsonSmartPlaylist {
    pub name: Option<String>,
    pub rules: SmartPlaylistRuleSet,
}

fn fold(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .map(|ch| match ch {
            'á' | 'à' | 'ä' => 'a',
            'é' | 'è' | 'ë' => 'e',
            'í' | 'ì' | 'ï' => 'i',
            'ó' | 'ò' | 'ö' => 'o',
            'ú' | 'ù' | 'ü' => 'u',
            'ñ' => 'n',
            other => other,
        })
        .collect()
}

fn text_field(name: &str) -> Option<T> {
    Some(match name {
        "titulo" | "nombre" => T::Title,
        "artista" => T::Artist,
        "album" => T::Album,
        "artista del album" => T::AlbumArtist,
        "compositor" => T::Composer,
        "genero" => T::Genre,
        "archivo" | "nombre de archivo" => T::FileName,
        "tonalidad" => T::MusicalKey,
        "comentario" | "comentarios" => T::Comment,
        _ => return None,
    })
}

fn number_field(name: &str) -> Option<N> {
    Some(match name {
        "reproducciones" | "veces reproducida" => N::PlayCount,
        "saltos" | "veces saltada" => N::SkipCount,
        "numero de pista" | "pista" => N::TrackNumber,
        "numero de disco" | "disco" => N::DiscNumber,
        "ano" | "año" => N::Year,
        "duracion" => N::DurationSeconds,
        "tasa de bits" | "bitrate" => N::BitrateKbps,
        "bpm" => N::Bpm,
        _ => return None,
    })
}

fn date_field(name: &str) -> Option<D> {
    Some(match name {
        "fecha anadida" | "fecha de agregado" | "agregada" => D::DateAdded,
        "ultima reproduccion" => D::LastPlayed,
        "ultimo salto" => D::LastSkipped,
        _ => return None,
    })
}

fn number_operator(op: &str) -> Option<O> {
    Some(match op {
        "es" | "igual" | "igual a" => O::Equal,
        "no es" | "distinto de" => O::NotEqual,
        "mayor que" => O::GreaterThan,
        "mayor o igual" | "mayor o igual que" => O::GreaterThanOrEqual,
        "menor que" => O::LessThan,
        "menor o igual" | "menor o igual que" => O::LessThanOrEqual,
        _ => return None,
    })
}

fn text_operator(op: &str) -> Option<TO> {
    Some(match op {
        "es" => TO::Is,
        "no es" => TO::IsNot,
        "contiene" => TO::Contains,
        "no contiene" => TO::DoesNotContain,
        "empieza con" | "comienza con" => TO::StartsWith,
        "termina con" => TO::EndsWith,
        _ => return None,
    })
}

fn selection(name: &str) -> Option<L> {
    Some(match name {
        "aleatorio" | "al azar" => L::Random,
        "album" => L::AlbumAscending,
        "artista" => L::ArtistAscending,
        "genero" => L::GenreAscending,
        "nombre" | "titulo" => L::TitleAscending,
        "mejor valoradas" | "mas valoradas" => L::HighestRating,
        "peor valoradas" | "menos valoradas" => L::LowestRating,
        "reproducidas recientemente" | "mas recientes reproducidas" => L::MostRecentlyPlayed,
        "reproducidas hace mas tiempo" => L::LeastRecentlyPlayed,
        "mas reproducidas" => L::MostOftenPlayed,
        "menos reproducidas" => L::LeastOftenPlayed,
        "agregadas recientemente" | "mas recientes" => L::MostRecentlyAdded,
        "agregadas hace mas tiempo" | "mas antiguas" => L::LeastRecentlyAdded,
        _ => return None,
    })
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// Días de una duración como "30 días", "2 semanas", "1 mes", "1 año".
fn duration_days(text: &str) -> Option<u32> {
    let mut parts = text.split_whitespace();
    let count: u32 = parts.next()?.parse().ok()?;
    let unit = parts.next().unwrap_or("dias");
    let factor = match unit {
        "dia" | "dias" => 1,
        "semana" | "semanas" => 7,
        "mes" | "meses" => 30,
        "ano" | "anos" => 365,
        _ => return None,
    };
    count.checked_mul(factor)
}

fn days(n: u32) -> Option<NonZeroU32> {
    NonZeroU32::new(n)
}

fn rule_from_json(rule: &Value) -> Result<R, String> {
    let field = fold(rule.get("field").and_then(Value::as_str).unwrap_or(""));
    let op = fold(rule.get("op").and_then(Value::as_str).unwrap_or(""));
    let value = rule.get("value").cloned().unwrap_or(Value::Null);
    let bad = || format!("no sé interpretar la regla {rule}");
    if field == "tipo de medio" && matches!(op.as_str(), "es" | "no es") {
        let mask = value
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(bad)?;
        return Ok(R::MediaKind {
            mask,
            equals: op == "es",
        });
    }
    let empty = matches!(op.as_str(), "esta vacio" | "vacio" | "no tiene");
    let present = matches!(op.as_str(), "no esta vacio" | "tiene");
    if field == "marcada" && matches!(op.as_str(), "es" | "no es") {
        let equals = value.as_bool().ok_or_else(bad)?;
        return Ok(R::Bool(crate::SmartPlaylistBoolRule {
            field: crate::SmartPlaylistBoolField::Checked,
            equals: if op == "no es" { !equals } else { equals },
        }));
    }
    if matches!(field.as_str(), "tiene letra" | "letra" | "con letra")
        && matches!(op.as_str(), "es" | "no es")
    {
        let equals = value.as_bool().ok_or_else(bad)?;
        return Ok(R::Bool(crate::SmartPlaylistBoolRule {
            field: crate::SmartPlaylistBoolField::HasLyrics,
            equals: if op == "no es" { !equals } else { equals },
        }));
    }
    if let Some(field) = text_field(&field) {
        if empty {
            return Ok(R::TextIsEmpty { field });
        }
        if present {
            return Ok(R::TextIsPresent { field });
        }
        return Ok(R::Text {
            field,
            operator: text_operator(&op).ok_or_else(bad)?,
            value: value_text(&value),
        });
    }
    if matches!(field.as_str(), "valoracion" | "calificacion" | "estrellas") {
        let stars: u8 = value_text(&value).trim().parse().map_err(|_| bad())?;
        return Ok(R::Rating {
            operator: number_operator(&op).ok_or_else(bad)?,
            value: Rating::new(stars).ok_or_else(bad)?,
        });
    }
    if let Some(field) = number_field(&field) {
        if empty {
            return Ok(R::NumberIsEmpty { field });
        }
        if present {
            return Ok(R::NumberIsPresent { field });
        }
        return Ok(R::Number {
            field,
            operator: number_operator(&op).ok_or_else(bad)?,
            value: value_text(&value).trim().parse().map_err(|_| bad())?,
        });
    }
    if let Some(field) = date_field(&field) {
        if empty {
            return Ok(R::DateIsEmpty { field });
        }
        if present {
            return Ok(R::DateIsPresent { field });
        }
        let text = fold(&value_text(&value));
        if op == "en los ultimos" || op == "no en los ultimos" {
            let n = days(duration_days(&text).ok_or_else(bad)?).ok_or_else(bad)?;
            return Ok(if op == "en los ultimos" {
                R::DateInLast { field, days: n }
            } else {
                R::DateNotInLast { field, days: n }
            });
        }
        let less = op.starts_with("menor");
        let greater = op.starts_with("mayor");
        if let Some(n) = duration_days(&text).and_then(days) {
            // Duración: se compara la antigüedad.
            if less {
                return Ok(R::DateInLast { field, days: n });
            }
            if greater {
                return Ok(R::DateNotInLast { field, days: n });
            }
        }
        let point = match text.as_str() {
            "hoy" => Some(0),
            "ayer" => Some(1),
            "antier" | "anteayer" => Some(2),
            _ => None,
        };
        if let Some(back) = point {
            // Punto relativo: se compara la fecha.
            if less && let Some(n) = days(back) {
                return Ok(R::DateNotInLast { field, days: n });
            }
            if greater {
                return Ok(R::DateInLast {
                    field,
                    days: days(back.max(1)).ok_or_else(bad)?,
                });
            }
        }
        if let Some(date) = CalendarDate::parse_iso(&text) {
            if less {
                return Ok(R::DateBefore { field, date });
            }
            if greater {
                return Ok(R::DateAfter { field, date });
            }
        }
        return Err(bad());
    }
    if matches!(field.as_str(), "falta el archivo" | "archivo falta") {
        let missing = match value {
            Value::Null => true,
            Value::Bool(flag) => flag,
            _ => return Err(bad()),
        };
        let missing = if op == "no es" { !missing } else { missing };
        return Ok(if missing {
            R::FileIsMissing
        } else {
            R::FileIsPresent
        });
    }
    if matches!(field.as_str(), "archivo disponible" | "archivo presente") {
        let present = match value {
            Value::Null => true,
            Value::Bool(flag) => flag,
            _ => return Err(bad()),
        };
        let present = if op == "no es" { !present } else { present };
        return Ok(if present {
            R::FileIsPresent
        } else {
            R::FileIsMissing
        });
    }
    Err(format!("campo desconocido en {rule}"))
}

fn match_kind_from_json(value: &Value) -> SmartPlaylistMatchKind {
    match value.get("match").and_then(Value::as_str) {
        Some("any") => SmartPlaylistMatchKind::Any,
        _ => SmartPlaylistMatchKind::All,
    }
}

/// Sustain300e: lee una lista de reglas, aplanando grupos anidados equivalentes
/// y rechazando grupos cuyo `match` difiere del padre (el modelo es plano).
fn rules_from_json(
    items: &[Value],
    parent_match: SmartPlaylistMatchKind,
) -> Result<Vec<R>, String> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        if let Some(nested) = item.get("rules").and_then(Value::as_array) {
            let nested_match = match_kind_from_json(item);
            let nested_rules = rules_from_json(nested, nested_match)?;
            if nested_rules.len() > 1 && nested_match != parent_match {
                return Err(
                    "no se admiten grupos anidados con distinto criterio de coincidencia"
                        .to_owned(),
                );
            }
            out.extend(nested_rules);
        } else {
            out.push(rule_from_json(item)?);
        }
    }
    Ok(out)
}

/// Lee una lista (objeto) o varias (arreglo).
pub fn smart_playlists_from_json(text: &str) -> Result<Vec<JsonSmartPlaylist>, String> {
    let value: Value =
        serde_json::from_str(text).map_err(|error| format!("JSON inválido: {error}"))?;
    let lists = match value {
        Value::Array(items) => items,
        object @ Value::Object(_) => vec![object],
        _ => return Err("se esperaba un objeto o un arreglo".to_owned()),
    };
    lists
        .iter()
        .map(|list| {
            let match_kind = match_kind_from_json(list);
            let rules = list
                .get("rules")
                .and_then(Value::as_array)
                .map(|rules| rules_from_json(rules, match_kind))
                .transpose()?
                .unwrap_or_default();
            let limit = match list.get("limit").and_then(Value::as_u64) {
                Some(count) => Some(SmartPlaylistLimit {
                    count: NonZeroU32::new(u32::try_from(count).unwrap_or(u32::MAX))
                        .ok_or("límite 0")?,
                    selection: list
                        .get("sort")
                        .and_then(Value::as_str)
                        .map(|sort| {
                            selection(&fold(sort)).ok_or(format!("orden desconocido: {sort}"))
                        })
                        .transpose()?
                        .unwrap_or(L::Random),
                }),
                None => None,
            };
            Ok(JsonSmartPlaylist {
                name: list
                    .get("nombre")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                rules: SmartPlaylistRuleSet {
                    frozen_track_ids: (list.get("live").and_then(Value::as_bool) == Some(false))
                        .then(Vec::new),
                    checked_only: list
                        .get("checked_only")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    match_kind,
                    rules,
                    limit,
                },
            })
        })
        .collect()
}

fn text_field_name(field: T) -> &'static str {
    match field {
        T::Title => "Nombre",
        T::Artist => "Artista",
        T::Album => "Álbum",
        T::AlbumArtist => "Artista del álbum",
        T::Composer => "Compositor",
        T::Genre => "Género",
        T::FileName => "Archivo",
        T::MusicalKey => "Tonalidad",
        T::Comment => "Comentario",
    }
}

fn number_field_name(field: N) -> &'static str {
    match field {
        N::PlayCount => "Reproducciones",
        N::SkipCount => "Saltos",
        N::TrackNumber => "Número de pista",
        N::DiscNumber => "Número de disco",
        N::Year => "Año",
        N::DurationSeconds => "Duración",
        N::BitrateKbps => "Tasa de bits",
        N::Bpm => "BPM",
    }
}

fn date_field_name(field: D) -> &'static str {
    match field {
        D::DateAdded => "Fecha añadida",
        D::LastPlayed => "Última reproducción",
        D::LastSkipped => "Último salto",
    }
}

fn number_operator_name(op: O) -> &'static str {
    match op {
        O::Equal => "es",
        O::NotEqual => "no es",
        O::GreaterThan => "mayor que",
        O::GreaterThanOrEqual => "mayor o igual",
        O::LessThan => "menor que",
        O::LessThanOrEqual => "menor o igual",
    }
}

fn selection_name(selection: L) -> &'static str {
    match selection {
        L::Random => "Aleatorio",
        L::AlbumAscending => "Álbum",
        L::ArtistAscending => "Artista",
        L::GenreAscending => "Género",
        L::TitleAscending => "Nombre",
        L::HighestRating => "Mejor valoradas",
        L::LowestRating => "Peor valoradas",
        L::MostRecentlyPlayed => "Reproducidas recientemente",
        L::LeastRecentlyPlayed => "Reproducidas hace más tiempo",
        L::MostOftenPlayed => "Más reproducidas",
        L::LeastOftenPlayed => "Menos reproducidas",
        L::MostRecentlyAdded => "Agregadas recientemente",
        L::LeastRecentlyAdded => "Agregadas hace más tiempo",
    }
}

fn rule_to_json(rule: &R) -> Value {
    match rule {
        R::MediaKind { mask, equals } => json!({"field": "Tipo de medio",
            "op": if *equals { "es" } else { "no es" }, "value": mask}),
        R::Text {
            field,
            operator,
            value,
        } => {
            let op = match operator {
                TO::Is => "es",
                TO::IsNot => "no es",
                TO::Contains => "contiene",
                TO::DoesNotContain => "no contiene",
                TO::StartsWith => "empieza con",
                TO::EndsWith => "termina con",
            };
            json!({"field": text_field_name(*field), "op": op, "value": value})
        }
        R::TextIsEmpty { field } => json!({"field": text_field_name(*field), "op": "está vacío"}),
        R::TextIsPresent { field } => {
            json!({"field": text_field_name(*field), "op": "no está vacío"})
        }
        R::Number {
            field,
            operator,
            value,
        } => {
            json!({"field": number_field_name(*field), "op": number_operator_name(*operator), "value": value})
        }
        R::NumberIsEmpty { field } => {
            json!({"field": number_field_name(*field), "op": "está vacío"})
        }
        R::NumberIsPresent { field } => {
            json!({"field": number_field_name(*field), "op": "no está vacío"})
        }
        R::Rating { operator, value } => {
            json!({"field": "Valoración", "op": number_operator_name(*operator), "value": value.stars()})
        }
        R::DateInLast { field, days } => {
            json!({"field": date_field_name(*field), "op": "menor que", "value": format!("{days} días")})
        }
        R::DateNotInLast { field, days } => match days.get() {
            1 => json!({"field": date_field_name(*field), "op": "menor que", "value": "ayer"}),
            2 => json!({"field": date_field_name(*field), "op": "menor que", "value": "antier"}),
            n => {
                json!({"field": date_field_name(*field), "op": "mayor que", "value": format!("{n} días")})
            }
        },
        R::DateBefore { field, date } => {
            json!({"field": date_field_name(*field), "op": "menor que",
            "value": format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())})
        }
        R::DateAfter { field, date } => json!({"field": date_field_name(*field), "op": "mayor que",
            "value": format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())}),
        R::DateIsEmpty { field } => json!({"field": date_field_name(*field), "op": "está vacío"}),
        R::DateIsPresent { field } => {
            json!({"field": date_field_name(*field), "op": "no está vacío"})
        }
        R::FileIsMissing => json!({"field": "Falta el archivo", "op": "es", "value": true}),
        R::FileIsPresent => json!({"field": "Falta el archivo", "op": "es", "value": false}),
        R::Bool(rule) => match rule.field {
            crate::SmartPlaylistBoolField::Checked => {
                json!({"field": "Marcada", "op": "es", "value": rule.equals})
            }
            crate::SmartPlaylistBoolField::HasLyrics => {
                json!({"field": "Tiene letra", "op": "es", "value": rule.equals})
            }
        },
    }
}

/// La lista en el JSON en español (con nombre).
pub fn smart_playlist_to_json(name: &str, rules: &SmartPlaylistRuleSet) -> String {
    let mut object = json!({
        "nombre": name,
        "match": if rules.match_kind == SmartPlaylistMatchKind::Any { "any" } else { "all" },
        "rules": rules.rules.iter().map(rule_to_json).collect::<Vec<_>>(),
    });
    if let Some(limit) = rules.limit {
        object["limit"] = json!(limit.count.get());
        object["sort"] = json!(selection_name(limit.selection));
    }
    object["checked_only"] = json!(rules.checked_only);
    object["live"] = json!(rules.frozen_track_ids.is_none());
    serde_json::to_string_pretty(&object).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_option_and_rule_round_trip() {
        let rules = SmartPlaylistRuleSet {
            frozen_track_ids: None,
            checked_only: true,
            rules: vec![R::Bool(crate::SmartPlaylistBoolRule {
                field: crate::SmartPlaylistBoolField::Checked,
                equals: true,
            })],
            ..SmartPlaylistRuleSet::default()
        };
        let exported = smart_playlist_to_json("Checked", &rules);
        let imported = smart_playlists_from_json(&exported).expect("import");
        assert_eq!(imported[0].rules, rules);
    }

    #[test]
    fn ejemplo_de_lista_inteligente() {
        let text = r#"{ "match": "all",
          "rules": [
            {"field": "Fecha añadida", "op": "menor que", "value": "ayer"},
            {"field": "Valoración", "op": "mayor o igual", "value": "4"},
            {"field": "Última reproducción", "op": "menor que", "value": "30 días"}
          ],
          "limit": 100, "sort": "Menos reproducidas", "live": true }"#;
        let lists = smart_playlists_from_json(text).expect("se lee");
        let rules = &lists[0].rules;
        assert_eq!(
            rules.rules,
            vec![
                R::DateNotInLast {
                    field: D::DateAdded,
                    days: NonZeroU32::new(1).unwrap_or(NonZeroU32::MIN)
                },
                R::Rating {
                    operator: O::GreaterThanOrEqual,
                    value: Rating::new(4).unwrap_or_default()
                },
                R::DateInLast {
                    field: D::LastPlayed,
                    days: NonZeroU32::new(30).unwrap_or(NonZeroU32::MIN)
                },
            ]
        );
        let limit = rules.limit.expect("límite");
        assert_eq!(
            (limit.count.get(), limit.selection),
            (100, L::LeastOftenPlayed)
        );
        // Ida y vuelta exacta del ejemplo de CLAUDE.md.
        let exported = smart_playlist_to_json("Favoritas recientes", rules);
        let again = smart_playlists_from_json(&exported).expect("reimportar");
        assert_eq!(&again[0].rules, rules);
    }

    #[test]
    fn todas_las_reglas_ida_y_vuelta() {
        let date = CalendarDate::new(2026, 2, 15).expect("fecha");
        let rules = SmartPlaylistRuleSet {
            frozen_track_ids: None,
            checked_only: true,
            match_kind: SmartPlaylistMatchKind::All,
            rules: vec![
                R::Text {
                    field: T::Artist,
                    operator: TO::Contains,
                    value: "Soda".to_owned(),
                },
                R::TextIsEmpty { field: T::Genre },
                R::TextIsPresent { field: T::Comment },
                R::Number {
                    field: N::PlayCount,
                    operator: O::GreaterThanOrEqual,
                    value: 5,
                },
                R::NumberIsEmpty { field: N::Year },
                R::NumberIsPresent { field: N::Bpm },
                R::Rating {
                    operator: O::Equal,
                    value: Rating::new(5).expect("estrellas"),
                },
                R::DateInLast {
                    field: D::LastPlayed,
                    days: NonZeroU32::new(30).expect("días"),
                },
                R::DateNotInLast {
                    field: D::DateAdded,
                    days: NonZeroU32::new(1).expect("días"),
                },
                R::DateNotInLast {
                    field: D::DateAdded,
                    days: NonZeroU32::new(2).expect("días"),
                },
                R::DateNotInLast {
                    field: D::LastSkipped,
                    days: NonZeroU32::new(14).expect("días"),
                },
                R::DateBefore {
                    field: D::DateAdded,
                    date,
                },
                R::DateAfter {
                    field: D::LastPlayed,
                    date,
                },
                R::DateIsEmpty {
                    field: D::LastSkipped,
                },
                R::DateIsPresent {
                    field: D::LastPlayed,
                },
                R::FileIsMissing,
                R::MediaKind {
                    mask: 33,
                    equals: true,
                },
                R::MediaKind {
                    mask: 4,
                    equals: false,
                },
                R::FileIsPresent,
                R::Bool(crate::SmartPlaylistBoolRule {
                    field: crate::SmartPlaylistBoolField::Checked,
                    equals: true,
                }),
                R::Bool(crate::SmartPlaylistBoolRule {
                    field: crate::SmartPlaylistBoolField::HasLyrics,
                    equals: false,
                }),
            ],
            limit: Some(SmartPlaylistLimit {
                count: NonZeroU32::new(50).expect("límite"),
                selection: L::MostRecentlyAdded,
            }),
        };
        let exported = smart_playlist_to_json("Completa", &rules);
        let imported = smart_playlists_from_json(&exported).expect("importar");
        assert_eq!(imported[0].name.as_deref(), Some("Completa"));
        assert_eq!(imported[0].rules, rules);
    }

    #[test]
    fn reglas_anidadas_equivalentes_y_error_si_difiere_match() {
        let same_match = r#"{
            "match": "all",
            "rules": [
                {"field": "Valoración", "op": "mayor o igual", "value": 4},
                {"match": "all", "rules": [
                    {"field": "Género", "op": "es", "value": "Rock"},
                    {"field": "Tiene letra", "op": "es", "value": true}
                ]}
            ]
        }"#;
        let lists = smart_playlists_from_json(same_match).expect("se aplana");
        assert_eq!(lists[0].rules.rules.len(), 3);

        let mixed_match = r#"{
            "match": "all",
            "rules": [
                {"match": "any", "rules": [
                    {"field": "Género", "op": "es", "value": "Rock"},
                    {"field": "Género", "op": "es", "value": "Jazz"}
                ]}
            ]
        }"#;
        assert!(smart_playlists_from_json(mixed_match).is_err());
    }

    #[test]
    fn ida_y_vuelta() {
        let text = r#"[{"nombre": "Provisionales", "match": "any", "rules": [
            {"field": "Comentario", "op": "contiene", "value": "YouTube (calidad provisional)"},
            {"field": "Género", "op": "está vacío"},
            {"field": "Fecha añadida", "op": "mayor que", "value": "2026-01-31"}]}]"#;
        let first = smart_playlists_from_json(text).expect("se lee");
        let exported = smart_playlist_to_json("Provisionales", &first[0].rules);
        let again = smart_playlists_from_json(&exported).expect("se vuelve a leer");
        assert_eq!(again[0].rules, first[0].rules);
        assert_eq!(again[0].name.as_deref(), Some("Provisionales"));
    }

    #[test]
    fn un_campo_desconocido_es_un_error() {
        assert!(
            smart_playlists_from_json(r#"{"rules":[{"field":"Color","op":"es","value":"rojo"}]}"#)
                .is_err()
        );
    }
    #[test]
    fn opcion_sin_actualizar_en_vivo_se_conserva_en_json() {
        let input =
            r#"{"live":false,"rules":[{"field":"Artista","op":"es","value":"Artista de prueba"}]}"#;
        let lists = smart_playlists_from_json(input).expect("datos sintéticos válidos");
        assert_eq!(lists[0].rules.frozen_track_ids, Some(vec![]));
        let exported = smart_playlist_to_json("Fija", &lists[0].rules);
        assert_eq!(
            smart_playlists_from_json(&exported).expect("datos sintéticos válidos")[0].rules,
            lists[0].rules
        );
    }
}
