// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: agrupación y filtro puros del explorador de Música.

use std::collections::HashSet;
use sustain_app_runtime::{CollationKey, TrackId, TrackMetadata};
use sustain_i18n::gettext;

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub(crate) enum Value {
    Text(String),
    Compilation,
}

impl Value {
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Compilation => gettext("Compilations"),
            Self::Text(text) if text.is_empty() => gettext("Unknown"),
            Self::Text(text) => text.clone(),
        }
    }
}

pub(crate) type Selection = [Vec<Value>; 3];

pub(crate) struct BrowserResult {
    pub(crate) values: [Vec<Value>; 3],
    pub(crate) selection: Selection,
    pub(crate) track_ids: HashSet<TrackId>,
}

fn text(value: &Option<String>) -> String {
    value.as_deref().unwrap_or_default().trim().to_owned()
}

fn facets(metadata: &TrackMetadata) -> [Value; 3] {
    let album_artist = text(&metadata.album_artist);
    [
        Value::Text(text(&metadata.genre)),
        if metadata.compilation == Some(true) {
            Value::Compilation
        } else {
            Value::Text(if album_artist.is_empty() {
                text(&metadata.artist)
            } else {
                album_artist
            })
        },
        Value::Text(text(&metadata.album)),
    ]
}

/// Recibe la biblioteca, antes de aplicar la búsqueda existente. Cada nivel
/// conserva su selección si aún existe dentro de los niveles anteriores.
pub(crate) fn browse(
    tracks: &[(TrackId, &TrackMetadata)],
    mut selection: Selection,
) -> BrowserResult {
    let mut candidates: Vec<_> = tracks
        .iter()
        .map(|(id, metadata)| (*id, facets(metadata)))
        .collect();
    let mut values: [Vec<Value>; 3] = Default::default();
    for column in 0..3 {
        let unique: HashSet<_> = candidates
            .iter()
            .map(|(_, facets)| facets[column].clone())
            .collect();
        let mut ordered: Vec<_> = unique
            .into_iter()
            .map(|value| {
                (
                    CollationKey::new(&match &value {
                        Value::Text(text) => text.clone(),
                        Value::Compilation => value.label(),
                    }),
                    value,
                )
            })
            .collect();
        // Sustain300e: Compilaciones encabeza artistas, como en iTunes 10.
        ordered.sort_by(|a, b| {
            (a.1 != Value::Compilation)
                .cmp(&(b.1 != Value::Compilation))
                .then_with(|| a.0.cmp(&b.0))
                .then_with(|| a.1.label().cmp(&b.1.label()))
        });
        values[column] = ordered.into_iter().map(|(_, value)| value).collect();
        selection[column].retain(|value| values[column].contains(value));
        if !selection[column].is_empty() {
            candidates.retain(|(_, facets)| selection[column].contains(&facets[column]));
        }
    }
    BrowserResult {
        values,
        selection,
        track_ids: candidates.into_iter().map(|(id, _)| id).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cascade_all_and_compilations() {
        let metadata = [
            TrackMetadata {
                genre: Some("Rock".into()),
                artist: Some("Guest".into()),
                album_artist: Some("Band".into()),
                album: Some("First".into()),
                ..Default::default()
            },
            TrackMetadata {
                genre: Some("Rock".into()),
                artist: Some("Band".into()),
                album: Some("Second".into()),
                ..Default::default()
            },
            TrackMetadata {
                genre: Some("Pop".into()),
                artist: Some("Guest".into()),
                album: Some("Mix".into()),
                compilation: Some(true),
                ..Default::default()
            },
        ];
        let tracks: Vec<_> = metadata
            .iter()
            .enumerate()
            .map(|(i, metadata)| {
                (
                    TrackId::new(i as i64 + 1).expect("valor de prueba existente"),
                    metadata,
                )
            })
            .collect();
        let value = |s: &str| vec![Value::Text(s.into())];
        let all = browse(&tracks, Default::default());
        assert_eq!(all.track_ids.len(), 3);
        assert_eq!(
            all.values[1],
            [Value::Compilation, Value::Text("Band".into())]
        );
        let rock = browse(&tracks, [value("Rock"), value("Band"), vec![]]);
        assert_eq!(rock.values[1], [Value::Text("Band".into())]);
        assert_eq!(rock.values[2].len(), 2);
        assert_eq!(rock.track_ids.len(), 2);
        let album = browse(&tracks, [value("Rock"), value("Band"), value("First")]);
        assert_eq!(album.track_ids, HashSet::from([tracks[0].0]));
        // Sustain300e: union dentro del nivel e interseccion entre niveles.
        let mixed = browse(
            &tracks,
            [
                vec![Value::Text("Rock".into()), Value::Text("Pop".into())],
                vec![Value::Text("Band".into()), Value::Compilation],
                vec![Value::Text("First".into()), Value::Text("Mix".into())],
            ],
        );
        assert_eq!(mixed.track_ids, HashSet::from([tracks[0].0, tracks[2].0]));
        assert_eq!(mixed.values[0].len(), 2);
        assert_eq!(mixed.values[1].len(), 2);
        assert_eq!(mixed.values[2].len(), 3);
        let reduced = browse(&tracks[..2], mixed.selection);
        assert_eq!(reduced.selection[0], value("Rock"));
        assert_eq!(reduced.selection[1], value("Band"));
        assert_eq!(reduced.selection[2], value("First"));
        assert_eq!(reduced.track_ids, HashSet::from([tracks[0].0]));
        let compilation = browse(&tracks, [vec![], vec![Value::Compilation], vec![]]);
        assert_eq!(compilation.track_ids, HashSet::from([tracks[2].0]));
        // La biblioteca perdió una pista; se conserva Band y se descarta First.
        let searched = browse(&tracks[1..2], album.selection);
        assert_eq!(searched.selection, [value("Rock"), value("Band"), vec![]]);
        assert_eq!(searched.track_ids, HashSet::from([tracks[1].0]));
        assert_eq!(
            browse(&[], searched.selection).selection,
            [vec![], vec![], vec![]]
        );
    }

    #[test]
    fn collation_and_empty_metadata() {
        let metadata: Vec<_> = ["Zulu", "éclair", "Alpha", ""]
            .iter()
            .map(|genre| TrackMetadata {
                genre: Some((*genre).into()),
                ..Default::default()
            })
            .collect();
        let tracks: Vec<_> = metadata
            .iter()
            .enumerate()
            .map(|(i, m)| {
                (
                    TrackId::new(i as i64 + 1).expect("valor de prueba existente"),
                    m,
                )
            })
            .collect();
        let result = browse(&tracks, Default::default());
        assert_eq!(
            result.values[0],
            ["", "Alpha", "éclair", "Zulu"].map(|v| Value::Text(v.into()))
        );
        assert_eq!(result.values[1], [Value::Text(String::new())]);
    }
}
