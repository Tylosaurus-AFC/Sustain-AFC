// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Playback wiring: the now-playing/titlebar/MPRIS refresh callback, queue
//! construction for the Songs/Albums/Playlists views, the playlists-header
//! play button, the toggle-or-start play action, play/pause sensitivity, and
//! the end-of-stream auto-advance hook.

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn playback_changed_callback(
    runtime: &SharedRuntime,
    now_playing: &NowPlayingView,
    titlebar: &Titlebar,
    songs_table_holder: Rc<RefCell<Option<TrackTable>>>,
    albums_view_holder: Rc<RefCell<Option<AlbumsView>>>,
    cd_import_panel_holder: Rc<RefCell<Option<CdImportPanel>>>,
    playlists_table_holder: Rc<RefCell<Option<TrackTable>>>,
    queue_view_holder: Rc<RefCell<Option<QueueView>>>,
    itunes_dj_holder: Rc<RefCell<Option<crate::itunes_dj::ItunesDjView>>>,
    mpris_service: Option<SharedMprisService>,
    lyrics_cache: Rc<RefCell<super::mpris_bridge::MprisLyricsCache>>,
) -> PlaybackChangedCallback {
    let runtime = runtime.clone();
    let now_playing = now_playing.clone();
    let titlebar = titlebar.clone();

    Rc::new(move || {
        let now_playing_state = runtime.borrow().now_playing();
        crate::cast_output::sync_button_style(
            &titlebar.cast_button,
            &runtime.borrow().active_output(),
        );
        let volume = runtime.borrow().playback_volume().as_scalar();
        titlebar.volume.set_value(volume);
        sync_play_pause_icon(&titlebar.play_pause_icon, &now_playing_state.state);
        // A track loading/clearing changes whether Play resumes a current
        // track or must cold-start the visible view.
        update_play_pause_sensitivity(&titlebar, &runtime.borrow());
        let playing_track_id = now_playing_state
            .item
            .as_ref()
            .and_then(sustain_app_runtime::NowPlayingItem::library_track)
            .map(|track| track.id);
        if let Some(songs_table) = songs_table_holder.borrow().as_ref() {
            songs_table.set_playing_track_id(playing_track_id);
        }
        if let Some(albums_view) = albums_view_holder.borrow().as_ref() {
            albums_view.set_playing_track_id(playing_track_id);
        }
        if let Some(playlists_table) = playlists_table_holder.borrow().as_ref() {
            playlists_table.set_playing_track_id(playing_track_id);
        }
        if let Some(cd_import_panel) = cd_import_panel_holder.borrow().as_ref() {
            cd_import_panel.refresh_playing_track();
        }
        now_playing.refresh(&now_playing_state);
        // Advancing the current track shifts the queue tail; keep an open
        // queue popover in sync (a no-op when it is closed).
        if let Some(queue_view) = queue_view_holder.borrow().as_ref() {
            queue_view.refresh_if_visible();
        }
        if let Some(itunes_dj) = itunes_dj_holder.borrow().as_ref() {
            itunes_dj.refresh_if_visible();
        }
        crate::genius_sidebar::playback_changed();
        if let Some(service) = mpris_service.as_deref() {
            let rt = runtime.borrow();
            super::mpris_bridge::publish_remote_catalog(
                &rt,
                service,
                &mut lyrics_cache.borrow_mut(),
            );
            let options = rt.playback_options();
            service.publish_options(
                options.shuffle_enabled(),
                match options.repeat_mode {
                    sustain_app_runtime::RepeatMode::Off => "None",
                    sustain_app_runtime::RepeatMode::One => "Track",
                    sustain_app_runtime::RepeatMode::All => "Playlist",
                },
                f64::from(rt.playback_volume().get()) / 100.0,
            );
            service.publish_playback_state(now_playing_state.state.clone());
            service.publish_now_playing(now_playing_to_mpris_metadata(
                &now_playing_state,
                &rt,
                &mut lyrics_cache.borrow_mut(),
            ));
        }
    })
}

/// Redraws what shows the current track's metadata — Now Playing and the
/// desktop media controls — once the track changed in the library while
/// its playback did not.
pub(super) fn current_track_metadata_changed_callback(
    runtime: &SharedRuntime,
    now_playing: &NowPlayingView,
    mpris_service: Option<SharedMprisService>,
    lyrics_cache: Rc<RefCell<super::mpris_bridge::MprisLyricsCache>>,
) -> Rc<dyn Fn()> {
    let runtime = runtime.clone();
    let now_playing = now_playing.clone();
    Rc::new(move || {
        let now_playing_state = runtime.borrow().now_playing();
        now_playing.refresh(&now_playing_state);
        if let Some(service) = mpris_service.as_deref() {
            lyrics_cache.borrow_mut().invalidate();
            service.publish_now_playing(now_playing_to_mpris_metadata(
                &now_playing_state,
                &runtime.borrow(),
                &mut lyrics_cache.borrow_mut(),
            ));
        }
    })
}

/// The queue source of the Songs list: the library, or under a search the
/// results the user sees.
pub(super) fn songs_queue_source(search_text: &str) -> PlaybackQueueSource {
    searched_queue_source(PlaybackQueueSource::Library, search_text)
}

/// The queue source of the Playlists table for a sidebar selection: the
/// selected playlist, smart playlist or folder, or under a search the
/// results the user sees. `None` for a selection the table never shows.
pub(super) fn playlists_queue_source(
    selection: Option<SidebarSelection>,
    search_text: &str,
) -> Option<PlaybackQueueSource> {
    let listed = match selection? {
        SidebarSelection::Item(PlaylistItem::Playlist(playlist_id)) => {
            PlaybackQueueSource::Playlist(playlist_id)
        }
        SidebarSelection::Item(PlaylistItem::SmartPlaylist(smart_playlist_id)) => {
            PlaybackQueueSource::SmartPlaylist(smart_playlist_id)
        }
        SidebarSelection::Item(PlaylistItem::Folder(folder_id)) => {
            PlaybackQueueSource::PlaylistFolder(folder_id)
        }
        // The table mirrors the Songs rows for the Music entry.
        SidebarSelection::Music => PlaybackQueueSource::Library,
        SidebarSelection::Albums | SidebarSelection::Statistics => return None,
    };
    Some(searched_queue_source(listed, search_text))
}

/// A search narrows a list to a slice of what it lists: the queue the
/// slice defines is those search results, not the listed source itself,
/// so library changes never widen it back (see `RepopulateQueue`).
fn searched_queue_source(listed: PlaybackQueueSource, search_text: &str) -> PlaybackQueueSource {
    let query = normalize_query(search_text);
    if query.is_empty() {
        listed
    } else {
        PlaybackQueueSource::SearchResults {
            within: Box::new(listed),
            query,
        }
    }
}

/// Activation handler for a track table: playback starts at the activated
/// row and continues through the table's rows in display order, so
/// without shuffle the next track is the next row. `queue_source` names
/// what the table lists at activation time; `None` (a list with no track
/// set) ignores the activation.
pub(super) fn track_activated_callback(
    command_controller: &SharedCommandController,
    playback_changed: PlaybackChangedCallback,
    locate_missing_track: &LocateMissingTrackCallback,
    queue_source: impl Fn() -> Option<PlaybackQueueSource> + 'static,
) -> TrackActivatedCallback {
    let command_controller = command_controller.clone();
    let locate_missing_track = locate_missing_track.clone();

    Rc::new(move |activation: TrackActivation| {
        let Some(source) = queue_source() else {
            return;
        };
        play_track_or_offer_locate(
            &command_controller,
            activation.track_id,
            PlaybackQueueRequest {
                source,
                ordered_track_ids: activation.ordered_track_ids,
            },
            &playback_changed,
            &locate_missing_track,
        );
    })
}

/// Re-sorting a list re-sorts the queue it defines: the runtime adopts
/// the new order when the queue was started from this list (see
/// [`PlaybackCommand::ResortQueue`]).
pub(super) fn install_queue_resort(
    table: &TrackTable,
    command_controller: &SharedCommandController,
    queue_source: impl Fn() -> Option<PlaybackQueueSource> + 'static,
) {
    let command_controller = command_controller.clone();
    table.set_rows_reordered_callback(Rc::new(move |ordered_track_ids| {
        let Some(source) = queue_source() else {
            return;
        };
        let _ = command_controller.dispatch(ApplicationCommand::Playback(
            PlaybackCommand::ResortQueue(PlaybackQueueRequest {
                source,
                ordered_track_ids,
            }),
        ));
    }));
}

/// Wires the Playlists header's Play and Shuffle buttons to play the
/// listed tracks (see [`PlaybackCommand::PlayList`]).
pub(super) fn install_playlists_header_playback(
    playlists_header: &PlaylistsHeader,
    command_controller: &SharedCommandController,
    view_queues: &VisibleViewQueues,
    playback_changed: &PlaybackChangedCallback,
) {
    for shuffle in [false, true] {
        let command_controller = command_controller.clone();
        let view_queues = view_queues.clone();
        let playback_changed = playback_changed.clone();
        let play = Rc::new(move || {
            let Some(queue) = view_queues.playlists_queue_request() else {
                return;
            };
            crate::list_playback::play_list(&command_controller, queue, shuffle, &playback_changed);
        });
        if shuffle {
            playlists_header.connect_shuffle(play);
        } else {
            playlists_header.connect_play(play);
        }
    }
}

/// What Play in the menu of the Music and Albums sidebar rows does: play
/// the library, as the Songs view lists it, in order (port of 849b150b).
pub(super) fn make_play_library(
    command_controller: &SharedCommandController,
    view_queues: &VisibleViewQueues,
    playback_changed: &PlaybackChangedCallback,
) -> Rc<dyn Fn()> {
    let command_controller = command_controller.clone();
    let songs_refresh = view_queues.songs_refresh.clone();
    let playback_changed = playback_changed.clone();
    Rc::new(move || {
        crate::list_playback::play_list(
            &command_controller,
            songs_refresh.queue_request(),
            false,
            &playback_changed,
        );
    })
}

/// What Shuffle in the menu of the Music and Albums sidebar rows does:
/// play the library, as the Songs view lists it, shuffled (port of 849b150b).
pub(super) fn make_shuffle_library(
    command_controller: &SharedCommandController,
    view_queues: &VisibleViewQueues,
    playback_changed: &PlaybackChangedCallback,
) -> Rc<dyn Fn()> {
    let command_controller = command_controller.clone();
    let songs_refresh = view_queues.songs_refresh.clone();
    let playback_changed = playback_changed.clone();
    Rc::new(move || {
        crate::list_playback::play_list(
            &command_controller,
            songs_refresh.queue_request(),
            true,
            &playback_changed,
        );
    })
}

fn first_playable_track(
    runtime: &ApplicationRuntime,
    queue: &PlaybackQueueRequest,
) -> Option<TrackId> {
    queue.ordered_track_ids.iter().copied().find(|track_id| {
        runtime
            .library_track(*track_id)
            .is_some_and(|track| !track.location.is_missing())
    })
}

/// The track lists the top-bar Play button and a cleared search reach
/// for: whichever view is visible defines the queue, in the order it
/// lists its tracks.
#[derive(Clone)]
pub(super) struct VisibleViewQueues {
    pub(super) content_stack: ContentStack,
    pub(super) songs_refresh: SongsViewRefresh,
    pub(super) albums_view: AlbumsView,
    pub(super) playlists_table: TrackTable,
    pub(super) duplicates_view: DuplicatesView,
    pub(super) history_view: HistoryView,
    pub(super) sidebar: PlaylistSidebar,
    pub(super) current_search_text: Rc<RefCell<String>>,
    pub(super) cd_import_panel: CdImportPanel,
    pub(super) itunes_dj_holder: Rc<RefCell<Option<crate::itunes_dj::ItunesDjView>>>,
}

impl VisibleViewQueues {
    /// "What would Play start right now?", resolved from the view the user
    /// is looking at when they press it: the first playable track of the
    /// visible list, or of the first album. `None` when that view has no
    /// playable track to anchor on. See issue #60.
    fn play_request(&self, runtime: &SharedRuntime) -> Option<(TrackId, PlaybackQueueRequest)> {
        if self.visible_view().as_deref() == Some(ALBUMS_VIEW) {
            return self.albums_view.first_album_play_request();
        }
        // Resolved before the runtime is borrowed: bringing a stale Songs
        // list up to date rebuilds its rows.
        let queue = self.listed_queue_request()?;
        let track_id = first_playable_track(&runtime.borrow(), &queue)?;
        Some((track_id, queue))
    }

    /// The queue a cleared search widens to: the visible list, now
    /// unfiltered. `None` for the views a search does not narrow into a
    /// queue — album playback always queues the whole album and is never
    /// search-narrowed (#78), the duplicate groups ignore the search, and
    /// the other views list no tracks. The runtime applies the request only
    /// while a track is playing and only when it still contains that track,
    /// so a stale view never clobbers the queue.
    pub(super) fn widened_queue_request(&self) -> Option<PlaybackQueueRequest> {
        match self.visible_view().as_deref() {
            Some(SONGS_VIEW) => Some(self.songs_refresh.queue_request()),
            Some(PLAYLISTS_VIEW) => self.playlists_queue_request(),
            _ => None,
        }
    }

    fn playlists_queue_request(&self) -> Option<PlaybackQueueRequest> {
        let source = playlists_queue_source(
            self.sidebar.current_selection(),
            &self.current_search_text.borrow(),
        )?;
        Some(PlaybackQueueRequest {
            source,
            ordered_track_ids: self.playlists_table.ordered_track_ids(),
        })
    }

    /// The queue the visible track list defines. Songs, and the views that
    /// list no tracks of their own (Statistics, devices, CD import), queue
    /// the library as the Songs view lists it.
    fn listed_queue_request(&self) -> Option<PlaybackQueueRequest> {
        match self.visible_view().as_deref() {
            Some(ALBUMS_VIEW) => None,
            Some(PLAYLISTS_VIEW) => self.playlists_queue_request(),
            Some(DUPLICATES_VIEW) => Some(PlaybackQueueRequest {
                source: PlaybackQueueSource::Duplicates,
                ordered_track_ids: self.duplicates_view.ordered_track_ids(),
            }),
            Some(HISTORY_VIEW) => Some(PlaybackQueueRequest {
                source: PlaybackQueueSource::History,
                ordered_track_ids: self.history_view.ordered_track_ids(),
            }),
            _ => Some(self.songs_refresh.queue_request()),
        }
    }

    fn visible_view(&self) -> Option<glib::GString> {
        self.content_stack.visible_child_name()
    }
}

/// Build the closure that backs both the top-bar Play button and the
/// Space shortcut. When a track is loaded it toggles play/pause; on a
/// cold start (controller stopped, nothing loaded) it begins playback
/// from the currently visible view (see [`VisibleViewQueues`]).
pub(super) fn make_toggle_or_start_playback(
    command_controller: &SharedCommandController,
    runtime: &SharedRuntime,
    view_queues: &VisibleViewQueues,
    playback_changed: &PlaybackChangedCallback,
) -> Rc<dyn Fn()> {
    let command_controller = command_controller.clone();
    let runtime = runtime.clone();
    let view_queues = view_queues.clone();
    let playback_changed = playback_changed.clone();

    Rc::new(move || {
        // `Stopped` is the authoritative "no track is loaded in the
        // controller" signal: a paused/playing track resumes as usual,
        // and only a genuine cold start cold-starts the visible view.
        let is_stopped = matches!(runtime.borrow().playback_state(), PlaybackState::Stopped);
        if is_stopped && view_queues.visible_view().as_deref() == Some(CD_IMPORT_VIEW) {
            // The CD page plays its disc from the first track, through the
            // same path as a double-click.
            view_queues.cd_import_panel.play_from_first_track();
            return;
        }
        if is_stopped && view_queues.visible_view().as_deref() == Some(ITUNES_DJ_VIEW) {
            if let Some(itunes_dj) = view_queues.itunes_dj_holder.borrow().as_ref().cloned() {
                itunes_dj.play_from_view();
            }
            return;
        }
        let dispatched = if is_stopped {
            match view_queues.play_request(&runtime) {
                Some((track_id, queue)) => {
                    if queue.source == PlaybackQueueSource::Album {
                        crate::albums::ensure_shuffle_disabled(&command_controller);
                    }
                    command_controller.dispatch_succeeded(ApplicationCommand::Playback(
                        PlaybackCommand::PlayTrack { track_id, queue },
                    ))
                }
                None => false,
            }
        } else {
            command_controller.dispatch_succeeded(ApplicationCommand::Playback(
                PlaybackCommand::TogglePlayPause,
            ))
        };
        if dispatched {
            playback_changed();
        }
    })
}

/// Enable the top-bar Play button when there is something it can act on
/// — a track already loaded in the controller (so it pauses/resumes) or
/// at least one track in the library (so it cold-starts the visible
/// view). Disabled only when the library is empty and nothing is loaded,
/// so a press is never a silent no-op. See issue #60.
pub(super) fn update_play_pause_sensitivity(titlebar: &Titlebar, runtime: &ApplicationRuntime) {
    let has_current_track = !matches!(runtime.playback_state(), PlaybackState::Stopped);
    let library_has_tracks = !runtime.library_tracks().is_empty();
    titlebar.set_play_pause_sensitive(has_current_track || library_has_tracks);
}

pub(super) fn install_playback_event_callback(
    runtime: &SharedRuntime,
    command_controller: &SharedCommandController,
    playback_changed: &PlaybackChangedCallback,
) {
    let runtime_for_callback = runtime.clone();
    let command_controller = command_controller.clone();
    let playback_changed = playback_changed.clone();
    let state_changed = playback_changed.clone();
    runtime
        .borrow_mut()
        .set_shared_playback_event_callback(Rc::new(move |event| {
            let runtime_for_callback = runtime_for_callback.clone();
            let command_controller = command_controller.clone();
            let playback_changed = playback_changed.clone();
            // Sustain300e: poll puede ejecutarse con el runtime prestado.
            glib::idle_add_local_once(move || match event {
                PlaybackEvent::TransitionStarted(id) => {
                    let _ = runtime_for_callback
                        .borrow_mut()
                        .handle_transition_started(id);
                    playback_changed();
                }
                // Re-publica el estado (ya Playing, con la posición real) a MPRIS.
                PlaybackEvent::Started(_) => playback_changed(),
                PlaybackEvent::TrackEnded => {
                    if command_controller.dispatch_succeeded(ApplicationCommand::Playback(
                        PlaybackCommand::PlayNextTrack,
                    )) {
                        playback_changed();
                    }
                }
                PlaybackEvent::FatalError(error) => {
                    let _ = runtime_for_callback
                        .borrow_mut()
                        .handle_playback_backend_error(error);
                    playback_changed();
                }
                PlaybackEvent::PauseRequested => {
                    let _ = runtime_for_callback
                        .borrow_mut()
                        .handle_playback_pause_request();
                    playback_changed();
                }
            });
        }));
    let weak = Rc::downgrade(runtime);
    let mut previous = None;
    glib::timeout_add_local(std::time::Duration::from_millis(250), move || {
        let Some(runtime) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let changed = if let Ok(mut runtime) = runtime.try_borrow_mut() {
            runtime.poll_playback_events();
            let state = runtime.playback_state();
            let key = (std::mem::discriminant(&state), state.playable());
            let changed = previous != Some(key);
            previous = Some(key);
            if changed {
                let _ = runtime.on_playback_tick();
            }
            changed
        } else {
            false
        };
        // Sustain300e: pausa/seek asíncronos deben actualizar también MPRIS.
        if changed {
            state_changed();
        }
        glib::ControlFlow::Continue
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use sustain_app_runtime::PlaylistId;

    #[test]
    fn a_search_turns_a_listed_source_into_search_results() {
        let playlist_id = PlaylistId::new(1).expect("valid id");
        let selection = Some(SidebarSelection::Item(PlaylistItem::Playlist(playlist_id)));

        assert_eq!(songs_queue_source("  "), PlaybackQueueSource::Library);
        assert_eq!(
            songs_queue_source(" ABBA "),
            PlaybackQueueSource::SearchResults {
                within: Box::new(PlaybackQueueSource::Library),
                query: "abba".to_owned(),
            }
        );
        assert_eq!(
            playlists_queue_source(selection, ""),
            Some(PlaybackQueueSource::Playlist(playlist_id))
        );
        assert_eq!(
            playlists_queue_source(selection, "abba"),
            Some(PlaybackQueueSource::SearchResults {
                within: Box::new(PlaybackQueueSource::Playlist(playlist_id)),
                query: "abba".to_owned(),
            })
        );
    }

    #[test]
    fn a_folder_queues_its_nested_lists() {
        let folder_id = PlaylistFolderId::new(1).expect("valid id");

        assert_eq!(
            playlists_queue_source(
                Some(SidebarSelection::Item(PlaylistItem::Folder(folder_id))),
                ""
            ),
            Some(PlaybackQueueSource::PlaylistFolder(folder_id))
        );
    }
}
