//! Mide tiempos de precálculo, generación de grafo y listas de Genius v2.1 vs v3.
//! Uso: benchmark_v3 <genius-datos.json> [semilla_id]
#![allow(clippy::unwrap_used, clippy::print_stdout)]

use std::path::Path;
use std::time::Instant;

use sustain_genius::Motor;
use sustain_genius::v3::OpcionesV3;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let ruta = Path::new(&args[1]);
    let t0 = Instant::now();
    let motor = Motor::cargar(ruta).unwrap();
    println!(
        "Carga JSON ({} pistas): {:.3}s",
        motor.len(),
        t0.elapsed().as_secs_f64()
    );

    let seed = args
        .get(2)
        .and_then(|s| s.parse::<i64>().ok())
        .or_else(|| motor.referencias().first().map(|r| r.semilla))
        .or_else(|| (1..=100_000).find(|&id| motor.contiene(id)))
        .unwrap();

    let t_v2_uno = Instant::now();
    let _ = motor.lista(seed, 25);
    println!(
        "v2.1 una lista (25, semilla {seed}): {:.3}s",
        t_v2_uno.elapsed().as_secs_f64()
    );

    let t_prep_sin = Instant::now();
    let opts_sin = OpcionesV3 {
        csls_alpha: 0.0,
        ..OpcionesV3::default()
    };
    let idx_sin = motor.preparar_v3(&opts_sin);
    println!(
        "v3 preparar_v3 (sin CSLS): {:.3}s",
        t_prep_sin.elapsed().as_secs_f64()
    );

    let t_v3_sin = Instant::now();
    let _ = motor.lista_v3(seed, 25, 0, &idx_sin);
    println!(
        "v3 lista_v3 (25, sin CSLS): {:.3}s",
        t_v3_sin.elapsed().as_secs_f64()
    );

    let t_prep = Instant::now();
    let idx = motor.preparar_v3(&OpcionesV3::default());
    println!(
        "v3 preparar_v3 (con CSLS k=20): {:.3}s",
        t_prep.elapsed().as_secs_f64()
    );

    let t_v3_uno = Instant::now();
    let _ = motor.lista_v3(seed, 25, 0, &idx);
    println!(
        "v3 lista_v3 (25, con CSLS): {:.3}s",
        t_v3_uno.elapsed().as_secs_f64()
    );

    let t_v3_50 = Instant::now();
    let _ = motor.lista_v3(seed, 50, 0, &idx);
    println!(
        "v3 lista_v3 (50, con CSLS): {:.3}s",
        t_v3_50.elapsed().as_secs_f64()
    );

    let t_grafo = Instant::now();
    let g = motor.grafo_completo_v3(&idx);
    println!(
        "v3 grafo_completo_v3 ({} pistas): {:.3}s",
        g.len(),
        t_grafo.elapsed().as_secs_f64()
    );
}
