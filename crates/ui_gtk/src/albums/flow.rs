// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: carrusel virtual de carátulas con dibujo por Snapshot.
use super::*;
use crate::track_table::{TrackTable, TrackTableRow, build_track_table};
use gtk::{gdk, graphene, gsk, subclass::prelude::*};
use std::{collections::HashSet, time::Instant};

#[derive(Clone)]
struct FlowData {
    albums: Rc<RefCell<Vec<AlbumViewModel>>>,
    loader: ArtworkLoader,
    caption: gtk::Label,
    rating: gtk::Box,
    runtime: SharedRuntime,
    tracks: gtk::Box,
    table: Rc<std::cell::OnceCell<TrackTable>>,
    navigation: gtk::Adjustment,
    controller: SharedCommandController,
    context: TrackRowContextMenu,
    playback: PlaybackChangedCallback,
    locate: LocateMissingTrackCallback,
    playing: Rc<Cell<Option<TrackId>>>,
    flow_toggle: gtk::ToggleButton,
}

mod imp {
    use super::*;
    #[derive(Default)]
    pub struct CoverFlow {
        pub(super) data: RefCell<Option<FlowData>>,
        pub(super) position: Cell<f64>,
        pub(super) syncing_navigation: Cell<bool>,
        pub(super) sources: RefCell<Vec<Option<ArtworkSource>>>,
        pub(super) target: Cell<f64>,
        pub(super) animation: RefCell<Option<(Instant, f64)>>,
        pub(super) tick: RefCell<Option<gtk::TickCallbackId>>,
        pub(super) textures: RefCell<hashlink::LinkedHashMap<usize, Option<gdk::Texture>>>,
        pub(super) pending: RefCell<HashSet<usize>>,
        pub(super) generation: Cell<u64>,
        pub(super) selected: RefCell<Option<AlbumKey>>,
        pub(super) drag_start: Cell<f64>,
        pub(super) drag_sample: RefCell<Option<(Instant, f64)>>,
        pub(super) velocity: Cell<f64>,
        pub(super) dragged: Cell<bool>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for CoverFlow {
        const NAME: &'static str = "SustainCoverFlow";
        type Type = super::CoverFlow;
        type ParentType = gtk::Widget;
    }
    impl ObjectImpl for CoverFlow {}
    impl WidgetImpl for CoverFlow {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            if orientation == gtk::Orientation::Horizontal {
                (240, 900, -1, -1)
            } else {
                (180, 320, -1, -1)
            }
        }
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let Some(data) = self.data.borrow().clone() else {
                return;
            };
            let width = obj.width() as f32;
            let height = obj.height() as f32;
            let bounds = graphene::Rect::new(0., 0., width, height);
            snapshot.push_clip(&bounds);
            snapshot.append_linear_gradient(
                &bounds,
                &graphene::Point::new(0., 0.),
                &graphene::Point::new(0., height),
                &[
                    gsk::ColorStop::new(0., gdk::RGBA::BLACK),
                    gsk::ColorStop::new(0.7, gdk::RGBA::new(0.035, 0.035, 0.04, 1.)),
                    gsk::ColorStop::new(1., gdk::RGBA::BLACK),
                ],
            );
            let len = data.albums.borrow().len();
            let position = self.position.get();
            let mut indices: Vec<_> = visible_range(position, len).collect();
            // Sustain300e: pintar de lejos a cerca garantiza la superposición.
            indices.sort_by(|a, b| {
                ((*b as f64 - position).abs()).total_cmp(&(*a as f64 - position).abs())
            });
            for index in indices {
                let offset = index as f64 - position;
                let cover = geometry(offset, width, height);
                snapshot.save();
                snapshot.translate(&graphene::Point::new(cover.x, cover.floor));
                snapshot.perspective(cover.size * 4.5);
                snapshot.rotate_3d(cover.angle, &graphene::Vec3::new(0., 1., 0.));
                let bounds =
                    graphene::Rect::new(-cover.size / 2., -cover.size, cover.size, cover.size);
                // Sustain300e: reutilizar la miniatura sin decodificar en el hilo GTK.
                let texture = obj.cover_texture(index, &data.loader);
                if let Some(texture) = texture.as_ref() {
                    snapshot.append_texture(texture, &bounds);
                    // Sustain300e: espejo de la MISMA textura en el mismo plano 3D.
                    // La máscara desvanece alfa, sin bandas ni tapar otros reflejos.
                    let reflection_height =
                        (height - cover.floor - 4.).max(1.).min(cover.size * 0.65);
                    snapshot.push_mask(gsk::MaskMode::Alpha);
                    snapshot.append_linear_gradient(
                        &graphene::Rect::new(-cover.size / 2., 3., cover.size, reflection_height),
                        &graphene::Point::new(0., 3.),
                        &graphene::Point::new(0., reflection_height + 3.),
                        &[
                            gsk::ColorStop::new(0., gdk::RGBA::new(1., 1., 1., 0.38)),
                            gsk::ColorStop::new(0.55, gdk::RGBA::new(1., 1., 1., 0.10)),
                            gsk::ColorStop::new(1., gdk::RGBA::new(1., 1., 1., 0.)),
                        ],
                    );
                    snapshot.pop();
                    snapshot.save();
                    snapshot.translate(&graphene::Point::new(0., 3.));
                    snapshot.scale(1., -1.);
                    snapshot.append_texture(texture, &bounds);
                    snapshot.restore();
                    snapshot.pop();
                } else {
                    snapshot.append_color(&gdk::RGBA::new(0.14, 0.14, 0.16, 1.), &bounds);
                    let layout = obj.create_pango_layout(Some("♫"));
                    snapshot.save();
                    snapshot.translate(&graphene::Point::new(-10., -cover.size / 2. - 12.));
                    snapshot.append_layout(&layout, &gdk::RGBA::WHITE);
                    snapshot.restore();
                }
                let shade = (offset.abs() as f32 * 0.07).min(0.62);
                snapshot.append_color(&gdk::RGBA::new(0., 0., 0., shade), &bounds);
                snapshot.restore();
            }
            snapshot.pop();
        }
    }
}

glib::wrapper! {
    pub struct CoverFlow(ObjectSubclass<imp::CoverFlow>)
        @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

fn visible_range(position: f64, len: usize) -> Range<usize> {
    let center = position.round().max(0.) as usize;
    center.saturating_sub(8)..center.saturating_add(9).min(len)
}

// Sustain300e: ventana acotada y prioridad visible, después anticipación direccional.
fn preload_indices(position: f64, len: usize, direction: f64) -> Vec<usize> {
    let center = position.round().max(0.) as usize;
    let before = if direction < 0. { 30 } else { 20 };
    let after = if direction > 0. { 30 } else { 20 };
    let mut indices: Vec<_> =
        (center.saturating_sub(before)..center.saturating_add(after + 1).min(len)).collect();
    indices.sort_by_key(|&index| {
        let distance = index.abs_diff(center);
        (
            if distance <= 8 {
                0
            } else if (index as f64 - position) * direction >= 0. {
                1
            } else {
                2
            },
            distance,
        )
    });
    indices
}

fn snap(position: f64, len: usize) -> f64 {
    position.round().clamp(0., len.saturating_sub(1) as f64)
}

// Sustain300e: la misma geometría se usa al pintar y al tocar una portada.
#[derive(Debug)]
struct CoverGeometry {
    x: f32,
    size: f32,
    angle: f32,
    floor: f32,
}

fn geometry(offset: f64, width: f32, height: f32) -> CoverGeometry {
    let distance = offset.abs() as f32;
    let turn = distance.min(1.);
    let central_size = (height - 90.).clamp(100., 360.);
    let size = central_size * (1. - 0.08 * turn);
    let first = central_size * 0.62;
    // Ocho laterales caben incluso con la barra lateral abierta en 1366×768.
    let step = ((width / 2. - first - central_size * 0.18 - 12.) / 7.).clamp(12., 60.);
    let x = width / 2. + offset.signum() as f32 * (turn * first + (distance - 1.).max(0.) * step);
    CoverGeometry {
        x,
        size,
        angle: -offset.signum() as f32 * 70. * turn,
        floor: central_size + 12.,
    }
}

fn save_height(pane: &gtk::Paned, runtime: &SharedRuntime, controller: &SharedCommandController) {
    if !pane.is_mapped() || pane.position() < 212 {
        return;
    }
    let mut settings = runtime.borrow().settings().ui.clone();
    let height = Some(pane.position() as u32);
    if settings.cover_flow_height == height {
        return;
    }
    settings.cover_flow_height = height;
    let result = runtime.borrow_mut().save_ui_settings(settings);
    if let Err(error) = result {
        controller.report_command_error(&error);
    }
}

impl CoverFlow {
    pub(super) fn install(view: &AlbumsView) -> Self {
        let obj: Self = glib::Object::new();
        obj.set_hexpand(true);
        obj.set_focusable(true);
        obj.set_overflow(gtk::Overflow::Hidden);
        obj.update_property(&[gtk::accessible::Property::Label(&gettext("Cover Flow"))]);
        let panel = gtk::Paned::new(gtk::Orientation::Vertical);
        panel.set_vexpand(true);
        panel.set_wide_handle(true);
        panel.set_resize_start_child(false);
        panel.set_shrink_start_child(false);
        panel.set_shrink_end_child(false);
        let stage = gtk::Box::new(gtk::Orientation::Vertical, 0);
        stage.add_css_class("cover-flow-stage");
        let overlay = gtk::Overlay::new();
        obj.set_vexpand(true);
        overlay.set_child(Some(&obj));
        let caption = gtk::Label::new(None);
        caption.set_ellipsize(gtk::pango::EllipsizeMode::End);
        caption.set_justify(gtk::Justification::Center);
        caption.set_halign(gtk::Align::Center);
        caption.set_valign(gtk::Align::End);
        caption.set_margin_bottom(20);
        caption.set_margin_start(12);
        caption.set_margin_end(12);
        caption.set_can_target(false);
        caption.add_css_class("cover-flow-caption");
        overlay.add_overlay(&caption);
        overlay.set_measure_overlay(&caption, false);
        stage.append(&overlay);
        let navigation = gtk::Adjustment::new(0., 0., 0., 1., 8., 0.);
        let navigator = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        navigator.set_margin_start(36);
        navigator.set_margin_end(36);
        navigator.set_margin_bottom(8);
        navigator.add_css_class("cover-flow-navigation");
        for (symbol, label, step) in [
            ("◀", gettext("Previous album"), -1.),
            ("▶", gettext("Next album"), 1.),
        ] {
            let button = gtk::Button::with_label(symbol);
            button.set_tooltip_text(Some(&label));
            let weak = obj.downgrade();
            button.connect_clicked(move |_| {
                if let Some(obj) = weak.upgrade() {
                    obj.grab_focus();
                    obj.animate(obj.imp().target.get() + step);
                }
            });
            if step > 0. {
                let scale = gtk::Scale::new(gtk::Orientation::Horizontal, Some(&navigation));
                scale.set_draw_value(false);
                // Sustain300e: identificar el deslizador para lectores de pantalla.
                scale.update_property(&[gtk::accessible::Property::Label(&gettext(
                    "Browse albums",
                ))]);
                scale.set_hexpand(true);
                scale.set_round_digits(0);
                navigator.append(&scale);
            }
            navigator.append(&button);
        }
        let weak = obj.downgrade();
        navigation.connect_value_changed(move |adjustment| {
            if let Some(obj) = weak.upgrade()
                && !obj.imp().syncing_navigation.get()
            {
                obj.animate(adjustment.value());
            }
        });
        // Sustain300e: el control de pantalla completa acompaña al navegador de iTunes.
        let fullscreen = gtk::Button::from_icon_name("view-fullscreen-symbolic");
        fullscreen.set_tooltip_text(Some(&gettext("Toggle fullscreen")));
        fullscreen.connect_clicked(|button| {
            if let Some(window) = button.root().and_downcast::<gtk::Window>() {
                if window.is_fullscreen() {
                    window.unfullscreen();
                } else {
                    window.fullscreen();
                }
            }
        });
        navigator.append(&fullscreen);
        // Sustain300e: estrellas del álbum central, bajo el carrusel.
        let rating = gtk::Box::new(gtk::Orientation::Vertical, 0);
        rating.set_halign(gtk::Align::Center);
        stage.append(&rating);
        stage.append(&navigator);
        let tracks = gtk::Box::new(gtk::Orientation::Vertical, 0);
        tracks.set_size_request(0, 100);
        tracks.set_vexpand(true);
        panel.set_start_child(Some(&stage));
        panel.set_end_child(Some(&tracks));
        panel.set_position(
            view.runtime
                .borrow()
                .settings()
                .ui
                .cover_flow_height
                .unwrap_or(360)
                .clamp(212, 600) as i32,
        );
        // Sustain300e: guardar al terminar el arrastre, con coalescencia de 250 ms.
        let pending = Rc::new(RefCell::new(None::<glib::SourceId>));
        let pending_for_position = pending.clone();
        let runtime = view.runtime.clone();
        let controller = view.command_controller.clone();
        panel.connect_position_notify(move |pane| {
            if !pane.is_mapped() {
                return;
            }
            if let Some(id) = pending_for_position.borrow_mut().take() {
                id.remove();
            }
            let weak = pane.downgrade();
            let runtime = runtime.clone();
            let controller = controller.clone();
            let pending = pending_for_position.clone();
            let id =
                glib::timeout_add_local_once(std::time::Duration::from_millis(250), move || {
                    pending.borrow_mut().take();
                    if let Some(pane) = weak.upgrade() {
                        save_height(&pane, &runtime, &controller);
                    }
                });
            *pending_for_position.borrow_mut() = Some(id);
        });
        let runtime = view.runtime.clone();
        let controller = view.command_controller.clone();
        panel.connect_unmap(move |pane| {
            if let Some(id) = pending.borrow_mut().take() {
                id.remove();
                // En unmap se conserva la última altura aunque ya no esté mapped.
                let mut settings = runtime.borrow().settings().ui.clone();
                settings.cover_flow_height = Some(pane.position().max(212) as u32);
                let result = runtime.borrow_mut().save_ui_settings(settings);
                if let Err(error) = result {
                    controller.report_command_error(&error);
                }
            }
        });
        let selector = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        selector.add_css_class("linked");
        selector.set_halign(gtk::Align::Center);
        // Sustain300e: el selector principal vive ahora en la barra de estado (View As)
        // para no robar altura en 1366x768.
        selector.set_visible(false);
        let grid = gtk::ToggleButton::with_label(&gettext("Grid"));
        let flow = gtk::ToggleButton::with_label(&gettext("Cover Flow"));
        flow.set_group(Some(&grid));
        selector.append(&grid);
        selector.append(&flow);
        *obj.imp().data.borrow_mut() = Some(FlowData {
            albums: view.albums.clone(),
            loader: view.artwork_loader.clone(),
            caption,
            rating,
            runtime: view.runtime.clone(),
            tracks,
            navigation,
            table: Rc::new(std::cell::OnceCell::new()),
            controller: view.command_controller.clone(),
            context: view.context_menu.clone(),
            playback: view.playback_changed.clone(),
            locate: view.locate_missing_track.clone(),
            playing: view.playing_track_id.clone(),
            flow_toggle: flow.clone(),
        });
        view.root.append(&selector);
        view.root.append(&view.scroller);
        view.root.append(&panel);
        let enabled = view.cover_flow_enabled.get();
        flow.set_active(enabled);
        grid.set_active(!enabled);
        panel.set_visible(enabled);
        view.scroller.set_visible(!enabled);
        let weak = obj.downgrade();
        let weak_panel = panel.downgrade();
        let weak_grid = view.scroller.downgrade();
        let runtime = view.runtime.clone();
        let controller = view.command_controller.clone();
        let is_library = view.source == AlbumsSource::Library;
        flow.connect_toggled(move |button| {
            let enabled = button.is_active();
            if let Some(panel) = weak_panel.upgrade() {
                panel.set_visible(enabled);
            }
            if let Some(grid) = weak_grid.upgrade() {
                grid.set_visible(!enabled);
            }
            if let Some(obj) = weak.upgrade() {
                if enabled {
                    obj.refresh();
                    obj.grab_focus();
                } else {
                    obj.imp().animation.borrow_mut().take();
                }
            }
            if is_library {
                let mut settings = runtime.borrow().settings().ui.clone();
                if settings.albums_cover_flow != enabled {
                    settings.albums_cover_flow = enabled;
                    let result = runtime.borrow_mut().save_ui_settings(settings);
                    if let Err(error) = result {
                        controller.report_command_error(&error);
                    }
                }
            }
        });
        obj.connect_map(|obj| obj.load_visible());
        obj.install_input();
        obj
    }

    pub(super) fn set_enabled(&self, enabled: bool) {
        if let Some(data) = self.imp().data.borrow().as_ref()
            && data.flow_toggle.is_active() != enabled
        {
            data.flow_toggle.set_active(enabled);
        }
    }

    pub(super) fn refresh(&self) {
        if !self.is_visible() || !self.parent().is_some_and(|p| p.is_visible()) {
            return;
        }
        let imp = self.imp();
        let Some(data) = imp.data.borrow().clone() else {
            return;
        };
        let albums = data.albums.borrow();
        let index = imp
            .selected
            .borrow()
            .as_ref()
            .and_then(|key| albums.iter().position(|a| a.key == *key))
            .unwrap_or(0);
        drop(albums);
        let sources: Vec<_> = data
            .albums
            .borrow()
            .iter()
            .map(|album| album.artwork_source.clone())
            .collect();
        if *imp.sources.borrow() != sources {
            *imp.sources.borrow_mut() = sources;
            imp.generation.set(imp.generation.get().wrapping_add(1));
            imp.textures.borrow_mut().clear();
            imp.pending.borrow_mut().clear();
        }
        imp.animation.borrow_mut().take();
        imp.position.set(index as f64);
        imp.target.set(index as f64);
        self.update_tracks();
        self.load_visible();
        self.queue_draw();
    }

    pub(super) fn reveal(&self, index: usize) {
        self.animate(index as f64);
    }

    pub(super) fn invalidate_artwork(&self) {
        let imp = self.imp();
        imp.generation.set(imp.generation.get().wrapping_add(1));
        imp.textures.borrow_mut().clear();
        imp.pending.borrow_mut().clear();
    }

    pub(super) fn update_rows(&self, rows: &HashMap<TrackId, TrackTableRow>) {
        if let Some(data) = self.imp().data.borrow().as_ref()
            && let Some(table) = data.table.get()
        {
            table.update_rows(rows);
        }
    }

    fn cover_texture(&self, index: usize, loader: &ArtworkLoader) -> Option<gdk::Texture> {
        let imp = self.imp();
        imp.textures
            .borrow_mut()
            .to_back(&index)
            .cloned()
            .flatten()
            .or_else(|| {
                imp.sources
                    .borrow()
                    .get(index)
                    .and_then(|source| source.as_ref())
                    .and_then(|source| loader.cached(source))
                    .and_then(|art| art.tile_texture)
            })
    }

    fn load_visible(&self) {
        let imp = self.imp();
        let Some(data) = imp.data.borrow().clone() else {
            return;
        };
        let albums = data.albums.borrow();
        if !self.is_mapped() {
            return;
        }
        let direction = if imp.drag_sample.borrow().is_some() && imp.dragged.get() {
            -imp.velocity.get().signum()
        } else {
            let delta = imp.target.get() - imp.position.get();
            if delta == 0. { 0. } else { delta.signum() }
        };
        let indices = preload_indices(imp.position.get(), albums.len(), direction);
        for index in indices {
            if imp.textures.borrow_mut().to_back(&index).is_some()
                || imp.pending.borrow().contains(&index)
            {
                continue;
            }
            // Sustain300e: un salto largo del deslizador no encola todo el catálogo.
            if imp.pending.borrow().len() >= 4 {
                break;
            }
            let Some(source) = albums[index].artwork_source.clone() else {
                continue;
            };
            imp.pending.borrow_mut().insert(index);
            let generation = imp.generation.get();
            let weak = self.downgrade();
            data.loader.request_detail(
                source,
                Box::new(move |art| {
                    let Some(obj) = weak.upgrade() else { return };
                    let imp = obj.imp();
                    if imp.generation.get() != generation {
                        return;
                    }
                    imp.pending.borrow_mut().remove(&index);
                    // Sustain300e: 128 x 396² RGBA ~ 77 MiB; conserva también el retorno.
                    let mut textures = imp.textures.borrow_mut();
                    if textures.len() >= 128 && !textures.contains_key(&index) {
                        textures.pop_front();
                    }
                    textures.insert(index, art.detail_texture);
                    drop(textures);
                    obj.queue_draw();
                    // Repone la ventana actual cuando finalizan solicitudes ya desplazadas.
                    let weak = obj.downgrade();
                    glib::idle_add_local_once(move || {
                        if let Some(obj) = weak.upgrade() {
                            obj.load_visible();
                        }
                    });
                }),
            );
        }
    }

    fn update_tracks(&self) {
        let imp = self.imp();
        let Some(data) = imp.data.borrow().clone() else {
            return;
        };
        let table = data.table.get_or_init(|| {
            let controller = data.controller.clone();
            let playback = data.playback.clone();
            let locate = data.locate.clone();
            let runtime = controller.runtime();
            let table = build_track_table(
                Vec::new(),
                Some(Rc::new(move |activation| {
                    ensure_shuffle_disabled(&controller);
                    crate::missing_track::play_track_or_offer_locate(
                        &controller,
                        activation.track_id,
                        PlaybackQueueRequest {
                            source: PlaybackQueueSource::Album,
                            ordered_track_ids: activation.ordered_track_ids,
                        },
                        &playback,
                        &locate,
                    );
                })),
                Some(data.context.clone()),
                Some(crate::main_window::rating_changed_callback(
                    &data.controller,
                )),
                None,
                Some(crate::main_window::begin_inline_edit_callback(
                    &runtime,
                    &data.controller,
                )),
            );
            table.set_checked_changed(crate::main_window::checked_changed_callback(
                &data.controller,
            ));
            if let Ok(Some(layout)) = runtime
                .borrow_mut()
                .load_track_column_layout(sustain_app_runtime::TrackColumnLayoutScope::Default)
            {
                table.apply_layout(&layout);
            }
            data.tracks.append(&table.widget());
            table
        });
        table.set_playing_track_id(data.playing.get());
        let albums = data.albums.borrow();
        imp.syncing_navigation.set(true);
        data.navigation.configure(
            imp.target.get(),
            0.,
            albums.len().saturating_sub(1) as f64,
            1.,
            8.,
            0.,
        );
        imp.syncing_navigation.set(false);
        let Some(album) = albums.get(imp.target.get() as usize) else {
            data.caption.set_text(&gettext("No albums"));
            table.replace_rows(Vec::new());
            imp.selected.borrow_mut().take();
            return;
        };
        let runtime = data.controller.runtime();
        let rows = {
            let runtime = runtime.borrow();
            album
                .tracks
                .iter()
                .filter_map(|track| runtime.library_track(track.id))
                .map(|track| {
                    TrackTableRow::from_track(track, runtime.settings().library.honor_sort_tags)
                })
                .collect()
        };
        if imp.selected.borrow().as_ref() == Some(&album.key) {
            table.reconcile_rows(rows);
        } else {
            table.flush_pending_edits();
            table.replace_rows(rows);
        }
        *imp.selected.borrow_mut() = Some(album.key.clone());
        data.caption
            .set_text(&format!("{}\n{}", album.title, album.artist));
        while let Some(child) = data.rating.first_child() {
            data.rating.remove(&child);
        }
        if let Some(track) = album.tracks.first() {
            data.rating
                .append(&crate::album_rating::album_rating_widget(
                    &data.runtime,
                    &data.controller,
                    track.id,
                ));
        }
    }

    fn animate(&self, target: f64) {
        let imp = self.imp();
        let len = imp
            .data
            .borrow()
            .as_ref()
            .map_or(0, |d| d.albums.borrow().len());
        imp.target.set(snap(target, len));
        let running = imp.tick.borrow().is_some();
        *imp.animation.borrow_mut() = Some((Instant::now(), imp.position.get()));
        self.update_tracks();
        if running {
            return;
        }
        let tick = self.add_tick_callback(|obj, _| {
            let imp = obj.imp();
            let Some((start, from)) = *imp.animation.borrow() else {
                imp.tick.borrow_mut().take();
                return glib::ControlFlow::Break;
            };
            let t = (start.elapsed().as_secs_f64() / 0.25).min(1.);
            imp.position
                .set(from + (imp.target.get() - from) * (1. - (1. - t).powi(3)));
            obj.load_visible();
            obj.queue_draw();
            if t >= 1. {
                imp.animation.borrow_mut().take();
                imp.tick.borrow_mut().take();
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
        *imp.tick.borrow_mut() = Some(tick);
    }

    fn install_input(&self) {
        let keys = gtk::EventControllerKey::new();
        let weak = self.downgrade();
        keys.connect_key_pressed(move |_, key, _, _| {
            let step = match key {
                gdk::Key::Left => -1.,
                gdk::Key::Right => 1.,
                _ => return glib::Propagation::Proceed,
            };
            if let Some(obj) = weak.upgrade() {
                obj.animate(obj.imp().target.get() + step);
            }
            glib::Propagation::Stop
        });
        self.add_controller(keys);
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        let weak = self.downgrade();
        wheel.connect_scroll(move |_, dx, dy| {
            let delta = if dx.abs() > dy.abs() { dx } else { dy };
            if delta != 0.
                && let Some(obj) = weak.upgrade()
            {
                obj.grab_focus();
                obj.animate(obj.imp().target.get() + delta.signum());
            }
            glib::Propagation::Stop
        });
        self.add_controller(wheel);
        let drag = gtk::GestureDrag::new();
        let weak = self.downgrade();
        drag.connect_drag_begin(move |_, _, _| {
            if let Some(obj) = weak.upgrade() {
                obj.grab_focus();
                let imp = obj.imp();
                imp.animation.borrow_mut().take();
                imp.drag_start.set(imp.position.get());
                imp.dragged.set(false);
                imp.velocity.set(0.);
                *imp.drag_sample.borrow_mut() = Some((Instant::now(), 0.));
            }
        });
        let weak = self.downgrade();
        drag.connect_drag_update(move |gesture, x, _| {
            if let Some(obj) = weak.upgrade() {
                let imp = obj.imp();
                if x.abs() > 6. {
                    imp.dragged.set(true);
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                }
                if let Some((time, previous)) = *imp.drag_sample.borrow() {
                    let dt = time.elapsed().as_secs_f64().max(0.001);
                    imp.velocity.set(((x - previous) / dt).clamp(-3000., 3000.));
                }
                *imp.drag_sample.borrow_mut() = Some((Instant::now(), x));
                let len = imp
                    .data
                    .borrow()
                    .as_ref()
                    .map_or(0, |d| d.albums.borrow().len());
                imp.position
                    .set((imp.drag_start.get() - x / 150.).clamp(0., len.saturating_sub(1) as f64));
                obj.load_visible();
                obj.queue_draw();
            }
        });
        let weak = self.downgrade();
        drag.connect_drag_end(move |_, _, _| {
            if let Some(obj) = weak.upgrade() {
                let imp = obj.imp();
                if !imp.dragged.get() {
                    return;
                }
                let recent = imp
                    .drag_sample
                    .borrow()
                    .as_ref()
                    .is_some_and(|(t, _)| t.elapsed().as_millis() < 100);
                let velocity = if recent { imp.velocity.get() } else { 0. };
                imp.drag_sample.borrow_mut().take();
                obj.animate(imp.position.get() - velocity * 0.12 / 150.);
            }
        });
        self.add_controller(drag);
        let click = gtk::GestureClick::new();
        let weak = self.downgrade();
        click.connect_released(move |_, _, x, y| {
            if let Some(obj) = weak.upgrade() {
                let imp = obj.imp();
                if imp.dragged.get() {
                    return;
                }
                let len = imp
                    .data
                    .borrow()
                    .as_ref()
                    .map_or(0, |d| d.albums.borrow().len());
                let position = imp.position.get();
                let mut indices: Vec<_> = visible_range(position, len).collect();
                indices.sort_by(|a, b| {
                    ((*a as f64 - position).abs()).total_cmp(&(*b as f64 - position).abs())
                });
                for index in indices {
                    let cover = geometry(
                        index as f64 - position,
                        obj.width() as f32,
                        obj.height() as f32,
                    );
                    let half = cover.size * cover.angle.to_radians().cos() / 2.;
                    if (x as f32 - cover.x).abs() <= half
                        && y as f32 >= cover.floor - cover.size
                        && y as f32 <= cover.floor
                    {
                        obj.animate(index as f64);
                        break;
                    }
                }
            }
        });
        self.add_controller(click);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flow_follows_search_and_persists_mode() {
        crate::test_support::with_gtk(|| {
            let css = gtk::CssProvider::new();
            css.load_from_string(include_str!("../app.css"));
            let display = gdk::Display::default().expect("pantalla de pruebas");
            gtk::style_context_add_provider_for_display(
                &display,
                &css,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
            let tracks = (1..=400)
                .map(|id| {
                    let mut track = crate::test_support::track(id, &format!("Song {id}"));
                    track.metadata.album = Some(format!("Album {:03}", (id - 1) / 4 + 1));
                    track.metadata.artist = Some("Synthetic Artist".into());
                    track
                })
                .collect();
            let runtime = crate::test_support::runtime_with_tracks(tracks);
            let window = gtk::Window::new();
            window.set_default_size(1000, 650);
            let view = AlbumsView::new(
                runtime.clone(),
                Rc::new(crate::command_controller::UiCommandController::new(
                    runtime.clone(),
                )),
                Rc::new(|| {}),
                crate::track_context::TrackRowContextMenu::new(
                    crate::track_context::TrackContextActionSet::new(Vec::new()),
                    window.clone(),
                    crate::track_context::TrackContextInvocationState::default(),
                ),
                Rc::new(|_, _| {}),
                crate::test_support::artwork_loader_with_cover(&[
                    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0,
                    0, 1, 8, 4, 0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99,
                    100, 248, 15, 0, 1, 5, 1, 1, 39, 24, 227, 102, 0, 0, 0, 0, 73, 69, 78, 68, 174,
                    66, 96, 130,
                ]),
            );
            window.set_child(Some(&view.widget()));
            view.set_shown(true);
            let selector = view.root.first_child().expect("selector de modo");
            let button = selector
                .last_child()
                .expect("botón Cover Flow")
                .downcast::<gtk::ToggleButton>()
                .expect("conmutador");
            button.set_active(true);
            assert!(runtime.borrow().settings().ui.albums_cover_flow);
            assert!(!view.scroller.is_visible());
            let flow = view.flow.get().expect("carrusel instalado");
            flow.reveal(10);
            window.present();
            // Sustain300e: esperar el fin de la animación, no un número de pausas.
            crate::test_support::wait_until("animación de Cover Flow terminada", || {
                flow.imp().animation.borrow().is_none()
            });
            assert_eq!(flow.imp().position.get(), 10.);
            let data = flow
                .imp()
                .data
                .borrow()
                .clone()
                .expect("datos del carrusel");
            assert_eq!(
                data.table
                    .get()
                    .expect("tabla instalada")
                    .ordered_track_ids()
                    .len(),
                4
            );
            assert!(data.caption.text().contains("Album 011"));
            // Sustain300e: el deslizador recorre el catálogo completo.
            data.navigation.set_value(19.);
            assert_eq!(flow.imp().target.get(), 19.);
            assert!(data.caption.text().contains("Album 020"));
            data.navigation.set_value(10.);
            let pane = view
                .root
                .last_child()
                .expect("divisor")
                .downcast::<gtk::Paned>()
                .expect("panel dividido");
            pane.set_position(380);
            pump_for(std::time::Duration::from_millis(300));
            assert_eq!(runtime.borrow().settings().ui.cover_flow_height, Some(380));
            // Captura reproducible de geometría, máscaras y tabla con datos sintéticos.
            for index in visible_range(10., 20) {
                flow.imp()
                    .textures
                    .borrow_mut()
                    .insert(index, Some(test_texture(index)));
            }
            flow.queue_draw();
            pump_for(std::time::Duration::from_millis(80));
            let paintable = gtk::WidgetPaintable::new(Some(&view.root));
            let snapshot = gtk::Snapshot::new();
            paintable.snapshot(
                &snapshot,
                f64::from(view.root.width()),
                f64::from(view.root.height()),
            );
            let node = snapshot.to_node().expect("escena Cover Flow");
            let texture = window
                .renderer()
                .expect("renderizador de prueba")
                .render_texture(&node, None);
            texture
                .save_to_png(std::env::temp_dir().join("sustain-cover-flow-2.png"))
                .expect("captura sintética");
            // Sustain300e: recorrido real del cargador con 100 fuentes sintéticas.
            for (index, album) in data.albums.borrow_mut().iter_mut().enumerate() {
                album.artwork_source = Some(ArtworkSource::embedded_track(
                    format!("synthetic-{index}").into(),
                    format!("/sustain-test-inexistent/cover-{index}").into(),
                ));
            }
            flow.invalidate_artwork();
            *flow.imp().sources.borrow_mut() = data
                .albums
                .borrow()
                .iter()
                .map(|album| album.artwork_source.clone())
                .collect();
            let source = flow.imp().sources.borrow()[0]
                .clone()
                .expect("fuente de prueba");
            let tile_ready = Rc::new(Cell::new(false));
            let ready = tile_ready.clone();
            data.loader
                .request(source.clone(), Box::new(move |_| ready.set(true)));
            let deadline = Instant::now() + std::time::Duration::from_secs(10);
            while !tile_ready.get() {
                assert!(Instant::now() < deadline);
                pump_for(std::time::Duration::from_millis(5));
            }
            let tile = data
                .loader
                .cached(&source)
                .expect("miniatura en RAM")
                .tile_texture;
            assert!(tile.is_some());
            assert_eq!(flow.cover_texture(0, &data.loader), tile);
            let before = data.loader.test_delivered_results();
            for index in 0..=30 {
                flow.imp().position.set(index as f64);
                flow.imp().target.set(index as f64 + 1.);
                flow.load_visible();
                settle_flow(flow);
                assert!(visible_range(index as f64, 100).all(|i| {
                    flow.imp()
                        .textures
                        .borrow()
                        .get(&i)
                        .is_some_and(Option::is_some)
                }));
            }
            let forward = data.loader.test_delivered_results() - before;
            for index in (0..30).rev() {
                flow.imp().position.set(index as f64);
                flow.imp().target.set(index as f64 - 1.);
                flow.load_visible();
                settle_flow(flow);
            }
            assert_eq!(forward, 61);
            assert_eq!(data.loader.test_delivered_results() - before, forward);
            println!(
                "Cover Flow: 30 álbumes: {forward} decodificaciones (31 iniciales + 30 nuevas); retorno: 0"
            );
            view.set_search_text("Album 020".into());
            assert_eq!(view.visible_album_count(), 1);
            assert_eq!(flow.imp().target.get(), 0.);
            assert!(data.caption.text().contains("Album 020"));
            view.set_search_text("absent album".into());
            assert_eq!(view.visible_album_count(), 0);
            assert!(
                data.table
                    .get()
                    .expect("tabla instalada")
                    .ordered_track_ids()
                    .is_empty()
            );
            button.set_active(false);
            assert!(!runtime.borrow().settings().ui.albums_cover_flow);
            assert!(view.scroller.is_visible());
            window.destroy();
            gtk::style_context_remove_provider_for_display(&display, &css);
        });
    }

    fn settle_flow(flow: &CoverFlow) {
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        loop {
            pump_for(std::time::Duration::from_millis(5));
            assert!(Instant::now() < deadline, "precarga no completada");
            if flow.imp().pending.borrow().is_empty() {
                break;
            }
        }
    }

    fn pump_for(duration: std::time::Duration) {
        let context = glib::MainContext::default();
        let until = Instant::now() + duration;
        while Instant::now() < until {
            while context.iteration(false) {}
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
    }

    fn test_texture(index: usize) -> gdk::Texture {
        let mut pixels = Vec::with_capacity(128 * 128 * 4);
        for y in 0..128 {
            for x in 0..128 {
                let stripe = if (x + y) / 24 % 2 == 0 { 70 } else { 0 };
                pixels.extend_from_slice(&[
                    ((index * 37 + stripe) % 180 + 40) as u8,
                    ((index * 73 + y) % 180 + 40) as u8,
                    ((index * 17 + x) % 180 + 40) as u8,
                    255,
                ]);
            }
        }
        gdk::MemoryTexture::new(
            128,
            128,
            gdk::MemoryFormat::R8g8b8a8,
            &glib::Bytes::from_owned(pixels),
            128 * 4,
        )
        .upcast()
    }
    #[test]
    fn preload_is_bounded_and_follows_direction() {
        let forward = preload_indices(50., 1000, 1.);
        let backward = preload_indices(50., 1000, -1.);
        assert_eq!(forward.len(), 51);
        assert_eq!(backward.len(), 51);
        assert!(forward.contains(&80) && !forward.contains(&29));
        assert!(backward.contains(&20) && !backward.contains(&71));
        assert!(
            forward[..17]
                .iter()
                .all(|i| visible_range(50., 1000).contains(i))
        );
        assert_eq!(preload_indices(0., 0, 0.), Vec::<usize>::new());
        assert_eq!(preload_indices(0., 3, -1.).len(), 3);
    }

    #[test]
    fn bounds_and_visible_window() {
        assert_eq!(snap(-3., 10), 0.);
        assert_eq!(snap(20., 10), 9.);
        assert_eq!(snap(3.6, 10), 4.);
        assert_eq!(snap(1., 0), 0.);
        assert_eq!(visible_range(50., 100), 42..59);
        assert_eq!(visible_range(0., 3), 0..3);
        assert_eq!(visible_range(0., 0), 0..0);
    }
    #[test]
    fn covers_are_symmetric_and_center_is_largest() {
        let center = geometry(0., 1000., 350.);
        assert_eq!(center.x, 500.);
        assert_eq!(center.size, 260.);
        let left = geometry(-1., 1000., 350.);
        let right = geometry(1., 1000., 350.);
        assert_eq!(left.x + right.x, 1000.);
        assert_eq!(left.size, right.size);
        assert_eq!(left.angle, -right.angle);
        assert_eq!(right.angle, -70.);
        assert!(left.size < center.size);
        // Sin hueco entre la central y la primera lateral.
        assert!(
            right.x - right.size * right.angle.to_radians().cos() / 2.
                < center.x + center.size / 2.
        );
        assert!(geometry(8., 800., 350.).x < 800.);
    }
}
