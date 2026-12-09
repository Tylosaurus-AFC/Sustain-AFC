// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Sustain300e: vistas «Películas» y «Series» estilo iTunes con cuadrícula de pósteres 2:3,
//! punto azul de no vista, filtro No vistas y cambio entre Cuadrícula y Lista.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use gtk::prelude::*;
use sustain_domain::{MediaType, Track, TrackId};
use sustain_i18n::{gettext, tr_format};

use crate::{
    SharedRuntime,
    artwork_loader::{ArtworkLoader, ArtworkSource},
    command_controller::SharedCommandController,
    content_stack::ContentStack,
    sidebar::PlaylistSidebar,
};

const POSTER_WIDTH: i32 = 132;
const POSTER_HEIGHT: i32 = 198;
const LIST_THUMB_WIDTH: i32 = 36;
const LIST_THUMB_HEIGHT: i32 = 54;

#[derive(Clone, Copy, PartialEq, Eq)]
enum VideoDisplayMode {
    Grid,
    List,
}

#[derive(Clone)]
struct VideoSection {
    is_tv: bool,
    unwatched_only: Rc<Cell<bool>>,
    display_mode: Rc<Cell<VideoDisplayMode>>,
    stack: gtk::Stack,
    grid: gtk::FlowBox,
    list: gtk::ListBox,
    status: gtk::Label,
    ids: Rc<RefCell<Vec<TrackId>>>,
    generation: Rc<Cell<u64>>,
}

#[derive(Clone)]
pub(crate) struct VideoViews {
    runtime: SharedRuntime,
    commands: SharedCommandController,
    artwork_loader: ArtworkLoader,
    movies_row: gtk::Box,
    tv_shows_row: gtk::Box,
    movies: VideoSection,
    tv_shows: VideoSection,
}

pub(crate) fn install(
    stack: &ContentStack,
    sidebar: &PlaylistSidebar,
    runtime: SharedRuntime,
    commands: SharedCommandController,
    artwork_loader: ArtworkLoader,
) -> VideoViews {
    let (movies_page, movies) = build_video_page(&gettext("Movies"), false);
    let (tv_shows_page, tv_shows) = build_video_page(&gettext("TV Shows"), true);

    stack.widget().add_named(&movies_page, Some("movies"));
    stack.widget().add_named(&tv_shows_page, Some("tv-shows"));

    let movies_row = sidebar.add_movies_navigation(Rc::new({
        let stack = stack.clone();
        move || stack.set_visible_child_name("movies")
    }));
    let tv_shows_row = sidebar.add_tv_shows_navigation(Rc::new({
        let stack = stack.clone();
        move || stack.set_visible_child_name("tv-shows")
    }));

    let views = VideoViews {
        runtime,
        commands,
        artwork_loader,
        movies_row,
        tv_shows_row,
        movies,
        tv_shows,
    };
    views.connect_section_controls(&views.movies);
    views.connect_section_controls(&views.tv_shows);
    views.refresh();
    views
}

impl VideoViews {
    fn connect_section_controls(&self, section: &VideoSection) {
        let views = self.clone();
        let section_clone = section.clone();
        section.grid.connect_child_activated(move |_, child| {
            let index = child.index();
            if index >= 0
                && let Some(&id) = section_clone.ids.borrow().get(index as usize)
            {
                views.play_video(id);
            }
        });
    }

    pub(crate) fn refresh(&self) {
        let mut movie_ids = self.runtime.borrow().tracks_by_media_type(MediaType::Movie);
        movie_ids.extend(
            self.runtime
                .borrow()
                .tracks_by_media_type(MediaType::HomeVideo),
        );
        let tv_ids = self
            .runtime
            .borrow()
            .tracks_by_media_type(MediaType::TvShow);

        self.movies_row.set_visible(!movie_ids.is_empty());
        self.tv_shows_row.set_visible(!tv_ids.is_empty());

        *self.movies.ids.borrow_mut() = movie_ids;
        *self.tv_shows.ids.borrow_mut() = tv_ids;

        self.render_section(&self.movies);
        self.render_section(&self.tv_shows);
    }

    fn render_section(&self, section: &VideoSection) {
        let next_gen = section.generation.get().wrapping_add(1);
        section.generation.set(next_gen);

        while let Some(child) = section.grid.first_child() {
            section.grid.remove(&child);
        }
        while let Some(child) = section.list.first_child() {
            section.list.remove(&child);
        }

        let unwatched_only = section.unwatched_only.get();
        let all_ids = section.ids.borrow().clone();
        let runtime = self.runtime.borrow();
        let mut visible_ids = Vec::with_capacity(all_ids.len());

        for &id in &all_ids {
            let Some(track) = runtime.library_track(id) else {
                continue;
            };
            if unwatched_only && track.statistics.play_count > 0 {
                continue;
            }
            visible_ids.push(id);
            let options = runtime.song_options(id).unwrap_or_default();
            let artwork_source = runtime.absolute_track_path(track).map(|absolute| {
                ArtworkSource::embedded_track(track.location.path().to_path_buf(), absolute)
            });
            let card = self.build_poster_card(
                track,
                &options,
                artwork_source.as_ref(),
                section.is_tv,
                &section.generation,
                next_gen,
            );
            section.grid.append(&card);

            let row = self.build_list_row(
                track,
                &options,
                artwork_source.as_ref(),
                section.is_tv,
                &section.generation,
                next_gen,
            );
            section.list.append(&row);
        }

        drop(runtime);
        *section.ids.borrow_mut() = all_ids;

        let mode_name = match section.display_mode.get() {
            VideoDisplayMode::Grid => "grid",
            VideoDisplayMode::List => "list",
        };
        section.stack.set_visible_child_name(mode_name);

        let count = visible_ids.len();
        let status_text = if section.is_tv {
            tr_format!(gettext("{count} episodes"), count = count)
        } else {
            tr_format!(gettext("{count} movies"), count = count)
        };
        section.status.set_text(&status_text);
    }

    fn build_poster_card(
        &self,
        track: &Track,
        options: &sustain_domain::SongOptions,
        artwork_source: Option<&ArtworkSource>,
        is_tv: bool,
        generation: &Rc<Cell<u64>>,
        expected_gen: u64,
    ) -> gtk::Box {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
        card.add_css_class("video-poster-card");
        card.set_size_request(POSTER_WIDTH, -1);
        card.set_halign(gtk::Align::Center);

        let frame = self.build_poster_widget(
            artwork_source,
            is_tv,
            POSTER_WIDTH,
            POSTER_HEIGHT,
            generation,
            expected_gen,
        );
        card.append(&frame);

        let title_row = gtk::Box::new(gtk::Orientation::Horizontal, 5);
        title_row.set_halign(gtk::Align::Center);
        if track.statistics.play_count == 0 {
            let dot = gtk::Label::new(Some("●"));
            dot.add_css_class("video-unwatched-dot");
            dot.set_tooltip_text(Some(&gettext("Unwatched")));
            title_row.append(&dot);
        }

        let title_label = gtk::Label::new(Some(track_title(track)));
        title_label.add_css_class("video-poster-title");
        title_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        title_label.set_max_width_chars(18);
        title_label.set_tooltip_text(Some(track_title(track)));
        title_row.append(&title_label);
        card.append(&title_row);

        let meta_text = video_subtitle(track, options, is_tv);
        if !meta_text.is_empty() {
            let meta = gtk::Label::new(Some(&meta_text));
            meta.add_css_class("video-poster-meta");
            meta.set_ellipsize(gtk::pango::EllipsizeMode::End);
            meta.set_max_width_chars(20);
            meta.set_halign(gtk::Align::Center);
            card.append(&meta);
        }

        card
    }

    fn build_list_row(
        &self,
        track: &Track,
        options: &sustain_domain::SongOptions,
        artwork_source: Option<&ArtworkSource>,
        is_tv: bool,
        generation: &Rc<Cell<u64>>,
        expected_gen: u64,
    ) -> gtk::Box {
        let row_box = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        row_box.add_css_class("video-list-row");

        let dot = gtk::Label::new(Some(if track.statistics.play_count == 0 {
            "●"
        } else {
            " "
        }));
        dot.add_css_class("video-unwatched-dot");
        dot.set_width_chars(2);
        row_box.append(&dot);

        let thumb = self.build_poster_widget(
            artwork_source,
            is_tv,
            LIST_THUMB_WIDTH,
            LIST_THUMB_HEIGHT,
            generation,
            expected_gen,
        );
        row_box.append(&thumb);

        let text_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
        text_box.set_hexpand(true);
        text_box.set_valign(gtk::Align::Center);

        let title_label = gtk::Label::new(Some(track_title(track)));
        title_label.set_xalign(0.0);
        title_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        title_label.add_css_class("heading");
        text_box.append(&title_label);

        let subtitle = video_subtitle(track, options, is_tv);
        if !subtitle.is_empty() {
            let sub_label = gtk::Label::new(Some(&subtitle));
            sub_label.set_xalign(0.0);
            sub_label.add_css_class("dim-label");
            sub_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            text_box.append(&sub_label);
        }

        let play_btn = gtk::Button::from_icon_name("media-playback-start-symbolic");
        play_btn.add_css_class("flat");
        play_btn.set_valign(gtk::Align::Center);
        play_btn.set_tooltip_text(Some(&gettext("Play")));
        let views = self.clone();
        let id = track.id;
        play_btn.connect_clicked(move |_| views.play_video(id));

        row_box.append(&text_box);
        row_box.append(&play_btn);
        row_box
    }

    fn build_poster_widget(
        &self,
        artwork_source: Option<&ArtworkSource>,
        is_tv: bool,
        width: i32,
        height: i32,
        generation: &Rc<Cell<u64>>,
        expected_gen: u64,
    ) -> gtk::Overlay {
        let overlay = gtk::Overlay::new();
        overlay.add_css_class("video-poster-frame");
        overlay.set_size_request(width, height);
        overlay.set_overflow(gtk::Overflow::Hidden);

        let placeholder = gtk::Box::new(gtk::Orientation::Vertical, 0);
        placeholder.add_css_class("video-poster-placeholder");
        placeholder.set_size_request(width, height);
        placeholder.set_halign(gtk::Align::Fill);
        placeholder.set_valign(gtk::Align::Fill);
        let icon_name = if is_tv {
            "video-display-symbolic"
        } else {
            "video-x-generic-symbolic"
        };
        let icon = gtk::Image::from_icon_name(icon_name);
        icon.set_pixel_size((width / 3).clamp(18, 44));
        icon.set_hexpand(true);
        icon.set_vexpand(true);
        icon.set_halign(gtk::Align::Center);
        icon.set_valign(gtk::Align::Center);
        placeholder.append(&icon);
        overlay.set_child(Some(&placeholder));

        let Some(source) = artwork_source else {
            return overlay;
        };
        if let Some(decoded) = self.artwork_loader.cached(source) {
            if let Some(texture) = decoded.tile_texture {
                set_poster_texture(&overlay, &texture, width, height);
            }
            return overlay;
        }

        let weak = overlay.downgrade();
        let gen_ref = generation.clone();
        self.artwork_loader.request(
            source.clone(),
            Box::new(move |decoded| {
                if gen_ref.get() != expected_gen {
                    return;
                }
                if let (Some(overlay), Some(texture)) = (weak.upgrade(), decoded.tile_texture) {
                    set_poster_texture(&overlay, &texture, width, height);
                }
            }),
        );

        overlay
    }

    fn play_video(&self, id: TrackId) {
        let _ = self
            .commands
            .dispatch(sustain_domain::ApplicationCommand::Playback(
                sustain_domain::PlaybackCommand::PlayTrack {
                    track_id: id,
                    queue: sustain_domain::PlaybackQueueRequest {
                        source: sustain_domain::PlaybackQueueSource::Library,
                        ordered_track_ids: vec![id],
                    },
                },
            ));
    }
}

fn set_poster_texture(
    overlay: &gtk::Overlay,
    texture: &gtk::gdk::Texture,
    width: i32,
    height: i32,
) {
    let picture = gtk::Picture::for_paintable(texture);
    picture.set_content_fit(gtk::ContentFit::Cover);
    picture.set_can_shrink(true);
    picture.set_size_request(width, height);
    overlay.set_child(Some(&picture));
}

fn track_title(track: &Track) -> &str {
    track
        .metadata
        .title
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("Untitled")
}

fn format_minutes(duration: Option<Duration>) -> String {
    let Some(duration) = duration else {
        return String::new();
    };
    let minutes = duration.as_secs().div_ceil(60);
    if minutes == 0 {
        return String::new();
    }
    tr_format!(gettext("{count} min"), count = minutes)
}

fn video_subtitle(track: &Track, options: &sustain_domain::SongOptions, is_tv: bool) -> String {
    let duration = format_minutes(track.metadata.duration);
    if is_tv {
        let show = options
            .tv_show
            .as_deref()
            .or(track.metadata.album.as_deref())
            .unwrap_or("");
        let ep = match (options.season_number, options.episode_number) {
            (Some(s), Some(e)) => format!("S{s:02}E{e:02}"),
            (None, Some(e)) => format!("E{e:02}"),
            _ => String::new(),
        };
        [show, &ep, &duration]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    } else {
        let year = track
            .metadata
            .year
            .map(|y| y.to_string())
            .unwrap_or_default();
        let artist = track.metadata.artist.as_deref().unwrap_or_default();
        let primary = if !duration.is_empty() {
            duration
        } else {
            artist.to_owned()
        };
        [primary.as_str(), year.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

fn build_video_page(title: &str, is_tv: bool) -> (gtk::Box, VideoSection) {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.add_css_class("video-page");

    let toolbar = gtk::CenterBox::new();
    toolbar.add_css_class("video-toolbar");

    let heading = gtk::Label::new(Some(title));
    heading.add_css_class("heading");
    heading.set_xalign(0.0);
    toolbar.set_start_widget(Some(&heading));

    let unwatched_only = Rc::new(Cell::new(false));
    let display_mode = Rc::new(Cell::new(VideoDisplayMode::Grid));

    let filter_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    filter_box.add_css_class("linked");
    let all_btn = gtk::ToggleButton::with_label(&gettext("All"));
    let unwatched_btn = gtk::ToggleButton::with_label(&gettext("Unwatched"));
    unwatched_btn.set_group(Some(&all_btn));
    all_btn.set_active(true);
    filter_box.append(&all_btn);
    filter_box.append(&unwatched_btn);
    toolbar.set_center_widget(Some(&filter_box));

    let mode_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    mode_box.add_css_class("linked");
    let grid_btn = gtk::ToggleButton::builder()
        .icon_name("view-grid-symbolic")
        .tooltip_text(gettext("Grid"))
        .build();
    let list_btn = gtk::ToggleButton::builder()
        .icon_name("view-list-symbolic")
        .tooltip_text(gettext("List"))
        .build();
    list_btn.set_group(Some(&grid_btn));
    grid_btn.set_active(true);
    mode_box.append(&grid_btn);
    mode_box.append(&list_btn);
    toolbar.set_end_widget(Some(&mode_box));

    root.append(&toolbar);

    let grid = gtk::FlowBox::new();
    grid.add_css_class("video-grid");
    grid.set_valign(gtk::Align::Start);
    grid.set_selection_mode(gtk::SelectionMode::Single);
    grid.set_activate_on_single_click(true);
    grid.set_homogeneous(true);
    grid.set_row_spacing(20);
    grid.set_column_spacing(18);
    grid.set_min_children_per_line(2);
    grid.set_max_children_per_line(8);

    let grid_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&grid)
        .build();

    let list = gtk::ListBox::new();
    list.add_css_class("video-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    let list_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&list)
        .build();

    let stack = gtk::Stack::new();
    stack.set_vexpand(true);
    stack.add_named(&grid_scroll, Some("grid"));
    stack.add_named(&list_scroll, Some("list"));
    stack.set_visible_child_name("grid");
    root.append(&stack);

    let status = gtk::Label::new(None);
    status.add_css_class("video-status");
    root.append(&status);

    let section = VideoSection {
        is_tv,
        unwatched_only: unwatched_only.clone(),
        display_mode: display_mode.clone(),
        stack: stack.clone(),
        grid,
        list,
        status,
        ids: Rc::new(RefCell::new(Vec::new())),
        generation: Rc::new(Cell::new(0)),
    };

    // Sustain300e: el cambio entre cuadrícula y lista no requiere reconstruir filas.
    grid_btn.connect_toggled({
        let stack = stack.clone();
        let display_mode = display_mode.clone();
        move |btn| {
            if btn.is_active() {
                display_mode.set(VideoDisplayMode::Grid);
                stack.set_visible_child_name("grid");
            }
        }
    });
    list_btn.connect_toggled({
        let stack = stack.clone();
        let display_mode = display_mode.clone();
        move |btn| {
            if btn.is_active() {
                display_mode.set(VideoDisplayMode::List);
                stack.set_visible_child_name("list");
            }
        }
    });

    // Sustain300e: el filtro No vistas oculta o muestra tarjetas ya construidas sin recargar portadas.
    let grid_for_filter = section.grid.clone();
    let list_for_filter = section.list.clone();
    unwatched_btn.connect_toggled(move |btn| {
        let only = btn.is_active();
        unwatched_only.set(only);
        filter_children_by_unwatched(&grid_for_filter, only);
        filter_children_by_unwatched(&list_for_filter, only);
    });

    (root, section)
}

fn filter_children_by_unwatched(container: &impl IsA<gtk::Widget>, unwatched_only: bool) {
    let mut child = container.first_child();
    while let Some(widget) = child {
        let next = widget.next_sibling();
        if !unwatched_only {
            widget.set_visible(true);
        } else {
            let has_dot = widget_has_unwatched_dot(&widget);
            widget.set_visible(has_dot);
        }
        child = next;
    }
}

fn widget_has_unwatched_dot(widget: &gtk::Widget) -> bool {
    if let Some(label) = widget.downcast_ref::<gtk::Label>()
        && label.has_css_class("video-unwatched-dot")
        && label.text() == "●"
    {
        return true;
    }
    let mut child = widget.first_child();
    while let Some(next_widget) = child {
        if widget_has_unwatched_dot(&next_widget) {
            return true;
        }
        child = next_widget.next_sibling();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_minutes_rounds_up_nonzero_duration() {
        assert_eq!(format_minutes(None), "");
        assert_eq!(format_minutes(Some(Duration::from_secs(0))), "");
        assert_eq!(format_minutes(Some(Duration::from_secs(7200))), "120 min");
        assert_eq!(format_minutes(Some(Duration::from_secs(61))), "2 min");
    }

    #[test]
    fn video_page_builds_grid_and_list_modes() {
        crate::test_support::with_gtk(|| {
            let (page, section) = build_video_page("Movies", false);
            assert_eq!(section.stack.visible_child_name().as_deref(), Some("grid"));
            assert!(page.measure(gtk::Orientation::Horizontal, -1).0 <= 1100);
        });
    }
}
