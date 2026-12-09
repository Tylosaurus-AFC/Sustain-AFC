// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e: ejemplo CLI para descubrir dispositivos Google Cast y emitir un archivo de audio.
//
// Uso:
//   cargo run -p sustain-chromecast --example cast_cli -- list
//   cargo run -p sustain-chromecast --example cast_cli -- play <ip[:puerto]> <archivo> [--title ...] [--artist ...] [--album ...] [--art <imagen>]

#![forbid(unsafe_code)]

use std::io::BufRead;
use std::net::IpAddr;
use std::path::PathBuf;
use std::process;
use std::time::Duration;

use sustain_chromecast::{
    CastClient, CastDevice, CastMediaMetadata, DEFAULT_CAST_PORT, LocalMediaServer,
    discover_devices, local_ip_for_target, prepare_media,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        print_usage();
        process::exit(2);
    }

    match args[0].as_str() {
        "list" => cmd_list(),
        "play" => cmd_play(&args[1..]),
        _ => {
            print_usage();
            process::exit(2);
        }
    }
}

fn print_usage() {
    eprintln!(
        "Uso:\n  cast_cli list\n  cast_cli play <ip[:puerto]> <archivo> [--title T] [--artist A] [--album B] [--art <imagen>]"
    );
}

fn cmd_list() {
    println!("Buscando dispositivos Google Cast (_googlecast._tcp) durante 4 s...");
    match discover_devices(Duration::from_secs(4)) {
        Ok(devices) if devices.is_empty() => {
            println!("No se encontraron dispositivos Google Cast.");
        }
        Ok(devices) => {
            for d in devices {
                println!(
                    "  {} ({}) -> {}:{} [id={}]",
                    d.name, d.model, d.host, d.port, d.id
                );
            }
        }
        Err(err) => {
            eprintln!("Error en descubrimiento mDNS: {err}");
            process::exit(1);
        }
    }
}

fn cmd_play(args: &[String]) {
    if args.len() < 2 {
        print_usage();
        process::exit(2);
    }

    let (host, port) = parse_host_port(&args[0]);
    let file_path = PathBuf::from(&args[1]);

    let mut title: Option<String> = None;
    let mut artist: Option<String> = None;
    let mut album: Option<String> = None;
    let mut art_path: Option<PathBuf> = None;

    let mut i = 2;
    while i + 1 < args.len() {
        match args[i].as_str() {
            "--title" => title = Some(args[i + 1].clone()),
            "--artist" => artist = Some(args[i + 1].clone()),
            "--album" => album = Some(args[i + 1].clone()),
            "--art" => art_path = Some(PathBuf::from(&args[i + 1])),
            _ => {}
        }
        i += 2;
    }

    let device = CastDevice {
        id: format!("{host}:{port}"),
        name: format!("{host}:{port}"),
        model: "Google Cast".to_owned(),
        host,
        port,
    };

    let prepared = match prepare_media(&file_path) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("Error preparando archivo: {err}");
            process::exit(1);
        }
    };

    let artwork = art_path.and_then(|p| {
        let bytes = std::fs::read(&p).ok()?;
        let mime = if p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("png"))
        {
            "image/png"
        } else {
            "image/jpeg"
        };
        Some((bytes, mime.to_owned()))
    });

    let server = match LocalMediaServer::start() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Error arrancando servidor HTTP local: {err}");
            process::exit(1);
        }
    };
    let advertise_ip = match local_ip_for_target(device.socket_addr()) {
        Ok(ip) => ip,
        Err(err) => {
            eprintln!("No se pudo determinar la IP local hacia {host}:{port}: {err}");
            process::exit(1);
        }
    };

    let (media_url, art_url) = match server.set_track(
        advertise_ip,
        prepared.path().to_path_buf(),
        prepared.content_type(),
        artwork,
    ) {
        Ok(urls) => urls,
        Err(err) => {
            eprintln!("Error registrando pista en servidor HTTP: {err}");
            process::exit(1);
        }
    };

    println!("Conectando a {}:{}...", device.host, device.port);
    let mut client = match CastClient::connect(&device, None) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("Error conectando al dispositivo Cast: {err}");
            process::exit(1);
        }
    };

    let metadata = CastMediaMetadata {
        title: title.or_else(|| {
            file_path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(str::to_owned)
        }),
        artist,
        album,
        artwork_url: art_url,
    };

    println!("Emitiendo {media_url} ({})...", prepared.content_type());
    if let Err(err) = client.load(
        &media_url,
        prepared.content_type(),
        &metadata,
        Duration::ZERO,
    ) {
        eprintln!("Error enviando LOAD: {err}");
        process::exit(1);
    }

    println!("Reproduciendo. Pulsa Enter para detener y desconectar...");
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);

    let _ = client.stop();
    client.disconnect();
    println!("Desconectado.");
}

fn parse_host_port(raw: &str) -> (IpAddr, u16) {
    if let Some((h, p)) = raw.rsplit_once(':')
        && let (Ok(ip), Ok(port)) = (h.parse::<IpAddr>(), p.parse::<u16>())
    {
        return (ip, port);
    }
    match raw.parse::<IpAddr>() {
        Ok(ip) => (ip, DEFAULT_CAST_PORT),
        Err(err) => {
            eprintln!("Dirección IP inválida '{raw}': {err}");
            process::exit(2);
        }
    }
}
