// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! MPRIS / media-key bridge: projects the runtime's now-playing state into
//! desktop metadata and routes incoming MPRIS commands (media keys, MPRIS
//! clients, GNOME shortcuts) back into the application's command surface.

use super::*;

// Sustain300e: una consulta por pista; los eventos de metadatos invalidan la
// caché compartida. La lectura es síncrona: no queda una respuesta pendiente
// que pueda publicar letras de una pista anterior.
#[derive(Default)]
pub(super) struct MprisLyricsCache {
    track_id: Option<sustain_app_runtime::PlayableId>,
    lrc: Option<String>,
}

impl MprisLyricsCache {
    pub(super) fn invalidate(&mut self) {
        *self = Self::default();
    }

    fn resolve(
        &mut self,
        id: Option<sustain_app_runtime::PlayableId>,
        load: impl FnOnce() -> Option<sustain_app_runtime::SyncedLyrics>,
    ) -> Option<String> {
        if self.track_id != id {
            self.track_id = id;
            self.lrc = load().map(|lyrics| lyrics_to_lrc(&lyrics));
        }
        self.lrc.clone()
    }
}

fn lyrics_to_lrc(lyrics: &sustain_app_runtime::SyncedLyrics) -> String {
    lyrics
        .lines
        .iter()
        .map(|line| {
            let ms = line.at_ms;
            format!(
                "[{:02}:{:02}.{:03}]{}\n",
                ms / 60_000,
                ms / 1000 % 60,
                ms % 1000,
                line.text
            )
        })
        .collect()
}

// Sustain300e: validar contra la pista actual al consumir el comando, nunca
// contra la que estaba sonando cuando el cliente envió su calificación.
fn rating_matches_current(
    current: Option<sustain_app_runtime::PlayableId>,
    requested: &str,
    value: f64,
) -> bool {
    value.is_finite()
        && (0.0..=1.0).contains(&value)
        && current.is_some_and(|id| {
            matches!(id, sustain_app_runtime::PlayableId::Library(_))
                && sustain_desktop::track_object_path(id).as_str() == requested
        })
}

pub(super) fn now_playing_to_mpris_metadata(
    now_playing: &sustain_app_runtime::NowPlaying,
    runtime: &sustain_app_runtime::ApplicationRuntime,
    lyrics_cache: &mut MprisLyricsCache,
) -> sustain_desktop::NowPlayingMetadata {
    let lrc = lyrics_cache.resolve(
        now_playing.item.as_ref().map(|item| item.playable()),
        || {
            let track = now_playing.item.as_ref()?.library_track()?;
            runtime.load_synced_lyrics(track.id).ok().flatten()
        },
    );
    let Some(item) = now_playing.item.as_ref() else {
        return sustain_desktop::NowPlayingMetadata::default();
    };
    let library_root = runtime.settings().library_path();
    let art_url = match (item, library_root) {
        (sustain_app_runtime::NowPlayingItem::Library(track), Some(root)) => {
            artwork_file_url(track.id, &track.location.absolute_path(root))
        }
        // Sustain300e: compartir el archivo cacheado, sin descargar desde GTK.
        (sustain_app_runtime::NowPlayingItem::YoutubeMusic(track), _) => track
            .entry
            .thumbnail_url
            .as_deref()
            .and_then(sustain_app_runtime::youtube_music::youtube_music_artwork_path)
            .filter(|path| path.is_file())
            .and_then(|path| glib::filename_to_uri(path, None).ok())
            .map(|uri| uri.to_string()),
        _ => None,
    };
    let metadata = item.metadata();
    sustain_desktop::NowPlayingMetadata {
        track_id: Some(item.playable()),
        title: metadata.title.clone(),
        artist: metadata.artist.clone(),
        album: metadata.album.clone(),
        album_artist: metadata.album_artist.clone(),
        genre: metadata.genre.clone(),
        track_number: metadata.track_number,
        disc_number: metadata.disc_number,
        duration: metadata.duration,
        art_url,
        rating: item.library_track().map(|track| track.rating.stars()),
        lyrics_plain: metadata.lyrics.clone(),
        lyrics_lrc: lrc,
        url: match (item, library_root) {
            (sustain_app_runtime::NowPlayingItem::Library(track), Some(root)) => {
                glib::filename_to_uri(track.location.absolute_path(root), None)
                    .ok()
                    .map(|uri| uri.to_string())
            }
            (sustain_app_runtime::NowPlayingItem::YoutubeMusic(track), _) => {
                Some(track.entry.watch_url.clone())
            }
            _ => None,
        },
    }
}

/// Sustain300e: la carátula temporal queda bajo la identidad de la distribución.
/// (en memoria, se borra al cerrar sesión), para `mpris:artUrl`. Solo queda la
/// de la canción actual.
fn artwork_file_url(
    track_id: sustain_app_runtime::TrackId,
    audio: &std::path::Path,
) -> Option<String> {
    use sustain_metadata::{LoftyMetadataService, MetadataService};
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("{}-mpris", sustain_domain::identity::XDG_NAME));
    let file = dir.join(format!("{}.img", track_id.get()));
    if !file.exists() {
        let bytes = LoftyMetadataService.read_artwork(audio).ok()??;
        std::fs::create_dir_all(&dir).ok()?;
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        std::fs::write(&file, bytes).ok()?;
    }
    Some(glib::filename_to_uri(&file, None).ok()?.to_string())
}

pub(super) fn install_mpris_command_consumer(
    receiver: MprisCommandReceiver,
    runtime: SharedRuntime,
    service: Option<SharedMprisService>,
    command_controller: SharedCommandController,
    playback_changed: PlaybackChangedCallback,
    app: gtk::Application,
    window: gtk::ApplicationWindow,
) {
    // No receiver means MPRIS startup failed; the UI just runs without
    // a media-key bridge, and the dropped sender on the desktop side
    // means future try_send calls would silently no-op anyway.
    glib::MainContext::default().spawn_local(async move {
        while let Ok(command) = receiver.recv().await {
            handle_mpris_command(
                command,
                &runtime,
                service.as_deref(),
                &command_controller,
                &playback_changed,
                &app,
                &window,
            );
        }
    });
}

fn handle_mpris_command(
    command: sustain_desktop::MprisCommand,
    runtime: &SharedRuntime,
    service: Option<&sustain_desktop::MprisService>,
    command_controller: &SharedCommandController,
    playback_changed: &PlaybackChangedCallback,
    app: &gtk::Application,
    window: &gtk::ApplicationWindow,
) {
    use sustain_desktop::MprisCommand;

    // Mapping MPRIS semantics into Sustain's PlaybackCommand surface:
    //
    // * `Play` is "resume from paused/stopped"; MPRIS clients use it as a
    //   distinct verb from `Pause`/`PlayPause` for state machines that
    //   want to be explicit. Map to `Resume`, which the runtime no-ops
    //   when there is no track loaded — the equivalent of MPRIS's
    //   "Play has no effect" clause for an empty queue.
    // * `Stop` is a hard stop with position reset; map to the existing
    //   `Stop` command.
    // * `Raise` / `Quit` are not playback at all; they are routed to GTK
    //   window/application actions directly.
    let playback_command = match command {
        MprisCommand::Genius(id, start, reply) => {
            crate::genius_dialog::request_current(
                window.upcast_ref(),
                runtime,
                command_controller,
                id.to_string(),
                start,
                reply,
            );
            return;
        }
        MprisCommand::GoTo(id) => {
            let rt = runtime.borrow();
            let playable = rt
                .playback_queue_upcoming_preview(usize::MAX)
                .into_iter()
                .map(|entry| entry.track_id())
                .find(|value| sustain_desktop::track_object_path(*value) == id);
            let Some(playable) = playable else {
                return;
            };
            PlaybackCommand::PlayQueueTrack(playable)
        }
        MprisCommand::ActivatePlaylist(id) => {
            let rt = runtime.borrow();
            let item = rt
                .playlists()
                .iter()
                .find(|p| playlist_path(false, p.id.get()) == id.as_str())
                .map(|p| PlaylistItem::Playlist(p.id))
                .or_else(|| {
                    rt.smart_playlists()
                        .iter()
                        .find(|p| playlist_path(true, p.id.get()) == id.as_str())
                        .map(|p| PlaylistItem::SmartPlaylist(p.id))
                });
            let Some(item) = item else {
                return;
            };
            let tracks = rt.playlist_item_track_ids(item).unwrap_or_default();
            let Some(track_id) = tracks.first().copied() else {
                return;
            };
            let source = match item {
                PlaylistItem::Playlist(id) => PlaybackQueueSource::Playlist(id),
                PlaylistItem::SmartPlaylist(id) => PlaybackQueueSource::SmartPlaylist(id),
                PlaylistItem::Folder(_) => return,
            };
            PlaybackCommand::PlayTrack {
                track_id,
                queue: PlaybackQueueRequest {
                    source,
                    ordered_track_ids: tracks,
                },
            }
        }
        MprisCommand::Seek(offset) => {
            let state = runtime.borrow().playback_state();
            let position = match state {
                sustain_app_runtime::PlaybackState::Playing { position, .. }
                | sustain_app_runtime::PlaybackState::Paused { position, .. } => position,
                _ => return,
            };
            let micros = i64::try_from(position.as_micros())
                .unwrap_or(i64::MAX)
                .saturating_add(offset)
                .max(0);
            let target = std::time::Duration::from_micros(micros as u64);
            if runtime
                .borrow()
                .now_playing()
                .item
                .as_ref()
                .and_then(|item| item.metadata().duration)
                .is_some_and(|duration| target > duration)
            {
                PlaybackCommand::SkipCurrentTrack
            } else {
                PlaybackCommand::Seek(target)
            }
        }
        MprisCommand::SetPosition(id, position) => {
            let now = runtime.borrow().now_playing();
            let Some(item) = now.item else {
                return;
            };
            if sustain_desktop::track_object_path(item.playable()) != id
                || position < 0
                || item
                    .metadata()
                    .duration
                    .is_some_and(|d| position as u128 > d.as_micros())
            {
                return;
            }
            PlaybackCommand::Seek(std::time::Duration::from_micros(position as u64))
        }
        MprisCommand::Shuffle(value) => PlaybackCommand::SetShuffleMode(if value {
            sustain_app_runtime::ShuffleMode::Pure
        } else {
            sustain_app_runtime::ShuffleMode::Off
        }),
        MprisCommand::Loop(value) => {
            use sustain_app_runtime::RepeatMode;
            let target = match value.as_str() {
                "Track" => RepeatMode::One,
                "Playlist" => RepeatMode::All,
                _ => RepeatMode::Off,
            };
            for _ in 0..3 {
                if runtime.borrow().playback_options().repeat_mode == target {
                    break;
                }
                command_controller.dispatch_succeeded(ApplicationCommand::Playback(
                    PlaybackCommand::CycleRepeatMode,
                ));
            }
            playback_changed();
            return;
        }
        MprisCommand::Volume(value) => {
            let volume =
                sustain_app_runtime::VolumePercent::from_clamped((value * 100.0).round() as u8);
            let _ = runtime.borrow_mut().save_playback_volume(volume);
            PlaybackCommand::SetVolume(volume)
        }
        MprisCommand::RateTrack(id, value) => {
            let now = runtime.borrow().now_playing();
            if let Some(track) = now.item.as_ref().and_then(|item| item.library_track())
                && rating_matches_current(
                    Some(sustain_app_runtime::PlayableId::Library(track.id)),
                    id.as_str(),
                    value,
                )
            {
                command_controller.dispatch_succeeded(ApplicationCommand::SetRating {
                    track_id: track.id,
                    rating: sustain_app_runtime::Rating::new((value * 5.0).round() as u8)
                        .unwrap_or_default(),
                });
                playback_changed();
            }
            return;
        }
        MprisCommand::Raise => {
            window.present();
            return;
        }
        MprisCommand::Quit => {
            crate::quit_application(app);
            return;
        }
        MprisCommand::PlayPause => PlaybackCommand::TogglePlayPause,
        MprisCommand::Play => PlaybackCommand::Resume,
        MprisCommand::Pause => PlaybackCommand::Pause,
        MprisCommand::Stop => PlaybackCommand::Stop,
        // Treat the desktop-integration Next (media keys, MPRIS clients,
        // GNOME shortcuts) as a user-initiated skip, matching the
        // titlebar Next button. Only the EOS auto-advance path stays on
        // PlayNextTrack so natural track endings never inflate
        // skip_count.
        MprisCommand::Next => PlaybackCommand::SkipCurrentTrack,
        MprisCommand::Previous => PlaybackCommand::PlayPreviousTrack,
    };
    let is_seek = matches!(playback_command, PlaybackCommand::Seek(_));
    if command_controller.dispatch_succeeded(ApplicationCommand::Playback(playback_command)) {
        if is_seek && let Some(service) = service {
            service.publish_seeked(runtime.borrow().playback_state());
        }
        playback_changed();
    }
}

fn playlist_path(smart: bool, id: i64) -> String {
    format!(
        "/io/github/open_sustain/sustain/{}/{id}",
        if smart { "smart_playlist" } else { "playlist" }
    )
}

// Sustain300e: instantanea de la cola y listas; sin sondeo en reposo.
pub(super) fn publish_remote_catalog(
    runtime: &sustain_app_runtime::ApplicationRuntime,
    service: &sustain_desktop::MprisService,
    lyrics_cache: &mut MprisLyricsCache,
) {
    let now = runtime.now_playing();
    let mut ids: Vec<_> = now
        .item
        .as_ref()
        .map(|item| item.playable())
        .into_iter()
        .collect();
    let mut seen: std::collections::HashSet<_> = ids.iter().copied().collect();
    for entry in runtime.playback_queue_upcoming_preview(usize::MAX) {
        if seen.insert(entry.track_id()) {
            ids.push(entry.track_id());
        }
    }
    let tracks = ids
        .into_iter()
        .filter_map(|id| {
            if let Some(item) = now.item.as_ref()
                && item.playable() == id
            {
                return Some(now_playing_to_mpris_metadata(&now, runtime, lyrics_cache));
            }
            let sustain_app_runtime::PlayableId::Library(id) = id else {
                return None;
            };
            let track = runtime.library_track(id)?;
            Some(sustain_desktop::NowPlayingMetadata {
                track_id: Some(sustain_app_runtime::PlayableId::Library(id)),
                title: track.metadata.title.clone(),
                artist: track.metadata.artist.clone(),
                album: track.metadata.album.clone(),
                album_artist: track.metadata.album_artist.clone(),
                genre: track.metadata.genre.clone(),
                track_number: track.metadata.track_number,
                disc_number: track.metadata.disc_number,
                duration: track.metadata.duration,
                rating: Some(track.rating.stars()),
                lyrics_plain: track.metadata.lyrics.clone(),
                url: runtime
                    .settings()
                    .library_path()
                    .and_then(|root| {
                        glib::filename_to_uri(track.location.absolute_path(root), None).ok()
                    })
                    .map(|uri| uri.to_string()),
                ..Default::default()
            })
        })
        .collect();
    let lists = runtime
        .playlists()
        .iter()
        .map(|p| (playlist_path(false, p.id.get()), p.name.clone()))
        .chain(
            runtime
                .smart_playlists()
                .iter()
                .map(|p| (playlist_path(true, p.id.get()), p.name.clone())),
        )
        .filter_map(|(id, name)| Some((id.try_into().ok()?, name, String::new())))
        .collect();
    let active = match runtime.playback_queue_source() {
        PlaybackQueueSource::Playlist(id) => Some(playlist_path(false, id.get())),
        PlaybackQueueSource::SmartPlaylist(id) => Some(playlist_path(true, id.get())),
        _ => None,
    }
    .and_then(|id| id.try_into().ok());
    service.publish_catalog(tracks, lists, active);
}

#[cfg(test)]
mod pruebas_contrato {
    use super::*;
    use sustain_app_runtime::{PlayableId, SyncedLyrics, TrackId};

    fn id(value: i64) -> Option<PlayableId> {
        TrackId::new(value).map(PlayableId::Library)
    }

    #[test]
    fn lrc_conserva_unicode_milisegundos_pausas_y_minutos_largos() {
        let lyrics =
            SyncedLyrics::parse_lrc("[00:01.007]Canción 日本語 🎵\n[01:02.345]\n[123:59.999]Fin")
                .expect("dato de prueba válido");
        let lrc = lyrics_to_lrc(&lyrics);
        assert_eq!(
            lrc,
            "[00:01.007]Canción 日本語 🎵\n[01:02.345]\n[123:59.999]Fin\n"
        );
        assert_eq!(SyncedLyrics::parse_lrc(&lrc), Some(lyrics));
        assert_eq!(lyrics_to_lrc(&SyncedLyrics::default()), "");
    }

    #[test]
    fn cache_sin_letra_actualizacion_tardia_y_cambio_rapido() {
        let mut cache = MprisLyricsCache::default();
        assert_eq!(cache.resolve(id(1), || None), None);
        let consultas = std::cell::Cell::new(0);
        assert_eq!(
            cache.resolve(id(1), || {
                consultas.set(consultas.get() + 1);
                None
            }),
            None
        );
        assert_eq!(consultas.get(), 0, "no consultar al pausar");
        cache.invalidate();
        let lyrics = || SyncedLyrics::parse_lrc("[00:00.123]Uno");
        assert_eq!(
            cache.resolve(id(1), lyrics).as_deref(),
            Some("[00:00.123]Uno\n")
        );
        assert_eq!(cache.resolve(id(2), || None), None);
        assert_eq!(cache.resolve(None, || None), None);
        assert_eq!(
            cache.resolve(id(1), lyrics).as_deref(),
            Some("[00:00.123]Uno\n")
        );
    }

    #[test]
    fn rating_atrasado_no_contamina_la_pista_siguiente() {
        let requested = sustain_desktop::track_object_path(id(1).expect("dato de prueba válido"));
        assert!(rating_matches_current(id(1), requested.as_str(), 0.0));
        assert!(rating_matches_current(id(1), requested.as_str(), 0.8));
        assert!(!rating_matches_current(id(2), requested.as_str(), 1.0));
        assert!(!rating_matches_current(None, requested.as_str(), 1.0));
        assert!(!rating_matches_current(
            Some(PlayableId::YoutubeMusic { id: 1 }),
            requested.as_str(),
            1.0
        ));
        assert!(!rating_matches_current(id(1), requested.as_str(), f64::NAN));
    }

    #[test]
    fn uri_local_escapa_espacios_unicode_y_caracteres_reservados() {
        let mut track = crate::test_support::track(37, "Prueba URI");
        track.location = sustain_app_runtime::TrackLocation::available(
            sustain_app_runtime::TrackRelativePath::new("Canción 日本語 #1.flac")
                .expect("dato de prueba válido"),
        );
        track.metadata.lyrics = Some("Letra conservada aunque falle SQLite".into());
        let runtime = sustain_app_runtime::ApplicationRuntime::with_settings_store(Box::new(
            sustain_settings::InMemorySettingsStore::new(
                sustain_app_runtime::UserSettings::with_library_path(Some(
                    "/sustain300e-prueba-inexistente".into(),
                )),
            ),
        ))
        .expect("dato de prueba válido");
        let now = sustain_app_runtime::NowPlaying {
            item: Some(sustain_app_runtime::NowPlayingItem::Library(track)),
            state: Default::default(),
            options: Default::default(),
        };
        let metadata =
            now_playing_to_mpris_metadata(&now, &runtime, &mut MprisLyricsCache::default());
        assert_eq!(
            metadata.url.as_deref(),
            Some(
                "file:///sustain300e-prueba-inexistente/Canci%C3%B3n%20%E6%97%A5%E6%9C%AC%E8%AA%9E%20%231.flac"
            )
        );
        assert!(metadata.lyrics_plain.is_some());
        assert_eq!(metadata.lyrics_lrc, None);
    }

    #[test]
    fn proyeccion_con_sqlite_en_memoria_y_letra_tardia() {
        let mut track = crate::test_support::track(1, "Prueba");
        let runtime = crate::test_support::runtime_with_tracks_and_clock(
            vec![track.clone()],
            std::sync::Arc::new(sustain_app_runtime::LocalClock),
        );
        let mut now = sustain_app_runtime::NowPlaying {
            item: Some(sustain_app_runtime::NowPlayingItem::Library(track.clone())),
            state: Default::default(),
            options: Default::default(),
        };
        let mut cache = MprisLyricsCache::default();
        let project =
            |now: &_, cache: &mut _| now_playing_to_mpris_metadata(now, &runtime.borrow(), cache);
        assert_eq!(project(&now, &mut cache).lyrics_plain, None);
        assert_eq!(project(&now, &mut cache).lyrics_lrc, None);
        track.metadata.lyrics = Some("Canción 日本語 🎵".into());
        now.item = Some(sustain_app_runtime::NowPlayingItem::Library(track.clone()));
        cache.invalidate();
        let plain = project(&now, &mut cache);
        assert_eq!(plain.lyrics_plain, track.metadata.lyrics);
        assert_eq!(plain.lyrics_lrc, None);
        let synced =
            SyncedLyrics::parse_lrc("[00:01.007]Canción 日本語 🎵").expect("dato de prueba válido");
        runtime
            .borrow()
            .library_store_arc()
            .expect("dato de prueba válido")
            .record_synced_lyrics(track.id, &synced, "prueba")
            .expect("dato de prueba válido");
        cache.invalidate();
        assert_eq!(
            project(&now, &mut cache).lyrics_lrc.as_deref(),
            Some("[00:01.007]Canción 日本語 🎵\n")
        );
        now.item = Some(sustain_app_runtime::NowPlayingItem::Library(
            crate::test_support::track(2, "Siguiente"),
        ));
        let next = project(&now, &mut cache);
        assert_eq!(next.lyrics_plain, None);
        assert_eq!(next.lyrics_lrc, None);
        now.item = None;
        assert_eq!(
            project(&now, &mut cache),
            sustain_desktop::NowPlayingMetadata::default()
        );
    }
}
