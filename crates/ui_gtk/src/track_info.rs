// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use gtk::prelude::*;
use gtk::{gdk, glib};
use sustain_app_runtime::{ApplicationCommand, MetadataChange, Track, TrackId};
use sustain_i18n::{gettext, pgettext, tr_format};

use super::{
    ArtworkChangedHolder, PlaybackChangedCallback, SharedRuntime,
    artwork_loader::{ArtworkLoader, ArtworkSource},
    command_controller::SharedCommandController,
    util::display_artist,
};

mod artwork;
mod details;
mod equalizer;
mod file_page;
mod form;
mod format;
mod lyrics;
mod multi;
mod options;
mod replace_file;
mod retrieve;
mod tag_chooser;

use artwork::{ArtworkPage, set_frame_texture};
use details::DetailsPage;
use file_page::FilePage;
use lyrics::LyricsPage;
pub(crate) use multi::open_multi_track_info_dialog;

const DIALOG_WIDTH: i32 = 760;
// Sustain300e: 120 px para que Resumen quepa sin cortarse en 1366×768.
const COVER_THUMB_SIZE: i32 = 120;
// Sustain300e: 240 (antes 320) para que los botones de la pestaña Portada
// quepan en las páginas de 400 px de alto (pantalla de 768 px).
const ARTWORK_PREVIEW_SIZE: i32 = 240;
const DIALOG_SIDE_MARGIN: i32 = 18;
const HEADER_GAP_BELOW: i32 = 14;
const NUMBER_ENTRY_WIDTH_CHARS: i32 = 5;
const PAIR_ENTRY_WIDTH_CHARS: i32 = 4;
/// Alto máximo de las páginas para que el diálogo quepa en 1366×768
/// (menos la barra superior, la cabecera y los botones).
const MAX_PAGES_HEIGHT: i32 = 400;

/// Stack name of the Artwork tab, where Ctrl+V pastes the artwork.
const SUMMARY_PAGE: &str = "summary";
const DETAILS_PAGE: &str = "details";
const LYRICS_PAGE: &str = "lyrics";
const ARTWORK_PAGE: &str = "artwork";

#[allow(clippy::too_many_arguments)]
pub(crate) fn open_track_info_dialog(
    parent: &gtk::Window,
    runtime: &SharedRuntime,
    command_controller: &SharedCommandController,
    artwork_changed_holder: &ArtworkChangedHolder,
    playback_changed: PlaybackChangedCallback,
    artwork_loader: &ArtworkLoader,
    ordered_track_ids: Vec<TrackId>,
    start_index: usize,
) {
    let Some(track_id) = ordered_track_ids.get(start_index).copied() else {
        return;
    };
    let Some(initial) = load_track(runtime, track_id) else {
        return;
    };
    let cursor = Rc::new(RefCell::new(DialogCursor::new(
        ordered_track_ids,
        start_index,
        initial.track.clone(),
    )));

    let window = gtk::Window::builder()
        .title(get_info_title(&initial.track))
        .transient_for(parent)
        .modal(true)
        .resizable(false)
        .default_width(DIALOG_WIDTH)
        .build();
    window.add_css_class("track-info-window");

    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    outer.set_margin_bottom(16);

    let header = build_header(&initial.track);
    // Sustain300e: portada y cabecera pertenecen exclusivamente al Resumen.

    let stack = gtk::Stack::new();
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    stack.set_transition_duration(120);
    stack.set_hexpand(true);
    stack.set_vhomogeneous(false);
    stack.set_margin_top(12);
    stack.set_margin_start(DIALOG_SIDE_MARGIN);
    stack.set_margin_end(DIALOG_SIDE_MARGIN);

    let details = DetailsPage::new(
        &initial.track.metadata,
        initial.track.rating,
        &initial.track.statistics,
        runtime.borrow().distinct_genres(),
    );

    let artwork = ArtworkPage::new(
        parent,
        command_controller,
        artwork_changed_holder,
        playback_changed,
        initial.track.id,
        header.cover_frame.clone(),
        artwork_loader,
        initial.artwork_source.clone(),
        initial.has_embedded_artwork,
    );

    let equalizer = equalizer::EqualizerPage::new(runtime, command_controller, initial.track.id);
    let options = options::OptionsPage::new(runtime, command_controller, initial.track.id);
    options.widget.append(&equalizer.widget);

    let lyrics = LyricsPage::new(&initial.track.metadata);

    let file_page = FilePage::new(runtime, &initial.track, initial.absolute_path.as_deref());
    // Sustain300e: "Reemplazar archivo…" debajo de los datos del archivo.
    let file_tab = gtk::Box::new(gtk::Orientation::Vertical, 0);
    file_tab.append(&header.widget);
    file_tab.append(&file_page.widget);
    let file_actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    file_actions.append(&replace_file::replace_file_button(
        &window,
        command_controller,
        Rc::new({
            let cursor = cursor.clone();
            move || cursor.borrow().current_track.clone()
        }),
    ));
    let tag_button = tag_chooser::tag_search_button(
        &window,
        command_controller,
        Rc::new({
            let cursor = cursor.clone();
            move || cursor.borrow().current_track.clone()
        }),
    );
    tag_button.set_margin_top(12);
    file_actions.append(&tag_button);
    file_tab.append(&file_actions);
    // Sustain300e: orden clásico de las siete pestañas de iTunes.
    stack.add_titled(&file_tab, Some(SUMMARY_PAGE), &gettext("Summary"));
    stack.add_titled(&details.widget, Some(DETAILS_PAGE), &gettext("Info"));
    stack.add_titled(&options.video_widget, Some("video"), &gettext("Video"));
    stack.add_titled(
        &details.sorting_widget,
        Some("sorting"),
        &gettext("Sorting"),
    );
    stack.add_titled(&options.widget, Some("options"), &gettext("Options"));
    stack.add_titled(&lyrics.widget, Some(LYRICS_PAGE), &gettext("Lyrics"));
    stack.add_titled(
        &artwork.widget,
        Some(ARTWORK_PAGE),
        &pgettext("Get Info tab", "Artwork"),
    );
    stack.set_visible_child_name(SUMMARY_PAGE);

    let switcher = gtk::StackSwitcher::new();
    switcher.set_stack(Some(&stack));
    switcher.set_halign(gtk::Align::Center);
    switcher.set_margin_top(HEADER_GAP_BELOW);
    switcher.set_margin_start(DIALOG_SIDE_MARGIN);
    switcher.set_margin_end(DIALOG_SIDE_MARGIN);
    outer.append(&switcher);
    // Sustain300e: en la pantalla de 768 px la pestaña Detalles era más alta
    // que la pantalla; las páginas se desplazan dentro de un alto máximo.
    let pages_scroll = gtk::ScrolledWindow::new();
    pages_scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
    pages_scroll.set_propagate_natural_height(true);
    pages_scroll.set_max_content_height(MAX_PAGES_HEIGHT);
    pages_scroll.set_vexpand(true);
    pages_scroll.set_child(Some(&stack));
    outer.append(&pages_scroll);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::Fill);
    buttons.set_margin_top(14);
    buttons.set_margin_start(DIALOG_SIDE_MARGIN);
    buttons.set_margin_end(DIALOG_SIDE_MARGIN);
    let previous = navigation_button("go-previous-symbolic", &gettext("Previous track (Ctrl+[)"));
    let next = navigation_button("go-next-symbolic", &gettext("Next track (Ctrl+])"));
    buttons.append(&previous);
    buttons.append(&next);
    // Sustain300e: acciones de cada pestaña en la barra inferior (portado de 250f1b30).
    buttons.append(&page_actions(
        &stack,
        &[
            (SUMMARY_PAGE, &file_page.show_in_folder),
            (DETAILS_PAGE, &details.retrieve_button),
            (LYRICS_PAGE, &lyrics.retrieve_button),
        ],
    ));
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    buttons.append(&spacer);
    let cancel = gtk::Button::with_label(&gettext("Cancel"));
    let ok = gtk::Button::with_label(&gettext("OK"));
    ok.add_css_class("suggested-action");
    buttons.append(&cancel);
    buttons.append(&ok);
    outer.append(&buttons);

    window.set_child(Some(&outer));

    // Make OK the dialog's default action so Enter in any single-line
    // field commits the edits (issue #57). The entries opt in via
    // `set_activates_default` in their form factories.
    window.set_default_widget(Some(&ok));

    // The handlers below belong to widgets of this window: they reach the
    // window, and the buttons that own them, weakly (#370).
    let window_for_cancel = window.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(window) = window_for_cancel.upgrade() {
            window.close();
        }
    });

    let pages = Rc::new(DialogPages {
        stack: stack.clone(),
        header,
        details,
        artwork,
        lyrics,
        equalizer,
        options,
        file: file_page,
    });
    retrieve::connect_retrieve_buttons(&pages, &cursor, command_controller);
    refresh_navigation_buttons(runtime, &cursor, &previous, &next);

    let navigate = {
        let window = window.downgrade();
        let runtime = runtime.clone();
        let cursor = cursor.clone();
        let pages = pages.clone();
        let command_controller = command_controller.clone();
        let previous = previous.downgrade();
        let next = next.downgrade();
        Rc::new(move |direction| {
            let (Some(window), Some(previous), Some(next)) =
                (window.upgrade(), previous.upgrade(), next.upgrade())
            else {
                return;
            };
            if !commit_current(&cursor, &pages, &command_controller) {
                return;
            }
            let Some(index) = find_valid_index(&runtime, &cursor.borrow(), direction) else {
                refresh_navigation_buttons(&runtime, &cursor, &previous, &next);
                return;
            };
            let track_id = cursor.borrow().ordered_ids[index];
            let Some(loaded) = load_track(&runtime, track_id) else {
                return;
            };
            reload_dialog(&window, &cursor, &pages, index, loaded);
            refresh_navigation_buttons(&runtime, &cursor, &previous, &next);
        })
    };
    let navigate_previous = navigate.clone();
    previous.connect_clicked(move |_| navigate_previous(Direction::Previous));
    next.connect_clicked(move |_| navigate(Direction::Next));

    let key_controller = gtk::EventControllerKey::new();
    let previous_for_key = previous.clone();
    let next_for_key = next.clone();
    let pages_for_key = pages.clone();
    key_controller.connect_key_pressed(move |controller, key, _keycode, state| {
        let control = state.contains(gdk::ModifierType::CONTROL_MASK);
        if key == gdk::Key::Escape {
            if let Some(window) = controller.widget().and_downcast::<gtk::Window>() {
                window.close();
            }
            glib::Propagation::Stop
        } else if control && key == gdk::Key::bracketleft {
            if previous_for_key.is_sensitive() {
                previous_for_key.emit_clicked();
            }
            glib::Propagation::Stop
        } else if control && key == gdk::Key::bracketright {
            if next_for_key.is_sensitive() {
                next_for_key.emit_clicked();
            }
            glib::Propagation::Stop
        } else if control
            && key.to_lower() == gdk::Key::v
            && stack.visible_child_name().as_deref() == Some(ARTWORK_PAGE)
        {
            // The Artwork tab holds no text field, so a paste there can
            // only mean the artwork; other tabs keep Ctrl+V for their
            // fields, which see it first.
            pages_for_key.artwork.paste();
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    window.add_controller(key_controller);

    let command_controller = command_controller.clone();
    let window_for_ok = window.downgrade();
    let cursor_for_ok = cursor.clone();
    let pages_for_ok = pages.clone();
    ok.connect_clicked(move |_| {
        if commit_current(&cursor_for_ok, &pages_for_ok, &command_controller)
            && let Some(window) = window_for_ok.upgrade()
        {
            window.close();
        }
    });

    window.present();
}

/// The bottom bar's slot for the action of the tab shown: each of
/// `actions` while its tab is shown, nothing for a tab without one. The
/// actions take no row of their tabs.
fn page_actions(stack: &gtk::Stack, actions: &[(&str, &gtk::Button)]) -> gtk::Stack {
    const NO_ACTION: &str = "none";
    let slot = gtk::Stack::new();
    slot.set_hhomogeneous(false);
    slot.set_margin_start(8);
    slot.add_named(
        &gtk::Box::new(gtk::Orientation::Horizontal, 0),
        Some(NO_ACTION),
    );
    for (page, action) in actions {
        slot.add_named(*action, Some(page));
    }
    let follow = move |stack: &gtk::Stack, slot: &gtk::Stack| {
        let page = stack
            .visible_child_name()
            .filter(|page| slot.child_by_name(page).is_some());
        slot.set_visible_child_name(page.as_deref().unwrap_or(NO_ACTION));
    };
    follow(stack, &slot);
    let slot_for_pages = slot.downgrade();
    stack.connect_visible_child_name_notify(move |stack| {
        if let Some(slot) = slot_for_pages.upgrade() {
            follow(stack, &slot);
        }
    });
    slot
}

struct DialogCursor {
    ordered_ids: Vec<TrackId>,
    index: usize,
    current_track: Track,
    baseline_metadata: sustain_app_runtime::TrackMetadata,
    baseline_rating: sustain_app_runtime::Rating,
}

impl DialogCursor {
    fn new(ordered_ids: Vec<TrackId>, index: usize, track: Track) -> Self {
        let mut cursor = Self {
            ordered_ids,
            index,
            current_track: track.clone(),
            baseline_metadata: track.metadata.clone(),
            baseline_rating: track.rating,
        };
        cursor.replace_current(index, track);
        cursor
    }

    fn replace_current(&mut self, index: usize, track: Track) {
        self.index = index;
        self.baseline_metadata = track.metadata.clone();
        self.baseline_rating = track.rating;
        self.current_track = track;
    }
}

struct LoadedTrack {
    track: Track,
    absolute_path: Option<PathBuf>,
    artwork_source: Option<ArtworkSource>,
    has_embedded_artwork: bool,
}

struct DialogPages {
    stack: gtk::Stack,
    header: Header,
    details: DetailsPage,
    artwork: ArtworkPage,
    lyrics: LyricsPage,
    equalizer: equalizer::EqualizerPage,
    options: options::OptionsPage,
    file: FilePage,
}

impl DialogPages {
    /// The track as the Details and Lyrics tabs show it, edits included,
    /// or the first Details field whose text is not a value it accepts.
    /// Sustain300e: portado desde upstream `ee0f41fb`.
    fn form_metadata(
        &self,
        cursor: &DialogCursor,
    ) -> Result<sustain_app_runtime::TrackMetadata, details::InvalidField> {
        let mut metadata = self.details.form_metadata(&cursor.baseline_metadata)?;
        metadata.apply_change(&MetadataChange {
            lyrics: self.lyrics.lyrics_diff(&cursor.baseline_metadata),
            ..MetadataChange::default()
        });
        Ok(metadata)
    }

    /// Return the user to `invalid`, a field of the tab named `page`
    /// holding text it cannot take, and say what it takes.
    fn refuse(
        &self,
        page: &str,
        invalid: details::InvalidField,
        command_controller: &SharedCommandController,
    ) {
        self.stack.set_visible_child_name(page);
        invalid.entry.grab_focus();
        command_controller.report_command_warning(invalid.message);
    }

    fn show_details(&self) {
        self.stack.set_visible_child_name(DETAILS_PAGE);
    }
}

#[derive(Clone, Copy)]
enum Direction {
    Previous,
    Next,
}

fn load_track(runtime: &SharedRuntime, track_id: TrackId) -> Option<LoadedTrack> {
    let runtime = runtime.borrow();
    let track = runtime.library_track(track_id)?.clone();
    let absolute_path = runtime.absolute_track_path(&track);
    let artwork_source = absolute_path.as_ref().map(|absolute| {
        ArtworkSource::embedded_track(track.location.path().to_path_buf(), absolute.clone())
    });
    let has_embedded_artwork = track.has_embedded_artwork == Some(true);
    Some(LoadedTrack {
        track,
        absolute_path,
        artwork_source,
        has_embedded_artwork,
    })
}

fn reload_dialog(
    window: &gtk::Window,
    cursor: &Rc<RefCell<DialogCursor>>,
    pages: &DialogPages,
    index: usize,
    loaded: LoadedTrack,
) {
    cursor
        .borrow_mut()
        .replace_current(index, loaded.track.clone());
    window.set_title(Some(&get_info_title(&loaded.track)));
    pages.header.reload(&loaded.track);
    pages.details.reload(
        &loaded.track.metadata,
        loaded.track.rating,
        &loaded.track.statistics,
    );
    pages.artwork.reload(
        loaded.track.id,
        loaded.artwork_source,
        loaded.has_embedded_artwork,
    );
    pages.lyrics.reload(&loaded.track.metadata);
    pages.equalizer.reload(loaded.track.id);
    pages.options.reload(loaded.track.id);
    pages
        .file
        .reload(&loaded.track, loaded.absolute_path.as_deref());
}

fn commit_current(
    cursor: &Rc<RefCell<DialogCursor>>,
    pages: &DialogPages,
    command_controller: &SharedCommandController,
) -> bool {
    let cursor = cursor.borrow();
    let mut change = match pages.details.metadata_diff(&cursor.baseline_metadata) {
        Ok(change) => change,
        Err(invalid) => {
            // Nothing is written while a field holds text it cannot take:
            // the dialog stays on this track, back on that field.
            drop(cursor);
            pages.show_details();
            invalid.entry.grab_focus();
            command_controller.report_command_warning(invalid.message);
            return false;
        }
    };
    change.lyrics = pages.lyrics.lyrics_diff(&cursor.baseline_metadata);
    let commands = edit_commands(
        cursor.current_track.id,
        change,
        cursor.baseline_rating,
        pages.details.current_rating(),
        pages.details.play_count_reset_requested(),
    );
    drop(cursor);

    // Every command is attempted even after one fails; the views follow
    // whatever the runtime committed.
    let mut all_succeeded = true;
    for command in commands {
        all_succeeded &= command_controller.dispatch(command).is_ok();
    }
    all_succeeded &= pages.artwork.commit();
    all_succeeded &= pages.equalizer.commit();
    all_succeeded &= pages.options.commit();
    all_succeeded
}

/// The commands one track's edits make. Reset is dispatched whenever the
/// user asked for it: it clears skips as well as plays, so a track with
/// no plays can still have history to reset.
fn edit_commands(
    track_id: TrackId,
    change: MetadataChange,
    baseline_rating: sustain_app_runtime::Rating,
    new_rating: sustain_app_runtime::Rating,
    reset_requested: bool,
) -> Vec<ApplicationCommand> {
    let mut commands = Vec::new();
    if change != MetadataChange::default() {
        commands.push(ApplicationCommand::UpdateMetadata {
            track_id,
            change: Box::new(change),
        });
    }
    if new_rating != baseline_rating {
        commands.push(ApplicationCommand::SetRating {
            track_id,
            rating: new_rating,
        });
    }
    if reset_requested {
        commands.push(ApplicationCommand::ResetPlayCount { track_id });
    }
    commands
}

fn refresh_navigation_buttons(
    runtime: &SharedRuntime,
    cursor: &Rc<RefCell<DialogCursor>>,
    previous: &gtk::Button,
    next: &gtk::Button,
) {
    let cursor = cursor.borrow();
    previous.set_sensitive(find_valid_index(runtime, &cursor, Direction::Previous).is_some());
    next.set_sensitive(find_valid_index(runtime, &cursor, Direction::Next).is_some());
}

fn find_valid_index(
    runtime: &SharedRuntime,
    cursor: &DialogCursor,
    direction: Direction,
) -> Option<usize> {
    let runtime = runtime.borrow();
    find_valid_index_by(cursor, direction, |track_id| {
        runtime.library_track(track_id).is_some()
    })
}

fn find_valid_index_by(
    cursor: &DialogCursor,
    direction: Direction,
    contains: impl Fn(TrackId) -> bool,
) -> Option<usize> {
    let mut index = cursor.index;
    loop {
        index = match direction {
            Direction::Previous => index.checked_sub(1)?,
            Direction::Next => index
                .checked_add(1)
                .filter(|index| *index < cursor.ordered_ids.len())?,
        };
        let track_id = cursor.ordered_ids[index];
        if contains(track_id) {
            return Some(index);
        }
    }
}

fn navigation_button(icon_name: &str, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon_name);
    button.set_tooltip_text(Some(tooltip));
    button
}

fn track_display_name(track: &Track) -> String {
    track
        .metadata
        .title
        .as_deref()
        .filter(|title| !title.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| {
            track
                .location
                .path()
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| gettext("Untitled"))
}

/// The dialog's title for one track: "Get Info - <track name>".
fn get_info_title(track: &Track) -> String {
    tr_format!(
        gettext("Get Info - {track}"),
        track = track_display_name(track)
    )
}

/// The header's title line: the title tag, or "Untitled" without one.
fn header_title(track: &Track) -> String {
    track
        .metadata
        .title
        .clone()
        .unwrap_or_else(|| gettext("Untitled"))
}

struct Header {
    widget: gtk::Box,
    cover_frame: gtk::Frame,
    title: gtk::Label,
    artist: gtk::Label,
    album: gtk::Label,
}

impl Header {
    fn reload(&self, track: &Track) {
        self.title.set_text(&header_title(track));
        self.artist.set_text(&display_artist(&track.metadata));
        self.album
            .set_text(track.metadata.album.as_deref().unwrap_or_default());
        self.album.set_visible(track.metadata.album.is_some());
    }
}

fn build_header(track: &Track) -> Header {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    row.add_css_class("track-info-header");
    row.set_hexpand(true);

    let cover_frame = gtk::Frame::new(None);
    cover_frame.add_css_class("track-info-cover");
    cover_frame.set_size_request(COVER_THUMB_SIZE, COVER_THUMB_SIZE);
    cover_frame.set_valign(gtk::Align::Center);
    // Starts as a placeholder; the decoded thumbnail is filled in by the
    // Artwork page's shared-loader request once the cover decodes (#107).
    set_frame_texture(&cover_frame, None, COVER_THUMB_SIZE);
    row.append(&cover_frame);

    let info = gtk::Box::new(gtk::Orientation::Vertical, 2);
    info.set_valign(gtk::Align::Center);
    info.set_hexpand(true);

    let title = gtk::Label::new(Some(&header_title(track)));
    title.add_css_class("track-info-title");
    title.set_xalign(0.0);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    info.append(&title);

    let artist = gtk::Label::new(Some(&display_artist(&track.metadata)));
    artist.add_css_class("track-info-artist");
    artist.set_xalign(0.0);
    artist.set_ellipsize(gtk::pango::EllipsizeMode::End);
    info.append(&artist);

    let album = gtk::Label::new(track.metadata.album.as_deref());
    album.add_css_class("track-info-album");
    album.set_xalign(0.0);
    album.set_ellipsize(gtk::pango::EllipsizeMode::End);
    album.set_visible(track.metadata.album.is_some());
    info.append(&album);

    row.append(&info);
    Header {
        widget: row,
        cover_frame,
        title,
        artist,
        album,
    }
}

#[cfg(test)]
mod tests {
    use gtk::prelude::*;
    use std::{cell::RefCell, path::PathBuf, rc::Rc};

    use sustain_app_runtime::{
        PlayStatistics, Rating, Track, TrackId, TrackLocation, TrackMetadata, TrackRelativePath,
    };

    use super::{DialogCursor, Direction, edit_commands, find_valid_index_by};
    use sustain_app_runtime::{ApplicationCommand, MetadataChange};

    #[test]
    fn the_closed_dialog_is_released() {
        crate::test_support::with_gtk(|| {
            // A genre gives the Genre field its suggestion list.
            let mut first = track(1, "One", 0, 0);
            first.metadata.genre = Some("Rock".to_owned());
            let runtime =
                crate::test_support::runtime_with_tracks(vec![first, track(2, "Two", 0, 0)]);
            let command_controller: crate::command_controller::SharedCommandController = Rc::new(
                crate::command_controller::UiCommandController::new(runtime.clone()),
            );
            let artwork_loader = crate::test_support::artwork_loader();
            let parent = gtk::Window::new();
            super::open_track_info_dialog(
                &parent,
                &runtime,
                &command_controller,
                &Rc::new(RefCell::new(None)),
                Rc::new(|| {}),
                &artwork_loader,
                vec![
                    TrackId::new(1).expect("track id"),
                    TrackId::new(2).expect("track id"),
                ],
                0,
            );
            crate::test_support::assert_closes_and_disposes("Get Info - One");
            parent.destroy();
        });
    }

    #[test]
    fn a_requested_reset_is_dispatched_for_a_track_with_skips_but_no_plays() {
        let track_id = TrackId::new(1).expect("track id");
        let commands = edit_commands(
            track_id,
            MetadataChange::default(),
            Rating::unrated(),
            Rating::unrated(),
            true,
        );
        assert!(matches!(
            commands.as_slice(),
            [ApplicationCommand::ResetPlayCount { track_id: reset }] if *reset == track_id
        ));
    }

    #[test]
    fn advancing_cursor_re_snapshots_the_new_track_baseline() {
        let first = track(1, "First", 2, 1);
        let second = track(2, "Second", 4, 3);
        let mut cursor = DialogCursor::new(vec![first.id, second.id], 0, first);

        cursor.replace_current(1, second.clone());

        assert_eq!(cursor.index, 1);
        assert_eq!(cursor.current_track.id, second.id);
        assert_eq!(cursor.baseline_metadata, second.metadata);
        assert_eq!(cursor.baseline_rating, second.rating);
    }

    #[test]
    fn navigation_skips_tracks_removed_after_dialog_open() {
        let first = track(1, "First", 0, 0);
        let removed = track(2, "Removed", 0, 0);
        let third = track(3, "Third", 0, 0);
        let cursor = DialogCursor::new(vec![first.id, removed.id, third.id], 0, first);

        let target = find_valid_index_by(&cursor, Direction::Next, |track_id| track_id == third.id);

        assert_eq!(target, Some(2));
    }

    #[test]
    fn the_bottom_bar_holds_the_action_of_the_tab_shown() {
        crate::test_support::with_gtk(|| {
            let pages = gtk::Stack::new();
            for page in ["with", "without"] {
                pages.add_named(&gtk::Box::new(gtk::Orientation::Vertical, 0), Some(page));
            }
            let action = gtk::Button::with_label("Act");

            let slot = super::page_actions(&pages, &[("with", &action)]);
            assert_eq!(slot.visible_child().as_ref(), Some(action.upcast_ref()));

            pages.set_visible_child_name("without");
            assert_ne!(slot.visible_child().as_ref(), Some(action.upcast_ref()));
            pages.set_visible_child_name("with");
            assert_eq!(slot.visible_child().as_ref(), Some(action.upcast_ref()));
        });
    }

    fn track(id: i64, title: &str, play_count: u64, rating: u8) -> Track {
        let metadata = TrackMetadata {
            title: Some(title.to_owned()),
            ..TrackMetadata::default()
        };
        Track {
            id: TrackId::new(id).expect("positive track id"),
            location: TrackLocation::available(
                TrackRelativePath::new(PathBuf::from(format!("{title}.flac")))
                    .expect("valid relative path"),
            ),
            metadata,
            rating: Rating::new(rating).expect("rating in range"),
            statistics: PlayStatistics {
                play_count,
                ..PlayStatistics::default()
            },
            file_size_bytes: None,
            has_embedded_artwork: None,
            checked: true,
            file_modified_at: None,
        }
    }
}
