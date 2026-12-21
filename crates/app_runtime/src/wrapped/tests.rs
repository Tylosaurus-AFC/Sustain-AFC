// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::unwrap_used, clippy::panic)]

use super::*;
use std::io::{Read, Write};

/// `fixture.csv` + `esperado.json`: la salida real de `tools/generar_datos.py` (el generador original de la web,
/// no distribuido) sobre ese CSV, guardada aquí. Si el script cambia, hay que regenerar los dos.
const CSV: &str = include_str!("fixture.csv");
const ESPERADO: &str = include_str!("esperado.json");

fn escuchas_del_csv() -> Vec<Escucha> {
    CSV.lines()
        .skip(1)
        .map(|l| {
            let mut c = csv_campos(l).into_iter();
            Escucha {
                ts: c.next().unwrap().parse().unwrap(),
                artista: c.next().unwrap(),
                pista: c.next().unwrap(),
                album: c.next().unwrap(),
                cliente: "lastfm".into(),
                duracion: 0,
            }
        })
        .collect()
}

/// CSV mínimo: el fixture solo usa comillas para campos con coma.
fn csv_campos(l: &str) -> Vec<String> {
    let (mut campos, mut actual, mut comillas) = (Vec::new(), String::new(), false);
    for ch in l.chars() {
        match ch {
            '"' => comillas = !comillas,
            ',' if !comillas => campos.push(std::mem::take(&mut actual)),
            _ => actual.push(ch),
        }
    }
    campos.push(actual);
    campos
}

#[test]
fn salida_igual_a_la_del_script_python() {
    let mut obtenido = construir_json(escuchas_del_csv(), "x", 0);
    let mut esperado: Value = serde_json::from_str(ESPERADO).unwrap();
    for v in [&mut obtenido, &mut esperado] {
        v["meta"]["generado"] = json!(0);
        v["meta"]["fuente"] = json!("x");
    }
    assert_eq!(obtenido, esperado);
}

#[test]
fn normaliza_como_el_script() {
    assert_eq!(normalizar("Café Tacvba"), "cafe tacvba");
    assert_eq!(normalizar("ERES (Remastered 2005)"), "eres");
    assert_eq!(normalizar("De Música Ligera - feat. X"), "de musica ligera");
    assert_eq!(normalizar("Soñé [en vivo]"), "sone");
    assert_eq!(normalizar("Song Version 2"), "song");
    assert_eq!(normalizar("Without You"), "without you");
    assert_eq!(normalizar("¡¿?!"), "");
}

fn base_de_prueba(dir: &Path) -> std::path::PathBuf {
    let ruta = dir.join("sustain.sqlite");
    let c = Connection::open(&ruta).unwrap();
    c.execute_batch(
        "CREATE TABLE tracks (id INTEGER PRIMARY KEY, title TEXT, artist TEXT, album TEXT, duration_seconds INTEGER);
         CREATE TABLE play_events (id INTEGER PRIMARY KEY, track_id INTEGER NOT NULL, played_at_unix INTEGER NOT NULL, source TEXT NOT NULL, play_count INTEGER NOT NULL DEFAULT 1);
         INSERT INTO tracks VALUES (1,'Eres','Café Tacvba','Re',200),(2,'Matador','Los Fabulosos Cadillacs',NULL,NULL);
         INSERT INTO play_events (track_id,played_at_unix,source,play_count) VALUES (1,1000000,'laptop',1),(1,2000000,'ipod',3),(2,3000000,'laptop',1);",
    )
    .unwrap();
    ruta
}

#[test]
fn lee_play_events_con_fechas_reales_y_repeticiones_escalonadas() {
    let dir = tempfile::tempdir().unwrap();
    let base = base_de_prueba(dir.path());
    let filas = leer_escuchas(&base).unwrap();
    let tiempos: Vec<i64> = filas.iter().map(|f| f.ts).collect();
    assert_eq!(
        tiempos,
        [1_000_000, 1_999_600, 1_999_800, 2_000_000, 3_000_000]
    );
    assert_eq!(filas[1].cliente, "iPod");
    assert_eq!(filas[0].cliente, "Laptop");
    assert_eq!(filas[4].duracion, 0);
    let valor = construir_json(filas, "t", 1);
    assert_eq!(valor["meta"]["total"], 5);
    assert_eq!(valor["clientes"], json!(["Laptop", "iPod"]));
    assert_eq!(valor["pistas"][0], json!([0, "Eres", "Re", 200]));
}

#[test]
fn base_sin_historial_da_error_claro_y_no_se_modifica() {
    let dir = tempfile::tempdir().unwrap();
    let ruta = dir.path().join("vacia.sqlite");
    Connection::open(&ruta)
        .unwrap()
        .execute_batch("CREATE TABLE x(a)")
        .unwrap();
    let antes = std::fs::read(&ruta).unwrap();
    assert!(leer_escuchas(&ruta).is_err());
    assert_eq!(antes, std::fs::read(&ruta).unwrap());
}

fn pedir(direccion: SocketAddr, ruta: &str) -> String {
    let mut s = TcpStream::connect(direccion).unwrap();
    write!(s, "GET {ruta} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let mut r = String::new();
    s.read_to_string(&mut r).unwrap();
    r
}

#[test]
fn servidor_local_sirve_web_datos_y_404() {
    let (oyente, dir) = abrir_oyente().unwrap();
    assert!(dir.ip().is_loopback());
    let datos = Contenido {
        escuchas: "{\"ok\":1}".into(),
        artistas: "{\"a\":1}".into(),
        imagenes: HashMap::from([("img/artistas/0".to_owned(), ("image/png", vec![1, 2, 3]))]),
        ..Default::default()
    };
    let hilo = std::thread::spawn(move || servir(&oyente, &datos, Some(8)));
    let _ociosa = TcpStream::connect(dir).unwrap(); // como la conexión de reserva de Chrome
    let index = pedir(dir, "/");
    assert!(index.starts_with("HTTP/1.1 200"));
    assert!(index.contains("WRAPPED") && index.contains("fetch('ping'"));
    assert!(pedir(dir, "/data/escuchas.json").ends_with("{\"ok\":1}"));
    assert!(pedir(dir, "/js/app.js").contains("200 OK"));
    assert!(pedir(dir, "/data/artistas.json").ends_with("{\"a\":1}"));
    let imagen = pedir(dir, "/img/artistas/0");
    assert!(imagen.contains("Content-Type: image/png") && imagen.starts_with("HTTP/1.1 200"));
    assert!(pedir(dir, "/img/artistas/99").starts_with("HTTP/1.1 404"));
    assert!(pedir(dir, "/ping").starts_with("HTTP/1.1 204"));
    hilo.join().unwrap().unwrap();
}

#[test]
fn clave_web_coincide_con_snorm_de_la_web() {
    assert_eq!(clave_web("Café Tacvba"), "cafe tacvba");
    assert_eq!(clave_web("  División Mínúscula!! "), "division minuscula");
}

#[test]
fn idioma_se_deduce_del_codigo_de_locale() {
    assert_eq!(Idioma::desde_codigo("es_MX.UTF-8"), Idioma::Espanol);
    assert_eq!(Idioma::desde_codigo("es"), Idioma::Espanol);
    assert_eq!(Idioma::desde_codigo("es-419"), Idioma::Espanol);
    assert_eq!(Idioma::desde_codigo("es_ES:en"), Idioma::Espanol);
    assert_eq!(Idioma::desde_codigo("en_US.UTF-8"), Idioma::Ingles);
    assert_eq!(Idioma::desde_codigo("fr_FR"), Idioma::Ingles);
    assert_eq!(Idioma::desde_codigo("C"), Idioma::Ingles);
    assert_eq!(Idioma::desde_codigo(""), Idioma::Ingles);
}

/// Cada línea en inglés de la tabla debe existir tal cual en el recurso: si alguien cambia el
/// texto en inglés sin actualizar `i18n/es.json`, esta prueba falla en vez de dejar la web a medias.
#[test]
fn tabla_es_coincide_con_las_lineas_en_ingles() {
    let tabla = tabla_es();
    assert!(!tabla.is_empty());
    for (archivo, pares) in tabla {
        let (_, _, cuerpo) = RECURSOS
            .iter()
            .find(|r| r.0 == archivo)
            .unwrap_or_else(|| panic!("recurso desconocido en la tabla: {archivo}"));
        let texto = String::from_utf8_lossy(cuerpo).replace("\r\n", "\n");
        let lineas: std::collections::HashSet<&str> = texto.split('\n').collect();
        for (en, es) in pares {
            assert!(
                lineas.contains(en.as_str()),
                "{archivo}: la línea en inglés ya no existe: {en}"
            );
            assert!(!es.is_empty());
            assert!(
                !es.contains("RESONANCIA") && !es.contains("America/Mexico_City"),
                "{archivo}: marca o zona fija heredada: {es}"
            );
        }
    }
}

#[test]
fn web_en_espanol_traduce_y_la_en_ingles_queda_igual() {
    let es = Contenido {
        idioma: Idioma::Espanol,
        ..Default::default()
    };
    let en = Contenido::default();
    for ruta in [
        "/",
        "/js/laminas.js",
        "/js/laminas2.js",
        "/js/datos.js",
        "/js/app.js",
    ] {
        let (_, _, cuerpo_es) = responder(ruta, &es);
        let (_, _, cuerpo_en) = responder(ruta, &en);
        assert_ne!(cuerpo_es, cuerpo_en, "{ruta} sin traducir");
    }
    let index = String::from_utf8(responder("/", &es).2).unwrap();
    assert!(index.contains("<html lang=\"es\">") && index.contains("Tu archivo musical"));
    assert!(index.contains("WRAPPED") && !index.contains("RESONANCIA"));
    let index_en = String::from_utf8(responder("/", &en).2).unwrap();
    assert!(index_en.contains("<html lang=\"en\">") && index_en.contains("YOUR LISTENING ARCHIVE"));
    // lo que no es texto (estilos, fuentes) se sirve igual
    assert_eq!(
        responder("/css/estilo.css", &es).2,
        responder("/css/estilo.css", &en).2
    );
    // la hora y el calendario siguen la zona del navegador, no una fija
    let datos = String::from_utf8(responder("/js/datos.js", &es).2).unwrap();
    assert!(datos.contains("const TZ = undefined") && datos.contains("\"es-MX\""));
    assert!(!datos.contains("Mexico_City"));
}
