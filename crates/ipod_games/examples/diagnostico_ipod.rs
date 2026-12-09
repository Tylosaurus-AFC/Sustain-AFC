//! Diagnóstico de solo lectura de un iPod montado: identidad, IC-Info.sidb (sin descifrar), juegos, cuentas
//! exigidas, coincidencia con la colección de iOpenPod y huella de las zonas protegidas.
//! `diagnostico-ipod <raíz del iPod> [game-downloads.json] [registro.jsonl]`. No escribe en el iPod.

use std::path::Path;

fn main() {
    let mut a = std::env::args().skip(1);
    let Some(raiz) = a.next() else {
        eprintln!("uso: diagnostico-ipod <raíz del iPod> [game-downloads.json] [registro.jsonl]");
        std::process::exit(2);
    };
    let raiz = Path::new(&raiz);
    let catalogo = a
        .next()
        .and_then(|c| sustain_ipod_games::autorizacion::catalogo_iopenpod(Path::new(&c)));
    let registro = a.next();
    let d = sustain_ipod_games::autorizacion::diagnosticar(raiz, catalogo.as_ref())
        .expect("diagnóstico");
    let estado = sustain_ipod_games::dispositivo::escanear(raiz).expect("escaneo");
    let huella = sustain_ipod_games::huella::tomar(raiz).expect("huella");
    let pendientes = sustain_ipod_games::operaciones::pendientes(raiz);
    if let Some(r) = registro {
        sustain_ipod_games::autorizacion::registrar(Path::new(&r), "diagnostico-fisico", &d, "")
            .expect("registro");
    }
    let salida = serde_json::json!({
        "diagnostico": d,
        "juegos": estado.juegos,
        "carpetas_partidas": estado.carpetas_partidas,
        "restos_preparacion": estado.restos_preparacion,
        "desinstalaciones_pendientes": pendientes,
        "zonas_protegidas": { "archivos": huella.len(), "bytes": huella.values().filter(|(t, _)| *t != u64::MAX).map(|(t, _)| t).sum::<u64>() },
    });
    println!("{}", serde_json::to_string_pretty(&salida).expect("json"));
    // La huella completa, aparte, para comparar antes/después (`--huella archivo`).
    if let Ok(p) = std::env::var("HUELLA") {
        std::fs::write(p, serde_json::to_vec_pretty(&huella).expect("json"))
            .expect("escribir huella");
    }
}
