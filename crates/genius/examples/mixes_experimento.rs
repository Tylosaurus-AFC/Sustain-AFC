//! Experimento de Genius Mixes con la biblioteca real (docs/GENIUS-MIXES.md).
//! Uso: mixes_experimento <genius-datos.json> <genius-historial.json> [salida.json]
//! Mide la deriva por posición (firmware vs Sustain anclado), calibra los pesos de la selección y escribe la
//! selección de 12 con semillas y mosaicos.
#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::print_stderr)]

use std::path::Path;
use std::time::Instant;

use serde::Deserialize;
use sustain_genius::Motor;
use sustain_genius::mixes::{
    Contexto, Historial, MAXIMO_CLASSIC, PesosSeleccion, Preferencias, elegir,
};

#[derive(Deserialize)]
struct Archivo {
    ahora: i64,
    pistas: Vec<Historial>,
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let t = Instant::now();
    let motor = Motor::cargar(Path::new(&a[1])).unwrap();
    let h: Archivo = serde_json::from_slice(&std::fs::read(&a[2]).unwrap()).unwrap();
    let grafo = motor.grafo_completo();
    println!(
        "pistas {} · grafo en {:.1}s",
        motor.len(),
        t.elapsed().as_secs_f64()
    );
    let mut ctx = Contexto::new(&motor, &grafo, h.pistas, h.ahora);
    let defs = ctx.definiciones(20);
    // Deriva en el firmware según cómo se eligen las semillas (exponente del "interior").
    println!("exp_interior -> retención media firmware (mixes de identidad) · por tipo");
    for e in [0.0, 1.0, 2.0, 3.0, 4.0] {
        ctx.exp_interior = e;
        let mut por: std::collections::BTreeMap<String, (f64, usize)> = Default::default();
        let (mut s, mut n, mut coh) = (0.0, 0, 0.0);
        for d in defs.iter().filter(|d| d.tipo.de_identidad()) {
            let m = ctx.construir(d, 0);
            s += m.firmware.retencion;
            n += 1;
            coh += m.firmware.coherencia;
            let x = por.entry(format!("{:?}", d.tipo)).or_default();
            x.0 += m.firmware.retencion;
            x.1 += 1;
        }
        let det: Vec<String> = por
            .iter()
            .map(|(k, (a, b))| format!("{k} {:.2}", a / *b as f64))
            .collect();
        println!(
            "  {e:.0}: {:.3} (coh {:.3}) · {}",
            s / n as f64,
            coh / n as f64,
            det.join(" · ")
        );
    }
    ctx.exp_interior = sustain_genius::mixes::EXP_INTERIOR;
    let mixes: Vec<_> = defs.iter().map(|d| ctx.construir(d, 0)).collect();
    println!(
        "definiciones {} · construidas en {:.1}s\n",
        defs.len(),
        t.elapsed().as_secs_f64()
    );
    println!(
        "{:<38} {:>5} {:>4} | {:>5} {:>5} {:>5} | {:>5} {:>5} | {:>5} {:>5}",
        "mix", "miemb", "sem", "fw2", "fw5", "fw10", "fwRet", "ancl", "coh", "afin"
    );
    for (d, m) in defs.iter().zip(&mixes) {
        let r = &m.firmware.retencion_posicion;
        println!(
            "{:<38} {:>5} {:>4} | {:>5.2} {:>5.2} {:>5.2} | {:>5.2} {:>5.2} | {:>5.3} {:>5.3}",
            format!("{} [{:?}]", m.nombre, m.tipo)
                .chars()
                .take(38)
                .collect::<String>(),
            d.miembros.len(),
            m.semillas.len(),
            r[1],
            r[4],
            r[9],
            m.firmware.retencion,
            m.anclado.retencion,
            m.firmware.coherencia,
            m.firmware.afinidad
        );
    }
    // Calibración: rejilla de pesos; objetivo = media geométrica de cobertura, retención, afinidad y distinción
    // normalizadas por el mejor valor visto.
    let pasos = [0.0, 0.25, 0.5, 0.75, 1.0];
    let mut res = Vec::new();
    for &c in &pasos {
        for &r in &pasos {
            for &f in &pasos {
                for &d in &pasos {
                    if c + r + f + d == 0.0 {
                        continue;
                    }
                    let p = PesosSeleccion {
                        cobertura: c,
                        coherencia: r,
                        afinidad: f,
                        diversidad: d,
                    };
                    let s = elegir(
                        &mixes,
                        motor.len(),
                        p,
                        &Preferencias::default(),
                        MAXIMO_CLASSIC,
                    );
                    res.push((p, s));
                }
            }
        }
    }
    let mx = |f: &dyn Fn(&sustain_genius::mixes::Seleccion) -> f64| {
        res.iter().map(|x| f(&x.1)).fold(1e-9, f64::max)
    };
    let (mc, mr, ma, md) = (
        mx(&|s| s.cobertura),
        mx(&|s| s.retencion),
        mx(&|s| s.afinidad),
        mx(&|s| s.distincion),
    );
    let mt = res.iter().map(|x| x.1.tipos).max().unwrap_or(1) as f64;
    let obj = |s: &sustain_genius::mixes::Seleccion| {
        ((s.cobertura / mc)
            * (s.retencion / mr)
            * (s.afinidad / ma)
            * (s.distincion / md)
            * (s.tipos as f64 / mt))
            .powf(0.2)
    };
    res.sort_by(|a, b| obj(&b.1).total_cmp(&obj(&a.1)));
    println!(
        "\ncalibración ({} combinaciones); mejores 5 y peor:",
        res.len()
    );
    for (p, s) in res.iter().take(5).chain(res.last()) {
        println!(
            "  c{:.2} r{:.2} a{:.2} d{:.2} -> obj {:.3} · cobertura {:.1}% ret {:.2} afin {:.3} dist {:.2} tipos {}",
            p.cobertura,
            p.coherencia,
            p.afinidad,
            p.diversidad,
            obj(s),
            100.0 * s.cobertura,
            s.retencion,
            s.afinidad,
            s.distincion,
            s.tipos
        );
    }
    let (pesos, sel) = &res[0];
    println!("\nselección para el Classic:");
    for k in &sel.claves {
        let m = mixes.iter().find(|m| &m.clave == k).unwrap();
        println!(
            "  {:016x} {:<34} [{:?}] semillas {:>2} alcance {:>4} ret fw {:.2} / anclado {:.2} (tanda {:.1})",
            m.id,
            m.nombre,
            m.tipo,
            m.semillas.len(),
            m.firmware.alcance,
            m.firmware.retencion,
            m.anclado.retencion,
            m.anclado.largo
        );
    }
    if let Some(salida) = a.get(3) {
        let elegidos: Vec<_> = sel
            .claves
            .iter()
            .filter_map(|k| mixes.iter().find(|m| &m.clave == k))
            .collect();
        let todo = serde_json::json!({ "pesos": pesos, "seleccion": sel, "mixes": elegidos, "todos": mixes });
        std::fs::write(salida, serde_json::to_vec_pretty(&todo).unwrap()).unwrap();
    }
}
