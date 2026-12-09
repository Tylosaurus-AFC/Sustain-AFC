// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: XML de iTunes y listas M3U; SQLite sigue siendo la fuente de verdad.

use plist::{Dictionary, Value};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use sustain_domain::{Track, TrackId};
use url::Url;

#[derive(Clone, Debug)]
pub struct ExchangePlaylist {
    pub name: String,
    pub tracks: Vec<TrackId>,
}

#[derive(Debug)]
pub struct ImportedPlaylist {
    pub name: String,
    pub tracks: Vec<TrackId>,
    pub missing: Vec<String>,
}

fn string(dict: &mut Dictionary, key: &str, value: &Option<String>) {
    if let Some(value) = value {
        dict.insert(key.into(), Value::String(value.clone()));
    }
}

/// Los identificadores persistentes derivan del ID SQLite, no del orden ni del nombre.
pub fn itunes_xml(
    tracks: &[Track],
    lists: &[ExchangePlaylist],
    root: &Path,
) -> Result<Vec<u8>, String> {
    let mut catalogue = Dictionary::new();
    for track in tracks {
        let mut d = Dictionary::new();
        d.insert("Track ID".into(), Value::Integer(track.id.get().into()));
        d.insert(
            "Persistent ID".into(),
            Value::String(format!("{:016X}", track.id.get())),
        );
        for (key, value) in [
            ("Name", &track.metadata.title),
            ("Artist", &track.metadata.artist),
            ("Album Artist", &track.metadata.album_artist),
            ("Album", &track.metadata.album),
            ("Genre", &track.metadata.genre),
        ] {
            string(&mut d, key, value);
        }
        for (key, value) in [
            ("Year", track.metadata.year.map(i64::from)),
            ("Track Number", track.metadata.track_number.map(i64::from)),
        ] {
            if let Some(value) = value {
                d.insert(key.into(), Value::Integer(value.into()));
            }
        }
        if let Some(duration) = track.metadata.duration {
            let millis = u64::try_from(duration.as_millis()).map_err(|e| e.to_string())?;
            d.insert("Total Time".into(), Value::Integer(millis.into()));
        }
        d.insert(
            "Play Count".into(),
            Value::Integer(track.statistics.play_count.into()),
        );
        d.insert(
            "Skip Count".into(),
            Value::Integer(track.statistics.skip_count.into()),
        );
        d.insert(
            "Rating".into(),
            Value::Integer(u64::from(track.rating.stars() * 20).into()),
        );
        d.insert("Disabled".into(), Value::Boolean(!track.checked));
        for (key, at) in [
            ("Date Added", track.statistics.date_added_at),
            ("Play Date UTC", track.statistics.last_played_at),
            ("Skip Date", track.statistics.last_skipped_at),
        ] {
            if let Some(at) = at {
                d.insert(key.into(), Value::Date(at.into()));
            }
        }
        let path = root.join(track.location.relative_path.as_path());
        let location =
            Url::from_file_path(path).map_err(|()| "La ruta de audio no es absoluta".to_owned())?;
        d.insert("Location".into(), Value::String(location.into()));
        catalogue.insert(track.id.get().to_string(), Value::Dictionary(d));
    }
    let playlists = lists
        .iter()
        .map(|list| {
            let mut d = Dictionary::new();
            d.insert("Name".into(), Value::String(list.name.clone()));
            let items = list
                .tracks
                .iter()
                .map(|id| {
                    let mut item = Dictionary::new();
                    item.insert("Track ID".into(), Value::Integer(id.get().into()));
                    Value::Dictionary(item)
                })
                .collect();
            d.insert("Playlist Items".into(), Value::Array(items));
            Value::Dictionary(d)
        })
        .collect();
    let mut library = Dictionary::new();
    let music_folder = Url::from_directory_path(root)
        .map_err(|()| "La carpeta de biblioteca no es absoluta".to_owned())?;
    library.insert("Music Folder".into(), Value::String(music_folder.into()));
    library.insert("Major Version".into(), Value::Integer(1.into()));
    library.insert("Minor Version".into(), Value::Integer(1.into()));
    library.insert("Tracks".into(), Value::Dictionary(catalogue));
    library.insert("Playlists".into(), Value::Array(playlists));
    let mut bytes = Vec::new();
    Value::Dictionary(library)
        .to_writer_xml(&mut bytes)
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

pub fn m3u8(tracks: &[Track], root: &Path) -> Result<Vec<u8>, String> {
    let mut text = String::from("#EXTM3U\n");
    for track in tracks {
        let path = root.join(track.location.relative_path.as_path());
        let url = Url::from_file_path(&path)
            .map_err(|()| "La ruta de audio no es absoluta".to_owned())?;
        // M3U8 usa rutas absolutas UTF-8; una URI protege nombres con saltos de línea.
        let path = path
            .to_str()
            .ok_or("La ruta no se puede representar en UTF-8")?;
        let location = if path.contains(['\r', '\n']) {
            url.as_str()
        } else {
            path
        };
        let title = track
            .metadata
            .title
            .as_deref()
            .unwrap_or("")
            .replace(['\r', '\n'], " ");
        let artist = track
            .metadata
            .artist
            .as_deref()
            .unwrap_or("")
            .replace(['\r', '\n'], " ");
        let seconds = track.metadata.duration.map_or(-1, |d| d.as_secs() as i64);
        text.push_str(&format!(
            "#EXTINF:{seconds},{artist} - {title}\n{location}\n"
        ));
    }
    Ok(text.into_bytes())
}

fn text<'a>(d: &'a Dictionary, key: &str) -> Option<&'a str> {
    d.get(key)?.as_string()
}

fn local_path(value: &str, base: &Path) -> Option<PathBuf> {
    if value.starts_with("file:") {
        Url::parse(value).ok()?.to_file_path().ok()
    } else if value.contains("://") {
        None
    } else {
        Some(base.join(value))
    }
}

fn normalized(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => (),
            std::path::Component::ParentDir => {
                result.pop();
            }
            other => result.push(other),
        }
    }
    result
}

fn resolve(
    path: Option<PathBuf>,
    artist: Option<&str>,
    title: Option<&str>,
    millis: Option<u64>,
    tracks: &[Track],
    root: &Path,
) -> Option<TrackId> {
    if let Some(path) = path {
        let path = normalized(&path);
        if let Some(track) = tracks
            .iter()
            .find(|t| normalized(&root.join(t.location.relative_path.as_path())) == path)
        {
            return Some(track.id);
        }
    }
    let (artist, title, millis) = (artist?, title?, millis?);
    let artist = artist.trim().to_lowercase();
    let title = title.trim().to_lowercase();
    let mut matches = tracks.iter().filter(|t| {
        t.metadata
            .artist
            .as_ref()
            .is_some_and(|s| s.trim().to_lowercase() == artist)
            && t.metadata
                .title
                .as_ref()
                .is_some_and(|s| s.trim().to_lowercase() == title)
            && t.metadata
                .duration
                .is_some_and(|d| d.as_millis().abs_diff(u128::from(millis)) <= 1000)
    });
    let id = matches.next()?.id;
    if matches.next().is_some() {
        None
    } else {
        Some(id)
    }
}

/// No crea archivos ni pistas: resuelve solamente canciones de la biblioteca actual.
pub fn import_playlists(
    path: &Path,
    tracks: &[Track],
    root: &Path,
) -> Result<Vec<ImportedPlaylist>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let base = path.parent().unwrap_or(Path::new("/"));
    let fallback = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("xml"))
    {
        let library = Value::from_reader_xml(bytes.as_slice()).map_err(|e| e.to_string())?;
        let library = library.as_dictionary().ok_or("XML sin diccionario plist")?;
        let catalogue = library
            .get("Tracks")
            .and_then(Value::as_dictionary)
            .ok_or("XML sin Tracks")?;
        let mut resolved = BTreeMap::new();
        for (key, track) in catalogue {
            let Some(d) = track.as_dictionary() else {
                continue;
            };
            let name = text(d, "Name").unwrap_or(key).to_owned();
            let id = resolve(
                text(d, "Location").and_then(|s| local_path(s, base)),
                text(d, "Artist"),
                text(d, "Name"),
                d.get("Total Time").and_then(Value::as_unsigned_integer),
                tracks,
                root,
            );
            resolved.insert(key.clone(), (id, name));
        }
        let lists = library
            .get("Playlists")
            .and_then(Value::as_array)
            .ok_or("XML sin Playlists")?;
        let mut result = Vec::new();
        for list in lists {
            let Some(d) = list.as_dictionary() else {
                continue;
            };
            if d.get("Folder").and_then(Value::as_boolean) == Some(true) {
                continue;
            }
            let mut list = ImportedPlaylist {
                name: text(d, "Name").unwrap_or(&fallback).to_owned(),
                tracks: vec![],
                missing: vec![],
            };
            if let Some(items) = d.get("Playlist Items").and_then(Value::as_array) {
                for item in items {
                    let key = item
                        .as_dictionary()
                        .and_then(|d| d.get("Track ID"))
                        .and_then(Value::as_unsigned_integer)
                        .ok_or("Playlist Item sin Track ID")?
                        .to_string();
                    match resolved.get(&key) {
                        Some((Some(id), _)) => list.tracks.push(*id),
                        Some((None, name)) => list.missing.push(name.clone()),
                        None => list.missing.push(key),
                    }
                }
            }
            result.push(list);
        }
        Ok(result)
    } else {
        let text = std::str::from_utf8(&bytes)
            .map_err(|e| e.to_string())?
            .trim_start_matches('\u{feff}');
        let mut list = ImportedPlaylist {
            name: fallback,
            tracks: vec![],
            missing: vec![],
        };
        let mut info = None;
        for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(value) = line.strip_prefix("#EXTINF:") {
                info = value.split_once(',').and_then(|(d, n)| {
                    Some((d.parse::<u64>().ok()?.checked_mul(1000)?, n.to_owned()))
                });
                continue;
            }
            if line.starts_with('#') {
                continue;
            }
            let meta = info.take();
            let names = meta.as_ref().and_then(|(_, n)| n.split_once(" - "));
            match resolve(
                local_path(line, base),
                names.map(|n| n.0),
                names.map(|n| n.1),
                meta.as_ref().map(|m| m.0),
                tracks,
                root,
            ) {
                Some(id) => list.tracks.push(id),
                None => list.missing.push(line.to_owned()),
            }
        }
        Ok(vec![list])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};
    use sustain_domain::{
        PlayStatistics, Rating, TrackAvailability, TrackLocation, TrackMetadata, TrackRelativePath,
    };

    fn track(id: i64, path: &str) -> Track {
        Track {
            id: TrackId::new(id).expect("dato de prueba válido"),
            location: TrackLocation {
                relative_path: TrackRelativePath::new(path).expect("dato de prueba válido"),
                availability: TrackAvailability::Available,
            },
            metadata: TrackMetadata {
                title: Some("Canción <&> ñ".into()),
                artist: Some("Artista".into()),
                album_artist: Some("Grupo".into()),
                album: Some("Álbum".into()),
                genre: Some("Rock".into()),
                year: Some(2020),
                track_number: Some(3),
                duration: Some(Duration::from_millis(123456)),
                ..Default::default()
            },
            checked: false,
            rating: Rating::new(4).expect("dato de prueba válido"),
            statistics: PlayStatistics {
                play_count: 23,
                skip_count: 2,
                date_added_at: Some(UNIX_EPOCH + Duration::from_secs(1700000000)),
                last_played_at: Some(UNIX_EPOCH + Duration::from_secs(1700000300)),
                ..Default::default()
            },
            file_size_bytes: None,
            has_embedded_artwork: None,
            file_modified_at: None,
        }
    }

    #[test]
    fn xml_roundtrip_preserves_fields_order_duplicates_empty_lists_and_stable_ids() {
        let temp = tempfile::tempdir().expect("dato de prueba válido");
        let root = temp.path().join("Biblioteca de prueba");
        let a = track(7, "Grupo/Álbum/03 # canción %.flac");
        let b = track(11, "Otra.flac");
        let lists = vec![
            ExchangePlaylist {
                name: "Favoritas & más".into(),
                tracks: vec![b.id, a.id, b.id],
            },
            ExchangePlaylist {
                name: "Vacía".into(),
                tracks: vec![],
            },
        ];
        let bytes =
            itunes_xml(&[a.clone(), b.clone()], &lists, &root).expect("dato de prueba válido");
        let parsed = Value::from_reader_xml(bytes.as_slice()).expect("dato de prueba válido");
        let d = parsed.as_dictionary().expect("dato de prueba válido")["Tracks"]
            .as_dictionary()
            .expect("dato de prueba válido")["7"]
            .as_dictionary()
            .expect("dato de prueba válido");
        assert_eq!(text(d, "Name"), a.metadata.title.as_deref());
        assert_eq!(text(d, "Album Artist"), Some("Grupo"));
        assert_eq!(text(d, "Album"), Some("Álbum"));
        assert_eq!(text(d, "Genre"), Some("Rock"));
        for (key, value) in [
            ("Track ID", 7),
            ("Year", 2020),
            ("Track Number", 3),
            ("Total Time", 123456),
            ("Play Count", 23),
            ("Rating", 80),
        ] {
            assert_eq!(d[key].as_unsigned_integer(), Some(value));
        }
        assert_eq!(d["Disabled"].as_boolean(), Some(true));
        assert_eq!(
            std::time::SystemTime::from(d["Date Added"].as_date().expect("dato de prueba válido")),
            a.statistics.date_added_at.expect("dato de prueba válido")
        );
        assert_eq!(
            std::time::SystemTime::from(
                d["Play Date UTC"].as_date().expect("dato de prueba válido")
            ),
            a.statistics.last_played_at.expect("dato de prueba válido")
        );
        assert_eq!(
            Url::parse(text(d, "Location").expect("dato de prueba válido"))
                .expect("dato de prueba válido")
                .to_file_path()
                .expect("dato de prueba válido"),
            root.join(a.location.relative_path.as_path())
        );
        let reverse =
            itunes_xml(&[b.clone(), a.clone()], &lists, &root).expect("dato de prueba válido");
        let reverse = Value::from_reader_xml(reverse.as_slice()).expect("dato de prueba válido");
        assert_eq!(
            d["Persistent ID"],
            reverse.as_dictionary().expect("dato de prueba válido")["Tracks"]
                .as_dictionary()
                .expect("dato de prueba válido")["7"]
                .as_dictionary()
                .expect("dato de prueba válido")["Persistent ID"]
        );
        let path = temp.path().join("lista.xml");
        std::fs::write(&path, bytes).expect("dato de prueba válido");
        let result =
            import_playlists(&path, &[a.clone(), b], &root).expect("dato de prueba válido");
        assert_eq!(result[0].tracks, lists[0].tracks);
        assert!(result[0].missing.is_empty());
        assert!(result[1].tracks.is_empty());

        // El importador histórico usa plistlib, rel_of y epoch. Se prueba sin ejecutar main ni acceder a datos reales.
        let script = r"
import importlib.util, plistlib, sqlite3, sys
from pathlib import Path
spec = importlib.util.spec_from_file_location('importer', sys.argv[1])
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)
with open(sys.argv[2], 'rb') as f:
    lib = plistlib.load(f)
t = lib['Tracks']['7']
assert m.rel_of(t, lib['Music Folder']) == 'Grupo/Álbum/03 # canción %.flac'
assert m.epoch(t['Date Added']) == 1700000000
assert round(t['Rating'] / 20) == 4
assert lib['Playlists'][0]['Playlist Items'] == [{'Track ID':11}, {'Track ID':7}, {'Track ID':11}]
db = Path(sys.argv[2]).with_suffix('.sqlite')
con = sqlite3.connect(db)
con.executescript('''
CREATE TABLE tracks(id INTEGER PRIMARY KEY, relative_path BLOB, checked INTEGER,
play_count INTEGER DEFAULT 0, skip_count INTEGER DEFAULT 0, rating INTEGER DEFAULT 0,
last_played_at_unix INTEGER, last_skipped_at_unix INTEGER, date_added_at_unix INTEGER DEFAULT 1800000000);
CREATE TABLE playlists(id INTEGER PRIMARY KEY, name TEXT, position INTEGER);
CREATE TABLE playlist_entries(playlist_id INTEGER, track_id INTEGER, position INTEGER);
''')
for key, track in lib['Tracks'].items():
    con.execute('INSERT INTO tracks(id,relative_path) VALUES (?,?)', (int(key),m.rel_of(track,lib['Music Folder']).encode()))
con.commit()
con.close()
sys.argv = ['importer', str(db), sys.argv[2]]
m.main()
con = sqlite3.connect(db)
assert con.execute('SELECT play_count,rating,date_added_at_unix,last_played_at_unix,checked FROM tracks WHERE id=7').fetchone() == (23,4,1700000000,1700000300,0)
assert con.execute('SELECT track_id FROM playlist_entries ORDER BY position').fetchall() == [(11,), (7,), (11,)]
con.close()
";
        let importer = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../herramientas-ipod/importar_itunes_a_sustain.py");
        // Sustain300e: el importador es una herramienta interna que no forma parte de la
        // distribución pública; sin él, esta comprobación cruzada no aplica.
        if !importer.exists() {
            eprintln!("omitida: falta {}", importer.display());
            return;
        }
        let status = std::process::Command::new("python3")
            .arg("-B")
            .arg("-c")
            .arg(script)
            .arg(importer)
            .arg(&path)
            .status()
            .expect("dato de prueba válido");
        assert!(status.success());
    }

    #[test]
    fn m3u_roundtrip_relative_paths_metadata_fallback_missing_and_ambiguous() {
        let temp = tempfile::tempdir().expect("dato de prueba válido");
        let root = temp.path().join("música");
        let a = track(1, "carpeta/uno.flac");
        let path = temp.path().join("lista.m3u8");
        std::fs::write(
            &path,
            m3u8(&[a.clone(), a.clone()], &root).expect("dato de prueba válido"),
        )
        .expect("dato de prueba válido");
        assert_eq!(
            import_playlists(&path, std::slice::from_ref(&a), &root)
                .expect("dato de prueba válido")[0]
                .tracks,
            vec![a.id, a.id]
        );
        std::fs::write(&path, "\u{feff}#EXTM3U\r\nmúsica/carpeta/../carpeta/uno.flac\r\n#EXTINF:123,Artista - Canción <&> ñ\n/antigua/uno.flac\n/no/existe.flac\n").expect("dato de prueba válido");
        let result = import_playlists(&path, std::slice::from_ref(&a), &root)
            .expect("dato de prueba válido");
        assert_eq!(result[0].tracks, vec![a.id, a.id]);
        assert_eq!(result[0].missing, vec!["/no/existe.flac"]);
        let b = track(2, "duplicada.flac");
        let result = import_playlists(&path, &[a, b], &root).expect("dato de prueba válido");
        assert_eq!(result[0].tracks.len(), 1);
        assert_eq!(result[0].missing.len(), 2);
        std::fs::write(
            &path,
            "#EXTINF:18446744073709551615,Artista - Canción\n/no/existe.flac\n",
        )
        .expect("dato de prueba válido");
        assert_eq!(
            import_playlists(&path, &[], &root).expect("dato de prueba válido")[0]
                .missing
                .len(),
            1
        );
    }

    #[test]
    fn xml_reports_unknown_references_and_rejects_malformed_input() {
        let temp = tempfile::tempdir().expect("dato de prueba válido");
        let path = temp.path().join("test.xml");
        let a = track(1, "uno.flac");
        let bytes = itunes_xml(
            std::slice::from_ref(&a),
            &[ExchangePlaylist {
                name: "Sin resolver".into(),
                tracks: vec![a.id, TrackId::new(9).expect("dato de prueba válido")],
            }],
            temp.path(),
        )
        .expect("dato de prueba válido");
        std::fs::write(&path, bytes).expect("dato de prueba válido");
        assert_eq!(
            import_playlists(&path, &[], temp.path()).expect("dato de prueba válido")[0]
                .missing
                .len(),
            2
        );
        std::fs::write(&path, b"<plist>truncado").expect("dato de prueba válido");
        assert!(import_playlists(&path, &[], temp.path()).is_err());
    }
}
