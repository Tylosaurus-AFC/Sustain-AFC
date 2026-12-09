// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

// Sustain300e: visualizador estilo iTunes 9-11 (Magnetosphere) con sprites
// pre-renderizados (sin GskPath por cuadro), 25 fps, reposo en silencio y costo
// cero cuando la ventana está oculta, minimizada o cerrada.
use crate::{
    SharedRuntime, artwork_color::ArtworkPalette, command_controller::SharedCommandController,
    util::non_empty_text,
};
use gtk::{gdk, gio, glib, graphene, prelude::*, subclass::prelude::*};
use std::{
    cell::{Cell, RefCell},
    f32::consts::{PI, TAU},
    fmt::Write as _,
    rc::Rc,
    time::{Duration, Instant},
};
use sustain_app_runtime::NowPlayingItem;
use sustain_i18n::gettext;

const SPECTRUM_BANDS: usize = 32;
const PALETTE_SLOTS: usize = 6;
const PARTICLE_COUNT: usize = 44;
const TRAIL_POINTS: usize = 3;
const SPHERE_POINTS: usize = 28;
const FRAME_INTERVAL_MS: u64 = 40; // 25 fps: fluido y ≤ 25 % CPU incluso en Celeron N5100.
const IDLE_FRAME_DIVISOR: u32 = 2; // ~12.5 fps en silencio total.

const BANNER_FADE_IN_SECS: f32 = 0.35;
const BANNER_HOLD_SECS: f32 = 5.0;
const BANNER_FADE_OUT_SECS: f32 = 2.0;
const BANNER_TOTAL_SECS: f32 = BANNER_FADE_IN_SECS + BANNER_HOLD_SECS + BANNER_FADE_OUT_SECS;

thread_local! {
    static PALETTE: RefCell<Option<ArtworkPalette>> = const { RefCell::new(None) };
    static ARTWORK: RefCell<Option<gdk::Texture>> = const { RefCell::new(None) };
    static ARTWORK_GEN: Cell<u64> = const { Cell::new(0) };
}

pub(crate) fn set_palette(palette: Option<ArtworkPalette>) {
    PALETTE.with(|p| p.replace(palette));
}

pub(crate) fn set_artwork(texture: Option<gdk::Texture>) {
    ARTWORK.with(|a| a.replace(texture));
    ARTWORK_GEN.with(|g| g.set(g.get().wrapping_add(1)));
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TrackBannerInfo {
    key: String,
    title: String,
    artist: String,
    album: String,
}

// Sustain300e: clave sin asignaciones en heap usando un buffer reutilizable.
fn write_track_key(buf: &mut String, item: &NowPlayingItem) {
    buf.clear();
    let _ = match item {
        NowPlayingItem::Library(track) => write!(buf, "lib:{:?}", track.id),
        NowPlayingItem::Podcast(track) => write!(buf, "pod:{}", track.episode.title),
        NowPlayingItem::YoutubeMusic(track) => write!(buf, "ytm:{}", track.entry.title),
        NowPlayingItem::AudioCd(track) => write!(buf, "cd:{:?}", track.metadata.title),
    };
}

impl TrackBannerInfo {
    fn from_now_playing(item: &NowPlayingItem) -> Self {
        let metadata = item.metadata();
        let mut key = String::new();
        write_track_key(&mut key, item);
        let title = match item {
            NowPlayingItem::Library(track) => crate::util::display_title(track),
            NowPlayingItem::Podcast(track) => track.episode.title.clone(),
            NowPlayingItem::YoutubeMusic(track) => track.entry.title.clone(),
            NowPlayingItem::AudioCd(track) => track.metadata.title.clone().unwrap_or_default(),
        };
        Self {
            key,
            title,
            artist: non_empty_text(&metadata.artist).unwrap_or_default(),
            album: non_empty_text(&metadata.album).unwrap_or_default(),
        }
    }
}

#[derive(Default)]
struct TrackBannerState {
    last_key: Option<String>,
    shown_at: Option<Instant>,
}

impl TrackBannerState {
    fn sync_track(&mut self, info: Option<&TrackBannerInfo>, now: Instant) -> bool {
        match info {
            Some(info) => {
                if self.last_key.as_deref() != Some(info.key.as_str()) {
                    self.last_key = Some(info.key.clone());
                    self.shown_at = Some(now);
                    return true;
                }
                false
            }
            None => {
                self.last_key = None;
                self.shown_at = None;
                false
            }
        }
    }

    fn show_again(&mut self, now: Instant) {
        if self.last_key.is_some() {
            self.shown_at = Some(now);
        }
    }

    fn opacity(&self, now: Instant) -> f32 {
        let Some(shown_at) = self.shown_at else {
            return 0.0;
        };
        let elapsed = now.saturating_duration_since(shown_at).as_secs_f32();
        banner_opacity(elapsed)
    }
}

fn banner_opacity(elapsed_secs: f32) -> f32 {
    if !(0.0..BANNER_TOTAL_SECS).contains(&elapsed_secs) {
        return 0.0;
    }
    if elapsed_secs < BANNER_FADE_IN_SECS {
        return (elapsed_secs / BANNER_FADE_IN_SECS).clamp(0.0, 1.0);
    }
    let fade_out_start = BANNER_FADE_IN_SECS + BANNER_HOLD_SECS;
    if elapsed_secs < fade_out_start {
        return 1.0;
    }
    let t = ((elapsed_secs - fade_out_start) / BANNER_FADE_OUT_SECS).clamp(0.0, 1.0);
    let smooth = t * t * (3.0 - 2.0 * t);
    (1.0 - smooth).clamp(0.0, 1.0)
}

#[derive(Clone, Copy)]
struct Particle {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    size: f32,
    band: usize,
    color_idx: usize,
    age: f32,
    life: f32,
    trail: [(f32, f32); TRAIL_POINTS],
    trail_len: usize,
}

struct Lcg(u32);

impl Lcg {
    fn next_u32(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.0
    }

    fn next_f32(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / ((1u32 << 24) as f32)
    }
}

struct VisualizerState {
    bands: [f32; SPECTRUM_BANDS],
    bass: f32,
    mid: f32,
    treble: f32,
    energy: f32,
    phase: f32,
    last_phase: f32,
    frame_counter: u32,
    rng: Lcg,
    particles: [Particle; PARTICLE_COUNT],
    sphere_dirs: [(f32, f32, f32); SPHERE_POINTS],
}

impl Default for VisualizerState {
    fn default() -> Self {
        let mut rng = Lcg(0x5A37_C0DE);
        let particles = std::array::from_fn(|i| {
            let mut p = spawn_particle(&mut rng, i, 0.0, (0.0, 0.0));
            // Distribuir edades iniciales para que el lienzo arranque lleno de vida.
            let pre_age = rng.next_f32() * p.life * 0.85;
            p.age = pre_age;
            let dist = pre_age * 0.45;
            p.x += p.vx * dist;
            p.y += p.vy * dist;
            p.trail = [(p.x, p.y); TRAIL_POINTS];
            p.trail_len = 1;
            p
        });
        Self {
            bands: [0.0; SPECTRUM_BANDS],
            bass: 0.0,
            mid: 0.0,
            treble: 0.0,
            energy: 0.0,
            phase: 0.0,
            last_phase: 0.0,
            frame_counter: 0,
            rng,
            particles,
            sphere_dirs: fibonacci_sphere(),
        }
    }
}

fn fibonacci_sphere() -> [(f32, f32, f32); SPHERE_POINTS] {
    let mut dirs = [(0.0, 0.0, 0.0); SPHERE_POINTS];
    let golden_angle = PI * (3.0 - 5.0_f32.sqrt());
    for (i, dir) in dirs.iter_mut().enumerate() {
        let y = 1.0 - (i as f32 / (SPHERE_POINTS as f32 - 1.0)) * 2.0;
        let radius = (1.0 - y * y).max(0.0).sqrt();
        let theta = golden_angle * i as f32;
        *dir = (theta.cos() * radius, y, theta.sin() * radius);
    }
    dirs
}

fn orb_positions(phase: f32) -> [(f32, f32); 3] {
    [
        ((phase * 0.41).sin() * 0.12, (phase * 0.33).cos() * 0.10),
        (
            (phase * 0.52 + 1.2).cos() * 0.30,
            (phase * 0.43 + 0.5).sin() * 0.24,
        ),
        (
            -(phase * 0.38 + 2.3).sin() * 0.28,
            (phase * 0.57 + 1.7).cos() * 0.22,
        ),
    ]
}

fn spawn_particle(rng: &mut Lcg, index: usize, energy: f32, origin: (f32, f32)) -> Particle {
    let angle = rng.next_f32() * TAU;
    let speed = 0.14 + rng.next_f32() * 0.36 + energy * 0.28;
    let jitter = rng.next_f32() * 0.03;
    let x = origin.0 + angle.cos() * jitter;
    let y = origin.1 + angle.sin() * jitter;
    let size = if index.is_multiple_of(7) {
        3.2 + rng.next_f32() * 3.4
    } else {
        1.2 + rng.next_f32() * 2.2
    };
    Particle {
        x,
        y,
        vx: angle.cos() * speed,
        vy: angle.sin() * speed,
        size,
        band: (index * 5) % SPECTRUM_BANDS,
        color_idx: index % PALETTE_SLOTS,
        age: 0.0,
        life: 2.2 + rng.next_f32() * 3.2,
        trail: [(x, y); TRAIL_POINTS],
        trail_len: 1,
    }
}

impl VisualizerState {
    fn step(&mut self, target: [f32; SPECTRUM_BANDS], phase: f32) {
        for (value, target) in self.bands.iter_mut().zip(target) {
            *value += (target - *value) * 0.25;
        }
        let dt = (phase - self.last_phase).clamp(0.0, 0.1);
        let dt = if dt > 0.0 { dt } else { 1.0 / 25.0 };
        self.last_phase = phase;
        self.phase = phase;
        self.frame_counter = self.frame_counter.wrapping_add(1);
        let push_trail = self.frame_counter.is_multiple_of(2);

        self.bass = self.bands[..4].iter().sum::<f32>() / 4.0;
        self.mid = self.bands[4..14].iter().sum::<f32>() / 10.0;
        self.treble = self.bands[14..].iter().sum::<f32>() / 18.0;
        self.energy = self.bands.iter().sum::<f32>() / SPECTRUM_BANDS as f32;

        let orbs = orb_positions(phase);
        let swirl = (phase * 0.45).sin() * (0.95 + self.mid * 1.45);
        let radial_push = 0.05 + self.bass * 0.48;

        for (i, p) in self.particles.iter_mut().enumerate() {
            p.age += dt;
            let band_level = self.bands[p.band];
            let dx = p.x - orbs[0].0;
            let dy = p.y - orbs[0].1;
            let dist = (dx * dx + dy * dy).sqrt().max(0.05);
            let nx = dx / dist;
            let ny = dy / dist;

            // Empuje radial y curvatura magnética estilo Magnetosphere.
            let ax = nx * (radial_push + band_level * 0.30) - ny * swirl * 0.65;
            let ay = ny * (radial_push + band_level * 0.30) + nx * swirl * 0.65;
            p.vx = (p.vx + ax * dt) * 0.985;
            p.vy = (p.vy + ay * dt) * 0.985;

            let speed_boost = 0.65 + self.energy * 1.25 + band_level * 0.55;
            p.x += p.vx * dt * speed_boost;
            p.y += p.vy * dt * speed_boost;

            // Registrar la estela cada 2 cuadros para curvas más largas con menos vértices.
            if push_trail {
                for slot in (1..TRAIL_POINTS).rev() {
                    p.trail[slot] = p.trail[slot - 1];
                }
                if p.trail_len < TRAIL_POINTS {
                    p.trail_len += 1;
                }
            }
            p.trail[0] = (p.x, p.y);

            if p.age >= p.life || p.x.abs() > 0.94 || p.y.abs() > 0.94 {
                let origin = orbs[i % orbs.len()];
                *p = spawn_particle(&mut self.rng, i, self.energy, origin);
            }
        }
    }
}

fn mix_rgba(a: gdk::RGBA, b: gdk::RGBA, t: f32) -> gdk::RGBA {
    let t = t.clamp(0.0, 1.0);
    gdk::RGBA::new(
        a.red() + (b.red() - a.red()) * t,
        a.green() + (b.green() - a.green()) * t,
        a.blue() + (b.blue() - a.blue()) * t,
        a.alpha() + (b.alpha() - a.alpha()) * t,
    )
}

fn with_alpha(mut color: gdk::RGBA, alpha: f32) -> gdk::RGBA {
    color.set_alpha(alpha.clamp(0.0, 1.0));
    color
}

fn visualizer_palette(palette: Option<ArtworkPalette>, phase: f32) -> [gdk::RGBA; PALETTE_SLOTS] {
    let mut colors = [
        gdk::RGBA::new(1.00, 0.97, 0.92, 1.0), // Blanco cálido luminoso
        gdk::RGBA::new(0.86, 0.30, 0.92, 1.0), // Magenta / púrpura Magnetosphere
        gdk::RGBA::new(0.97, 0.30, 0.42, 1.0), // Coral / rubí
        gdk::RGBA::new(0.98, 0.68, 0.22, 1.0), // Ámbar dorado
        gdk::RGBA::new(0.28, 0.78, 0.98, 1.0), // Cian eléctrico
        gdk::RGBA::new(0.68, 0.92, 0.34, 1.0), // Lima brillante
    ];
    if let Some(artwork) = palette {
        let accent = artwork.chrome_rgba();
        let bg = artwork.background_rgba();
        colors[1] = mix_rgba(colors[1], accent, 0.50);
        colors[2] = mix_rgba(colors[2], bg, 0.35);
    } else {
        // Leve deriva cromática orgánica cuando no hay portada.
        let shift = (phase * 0.12).sin() * 0.5 + 0.5;
        colors[1] = mix_rgba(
            colors[1],
            gdk::RGBA::new(0.55, 0.32, 0.98, 1.0),
            shift * 0.45,
        );
    }
    colors
}

const ORB_TEX_SIZE: usize = 64;
const PARTICLE_TEX_SIZE: usize = 32;
const SPHERE_TEX_SIZE: usize = 128;

fn build_orb_texture(halo_color: gdk::RGBA) -> gdk::MemoryTexture {
    let mut data = vec![0u8; ORB_TEX_SIZE * ORB_TEX_SIZE * 4];
    let half = (ORB_TEX_SIZE as f32 - 1.0) * 0.5;
    let hr = halo_color.red();
    let hg = halo_color.green();
    let hb = halo_color.blue();
    for y in 0..ORB_TEX_SIZE {
        let dy = (y as f32 - half) / half;
        for x in 0..ORB_TEX_SIZE {
            let dx = (x as f32 - half) / half;
            let r2 = dx * dx + dy * dy;
            if r2 >= 1.0 {
                continue;
            }
            let r = r2.sqrt();
            // Núcleo blanco incandescente + halo gaussiano suave estilo Magnetosphere.
            let core = (-r2 * 22.0).exp();
            let glow = (-r2 * 4.2).exp() * (1.0 - r).powf(0.6);
            let alpha = (core * 0.98 + glow * 0.58).clamp(0.0, 1.0);
            let white_mix = (core * 1.15).clamp(0.0, 1.0);
            let cr = hr + (1.0 - hr) * white_mix;
            let cg = hg + (1.0 - hg) * white_mix;
            let cb = hb + (1.0 - hb) * white_mix;
            // Premultiplied RGBA8
            let idx = (y * ORB_TEX_SIZE + x) * 4;
            data[idx] = (cr * alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            data[idx + 1] = (cg * alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            data[idx + 2] = (cb * alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            data[idx + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    gdk::MemoryTexture::new(
        ORB_TEX_SIZE as i32,
        ORB_TEX_SIZE as i32,
        gdk::MemoryFormat::R8g8b8a8Premultiplied,
        &glib::Bytes::from_owned(data),
        ORB_TEX_SIZE * 4,
    )
}

// Sustain300e: sprite pre-renderizado de partícula (chispa blanca + núcleo + halo bokeh)
// que reemplaza 3 GskPath::add_circle + append_fill por un único quad texturizado.
fn build_particle_texture(color: gdk::RGBA) -> gdk::MemoryTexture {
    let mut data = vec![0u8; PARTICLE_TEX_SIZE * PARTICLE_TEX_SIZE * 4];
    let half = (PARTICLE_TEX_SIZE as f32 - 1.0) * 0.5;
    let cr_base = color.red();
    let cg_base = color.green();
    let cb_base = color.blue();
    for y in 0..PARTICLE_TEX_SIZE {
        let dy = (y as f32 - half) / half;
        for x in 0..PARTICLE_TEX_SIZE {
            let dx = (x as f32 - half) / half;
            let r2 = dx * dx + dy * dy;
            if r2 >= 1.0 {
                continue;
            }
            let r = r2.sqrt();
            // Chispa central + núcleo sólido suave + halo bokeh gaussiano.
            let spark = (-r2 * 42.0).exp();
            let core = (-r2 * 10.5).exp();
            let halo = (-r2 * 2.8).exp() * (1.0 - r).powf(0.75);
            let alpha = (core * 0.92 + halo * 0.34).clamp(0.0, 1.0);
            let white_mix = (spark * 0.92).clamp(0.0, 1.0);
            let cr = cr_base + (1.0 - cr_base) * white_mix;
            let cg = cg_base + (1.0 - cg_base) * white_mix;
            let cb = cb_base + (1.0 - cb_base) * white_mix;
            let idx = (y * PARTICLE_TEX_SIZE + x) * 4;
            data[idx] = (cr * alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            data[idx + 1] = (cg * alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            data[idx + 2] = (cb * alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            data[idx + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    gdk::MemoryTexture::new(
        PARTICLE_TEX_SIZE as i32,
        PARTICLE_TEX_SIZE as i32,
        gdk::MemoryFormat::R8g8b8a8Premultiplied,
        &glib::Bytes::from_owned(data),
        PARTICLE_TEX_SIZE * 4,
    )
}

// Sustain300e: sprite pre-renderizado de la esfera 3D translúcida con borde luminoso
// (reemplaza PathBuilder::add_circle + append_fill + append_stroke).
fn build_sphere_texture(rim_color: gdk::RGBA) -> gdk::MemoryTexture {
    let mut data = vec![0u8; SPHERE_TEX_SIZE * SPHERE_TEX_SIZE * 4];
    let half = (SPHERE_TEX_SIZE as f32 - 1.0) * 0.5;
    let rr = rim_color.red();
    let rg = rim_color.green();
    let rb = rim_color.blue();
    for y in 0..SPHERE_TEX_SIZE {
        let dy = (y as f32 - half) / half;
        for x in 0..SPHERE_TEX_SIZE {
            let dx = (x as f32 - half) / half;
            let r2 = dx * dx + dy * dy;
            if r2 >= 1.0 {
                continue;
            }
            let r = r2.sqrt();
            // Disco interior translúcido oscuro (r <= 0.93) + borde luminoso suave en r ~ 0.92.
            let body_mask = ((0.95 - r) / 0.04).clamp(0.0, 1.0);
            let body_alpha = body_mask * 0.42;
            let rim_dist = (r - 0.915) / 0.045;
            let rim = (-rim_dist * rim_dist).exp() * 0.42;
            let alpha = (body_alpha + rim * (1.0 - body_alpha)).clamp(0.0, 1.0);
            if alpha <= 0.001 {
                continue;
            }
            let cr = (0.05 * body_alpha + rr * rim * (1.0 - body_alpha)) / alpha;
            let cg = (0.03 * body_alpha + rg * rim * (1.0 - body_alpha)) / alpha;
            let cb = (0.08 * body_alpha + rb * rim * (1.0 - body_alpha)) / alpha;
            let idx = (y * SPHERE_TEX_SIZE + x) * 4;
            data[idx] = (cr * alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            data[idx + 1] = (cg * alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            data[idx + 2] = (cb * alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            data[idx + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    gdk::MemoryTexture::new(
        SPHERE_TEX_SIZE as i32,
        SPHERE_TEX_SIZE as i32,
        gdk::MemoryFormat::R8g8b8a8Premultiplied,
        &glib::Bytes::from_owned(data),
        SPHERE_TEX_SIZE * 4,
    )
}

// Sustain300e: caché unificado de sprites por paleta para evitar cualquier
// creación de texturas o GskPath durante el bucle de renderizado.
struct SpriteCache {
    palette: Option<ArtworkPalette>,
    colors: [gdk::RGBA; PALETTE_SLOTS],
    orbs: [gdk::MemoryTexture; 3],
    particles: [gdk::MemoryTexture; PALETTE_SLOTS],
    sphere: gdk::MemoryTexture,
}

impl SpriteCache {
    fn new(palette: Option<ArtworkPalette>) -> Self {
        let colors = visualizer_palette(palette, 0.0);
        Self {
            palette,
            colors,
            orbs: [
                build_orb_texture(colors[1]),
                build_orb_texture(colors[2]),
                build_orb_texture(colors[4]),
            ],
            particles: std::array::from_fn(|i| build_particle_texture(colors[i])),
            sphere: build_sphere_texture(colors[1]),
        }
    }

    fn ensure_palette(&mut self, palette: Option<ArtworkPalette>) {
        if self.palette != palette {
            *self = Self::new(palette);
        }
    }
}

fn append_sprite(
    snapshot: &gtk::Snapshot,
    texture: &gdk::MemoryTexture,
    cx: f32,
    cy: f32,
    radius: f32,
) {
    if radius <= 1.0 {
        return;
    }
    let bounds = graphene::Rect::new(cx - radius, cy - radius, radius * 2.0, radius * 2.0);
    snapshot.append_texture(texture, &bounds);
}

// Sustain300e: segmento de estela con quad rotado (sin GskPath::stroke).
fn append_trail_segment(
    snapshot: &gtk::Snapshot,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    thickness: f32,
    color: &gdk::RGBA,
) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len_sq = dx * dx + dy * dy;
    if len_sq < 2.25 {
        return;
    }
    let len = len_sq.sqrt();
    let angle = dy.atan2(dx).to_degrees();
    snapshot.save();
    snapshot.translate(&graphene::Point::new(x0, y0));
    snapshot.rotate(angle);
    snapshot.append_color(
        color,
        &graphene::Rect::new(0.0, -thickness * 0.5, len, thickness),
    );
    snapshot.restore();
}

mod imp {
    use super::*;

    pub struct Visualizer {
        pub(super) state: RefCell<VisualizerState>,
        pub(super) sprites: RefCell<Option<SpriteCache>>,
    }

    impl Default for Visualizer {
        fn default() -> Self {
            Self {
                state: RefCell::new(VisualizerState::default()),
                sprites: RefCell::new(None),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Visualizer {
        const NAME: &'static str = "SustainVisualizer";
        type Type = super::Visualizer;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Visualizer {}

    impl WidgetImpl for Visualizer {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let w = widget.width() as f32;
            let h = widget.height() as f32;
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let state = self.state.borrow();
            let palette = PALETTE.with(|p| *p.borrow());
            let mut cache_ref = self.sprites.borrow_mut();
            let cache = cache_ref.get_or_insert_with(|| SpriteCache::new(palette));
            cache.ensure_palette(palette);

            let min_dim = w.min(h);
            let cx = w * 0.5;
            let cy = h * 0.5;
            let half_w = w * 0.52;
            let half_h = h * 0.52;

            // 1. Fondo negro profundo estilo iTunes 9-11.
            let full = graphene::Rect::new(0.0, 0.0, w, h);
            snapshot.append_color(&gdk::RGBA::BLACK, &full);
            let orbs = orb_positions(state.phase);

            // 2. Esfera 3D translúcida (sprite pre-renderizado con borde luminoso).
            let sphere_cx = cx + (state.phase * 0.27 + 0.8).cos() * w * 0.14;
            let sphere_cy = cy - (state.phase * 0.21 + 0.4).sin() * h * 0.13;
            let sphere_r = min_dim * (0.11 + state.mid * 0.035);
            append_sprite(snapshot, &cache.sphere, sphere_cx, sphere_cy, sphere_r);

            // 3. Estelas de partículas con quads rotados (sin GskPath::stroke).
            let trail_alpha = (0.34 + state.energy * 0.22).min(0.65);
            for p in &state.particles {
                if p.trail_len < 2 {
                    continue;
                }
                let life_ratio = (p.age / p.life).clamp(0.0, 1.0);
                let fade = (life_ratio * 5.0).min(1.0) * (1.0 - life_ratio).min(1.0);
                if fade <= 0.10 {
                    continue;
                }
                let base_color = cache.colors[p.color_idx];
                let segs = p.trail_len - 1;
                for seg in 0..segs {
                    let (ax, ay) = p.trail[seg];
                    let (bx, by) = p.trail[seg + 1];
                    let seg_alpha = trail_alpha * fade * (1.0 - seg as f32 * 0.42);
                    if seg_alpha <= 0.02 {
                        continue;
                    }
                    append_trail_segment(
                        snapshot,
                        cx + ax * half_w,
                        cy + ay * half_h,
                        cx + bx * half_w,
                        cy + by * half_h,
                        1.6,
                        &with_alpha(base_color, seg_alpha),
                    );
                }
            }

            // 4. Puntos de la esfera 3D rotando (sprites con núcleo + halo integrados).
            let rot_y = state.phase * (0.45 + state.energy * 0.4);
            let rot_x = state.phase * 0.26;
            let (sy, cy_rot) = rot_y.sin_cos();
            let (sx, cx_rot) = rot_x.sin_cos();
            for (i, &(dx, dy, dz)) in state.sphere_dirs.iter().enumerate() {
                let x1 = dx * cy_rot + dz * sy;
                let z1 = -dx * sy + dz * cy_rot;
                let y2 = dy * cx_rot - z1 * sx;
                let z2 = dy * sx + z1 * cx_rot;
                let depth = 1.65 / (2.5 - z2);
                let px = sphere_cx + x1 * sphere_r * depth;
                let py = sphere_cy + y2 * sphere_r * depth;
                let level = state.bands[(i * 3) % SPECTRUM_BANDS];
                let core_r = (1.1 + depth * 1.4 + level * 2.2) * (0.75 + 0.25 * (z2 + 1.0) * 0.5);
                let sprite_r = core_r * if z2 > 0.25 { 2.4 } else { 1.8 };
                let color_idx = (i + 1) % PALETTE_SLOTS;
                append_sprite(snapshot, &cache.particles[color_idx], px, py, sprite_r);
            }

            // 5. Partículas libres (un único sprite bokeh por partícula).
            for p in &state.particles {
                let life_ratio = (p.age / p.life).clamp(0.0, 1.0);
                let fade = (life_ratio * 5.0).min(1.0) * (1.0 - life_ratio).min(1.0);
                if fade <= 0.02 {
                    continue;
                }
                let px = cx + p.x * half_w;
                let py = cy + p.y * half_h;
                let band_level = state.bands[p.band];
                let core_r = p.size * (0.65 + fade * 0.55 + band_level * 0.95);
                let sprite_r = core_r * if core_r > 2.4 { 2.5 } else { 1.85 };
                append_sprite(snapshot, &cache.particles[p.color_idx], px, py, sprite_r);
            }

            // 6. Orbes luminosos principales estilo Magnetosphere (sprites gaussianos).
            let orb_specs = [
                (
                    cx + orbs[0].0 * w * 0.45,
                    cy + orbs[0].1 * h * 0.45,
                    min_dim * (0.105 + state.bass * 0.085),
                ),
                (
                    cx + orbs[1].0 * w * 0.45,
                    cy + orbs[1].1 * h * 0.45,
                    min_dim * (0.068 + state.mid * 0.052),
                ),
                (
                    cx + orbs[2].0 * w * 0.45,
                    cy + orbs[2].1 * h * 0.45,
                    min_dim * (0.058 + state.treble * 0.045),
                ),
            ];
            for (tex, (ox, oy, r)) in cache.orbs.iter().zip(orb_specs) {
                append_sprite(snapshot, tex, ox, oy, r);
            }
        }
    }
}

glib::wrapper! {
    pub struct Visualizer(ObjectSubclass<imp::Visualizer>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Visualizer {
    fn update(&self, target: [f32; SPECTRUM_BANDS], phase: f32) {
        self.imp().state.borrow_mut().step(target, phase);
        self.queue_draw();
    }

    fn is_silent(&self) -> bool {
        self.imp().state.borrow().energy < 0.0005
    }
}

struct TrackBannerWidgets {
    container: gtk::Box,
    artwork: gtk::Picture,
    title: gtk::Label,
    artist: gtk::Label,
    album: gtk::Label,
    state: RefCell<TrackBannerState>,
    key_buf: RefCell<String>,
    last_opacity: Cell<f32>,
    last_artwork_gen: Cell<u64>,
}

impl TrackBannerWidgets {
    fn new() -> Self {
        let container = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        container.add_css_class("visualizer-track-banner");
        container.set_halign(gtk::Align::Start);
        container.set_valign(gtk::Align::End);
        container.set_margin_start(28);
        container.set_margin_bottom(28);
        container.set_can_target(false);
        container.set_visible(false);

        let artwork = gtk::Picture::new();
        artwork.add_css_class("visualizer-track-artwork");
        artwork.set_size_request(64, 64);
        artwork.set_content_fit(gtk::ContentFit::Cover);
        artwork.set_can_shrink(true);
        artwork.set_visible(false);
        container.append(&artwork);

        let text_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
        text_box.set_valign(gtk::Align::Center);

        let title = gtk::Label::new(None);
        title.add_css_class("visualizer-track-title");
        title.set_halign(gtk::Align::Start);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        title.set_max_width_chars(46);

        let artist = gtk::Label::new(None);
        artist.add_css_class("visualizer-track-artist");
        artist.set_halign(gtk::Align::Start);
        artist.set_ellipsize(gtk::pango::EllipsizeMode::End);
        artist.set_max_width_chars(48);

        let album = gtk::Label::new(None);
        album.add_css_class("visualizer-track-album");
        album.set_halign(gtk::Align::Start);
        album.set_ellipsize(gtk::pango::EllipsizeMode::End);
        album.set_max_width_chars(48);

        text_box.append(&title);
        text_box.append(&artist);
        text_box.append(&album);
        container.append(&text_box);

        Self {
            container,
            artwork,
            title,
            artist,
            album,
            state: RefCell::new(TrackBannerState::default()),
            key_buf: RefCell::new(String::with_capacity(64)),
            last_opacity: Cell::new(-1.0),
            last_artwork_gen: Cell::new(u64::MAX),
        }
    }

    // Sustain300e: evita construir TrackBannerInfo (4 String) en cada cuadro si la pista no cambió.
    fn sync_now_playing(&self, item: Option<&NowPlayingItem>, now: Instant) {
        let same_track = match item {
            Some(item) => {
                let mut buf = self.key_buf.borrow_mut();
                write_track_key(&mut buf, item);
                self.state.borrow().last_key.as_deref() == Some(buf.as_str())
            }
            None => self.state.borrow().last_key.is_none(),
        };
        if !same_track {
            let info = item.map(TrackBannerInfo::from_now_playing);
            let changed = self.state.borrow_mut().sync_track(info.as_ref(), now);
            if changed && let Some(info) = info {
                self.title.set_text(&info.title);
                self.artist.set_text(&info.artist);
                self.artist.set_visible(!info.artist.is_empty());
                self.album.set_text(&info.album);
                self.album.set_visible(!info.album.is_empty());
            }
        }
        let opacity = self.state.borrow().opacity(now);
        if opacity > 0.005 {
            // Sincronizar la portada solo si cambió su generación.
            let artwork_gen = ARTWORK_GEN.with(Cell::get);
            if self.last_artwork_gen.get() != artwork_gen {
                self.last_artwork_gen.set(artwork_gen);
                let texture = ARTWORK.with(|a| a.borrow().clone());
                let paintable = texture.as_ref().map(|t| t.upcast_ref::<gdk::Paintable>());
                self.artwork.set_paintable(paintable);
                self.artwork.set_visible(texture.is_some());
            }
            if (opacity - self.last_opacity.get()).abs() > 0.002 {
                self.last_opacity.set(opacity);
                self.container.set_opacity(f64::from(opacity));
            }
            if !self.container.is_visible() {
                self.container.set_visible(true);
            }
        } else if self.container.is_visible() {
            self.last_opacity.set(0.0);
            self.container.set_visible(false);
        }
    }

    fn show_again(&self, now: Instant) {
        self.state.borrow_mut().show_again(now);
    }
}

// Sustain300e: pausa renderizado y FFT cuando la ventana no está visible, mapeada o activa.
#[derive(Clone, Copy, Debug)]
struct WindowRenderState {
    visible: bool,
    mapped: bool,
    minimized: bool,
    suspended: bool,
}

impl WindowRenderState {
    fn is_renderable(self) -> bool {
        self.visible && self.mapped && !self.minimized && !self.suspended
    }
}

fn window_is_renderable(window: &gtk::Window, canvas: &Visualizer) -> bool {
    let (minimized, suspended) = window
        .surface()
        .and_then(|s| s.downcast::<gdk::Toplevel>().ok())
        .map(|top| {
            let state = top.state();
            (
                state.contains(gdk::ToplevelState::MINIMIZED),
                state.contains(gdk::ToplevelState::SUSPENDED),
            )
        })
        .unwrap_or((false, false));
    WindowRenderState {
        visible: window.is_visible(),
        mapped: canvas.is_mapped(),
        minimized,
        suspended,
    }
    .is_renderable()
}

pub(crate) fn install(
    app: &gtk::Application,
    parent: &gtk::ApplicationWindow,
    runtime: &SharedRuntime,
    commands: &SharedCommandController,
) {
    let action = gio::SimpleAction::new("visualizer", None);
    let current = Rc::new(RefCell::new(glib::WeakRef::<gtk::Window>::new()));
    let parent = parent.downgrade();
    let runtime = runtime.clone();
    let commands = commands.clone();
    action.connect_activate(move |_, _| {
        if let Some(window) = current.borrow().upgrade() {
            // Sustain300e: Ctrl+T alterna el visualizador como en iTunes.
            window.close();
            return;
        }
        let Some(parent) = parent.upgrade() else {
            return;
        };
        if runtime.borrow().set_visualizer(true).is_err() {
            commands.report_command_warning(gettext("Could not open the visualizer."));
            return;
        }
        let canvas: Visualizer = glib::Object::new();
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&canvas));

        let banner = Rc::new(TrackBannerWidgets::new());
        overlay.add_overlay(&banner.container);

        let close = gtk::Button::with_label(&gettext("Close visualizer"));
        close.add_css_class("visualizer-close-button");
        close.set_halign(gtk::Align::End);
        close.set_valign(gtk::Align::Start);
        close.set_margin_top(14);
        close.set_margin_end(14);
        overlay.add_overlay(&close);

        let window = gtk::Window::builder()
            .title(gettext("Visualizer"))
            .transient_for(&parent)
            .destroy_with_parent(true)
            .child(&overlay)
            .build();
        window.add_css_class("visualizer-window");
        if let Some(app) = parent.application() {
            window.set_application(Some(&app));
        }
        let weak = window.downgrade();
        close.connect_clicked(move |_| {
            if let Some(w) = weak.upgrade() {
                w.close();
            }
        });
        let keys = gtk::EventControllerKey::new();
        let weak = window.downgrade();
        let banner_keys = Rc::clone(&banner);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                if let Some(w) = weak.upgrade() {
                    w.close();
                }
                glib::Propagation::Stop
            } else if key == gdk::Key::i || key == gdk::Key::I {
                // Sustain300e: la tecla I vuelve a mostrar título y artista como en iTunes.
                banner_keys.show_again(Instant::now());
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        window.add_controller(keys);

        let weak = canvas.downgrade();
        let weak_win = window.downgrade();
        let rt = runtime.clone();
        let banner_tick = Rc::clone(&banner);
        let analyzer_active = Rc::new(Cell::new(true));
        let analyzer_tick = Rc::clone(&analyzer_active);
        let start = Instant::now();
        let mut tick_count: u32 = 0;
        let timer = glib::timeout_add_local(Duration::from_millis(FRAME_INTERVAL_MS), move || {
            let (Some(canvas), Some(window)) = (weak.upgrade(), weak_win.upgrade()) else {
                return glib::ControlFlow::Break;
            };
            if !window_is_renderable(&window, &canvas) {
                // Sustain300e: pausar también la FFT cuando la ventana no está visible.
                if analyzer_tick.get() {
                    let _ = rt.borrow().set_visualizer(false);
                    analyzer_tick.set(false);
                }
                return glib::ControlFlow::Continue;
            }
            if !analyzer_tick.get() && rt.borrow().set_visualizer(true).is_ok() {
                analyzer_tick.set(true);
            }
            tick_count = tick_count.wrapping_add(1);
            let now = Instant::now();
            let frame = {
                let runtime = rt.borrow();
                let now_playing = runtime.now_playing();
                banner_tick.sync_now_playing(now_playing.item.as_ref(), now);
                runtime.visualizer_spectrum()
            };
            let target = frame
                .filter(|f| f.captured.elapsed() < Duration::from_millis(200))
                .map_or([0.0; SPECTRUM_BANDS], |f| f.bands);
            let silent_input = target.iter().all(|b| *b < 0.0005);
            if silent_input && canvas.is_silent() && !tick_count.is_multiple_of(IDLE_FRAME_DIVISOR)
            {
                return glib::ControlFlow::Continue;
            }
            canvas.update(target, start.elapsed().as_secs_f32());
            glib::ControlFlow::Continue
        });
        let timer = RefCell::new(Some(timer));
        let rt = runtime.clone();
        window.connect_unrealize(move |_| {
            if let Some(timer) = timer.borrow_mut().take() {
                timer.remove();
            }
            if analyzer_active.replace(false) {
                let _ = rt.borrow().set_visualizer(false);
            }
        });
        *current.borrow_mut() = window.downgrade();
        window.fullscreen();
        window.present();
    });
    app.add_action(&action);
    app.set_accels_for_action("app.visualizer", &["<Control>t"]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gst::prelude::*;
    use gstreamer as gst;
    use gtk::gsk;

    fn node_contains_path_raster(node: &gsk::RenderNode) -> bool {
        match node.node_type() {
            gsk::RenderNodeType::FillNode | gsk::RenderNodeType::StrokeNode => true,
            gsk::RenderNodeType::ContainerNode => {
                node.downcast_ref::<gsk::ContainerNode>().is_some_and(|c| {
                    (0..c.n_children()).any(|i| node_contains_path_raster(&c.child(i)))
                })
            }
            gsk::RenderNodeType::TransformNode => node
                .downcast_ref::<gsk::TransformNode>()
                .is_some_and(|t| node_contains_path_raster(&t.child())),
            _ => false,
        }
    }

    #[test]
    fn dibuja_y_decae_al_silencio() {
        crate::test_support::with_gtk(|| {
            let canvas: Visualizer = glib::Object::new();
            canvas.update([1.0; SPECTRUM_BANDS], 0.040);
            assert_eq!(canvas.imp().state.borrow().bands[0], 0.25);
            assert!(!canvas.is_silent());
            for step in 1..=45 {
                canvas.update([0.0; SPECTRUM_BANDS], 0.040 * (step as f32 + 1.0));
            }
            assert!(canvas.imp().state.borrow().bands.iter().all(|b| *b < 0.001));
            assert!(canvas.is_silent());
            canvas.allocate(1366, 768, -1, None);
            let snapshot = gtk::Snapshot::new();
            canvas.imp().snapshot(&snapshot);
            let node = snapshot.to_node().expect("árbol GSK");
            assert!(
                !node_contains_path_raster(&node),
                "el visualizador no debe emitir FillNode ni StrokeNode por cuadro"
            );
        });
    }

    #[test]
    fn pausa_cuando_ventana_no_es_visible_o_minimizada() {
        let base = WindowRenderState {
            visible: true,
            mapped: true,
            minimized: false,
            suspended: false,
        };
        assert!(base.is_renderable());
        assert!(
            !WindowRenderState {
                visible: false,
                ..base
            }
            .is_renderable()
        );
        assert!(
            !WindowRenderState {
                mapped: false,
                ..base
            }
            .is_renderable()
        );
        assert!(
            !WindowRenderState {
                minimized: true,
                ..base
            }
            .is_renderable()
        );
        assert!(
            !WindowRenderState {
                suspended: true,
                ..base
            }
            .is_renderable()
        );
    }

    #[test]
    fn sprites_se_reutilizan_mientras_paleta_no_cambia() {
        crate::test_support::with_gtk(|| {
            let mut cache = SpriteCache::new(None);
            let original_sphere = cache.sphere.clone();
            let original_particle = cache.particles[0].clone();
            cache.ensure_palette(None);
            assert_eq!(cache.sphere, original_sphere);
            assert_eq!(cache.particles[0], original_particle);

            let pixbuf =
                gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 4, 4)
                    .expect("pixbuf");
            pixbuf.fill(0x3366_CCFF);
            let custom = ArtworkPalette::from_pixbuf(&pixbuf).expect("paleta");
            cache.ensure_palette(Some(custom));
            assert_ne!(cache.sphere, original_sphere);
            assert_ne!(cache.particles[0], original_particle);
        });
    }

    #[test]
    fn banner_aparece_al_cambiar_cancion_y_se_desvanece() {
        let t0 = Instant::now();
        let mut banner = TrackBannerState::default();
        assert_eq!(banner.opacity(t0), 0.0);

        let track_a = TrackBannerInfo {
            key: "lib:1".to_owned(),
            title: "I Shot The Sheriff".to_owned(),
            artist: "Bob Marley & The Wailers".to_owned(),
            album: "Burnin'".to_owned(),
        };
        assert!(banner.sync_track(Some(&track_a), t0));
        // No se reinicia si la canción sigue siendo la misma.
        assert!(!banner.sync_track(Some(&track_a), t0 + Duration::from_secs(2)));
        // Durante el tramo visible tiene opacidad completa.
        assert_eq!(banner.opacity(t0 + Duration::from_secs(2)), 1.0);
        // Durante el desvanecimiento decae suavemente entre 0 y 1.
        let mid_fade = banner.opacity(t0 + Duration::from_millis(6_350));
        assert!(mid_fade > 0.1 && mid_fade < 0.9, "mid_fade={mid_fade}");
        // Al concluir el fade-out desaparece por completo.
        assert_eq!(banner.opacity(t0 + Duration::from_secs(8)), 0.0);

        // Pulsar I vuelve a mostrarlo.
        let t_info = t0 + Duration::from_secs(10);
        banner.show_again(t_info);
        assert_eq!(banner.opacity(t_info + Duration::from_secs(1)), 1.0);

        // Al cambiar de canción vuelve a aparecer.
        let track_b = TrackBannerInfo {
            key: "lib:2".to_owned(),
            title: "Viva Las Vegas".to_owned(),
            artist: "Milking The Sacred Cow".to_owned(),
            album: String::new(),
        };
        let t_next = t0 + Duration::from_secs(20);
        assert!(banner.sync_track(Some(&track_b), t_next));
        assert_eq!(banner.opacity(t_next + Duration::from_secs(1)), 1.0);

        // Sin pista se oculta.
        assert!(!banner.sync_track(None, t_next + Duration::from_secs(2)));
        assert_eq!(banner.opacity(t_next + Duration::from_secs(2)), 0.0);
    }

    #[test]
    fn curva_opacidad_banner_es_continua() {
        assert_eq!(banner_opacity(-1.0), 0.0);
        assert_eq!(banner_opacity(0.0), 0.0);
        assert!(banner_opacity(0.18) > 0.4 && banner_opacity(0.18) < 0.6);
        assert_eq!(banner_opacity(1.0), 1.0);
        assert_eq!(banner_opacity(5.0), 1.0);
        assert!(banner_opacity(6.35) > 0.4 && banner_opacity(6.35) < 0.6);
        assert_eq!(banner_opacity(BANNER_TOTAL_SECS), 0.0);
        assert_eq!(banner_opacity(BANNER_TOTAL_SECS + 5.0), 0.0);
    }

    #[test]
    #[ignore = "Medición aislada con pipeline sintético y ventana 1366×768: --ignored --nocapture"]
    fn medir_cpu_visualizador_sintetico() {
        crate::test_support::with_gtk(|| {
            gst::init().expect("GStreamer");
            let pipeline = gst::parse::launch("audiotestsrc is-live=true wave=saw ! audio/x-raw,rate=44100,channels=2 ! tee name=t t. ! fakesink sync=true t. ! queue leaky=downstream max-size-buffers=2 max-size-bytes=0 max-size-time=0 ! spectrum bands=32 interval=40000000 threshold=-80 message-phase=false ! fakesink sync=true async=false").expect("pipeline sintético");
            let canvas: Visualizer = glib::Object::new();
            let window = gtk::Window::builder()
                .default_width(1366)
                .default_height(768)
                .child(&canvas)
                .build();
            window.present();
            pipeline.set_state(gst::State::Playing).expect("reproducir");
            let bus = pipeline.bus().expect("bus");
            let context = glib::MainContext::default();
            fn ticks() -> u64 {
                let stat = std::fs::read_to_string("/proc/self/stat").expect("CPU");
                let fields: Vec<_> = stat
                    .rsplit_once(") ")
                    .expect("comm")
                    .1
                    .split_whitespace()
                    .collect();
                fields[11].parse::<u64>().expect("utime")
                    + fields[12].parse::<u64>().expect("stime")
            }
            let hz = std::process::Command::new("getconf")
                .arg("CLK_TCK")
                .output()
                .expect("getconf");
            let hz: f64 = std::str::from_utf8(&hz.stdout)
                .expect("texto")
                .trim()
                .parse()
                .expect("Hz");
            let start_ticks = ticks();
            let start = Instant::now();
            let mut frames = 0u32;
            let mut busy_total = Duration::ZERO;
            let mut bands = [0.0; SPECTRUM_BANDS];
            while start.elapsed() < Duration::from_secs(6) {
                let frame_start = Instant::now();
                while let Some(message) = bus.pop() {
                    assert!(
                        !matches!(message.view(), gst::MessageView::Error(_)),
                        "{message:?}"
                    );
                    if let gst::MessageView::Element(e) = message.view()
                        && let Some(s) = e.structure().filter(|s| s.name() == "spectrum")
                    {
                        let list = s.get::<gst::List>("magnitude").expect("magnitudes");
                        for (b, v) in bands.iter_mut().zip(list.iter()) {
                            *b = ((v.get::<f32>().expect("dB") + 80.0) / 80.0).clamp(0.0, 1.0);
                        }
                    }
                }
                canvas.update(bands, start.elapsed().as_secs_f32());
                while context.pending() {
                    context.iteration(false);
                }
                busy_total += frame_start.elapsed();
                frames += 1;
                std::thread::sleep(
                    Duration::from_millis(FRAME_INTERVAL_MS).saturating_sub(frame_start.elapsed()),
                );
            }
            let elapsed_secs = start.elapsed().as_secs_f64();
            let cpu = 100.0 * (ticks() - start_ticks) as f64 / hz / elapsed_secs;
            let fps = f64::from(frames) / elapsed_secs;
            let ms_per_frame = busy_total.as_secs_f64() * 1000.0 / f64::from(frames.max(1));

            // Medir también el tiempo puro de snapshot() a 1366×768 (100 cuadros).
            let snap_start = Instant::now();
            for _ in 0..100 {
                let snapshot = gtk::Snapshot::new();
                canvas.imp().snapshot(&snapshot);
                let _ = snapshot.to_node();
            }
            let ms_per_snapshot = snap_start.elapsed().as_secs_f64() * 1000.0 / 100.0;

            eprintln!(
                "VISUALIZADOR: CPU={cpu:.2}% de un núcleo; cuadros={frames}; fps={fps:.1}; ms/cuadro={ms_per_frame:.2}; ms/snapshot={ms_per_snapshot:.3}; segundos={elapsed_secs:.2}; renderer={}",
                std::env::var("GSK_RENDERER").unwrap_or_default()
            );
            assert!(bands.iter().any(|b| *b > 0.1));
            let snapshot = gtk::Snapshot::new();
            canvas.imp().snapshot(&snapshot);
            let node = snapshot.to_node().expect("dibujo");
            let texture = window
                .renderer()
                .expect("renderer")
                .render_texture(&node, None);
            texture
                .save_to_png("/tmp/sustain-visualizador-prueba.png")
                .expect("captura");
            pipeline
                .set_state(gst::State::Null)
                .expect("cerrar pipeline");
            window.close();
        });
    }
}
