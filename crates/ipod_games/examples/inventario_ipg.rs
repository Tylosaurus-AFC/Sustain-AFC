//! Inventario de una carpeta de `.ipg` en JSON (stdout): `cargo run -p sustain-ipod-games --example
//! inventario-ipg -- <carpeta> [--verificar]`. Solo lee; no extrae ni ejecuta nada.

use std::path::Path;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(dir) = args.next() else {
        eprintln!("uso: inventario-ipg <carpeta> [--verificar]");
        std::process::exit(2);
    };
    let verificar = args.any(|a| a == "--verificar");
    // .ipg y juegos ya preparados (una carpeta Games_RO o la raíz de un iPod).
    let rutas = sustain_ipod_games::biblioteca::expandir(Path::new(&dir)).expect("carpeta legible");
    let mut salida = Vec::new();
    for r in &rutas {
        let fila = match sustain_ipod_games::paquete::analizar(r) {
            Ok(p) => {
                let integridad = (verificar && r.is_file())
                    .then(|| sustain_ipod_games::paquete::verificar_integridad(Path::new(r)));
                let mut v = serde_json::to_value(&p).expect("serializable");
                v["compat_classic"] = serde_json::to_value(sustain_ipod_games::compat::veredicto(
                    sustain_ipod_games::compat::Familia::Classic,
                    &p.ids_plataforma(),
                ))
                .expect("serializable");
                if let Some(i) = integridad {
                    v["integridad"] = match i {
                        Ok(f) => serde_json::to_value(f).expect("serializable"),
                        Err(e) => serde_json::json!([e.to_string()]),
                    };
                }
                v
            }
            Err(e) => serde_json::json!({"archivo": r, "error": e.to_string()}),
        };
        salida.push(fila);
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&salida).expect("serializable")
    );
}
