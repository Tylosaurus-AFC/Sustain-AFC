//! Instala un juego (`.ipg` o carpeta preparada) en un iPod montado con las mismas garantías que la ventana Juegos:
//! compatibilidad por familia leída del iPod (desconocido = no se instala), espacio, atómico, Manifest al final.
//! `instalar-juego <raíz del iPod> <juego>`. Exige `SUSTAIN300E_PERMITIR_ESCRIBIR_IPOD=1`.

use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [raiz, juego] = a.as_slice() else {
        eprintln!("uso: instalar-juego <raíz del iPod> <juego>");
        std::process::exit(2);
    };
    if std::env::var_os("SUSTAIN300E_PERMITIR_ESCRIBIR_IPOD").is_none_or(|v| v != "1") {
        eprintln!("escritura del iPod desactivada (SUSTAIN300E_PERMITIR_ESCRIBIR_IPOD)");
        std::process::exit(3);
    }
    let raiz = Path::new(raiz);
    let Some(familia) = sustain_ipod_games::autorizacion::identidad(raiz).familia() else {
        eprintln!("iPod desconocido: no se instala nada");
        std::process::exit(4);
    };
    let op = sustain_ipod_games::operaciones::Opciones {
        familia: Some(familia),
        ..Default::default()
    };
    match sustain_ipod_games::operaciones::instalar(raiz, Path::new(juego), &op) {
        Ok(i) => println!(
            "instalado {} ({}): {} archivos, {} bytes",
            i.nombre, i.guid, i.archivos, i.bytes
        ),
        Err(e) => {
            eprintln!("no instalado: {e}");
            std::process::exit(1);
        }
    }
}
