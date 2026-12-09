//! Sustain300e: el grafo Genius que va a un iPod solo puede nombrar canciones que el iPod tiene.
//!
//! Sustain300e: en el nano 6G, el `Genius.itdb` puede llevar las similitudes de toda
//! la biblioteca, incluidas referencias a canciones que no están en el aparato.
//! El firmware las elige igual y muestra una "canción" vacía, sin datos y de 0:00 ("2 de
//! 25" en una Mezcla Genius). Aquí se quitan las filas de canciones ausentes y, de cada lista de similares, los ids
//! ausentes (en el mismo orden). Formato de `genius_similarities.data` (iOpenPod `codec.py`, docs/GENIUS.md):
//! `u32 bandera_zlib, u32 tamaño` + cuerpo (`u32 n` + `n × u64` Genius id + resto). Se reescribe sin comprimir.

use std::collections::{HashMap, HashSet};
use std::io::Read;

use rusqlite::{Connection, params};

// Sustain300e: semilla → candidata → cupos de todos sus artistas.
type Cupos = HashMap<i64, HashMap<u64, Vec<(String, usize)>>>;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Poda {
    pub filas_antes: usize,
    pub filas_despues: usize,
    pub similares_antes: usize,
    pub similares_despues: usize,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Quita del cuerpo de similitudes los ids que no están en `presentes`.
pub fn podar_blob<S: std::hash::BuildHasher>(
    data: &[u8],
    presentes: &HashSet<u64, S>,
) -> Option<(Vec<u8>, usize, usize)> {
    podar_blob_con(data, presentes, 32, |_| true)
}

fn podar_blob_con<S: std::hash::BuildHasher>(
    data: &[u8],
    presentes: &HashSet<u64, S>,
    limite: usize,
    mut aceptar: impl FnMut(u64) -> bool,
) -> Option<(Vec<u8>, usize, usize)> {
    let flag = u32::from_le_bytes(data.get(0..4)?.try_into().ok()?);
    let size = u32::from_le_bytes(data.get(4..8)?.try_into().ok()?) as usize;
    let body = if flag != 0 {
        let mut out = Vec::new();
        flate2::read::ZlibDecoder::new(data.get(8..)?)
            .read_to_end(&mut out)
            .ok()?;
        out
    } else {
        data.get(8..8 + size)?.to_vec()
    };
    let n = u32::from_le_bytes(body.get(0..4)?.try_into().ok()?) as usize;
    let fin = 4 + 8 * n;
    let ids: Vec<u64> = body
        .get(4..fin)?
        .chunks_exact(8)
        .map(|c| u64::from_le_bytes(c.try_into().unwrap_or([0; 8])))
        .collect();
    // Sustain300e: filtrar antes de recortar permite rellenar aparatos con biblioteca parcial.
    let quedan: Vec<u64> = ids
        .iter()
        .copied()
        .filter(|g| presentes.contains(g) && aceptar(*g))
        .take(limite)
        .collect();
    let mut nuevo = Vec::with_capacity(4 + 8 * quedan.len() + body.len() - fin);
    nuevo.extend_from_slice(&(quedan.len() as u32).to_le_bytes());
    for g in &quedan {
        nuevo.extend_from_slice(&g.to_le_bytes());
    }
    nuevo.extend_from_slice(&body[fin..]);
    let mut salida = Vec::with_capacity(8 + nuevo.len());
    salida.extend_from_slice(&0u32.to_le_bytes());
    salida.extend_from_slice(&(nuevo.len() as u32).to_le_bytes());
    salida.extend_from_slice(&nuevo);
    Some((salida, n, quedan.len()))
}

/// Copia del SQLite Genius (`Extras.itdb` del Classic / `Genius.itdb` del nano) con solo lo presente.
pub fn podar<S: std::hash::BuildHasher>(
    tablas: &[u8],
    presentes: &HashSet<u64, S>,
) -> Result<(Vec<u8>, Poda), String> {
    let path = std::env::temp_dir().join(format!(
        "sustain300e-genius-poda-{}-{}.itdb",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    std::fs::write(&path, tablas).map_err(err)?;
    let resultado = (|| {
        let conn = Connection::open(&path).map_err(err)?;
        conn.execute_batch("PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF; BEGIN")
            .map_err(err)?;
        // Sustain300e: parcial es el aparato al que le falta más del 10 % de lo exportado (el nano o el
        // shuffle). Unas pocas pistas fuera de las listas no cambian el comportamiento del Classic.
        let parcial = {
            let mut st = conn
                .prepare("SELECT genius_id FROM genius_metadata")
                .map_err(err)?;
            let ids = st.query_map([], |r| r.get::<_, i64>(0)).map_err(err)?;
            let (mut total, mut faltan) = (0usize, 0usize);
            for id in ids {
                total += 1;
                faltan += usize::from(!presentes.contains(&(id.map_err(err)? as u64)));
            }
            faltan * 10 > total
        };
        let tiene_afines: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='sustain_afines')",
                [],
                |r| r.get(0),
            )
            .map_err(err)?;
        let mut afines: HashMap<i64, HashSet<u64>> = HashMap::new();
        if parcial && tiene_afines {
            let mut st = conn
                .prepare("SELECT semilla, candidata FROM sustain_afines")
                .map_err(err)?;
            let filas = st
                .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
                .map_err(err)?;
            for fila in filas {
                let (s, c) = fila.map_err(err)?;
                if presentes.contains(&(s as u64)) && presentes.contains(&(c as u64)) {
                    afines.entry(s).or_default().insert(c as u64);
                }
            }
        }
        if parcial {
            conn.execute(
                "UPDATE genius_config SET default_num_results=25, min_num_results=15",
                [],
            )
            .map_err(err)?;
        }
        // Sustain300e: los cupos incluyen a todos los colaboradores, calculados por el motor.
        // Las reservas antiguas ya estaban limitadas y no traen esta tabla.
        let tiene_cupos = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='sustain_cupos')",
                [],
                |r| r.get::<_, bool>(0),
            )
            .map_err(err)?;
        let mut cupos = Cupos::new();
        if tiene_cupos {
            let mut st = conn
                .prepare("SELECT semilla, candidata, artista, tope FROM sustain_cupos")
                .map_err(err)?;
            let filas = st
                .query_map([], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                })
                .map_err(err)?;
            for fila in filas {
                let (s, c, a, t) = fila.map_err(err)?;
                if !presentes.contains(&(s as u64)) || !presentes.contains(&(c as u64)) {
                    continue;
                }
                cupos
                    .entry(s)
                    .or_default()
                    .entry(c as u64)
                    .or_default()
                    .push((a, usize::try_from(t).unwrap_or(0)));
            }
        }
        let mut poda = Poda::default();
        let filas: Vec<(i64, Vec<u8>)> = {
            let mut st = conn
                .prepare("SELECT genius_id, data FROM genius_similarities")
                .map_err(err)?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(err)?
                .filter_map(Result::ok)
                .collect()
        };
        poda.filas_antes = filas.len();
        for (gid, data) in filas {
            if !presentes.contains(&(gid as u64)) {
                conn.execute(
                    "DELETE FROM genius_similarities WHERE genius_id = ?1",
                    [gid],
                )
                .map_err(err)?;
                continue;
            }
            let mut cuenta: HashMap<&str, usize> = HashMap::new();
            let reglas = cupos.get(&gid);
            let mut incompleto = false;
            let Some((nuevo, antes, despues)) =
                podar_blob_con(&data, presentes, if parcial { 25 } else { 32 }, |c| {
                    // Exportaciones antiguas sin evidencia requieren regenerar Genius.
                    if parcial
                        && (c == gid as u64
                            || !afines.get(&gid).is_some_and(|ids| ids.contains(&c)))
                    {
                        return false;
                    }
                    if !tiene_cupos {
                        return true;
                    }
                    let Some(arts) = reglas.and_then(|r| r.get(&c)) else {
                        incompleto = true;
                        return false;
                    };
                    if arts
                        .iter()
                        .any(|(a, t)| cuenta.get(a.as_str()).copied().unwrap_or(0) >= *t)
                    {
                        return false;
                    }
                    for (a, _) in arts {
                        *cuenta.entry(a.as_str()).or_default() += 1;
                    }
                    true
                })
            else {
                return Err(format!("similitudes de {gid} con formato inesperado"));
            };
            if incompleto {
                return Err(format!("cupos incompletos para {gid}"));
            }
            poda.similares_antes += antes;
            if parcial && despues < 15 {
                conn.execute(
                    "DELETE FROM genius_similarities WHERE genius_id = ?1",
                    [gid],
                )
                .map_err(err)?;
                continue;
            }
            poda.similares_despues += despues;
            poda.filas_despues += 1;
            conn.execute(
                "UPDATE genius_similarities SET data = ?2 WHERE genius_id = ?1",
                params![gid, nuevo],
            )
            .map_err(err)?;
        }
        let ausentes: Vec<i64> = {
            let mut st = conn
                .prepare("SELECT genius_id FROM genius_metadata")
                .map_err(err)?;
            st.query_map([], |r| r.get(0))
                .map_err(err)?
                .filter_map(Result::ok)
                .collect()
        };
        for gid in ausentes
            .into_iter()
            .filter(|g| !presentes.contains(&(*g as u64)))
        {
            conn.execute("DELETE FROM genius_metadata WHERE genius_id = ?1", [gid])
                .map_err(err)?;
        }
        conn.execute_batch("DROP TABLE IF EXISTS sustain_cupos; DROP TABLE IF EXISTS sustain_afines; COMMIT; VACUUM")
            .map_err(err)?;
        conn.close().map_err(|(_, e)| err(e))?;
        let bytes = std::fs::read(&path).map_err(err)?;
        Ok((bytes, poda))
    })();
    let _ = std::fs::remove_file(&path);
    resultado
}

fn temporal(nombre: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "sustain300e-genius-{nombre}-{}-{}.itdb",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ))
}

/// Las listas de similares de un SQLite Genius, por Genius id (para pruebas y herramientas).
pub fn leer(tablas: &[u8]) -> Result<Vec<(u64, Vec<u64>)>, String> {
    let path = temporal("leer");
    std::fs::write(&path, tablas).map_err(err)?;
    let r = (|| {
        let conn = Connection::open(&path).map_err(err)?;
        let mut st = conn
            .prepare("SELECT genius_id, data FROM genius_similarities ORDER BY genius_id")
            .map_err(err)?;
        let filas: Vec<(i64, Vec<u8>)> = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?
            .filter_map(Result::ok)
            .collect();
        filas
            .into_iter()
            .map(|(g, d)| {
                let n = u32::from_le_bytes(d.get(8..12).ok_or("corto")?.try_into().map_err(err)?)
                    as usize;
                let ids = d
                    .get(12..12 + 8 * n)
                    .ok_or("corto")?
                    .chunks_exact(8)
                    .map(|c| u64::from_le_bytes(c.try_into().unwrap_or([0; 8])))
                    .collect();
                Ok((g as u64, ids))
            })
            .collect::<Result<Vec<_>, String>>()
    })();
    let _ = std::fs::remove_file(&path);
    r
}

/// Un SQLite Genius mínimo (tablas `genius_metadata` y `genius_similarities` sin comprimir), para pruebas.
pub fn tablas_de_prueba(similares: &[(u64, &[u64])]) -> Vec<u8> {
    let path = temporal("prueba");
    let bytes = (|| {
        let c = Connection::open(&path).ok()?;
        c.execute_batch(
            "CREATE TABLE genius_config (id INTEGER NOT NULL PRIMARY KEY, version INTEGER UNIQUE, default_num_results INTEGER, min_num_results INTEGER, data BLOB);
             CREATE TABLE genius_metadata (genius_id INTEGER NOT NULL PRIMARY KEY, version INTEGER, data BLOB);
             CREATE TABLE genius_similarities (genius_id INTEGER NOT NULL PRIMARY KEY, version INTEGER, data BLOB);",
        )
        .ok()?;
        for (g, ids) in similares {
            let mut body = (ids.len() as u32).to_le_bytes().to_vec();
            for i in *ids {
                body.extend_from_slice(&i.to_le_bytes());
            }
            let mut data = 0u32.to_le_bytes().to_vec();
            data.extend_from_slice(&(body.len() as u32).to_le_bytes());
            data.extend_from_slice(&body);
            c.execute(
                "INSERT INTO genius_metadata VALUES (?1, 1, x'00')",
                [*g as i64],
            )
            .ok()?;
            c.execute(
                "INSERT INTO genius_similarities VALUES (?1, 1, ?2)",
                params![*g as i64, data],
            )
            .ok()?;
        }
        drop(c);
        std::fs::read(&path).ok()
    })();
    let _ = std::fs::remove_file(&path);
    bytes.unwrap_or_default()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn blob(ids: &[u64], comprimido: bool) -> Vec<u8> {
        let mut body = (ids.len() as u32).to_le_bytes().to_vec();
        for i in ids {
            body.extend_from_slice(&i.to_le_bytes());
        }
        let datos = if comprimido {
            use std::io::Write;
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            z.write_all(&body).unwrap();
            z.finish().unwrap()
        } else {
            body.clone()
        };
        let mut out = u32::from(comprimido).to_le_bytes().to_vec();
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&datos);
        out
    }

    #[test]
    fn parcial_solo_afines_con_minimo_y_maximo_sin_cambiar_completa() {
        let ids: Vec<u64> = (2..=100).collect();
        for cantidad in [14usize, 15, 25, 30] {
            for comprimido in [false, true] {
                let path = temporal("afines");
                std::fs::write(&path, tablas_de_prueba(&[(1, &ids), (999, &[])])).unwrap();
                let c = Connection::open(&path).unwrap();
                c.execute_batch(
                    "CREATE TABLE sustain_afines (semilla INTEGER, candidata INTEGER);
                    CREATE TABLE sustain_cupos (semilla INTEGER, candidata INTEGER, artista TEXT, tope INTEGER);
                    INSERT INTO genius_config VALUES (1, 2, 25, 10, x'00')",
                )
                .unwrap();
                c.execute(
                    "UPDATE genius_similarities SET data=?1 WHERE genius_id=1",
                    [blob(&ids, comprimido)],
                )
                .unwrap();
                for id in &ids {
                    c.execute(
                        "INSERT INTO sustain_cupos VALUES (1, ?1, ?2, 2)",
                        params![*id as i64, format!("a{id}")],
                    )
                    .unwrap();
                }
                // La reserva profunda empieza con muchas presentes pero ajenas.
                for id in 60..60 + cantidad as i64 {
                    c.execute("INSERT INTO sustain_afines VALUES (1, ?1)", [id])
                        .unwrap();
                }
                drop(c);
                let bytes = std::fs::read(&path).unwrap();
                for completa in [false, true] {
                    let mut presentes: HashSet<u64> = (1..=100).collect();
                    if completa {
                        presentes.insert(999);
                    }
                    let (salida, _) = podar(&bytes, &presentes).unwrap();
                    let filas = leer(&salida).unwrap();
                    let semilla = filas.iter().find(|(g, _)| *g == 1);
                    if completa {
                        assert_eq!(semilla.unwrap().1, (2..34).collect::<Vec<_>>());
                    } else if cantidad < 15 {
                        assert!(semilla.is_none());
                    } else {
                        assert_eq!(
                            semilla.unwrap().1,
                            (60..60 + cantidad.min(25) as u64).collect::<Vec<_>>()
                        );
                    }
                    std::fs::write(&path, salida).unwrap();
                    let c = Connection::open(&path).unwrap();
                    let auxiliares: i64 = c
                        .query_row(
                            "SELECT count(*) FROM sqlite_master WHERE name IN ('sustain_cupos', 'sustain_afines')",
                            [],
                            |r| r.get(0),
                        )
                        .unwrap();
                    assert_eq!(auxiliares, 0);
                    let minimo: i64 = c
                        .query_row("SELECT min_num_results FROM genius_config", [], |r| {
                            r.get(0)
                        })
                        .unwrap();
                    assert_eq!(minimo, if completa { 10 } else { 15 });
                }
                std::fs::remove_file(path).unwrap();
            }
        }
    }

    #[test]
    fn cupos_por_aparato_cuentan_colaboraciones_y_no_viajan_al_ipod() {
        let ids: Vec<u64> = (2..=60).collect();
        let path = temporal("cupos");
        std::fs::write(&path, tablas_de_prueba(&[(1, &ids)])).unwrap();
        let c = Connection::open(&path).unwrap();
        c.execute_batch("CREATE TABLE sustain_cupos (semilla INTEGER, candidata INTEGER, artista TEXT, tope INTEGER)")
            .unwrap();
        for id in &ids {
            // Primeras diez propias; después, artistas distintos para rellenar hasta 32.
            let art = if *id <= 11 {
                "propio".to_owned()
            } else {
                format!("otro{id}")
            };
            c.execute(
                "INSERT INTO sustain_cupos VALUES (1, ?1, ?2, ?3)",
                params![*id as i64, art, if *id <= 11 { 5 } else { 2 }],
            )
            .unwrap();
            if (7..=9).contains(id) {
                c.execute(
                    "INSERT INTO sustain_cupos VALUES (1, ?1, 'invitado', 2)",
                    [*id as i64],
                )
                .unwrap();
            }
        }
        drop(c);
        let bytes = std::fs::read(&path).unwrap();
        let todos: HashSet<u64> = (1..=60).collect();
        let parcial: HashSet<u64> = std::iter::once(1).chain(7..=60).collect();
        for (presentes, propias) in [(todos, vec![2, 3, 4, 5, 6]), (parcial, vec![7, 8, 10, 11])] {
            let (salida, _) = podar(&bytes, &presentes).unwrap();
            let filas = leer(&salida).unwrap();
            assert_eq!(filas[0].1.len(), 32);
            assert_eq!(
                filas[0]
                    .1
                    .iter()
                    .copied()
                    .filter(|g| *g <= 11)
                    .collect::<Vec<_>>(),
                propias
            );
            std::fs::write(&path, salida).unwrap();
            let c = Connection::open(&path).unwrap();
            let auxiliares: i64 = c
                .query_row(
                    "SELECT count(*) FROM sqlite_master WHERE name='sustain_cupos'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(auxiliares, 0);
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn reserva_profunda_se_filtra_antes_del_limite() {
        let ids: Vec<u64> = (1..=200).collect();
        for comprimido in [false, true] {
            for presentes in [(1..=200).collect::<HashSet<u64>>(), (100..=140).collect()] {
                let (salida, antes, despues) =
                    podar_blob(&blob(&ids, comprimido), &presentes).unwrap();
                let esperados: Vec<u64> = ids
                    .iter()
                    .copied()
                    .filter(|g| presentes.contains(g))
                    .take(32)
                    .collect();
                assert_eq!(antes, 200);
                assert_eq!(despues, 32);
                assert_eq!(salida, blob(&esperados, false));
            }
        }
    }

    #[test]
    fn quita_filas_y_similares_ausentes_en_orden() {
        let dir = std::env::temp_dir().join(format!("poda-prueba-{}.itdb", std::process::id()));
        let _ = std::fs::remove_file(&dir);
        let c = Connection::open(&dir).unwrap();
        c.execute_batch(
            "CREATE TABLE genius_config (default_num_results INTEGER, min_num_results INTEGER);
             CREATE TABLE genius_metadata (genius_id INTEGER NOT NULL PRIMARY KEY, version INTEGER, data BLOB);
             CREATE TABLE genius_similarities (genius_id INTEGER NOT NULL PRIMARY KEY, version INTEGER, data BLOB);",
        )
        .unwrap();
        for g in [1i64, 2, 3] {
            c.execute("INSERT INTO genius_metadata VALUES (?1, 1, x'00')", [g])
                .unwrap();
        }
        c.execute(
            "INSERT INTO genius_similarities VALUES (1, 1, ?1)",
            [blob(&[9, 2, 8, 3], true)],
        )
        .unwrap();
        c.execute(
            "INSERT INTO genius_similarities VALUES (2, 1, ?1)",
            [blob(&[1], false)],
        )
        .unwrap();
        c.execute(
            "INSERT INTO genius_similarities VALUES (3, 1, ?1)",
            [blob(&[1, 2], false)],
        )
        .unwrap();
        drop(c);
        let bytes = std::fs::read(&dir).unwrap();
        std::fs::remove_file(&dir).unwrap();
        let presentes: HashSet<u64> = [1, 2].into_iter().collect();
        let (podado, poda) = podar(&bytes, &presentes).unwrap();
        assert_eq!(
            poda,
            Poda {
                filas_antes: 3,
                filas_despues: 0,
                similares_antes: 5,
                similares_despues: 0
            }
        );
        let ruta = std::env::temp_dir().join(format!("poda-leer-{}.itdb", std::process::id()));
        std::fs::write(&ruta, podado).unwrap();
        let c = Connection::open(&ruta).unwrap();
        let filas: i64 = c
            .query_row("SELECT count(*) FROM genius_similarities", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            filas, 0,
            "una reserva antigua parcial no certifica afinidad"
        );
        let meta: i64 = c
            .query_row("SELECT count(*) FROM genius_metadata", [], |r| r.get(0))
            .unwrap();
        assert_eq!(meta, 2);
        drop(c);
        std::fs::remove_file(&ruta).unwrap();
    }
}
