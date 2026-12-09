// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Tylosaurus-AFC

//! Sustain300e: la salida pública de Python debe ser legible e idéntica al motor de la app.

use std::path::Path;
use std::process::Command;

#[test]
fn cadena_publica_sin_red_y_equivalencia_con_python() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tools = root.join("tools/genius");
    let temp = tempfile::tempdir().expect("carpeta de prueba");
    let db = temp.path().join("library.sqlite");
    assert!(
        Command::new("python3")
            .arg(tools.join("tests/biblioteca.py"))
            .arg(&db)
            .status()
            .expect("crear biblioteca ficticia")
            .success()
    );
    let run = |script: &str, args: &[&str]| {
        let out = Command::new("python3")
            .arg(tools.join(script))
            .args(args)
            .env("SUSTAIN_GENIUS_DATA_DIR", temp.path())
            .env("SUSTAIN_GENIUS_DATABASE", &db)
            .env("SUSTAIN_GENIUS_CACHE_DIR", temp.path().join("cache"))
            .env("SUSTAIN_GENIUS_CONFIG_DIR", temp.path().join("config"))
            .output()
            .expect("ejecutar Python");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run("genius_actualizar.py", &["--offline"]);
    let generated = temp.path().join("genius-datos.json");
    let motor = sustain_genius::Motor::cargar(&generated).expect("leer JSON generado");
    assert_eq!(motor.len(), 36);
    assert!(motor.contiene(1));
    assert!(!motor.candidatas(1).is_empty());
    run("genius_datos.py", &["--referencias", "12"]);
    let motor = sustain_genius::Motor::cargar(&generated).expect("leer referencias Python");
    assert_eq!(motor.referencias().len(), 12);
    for reference in motor.referencias() {
        assert_eq!(motor.candidatas(reference.semilla), reference.candidatas);
        assert_eq!(motor.lista(reference.semilla, 25), reference.lista);
    }
}
