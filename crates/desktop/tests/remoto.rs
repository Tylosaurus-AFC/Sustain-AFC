// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

// Sustain300e: prueba real del bus, aislada de bibliotecas y dispositivos.
use std::{process::Command, sync::mpsc, time::Duration};
use sustain_desktop::{
    MprisCommand, MprisPlaybackSink, MprisService, MprisStartConfig, NowPlayingMetadata,
    PlayableId, PlaybackState, TrackId, track_object_path,
};

fn player(args: &[&str]) -> std::process::Output {
    Command::new("playerctl")
        .args([
            "--player",
            sustain_domain::identity::MPRIS_BUS_NAME.trim_start_matches("org.mpris.MediaPlayer2."),
        ])
        .args(args)
        .output()
        .expect("playerctl instalado")
}
fn bus(method: &str, args: &[&str]) -> String {
    let output = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            sustain_domain::identity::MPRIS_BUS_NAME,
            "--object-path",
            "/org/mpris/MediaPlayer2",
            "--method",
            method,
        ])
        .args(args)
        .output()
        .expect("gdbus instalado");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("dato de prueba valido")
}

#[test]
#[ignore = "Ejecutar con dbus-run-session y playerctl instalados"]
fn remoto_bus_playerctl() {
    let (tx, rx) = mpsc::channel();
    let service = MprisService::start(MprisStartConfig {
        command_sink: MprisPlaybackSink::new(move |command| {
            tx.send(command).expect("dato de prueba valido");
        }),
    })
    .expect("dato de prueba valido");
    let id = PlayableId::Library(TrackId::new(17).expect("dato de prueba valido"));
    let metadata = NowPlayingMetadata {
        track_id: Some(id),
        title: Some("Prueba remota".into()),
        artist: Some("Artista remoto".into()),
        album: Some("Álbum remoto".into()),
        rating: Some(4),
        duration: Some(Duration::from_secs(120)),
        art_url: Some("file:///tmp/portada-prueba.jpg".into()),
        ..Default::default()
    };
    service.publish_now_playing(metadata.clone());
    service.publish_playback_state(PlaybackState::Paused {
        track_id: id,
        position: Duration::from_secs(10),
    });
    service.publish_options(true, "Playlist", 0.6);
    let list = zbus::OwnedObjectPath::try_from("/playlist/1").expect("dato de prueba valido");
    service.publish_catalog(
        vec![metadata.clone()],
        vec![(list.clone(), "Lista de prueba".into(), String::new())],
        Some(list.clone()),
    );
    let mut ready = false;
    for _ in 0..100 {
        let result = player(&["metadata", "xesam:title"]);
        if result.status.success()
            && String::from_utf8_lossy(&result.stdout).contains("Prueba remota")
        {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(ready, "MPRIS no publico metadatos");
    assert!(String::from_utf8_lossy(&player(&["status"]).stdout).contains("Paused"));
    assert!(
        String::from_utf8_lossy(&player(&["metadata", "xesam:artist"]).stdout)
            .contains("Artista remoto")
    );
    assert!(
        String::from_utf8_lossy(&player(&["metadata", "xesam:album"]).stdout)
            .contains("Álbum remoto")
    );
    assert!(
        String::from_utf8_lossy(&player(&["metadata", "mpris:length"]).stdout)
            .contains("120000000")
    );
    assert!(
        String::from_utf8_lossy(&player(&["metadata", "xesam:userRating"]).stdout).contains("0.8")
    );
    assert!(
        String::from_utf8_lossy(&player(&["metadata", "mpris:artUrl"]).stdout)
            .contains("file:///tmp/")
    );
    assert!(String::from_utf8_lossy(&player(&["volume"]).stdout).contains("0.6"));
    for (args, expected) in [
        (vec!["play"], MprisCommand::Play),
        (vec!["pause"], MprisCommand::Pause),
        (vec!["play-pause"], MprisCommand::PlayPause),
        (vec!["next"], MprisCommand::Next),
        (vec!["previous"], MprisCommand::Previous),
        (vec!["stop"], MprisCommand::Stop),
        (vec!["position", "5+"], MprisCommand::Seek(5_000_000)),
        (vec!["position", "5-"], MprisCommand::Seek(-5_000_000)),
        (
            vec!["position", "20"],
            MprisCommand::SetPosition(track_object_path(id), 20_000_000),
        ),
        (vec!["shuffle", "Off"], MprisCommand::Shuffle(false)),
        (vec!["loop", "Track"], MprisCommand::Loop("Track".into())),
        (vec!["volume", "0.4"], MprisCommand::Volume(0.4)),
    ] {
        let result = player(&args);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2))
                .expect("dato de prueba valido"),
            expected
        );
    }
    assert!(
        bus(
            "org.mpris.MediaPlayer2.Playlists.GetPlaylists",
            &["0", "10", "Alphabetical", "false"]
        )
        .contains("Lista de prueba")
    );
    assert!(
        bus(
            "org.freedesktop.DBus.Properties.Get",
            &["org.mpris.MediaPlayer2.Playlists", "ActivePlaylist"]
        )
        .contains("Lista de prueba")
    );
    assert!(
        bus(
            "org.freedesktop.DBus.Properties.Get",
            &["org.mpris.MediaPlayer2.TrackList", "Tracks"]
        )
        .contains(track_object_path(id).as_str())
    );
    async_io::block_on(async {
        use futures_lite::{FutureExt, StreamExt};
        let connection = zbus::Connection::session().await.expect("bus aislado");
        let proxy = zbus::Proxy::new(
            &connection,
            "org.mpris.MediaPlayer2.sustain",
            "/org/mpris/MediaPlayer2",
            "org.mpris.MediaPlayer2.Player",
        )
        .await
        .expect("proxy");
        let mut signals = proxy.receive_signal("Seeked").await.expect("suscripcion");
        service.publish_seeked(PlaybackState::Paused {
            track_id: id,
            position: Duration::from_millis(10100),
        });
        let signal = signals
            .next()
            .or(async {
                async_io::Timer::after(Duration::from_secs(2)).await;
                None
            })
            .await
            .expect("Seeked incluso para saltos menores de 250 ms");
        assert_eq!(
            signal.body().deserialize::<i64>().expect("posicion"),
            10_100_000
        );
    });
    bus(
        "org.mpris.MediaPlayer2.Playlists.ActivatePlaylist",
        &[list.as_str()],
    );
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(2))
            .expect("dato de prueba valido"),
        MprisCommand::ActivatePlaylist(list)
    );
    assert!(
        bus(
            "org.mpris.MediaPlayer2.TrackList.GetTracksMetadata",
            &[&format!("['{}']", track_object_path(id).as_str())]
        )
        .contains("Prueba remota")
    );
    bus(
        "org.mpris.MediaPlayer2.TrackList.GoTo",
        &[track_object_path(id).as_str()],
    );
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(2))
            .expect("dato de prueba valido"),
        MprisCommand::GoTo(track_object_path(id))
    );
    bus(
        "org.mpris.MediaPlayer2.Ratings.SetRating",
        &[track_object_path(id).as_str(), "1.0"],
    );
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(2))
            .expect("dato de prueba valido"),
        MprisCommand::RateTrack(track_object_path(id), 1.0)
    );
    let mut rated = metadata;
    rated.rating = Some(5);
    service.publish_now_playing(rated);
    let mut updated = false;
    for _ in 0..50 {
        if String::from_utf8_lossy(&player(&["metadata", "xesam:userRating"]).stdout)
            .contains("1.0")
        {
            updated = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(updated, "MPRIS no actualizo xesam:userRating tras valorar");

    // Sustain300e: llegada tardía sin cambiar trackid y limpieza al avanzar.
    async_io::block_on(async {
        use futures_lite::{FutureExt, StreamExt};
        let connection = zbus::Connection::session().await.expect("bus aislado");
        let proxy = zbus::Proxy::new(
            &connection,
            "org.mpris.MediaPlayer2.sustain",
            "/org/mpris/MediaPlayer2",
            "org.freedesktop.DBus.Properties",
        )
        .await
        .expect("proxy de propiedades");
        let mut signals = proxy
            .receive_signal("PropertiesChanged")
            .await
            .expect("suscripción");
        let late = NowPlayingMetadata {
            track_id: Some(id),
            lyrics_plain: Some("Canción 日本語 🎵\nOtra línea".into()),
            lyrics_lrc: Some("[00:01.007]Canción 日本語 🎵\n".into()),
            url: Some("file:///tmp/Canci%C3%B3n%20%231.flac".into()),
            art_url: Some("file:///tmp/miniatura-tardia.jpg".into()),
            rating: Some(5),
            ..Default::default()
        };
        let next = NowPlayingMetadata {
            track_id: Some(PlayableId::Library(
                TrackId::new(18).expect("dato de prueba válido"),
            )),
            rating: Some(0),
            ..Default::default()
        };
        for metadata in [late, next] {
            service.publish_now_playing(metadata.clone());
            let changed = async {
                loop {
                    let signal = signals.next().await?;
                    let (interface, values, _): (
                        String,
                        std::collections::HashMap<String, zbus::OwnedVariant>,
                        Vec<String>,
                    ) = signal
                        .body()
                        .deserialize()
                        .expect("PropertiesChanged válido");
                    if interface == "org.mpris.MediaPlayer2.Player"
                        && values.contains_key("Metadata")
                    {
                        return Some(());
                    }
                }
            }
            .or(async {
                async_io::Timer::after(Duration::from_secs(2)).await;
                None
            })
            .await;
            assert!(changed.is_some(), "falta señal de Metadata");
            for (key, expected) in [
                ("xesam:asText", metadata.lyrics_plain),
                ("sustain:lyricsLrc", metadata.lyrics_lrc),
                ("xesam:url", metadata.url),
                ("mpris:artUrl", metadata.art_url),
            ] {
                let output = player(&["metadata", key]);
                match expected {
                    Some(text) => assert_eq!(
                        String::from_utf8_lossy(&output.stdout).trim_end(),
                        text.trim_end()
                    ),
                    None => assert!(
                        output.stdout.is_empty(),
                        "{key} se filtró a la siguiente pista"
                    ),
                }
            }
        }
        assert!(
            String::from_utf8_lossy(&player(&["metadata", "xesam:userRating"]).stdout)
                .contains("0.0")
        );
    });
}

#[test]
#[ignore = "Ejecutar con dbus-run-session y gdbus instalados"]
fn genius_bus_privado() {
    // Sustain300e: el subproceso nunca usa el bus de sesión del usuario.
    if std::env::var_os("SUSTAIN_GENIUS_TEST_BUS").is_none() {
        let output = Command::new("dbus-run-session")
            .arg("--")
            .arg(std::env::current_exe().expect("binario de pruebas"))
            .args(["--exact", "genius_bus_privado", "--ignored", "--nocapture"])
            .env("SUSTAIN_GENIUS_TEST_BUS", "1")
            .output()
            .expect("dbus-run-session instalado");
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let id = PlayableId::Library(TrackId::new(17).expect("id ficticio"));
    let path = track_object_path(id);
    let expected = path.clone();
    let (tx, rx) = mpsc::channel();
    let _service = MprisService::start(MprisStartConfig {
        command_sink: MprisPlaybackSink::new(move |command| {
            if let MprisCommand::Genius(track, start, reply) = command {
                tx.send((track.clone(), start)).expect("receptor de prueba");
                reply.send(track == expected);
            }
        }),
    })
    .expect("servicio de prueba");
    for _ in 0..100 {
        let ready = Command::new("gdbus")
            .args([
                "introspect",
                "--session",
                "--dest",
                "org.mpris.MediaPlayer2.sustain",
                "--object-path",
                "/org/mpris/MediaPlayer2",
            ])
            .output()
            .expect("gdbus instalado");
        if ready.status.success() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let iface = "io.github.tylosaurus_afc.Sustain300e.Genius";
    assert_eq!(
        bus(&format!("{iface}.CanStart"), &[path.as_str()]).trim(),
        "(true,)"
    );
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(2)).expect("consulta"),
        (path.clone(), false)
    );
    assert_eq!(
        bus(&format!("{iface}.Start"), &[path.as_str()]).trim(),
        "(true,)"
    );
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(2)).expect("orden"),
        (path, true)
    );
    assert_eq!(
        bus(&format!("{iface}.Start"), &["/track/obsoleto"]).trim(),
        "(false,)"
    );
}
