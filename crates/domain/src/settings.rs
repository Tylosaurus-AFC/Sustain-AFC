// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

use std::path::{Path, PathBuf};

use crate::{PlaylistItem, ShuffleMode, VolumePercent};

/// Volume picked the first time the app runs, before any persisted value
/// exists. 80% matches the previous UI-side constant and is loud enough to
/// be obviously audible without startling anyone with sensitive headphones.
pub const DEFAULT_PLAYBACK_VOLUME_PERCENT: u8 = 80;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LibrarySettings {
    // Sustain300e: rutas relativas a la biblioteca o absolutas que no se importan.
    pub excluded_folders: Vec<PathBuf>,
    pub path: Option<PathBuf>,
    pub management_mode: LibraryManagementMode,
    /// Honor the tag-derived "sort as" names (issue #13) when ordering
    /// the library. On by default for well-tagged libraries; users who
    /// tag sort fields inconsistently can turn it off for strict
    /// alphabetic-as-shown ordering.
    pub honor_sort_tags: bool,
}

impl Default for LibrarySettings {
    fn default() -> Self {
        Self {
            path: None,
            management_mode: LibraryManagementMode::default(),
            honor_sort_tags: true,
            excluded_folders: LibrarySettings::default_excluded_folders(),
        }
    }
}

impl LibrarySettings {
    pub fn default_excluded_folders() -> Vec<PathBuf> {
        vec![
            "iTunes/iTunes Media/Downloads".into(),
            "iTunes/iTunes Media/Podcasts".into(),
        ]
    }

    pub fn resolved_excluded_folders(&self) -> Vec<PathBuf> {
        self.excluded_folders
            .iter()
            .filter_map(|path| {
                if path.as_os_str().is_empty() {
                    return None;
                }
                if path.is_absolute() {
                    Some(path.clone())
                } else {
                    self.path.as_ref().map(|root| root.join(path))
                }
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LibraryManagementMode {
    #[default]
    ReferenceFilesInPlace,
    CopyAddedFilesIntoLibrary,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlaybackSettings {
    // Sustain300e: fundido opcional de 1 a 12 segundos.
    pub crossfade: bool,
    pub crossfade_seconds: u8,
    pub sound_check: bool,
    pub volume: VolumePercent,
    /// Persisted shuffle preference. Restored at startup into the
    /// runtime's initial `PlaybackQueue::options()` so a user who
    /// closed the app with Smart shuffle on reopens with it on. The
    /// tri-state enum replaces the old `shuffle_enabled: bool` —
    /// `ShuffleMode::Off` is the silent default, `ShuffleMode::Pure`
    /// is the Fisher-Yates random walk, `ShuffleMode::Smart` defers
    /// next-track choice to the perceptual transition picker.
    pub shuffle_mode: ShuffleMode,
    /// Smart-shuffle exploration slider (focused / balanced /
    /// adventurous), exposed in the Shuffle preferences tab.
    /// Controls the candidate pool width and the softmax temperature
    /// applied to candidate scores; has no effect when Pure shuffle
    /// is active.
    pub smart_shuffle_entropy: SmartShuffleEntropy,
}

impl Default for PlaybackSettings {
    fn default() -> Self {
        Self {
            crossfade: false,
            crossfade_seconds: 6,
            sound_check: false,
            volume: VolumePercent::from_clamped(DEFAULT_PLAYBACK_VOLUME_PERCENT),
            shuffle_mode: ShuffleMode::Off,
            smart_shuffle_entropy: SmartShuffleEntropy::default(),
        }
    }
}

/// User-facing entropy preset for Smart Shuffle. The three stops on
/// the preferences slider map onto softmax temperatures; higher
/// entropy widens the distribution, giving lower-scoring candidates
/// more chance of being chosen.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SmartShuffleEntropy {
    Focused,
    #[default]
    Balanced,
    Adventurous,
}

impl SmartShuffleEntropy {
    /// Softmax temperature applied to the candidate score
    /// distribution. Higher = flatter (more exploration); lower =
    /// peakier (more exploitation of the top-scoring candidate).
    /// Calibrated empirically — the absolute values are not load-
    /// bearing, only their order matters.
    pub const fn temperature(self) -> f32 {
        match self {
            Self::Focused => 0.35,
            Self::Balanced => 0.7,
            Self::Adventurous => 1.4,
        }
    }
}

/// Sustain300e: clave de álbum seleccionado para sincronizar en un dispositivo.
#[derive(Clone, Debug, Eq, Hash, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DeviceAlbumSelection {
    pub album: String,
    pub artist: String,
}

/// Sustain300e: modo de selección de películas o series para sincronizar en un iPod.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceVideoSyncMode {
    #[default]
    All,
    Unwatched,
    Selected,
}

fn default_sync_music() -> bool {
    true
}

fn default_tv_shows_mode() -> DeviceVideoSyncMode {
    DeviceVideoSyncMode::Unwatched
}

/// Sustain300e: opciones detalladas por dispositivo para las pestañas del iPod estilo iTunes 11.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct DeviceSyncOptions {
    #[serde(default = "default_sync_music")]
    pub sync_music: bool,
    pub entire_music_library: bool,
    pub include_music_videos: bool,
    pub fill_free_space: bool,
    pub selected_genres: Vec<String>,
    pub podcasts_selected_only: bool,
    pub selected_podcast_ids: Vec<i64>,
    pub movies_mode: DeviceVideoSyncMode,
    pub selected_movie_ids: Vec<i64>,
    #[serde(default = "default_tv_shows_mode")]
    pub tv_shows_mode: DeviceVideoSyncMode,
    pub selected_tv_shows: Vec<String>,
    pub photos_selected_only: bool,
    pub selected_photo_folders: Vec<String>,
    // Sustain300e: contactos, calendarios y notas locales hacia iPod Classic (carpetas Contacts/Calendars/Notes).
    pub sync_contacts: bool,
    pub contacts_folder: Option<String>,
    pub sync_calendars: bool,
    pub calendars_folder: Option<String>,
    pub sync_notes: bool,
    pub notes_folder: Option<String>,
    // Sustain300e: al final del struct para serializar el arreglo de tablas después de los escalares en TOML.
    pub selected_albums: Vec<DeviceAlbumSelection>,
}

impl Default for DeviceSyncOptions {
    fn default() -> Self {
        Self {
            sync_music: true,
            entire_music_library: false,
            include_music_videos: false,
            fill_free_space: false,
            selected_genres: Vec::new(),
            podcasts_selected_only: false,
            selected_podcast_ids: Vec::new(),
            movies_mode: DeviceVideoSyncMode::All,
            selected_movie_ids: Vec::new(),
            tv_shows_mode: DeviceVideoSyncMode::Unwatched,
            selected_tv_shows: Vec::new(),
            photos_selected_only: false,
            selected_photo_folders: Vec::new(),
            sync_contacts: false,
            contacts_folder: None,
            sync_calendars: false,
            calendars_folder: None,
            sync_notes: false,
            notes_folder: None,
            selected_albums: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UiSettings {
    /// Sustain300e: ancho del minirreproductor (Wayland administra la posición).
    pub mini_player_width: Option<u32>,
    pub mini_player_height: Option<u32>,
    /// Sustain300e: modo de carátulas en Álbumes.
    pub albums_cover_flow: bool,
    /// Sustain300e: "Convertir canciones de mayor calidad a AAC de N kbps" por dispositivo (id → kbps), como iTunes.
    pub device_convert_kbps: std::collections::BTreeMap<String, u32>,
    /// Sustain300e: "Administrar música manualmente" por dispositivo (id → bool), como iTunes.
    pub device_manual_manage: std::collections::BTreeMap<String, bool>,
    /// Sustain300e: canciones (track_id) elegidas manualmente por dispositivo (id → lista ordenada sin duplicados).
    pub device_manual_tracks: std::collections::BTreeMap<String, Vec<i64>>,
    /// Sustain300e: "Sincronizar fotos desde" en iPod Classic (id → ruta de carpeta), como iTunes.
    pub device_photos_folder: std::collections::BTreeMap<String, String>,
    /// Sustain300e: "Sincronizar películas" en iPod Classic (id → bool).
    pub device_sync_movies: std::collections::BTreeMap<String, bool>,
    /// Sustain300e: "Sincronizar series (no vistas)" en iPod Classic (id → bool).
    pub device_sync_unwatched_tv_shows: std::collections::BTreeMap<String, bool>,
    /// Sustain300e: "Habilitar VoiceOver" en iPod shuffle (id → bool; por omisión activo).
    pub device_voiceover_enabled: std::collections::BTreeMap<String, bool>,
    /// Sustain300e: idioma de VoiceOver en iPod shuffle (id → código de idioma, p. ej. `"es_MX"`).
    pub device_voiceover_language: std::collections::BTreeMap<String, String>,
    /// Sustain300e: "Habilitar uso como disco" por dispositivo (id → bool).
    pub device_disk_use: std::collections::BTreeMap<String, bool>,
    /// Sustain300e: "Limitar volumen máximo" en iPod shuffle (id → porcentaje 10..=100; ausente = sin límite).
    pub device_volume_limit: std::collections::BTreeMap<String, u8>,
    /// Sustain300e: opciones de sincronización estilo iTunes 11 por dispositivo (Música, Podcasts, Películas, Fotos).
    pub device_sync_options: std::collections::BTreeMap<String, DeviceSyncOptions>,
    /// Sustain300e: altura del escenario, incluido su navegador horizontal.
    pub cover_flow_height: Option<u32>,
    pub search_text: String,
    /// What the sidebar currently has selected — i.e. which view the
    /// user is looking at. The sidebar is the sole navigation surface,
    /// so a single enum captures both *which page* (Music / Albums /
    /// Playlists) and *which playlist* in one value.
    pub sidebar_selection: UiSidebarSelection,
    /// How Music shows the library (#464; port of d22af8b9).
    pub music_view_as: ViewAs,
    /// How playlists show their tracks (#464; port of 849d4aeb).
    pub playlists_view_as: ViewAs,
    /// Whether the sidebar is slid out of view. The content beneath
    /// still occupies the full window width; the sidebar comes back
    /// from the floating bottom-left collapse toggle.
    pub sidebar_collapsed: bool,
    /// The user's manually-set sidebar width, in pixels. `None` means
    /// "no override has been saved" — the UI falls back to its
    /// default width. Always the last *expanded* width; collapsing
    /// the sidebar does not zero this out, so re-expanding restores
    /// the same width.
    pub sidebar_width: Option<u32>,
    /// Sustain300e: portado de upstream 4640094b (`ui.artist_list_width`).
    /// Ancho en píxeles que el usuario arrastró en la lista de artistas.
    pub artist_list_width: Option<u32>,
    // Sustain300e: estado del explorador de columnas de Música.
    pub column_browser_visible: bool,
    pub column_browser_height: Option<u32>,
    /// Sustain300e: panel Genius de canciones parecidas abierto.
    pub genius_sidebar_visible: bool,
    /// Legacy Library fold state. The GTK sidebar keeps Library always
    /// visible and writes this as `false`; retained so older settings files
    /// still parse without a migration layer.
    pub library_section_collapsed: bool,
    /// Whether the Playlists disclosure section (the playlist tree) is
    /// folded shut. Independent of [`Self::library_section_collapsed`].
    pub playlists_section_collapsed: bool,
    /// Whether the sidebar's Library → Duplicates row is shown. On by
    /// default.
    pub sidebar_show_duplicates: bool,
    /// Whether the sidebar's Library → Statistics row is shown. On by
    /// default.
    pub sidebar_show_statistics: bool,
    /// Whether the sidebar shows the track count of the Music row, the
    /// album count of the Albums row, and the track count of every
    /// playlist at its right. On by default.
    pub sidebar_show_counts: bool,
    /// Whether the status bar runs along the bottom of the window. When
    /// it is hidden, its summary and notifications float in an opaque
    /// pill instead. Shown by default.
    pub status_bar_visible: bool,
    /// Sustain300e: mostrar la entrada Historial en la barra lateral (oculta por defecto; de 173baa0d).
    pub sidebar_show_history: bool,
    /// Whether Now Playing shows the playing track's waveform in place
    /// of its progress bar, when the track has one. Off by default.
    pub now_playing_waveform: bool,
    /// Whether Sustain is drawn light or dark, or as the desktop asks.
    pub appearance: Appearance,
    /// How large the song lists draw their rows. Small, the dense table,
    /// by default.
    pub song_list_size: ListSize,
    /// How large the sidebar draws its rows. Medium by default.
    pub sidebar_size: ListSize,
    /// The main window's size when it is neither maximized nor full
    /// screen. `None` until a session has ended: the window opens at its
    /// default size.
    pub window_size: Option<UiWindowSize>,
    /// Whether the main window was maximized when the session ended.
    pub window_maximized: bool,
}

/// Whether Sustain is drawn with GTK's light or dark appearance. Both are
/// the toolkit's own; Sustain has no themes of its own.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Appearance {
    /// Light or dark as the desktop's style asks.
    #[default]
    FollowSystem,
    Light,
    Dark,
}

/// How a pane shows its set of tracks, the library or a playlist: the
/// main menu's and the status bar's View As (#464; Sustain300e: ofrece
/// nuestro Cover Flow propio como tercera opción).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ViewAs {
    /// A table of the tracks.
    #[default]
    List,
    /// A grid of their albums' covers.
    Albums,
    /// Sustain300e: nuestro Cover Flow propio.
    CoverFlow,
}

/// How large a list draws its rows: their text and, growing faster, the
/// room around it. Each list has its own default.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ListSize {
    Small,
    Medium,
    Large,
}

/// A window size in logical pixels; both sides are positive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UiWindowSize {
    pub width: u32,
    pub height: u32,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            mini_player_width: None,
            mini_player_height: None,
            albums_cover_flow: false,
            device_convert_kbps: std::collections::BTreeMap::new(),
            device_manual_manage: std::collections::BTreeMap::new(),
            device_manual_tracks: std::collections::BTreeMap::new(),
            device_photos_folder: std::collections::BTreeMap::new(),
            device_sync_movies: std::collections::BTreeMap::new(),
            device_sync_unwatched_tv_shows: std::collections::BTreeMap::new(),
            device_voiceover_enabled: std::collections::BTreeMap::new(),
            device_voiceover_language: std::collections::BTreeMap::new(),
            device_disk_use: std::collections::BTreeMap::new(),
            device_volume_limit: std::collections::BTreeMap::new(),
            device_sync_options: std::collections::BTreeMap::new(),
            cover_flow_height: None,
            search_text: String::new(),
            sidebar_selection: UiSidebarSelection::default(),
            music_view_as: ViewAs::default(),
            playlists_view_as: ViewAs::default(),
            sidebar_collapsed: false,
            sidebar_width: None,
            artist_list_width: None,
            column_browser_visible: false,
            column_browser_height: None,
            genius_sidebar_visible: false,
            library_section_collapsed: false,
            playlists_section_collapsed: false,
            sidebar_show_duplicates: true,
            sidebar_show_statistics: true,
            sidebar_show_counts: true,
            status_bar_visible: true,
            sidebar_show_history: false,
            now_playing_waveform: false,
            appearance: Appearance::default(),
            song_list_size: ListSize::Small,
            sidebar_size: ListSize::Medium,
            window_size: None,
            window_maximized: false,
        }
    }
}

/// The persisted sidebar entry the user had selected when the session
/// ended. Drives both which content-stack page is shown on next launch
/// and which row the sidebar paints as active.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum UiSidebarSelection {
    /// Library → Music. Default for a fresh install and the natural
    /// landing surface: the whole library, shown as
    /// [`UiSettings::music_view_as`] says.
    #[default]
    Music,
    /// Library → Albums. Full-width album-cover grid.
    Albums,
    /// Library → Statistics. Whole-library diagnostic charts.
    Statistics,
    /// Playlists → a specific playlist, smart playlist, or folder row.
    Playlist(PlaylistItem),
}

/// The `[min, max]` BPM window the tempo estimator octave-normalizes its
/// raw estimate into: a detected tempo below `min` is doubled, and one above
/// `max` is halved, while doing so keeps the result inside the window. Stored
/// as whole BPM — the user never needs sub-BPM bounds — and exposed in the
/// Analysis preferences tab.
///
/// The constructor repairs invalid input rather than rejecting it, so a
/// hand-edited config or a stale UI state can never hand the analyzer a
/// degenerate window: both bounds are clamped into
/// `[ABSOLUTE_MIN, ABSOLUTE_MAX]` and `max` is forced strictly above `min`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BpmRange {
    min: u16,
    max: u16,
}

impl BpmRange {
    /// Lowest tempo bound the window may take. Below this, octave folding
    /// stops being meaningful for the music Sustain targets.
    pub const ABSOLUTE_MIN: u16 = 30;
    /// Highest tempo bound the window may take.
    pub const ABSOLUTE_MAX: u16 = 300;

    /// Construct a range, clamping both bounds into
    /// `[ABSOLUTE_MIN, ABSOLUTE_MAX]` and guaranteeing `min < max`. Invalid
    /// input (out of range, inverted, or collapsed to a point) is repaired,
    /// never rejected.
    pub fn new(min: u16, max: u16) -> Self {
        let min = min.clamp(Self::ABSOLUTE_MIN, Self::ABSOLUTE_MAX - 1);
        let max = max.clamp(min + 1, Self::ABSOLUTE_MAX);
        Self { min, max }
    }

    /// Lower bound, in whole BPM.
    pub fn min(self) -> u16 {
        self.min
    }

    /// Upper bound, in whole BPM.
    pub fn max(self) -> u16 {
        self.max
    }
}

impl Default for BpmRange {
    /// Sustain's shipped preset: 76–155 BPM. Wide enough to keep
    /// double-time house and half-time hip-hop near their notated tempo,
    /// narrow enough that the octave fold has a single obvious target for
    /// most material.
    fn default() -> Self {
        Self { min: 76, max: 155 }
    }
}

/// The persisted "Analysis" settings section: the background-capability
/// toggles plus the BPM-detection range.
///
/// Each capability flag (`bpm`, `key`, `audio`) enables a paced background
/// worker that fills the matching value on tracks that are missing it. Flags
/// never gate manual right-click runs — those are always available and
/// intentionally overwrite existing values.
///
/// The `audio` flag covers the single heavy decode pass: the perceptual
/// acoustic features (loudness, onset density, timbre) Smart Shuffle
/// consumes, the color waveforms (skipped on very long tracks), **and**
/// BPM + key — the analyzer derives all three from the one in-memory
/// decode, so enabling `audio` implies enabling `bpm` and `key`. See
/// [`AnalysisSettings::normalized`].
///
/// `bpm_range` is a DSP tunable rather than a capability gate: it is the
/// window BPM detection octave-normalizes into, and it applies to every
/// analysis run — background sweeps and manual one-off runs alike.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AnalysisSettings {
    pub bpm: bool,
    pub key: bool,
    pub audio: bool,
    pub bpm_range: BpmRange,
}

impl AnalysisSettings {
    /// Enforce the invariant that the heavy `audio` pass also yields BPM
    /// and key. The analyzer decodes one centered window per track and
    /// reads BPM, key, and the acoustic features off it, so asking for
    /// `audio` without `bpm`/`key` is a contradiction — there is no
    /// cheaper path that produces acoustics but skips the tempo/key it
    /// already has the samples for. Normalising at every ingestion point
    /// (settings load, the `UpdateSettings` command) means a hand-edited
    /// config or a stale UI state can never reach the scheduler with
    /// `audio: true, bpm: false`. The BPM range is orthogonal to the
    /// toggles and is preserved unchanged.
    pub fn normalized(self) -> Self {
        if self.audio {
            Self {
                bpm: true,
                key: true,
                audio: true,
                bpm_range: self.bpm_range,
            }
        } else {
            self
        }
    }
}

/// Background-capability toggles for network-bound retrieval. Same
/// missing-only, paced-background semantics as [`AnalysisSettings`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct OnlineSettings {
    pub artwork: bool,
    pub tags: bool,
    pub lyrics: bool,
}

/// How much of the machine's resources background jobs (audio analysis
/// today; potentially other long-running workers later) are allowed to
/// take. The setting controls both the number of worker threads spawned
/// for these jobs and their CPU/IO scheduling priority — the
/// `Innocuous` end is intentionally polite (one thread, deeply niced)
/// so that day-job playback and UI work always win, while `Aggressive`
/// is closer to "drain the queue as fast as possible". The middle
/// `Balanced` stop is the maintainer's default: enough parallelism to
/// chew through a large library overnight while still leaving the
/// machine usable.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BackgroundResourceUsage {
    /// One worker, lowest priority. Suitable when the machine is also
    /// the daily driver and the user prefers absolute zero impact on
    /// foreground work.
    Innocuous,
    /// Default. Roughly half the available cores, mid-low priority.
    #[default]
    Balanced,
    /// All available cores, near-default priority. Suitable for
    /// dedicated transcoding/analysis sessions.
    Aggressive,
}

impl BackgroundResourceUsage {
    /// Number of worker threads to spawn given the machine's available
    /// parallelism. Always at least one (a zero-worker scheduler would
    /// be silently broken). Every preset other than `Innocuous`
    /// **reserves two cores for the foreground** — playback, UI, and
    /// the rest of the desktop session — so even `Aggressive` does
    /// not saturate the machine. The reserved headroom matters more
    /// than the absolute throughput; a 32-core box running 32 workers
    /// at +0 nice would still stutter the audio pipeline.
    pub fn worker_count(self, cores: usize) -> usize {
        let cores = cores.max(1);
        // Headroom (in cores) reserved for foreground work. Anything
        // less than this clamps the preset to a single worker — the
        // user's day-job CPU time wins over background analysis on
        // small machines.
        const HEADROOM: usize = 2;
        match self {
            Self::Innocuous => 1,
            // Half the box, minus headroom; clamped to ≥ 1 so a
            // 4- or 6-core machine still gets one worker.
            Self::Balanced => (cores / 2).saturating_sub(HEADROOM).max(1),
            // Whole box minus headroom; clamped to ≥ 1.
            Self::Aggressive => cores.saturating_sub(HEADROOM).max(1),
        }
    }
}

/// Settings that govern how background jobs (audio analysis,
/// long-running scans) share the machine with the foreground app.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BackgroundJobsSettings {
    pub resource_usage: BackgroundResourceUsage,
}

/// Audio encoding profile used when ripping an audio CD into the library.
///
/// A closed enum so an invalid format/bitrate combination can never be
/// represented: there is no "MP3 at an arbitrary bitrate" state to leak
/// into the encoder. FLAC is the lossless default; the two MP3 profiles
/// are constant-bitrate-targeted at exactly 256 or 320 kbps.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CdEncodingProfile {
    #[default]
    Flac,
    Mp3Cbr256,
    Mp3Cbr320,
}

impl CdEncodingProfile {
    pub const ALL: [Self; 3] = [Self::Flac, Self::Mp3Cbr256, Self::Mp3Cbr320];

    /// Library file extension for files produced under this profile.
    /// Not localized — it is a filesystem fact, safe to keep in the
    /// durable domain.
    pub const fn file_extension(self) -> &'static str {
        match self {
            Self::Flac => "flac",
            Self::Mp3Cbr256 | Self::Mp3Cbr320 => "mp3",
        }
    }

    /// The targeted constant bitrate in kbps for the MP3 profiles, or
    /// `None` for the lossless FLAC profile.
    pub const fn mp3_bitrate_kbps(self) -> Option<u32> {
        match self {
            Self::Flac => None,
            Self::Mp3Cbr256 => Some(256),
            Self::Mp3Cbr320 => Some(320),
        }
    }
}

/// How thoroughly Sustain reads an audio CD when ripping — a single
/// speed/accuracy dial that bundles the `cdparanoiasrc` knobs that go
/// together: error-correction depth and a read-speed cap. Higher accuracy
/// re-reads and verifies more (and, at the top, slows the drive), which is
/// what protects damaged discs at the cost of speed.
///
/// A closed enum so the encoder is never handed an arbitrary flag/speed
/// combination; each variant resolves to a trusted `paranoia-mode` nick and
/// a `read-speed`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CdReadMode {
    /// Raw read at full drive speed with no jitter correction — fastest,
    /// best for clean discs.
    Fast,
    /// `cdparanoia`'s real jitter correction — fragment reconstruction plus
    /// dynamic overlap reads — at full drive speed, without the heavy
    /// scratch/repair re-reads. The sensible everyday default.
    #[default]
    Balanced,
    /// Maximum overlap / scratch / repair correction with the drive capped
    /// to 1× — slowest, for scratched or archival discs.
    Paranoid,
}

impl CdReadMode {
    pub const ALL: [Self; 3] = [Self::Fast, Self::Balanced, Self::Paranoid];

    /// The `cdparanoiasrc` `paranoia-mode` flag nick for this mode. A
    /// trusted constant applied via `set_property_from_str` — never user
    /// input.
    pub const fn paranoia_mode_nick(self) -> &'static str {
        match self {
            Self::Fast => "disable",
            Self::Balanced => "fragment+overlap",
            Self::Paranoid => "full",
        }
    }

    /// The `cdparanoiasrc` `read-speed` to request: `-1` leaves the drive at
    /// full speed; `Paranoid` caps it to 1× to minimise read errors on
    /// damaged media.
    pub const fn read_speed(self) -> i32 {
        match self {
            Self::Fast | Self::Balanced => -1,
            Self::Paranoid => 1,
        }
    }
}

/// Settings that govern how Sustain encodes newly created audio files and
/// reads audio CDs. It lives in its own section so later encode-time choices
/// have a natural home.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct EncodingSettings {
    pub cd_profile: CdEncodingProfile,
    pub cd_read_mode: CdReadMode,
}

// Sustain300e: opciones públicas; los secretos viven exclusivamente en lastfm.json.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct LastfmSettings {
    pub enabled: bool,
    pub now_playing: bool,
    pub skip_muted: bool,
}

impl Default for LastfmSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            now_playing: true,
            skip_muted: true,
        }
    }
}

// Sustain300e: opciones públicas de Koito; la URL y el token viven en koito.json (permisos 0600).
// Desactivado por omisión; koito_desde (unix) evita enviar historial antiguo por accidente al activar.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct KoitoSettings {
    pub enabled: bool,
    pub koito_desde: Option<i64>,
}

// Sustain300e: escrituras voluntarias, desactivadas para instalaciones nuevas.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SafetySettings {
    pub write_file_tags: bool,
    pub allow_ipod_writes: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UserSettings {
    pub safety: SafetySettings,
    pub lastfm: LastfmSettings,
    pub koito: KoitoSettings,
    // Sustain300e: indirecto para no agrandar los comandos UpdateSettings.
    pub sharing: Box<SharingSettings>,
    /// Sustain300e: carpeta de episodios; None usa el directorio XDG de datos.
    pub podcast_defaults: crate::PodcastDefaults,
    /// Sustain300e: carpeta vigilada de canciones nuevas.
    pub incoming_directory: Option<PathBuf>,
    pub podcast_download_directory: Option<PathBuf>,
    pub equalizer: crate::equalizer::EqualizerSettings,
    pub library: LibrarySettings,
    pub playback: PlaybackSettings,
    pub ui: UiSettings,
    pub analysis: AnalysisSettings,
    pub online: OnlineSettings,
    pub background_jobs: BackgroundJobsSettings,
    pub encoding: EncodingSettings,
    /// Sustain300e: preferencias de iTunes DJ (origen, historial reciente, próximas y peso por estrellas).
    pub itunes_dj: ItunesDjSettings,
}

impl UserSettings {
    pub fn with_library_path(library_path: Option<PathBuf>) -> Self {
        Self {
            library: LibrarySettings {
                path: library_path,
                management_mode: LibraryManagementMode::ReferenceFilesInPlace,
                honor_sort_tags: true,
                excluded_folders: LibrarySettings::default_excluded_folders(),
            },
            sharing: Box::default(),
            lastfm: LastfmSettings::default(),
            koito: KoitoSettings::default(),
            safety: SafetySettings::default(),
            podcast_defaults: Default::default(),
            incoming_directory: None,
            podcast_download_directory: None,
            equalizer: Default::default(),
            playback: PlaybackSettings::default(),
            ui: UiSettings::default(),
            analysis: AnalysisSettings::default(),
            online: OnlineSettings::default(),
            background_jobs: BackgroundJobsSettings::default(),
            encoding: EncodingSettings::default(),
            itunes_dj: ItunesDjSettings::default(),
        }
    }

    pub fn library_path(&self) -> Option<&Path> {
        self.library.path.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{
        AnalysisSettings, BackgroundJobsSettings, BackgroundResourceUsage, BpmRange,
        CdEncodingProfile, CdReadMode, EncodingSettings, LibraryManagementMode, OnlineSettings,
        UserSettings,
    };

    #[test]
    fn library_path_is_unset_by_default() {
        assert_eq!(UserSettings::default().library.path, None);
        assert_eq!(
            UserSettings::default().library.management_mode,
            LibraryManagementMode::ReferenceFilesInPlace
        );
    }

    #[test]
    fn settings_can_hold_a_library_path() {
        let settings = UserSettings::with_library_path(Some(PathBuf::from("/music")));

        assert_eq!(settings.library.path, Some(PathBuf::from("/music")));
        assert_eq!(
            settings.library.management_mode,
            LibraryManagementMode::ReferenceFilesInPlace
        );
    }

    #[test]
    fn background_capability_toggles_are_off_by_default() {
        let settings = UserSettings::default();

        assert_eq!(settings.analysis, AnalysisSettings::default());
        assert_eq!(settings.online, OnlineSettings::default());
        assert!(!settings.analysis.bpm);
        assert!(!settings.analysis.key);
        assert!(!settings.analysis.audio);
        assert!(!settings.online.artwork);
        assert!(!settings.online.tags);
        assert!(!settings.online.lyrics);
    }

    #[test]
    fn audio_normalization_forces_bpm_and_key_on() {
        // `audio` on implies `bpm` and `key` on — they come off the same
        // decode, so the scheduler must never see audio-without-the-rest.
        // The BPM range is orthogonal and must survive untouched.
        let custom_range = BpmRange::new(60, 180);
        assert_eq!(
            AnalysisSettings {
                bpm: false,
                key: false,
                audio: true,
                bpm_range: custom_range,
            }
            .normalized(),
            AnalysisSettings {
                bpm: true,
                key: true,
                audio: true,
                bpm_range: custom_range,
            }
        );
        // With `audio` off the other flags are left exactly as they are.
        let bpm_only = AnalysisSettings {
            bpm: true,
            key: false,
            audio: false,
            bpm_range: custom_range,
        };
        assert_eq!(bpm_only.normalized(), bpm_only);
        assert_eq!(
            AnalysisSettings::default().normalized(),
            AnalysisSettings::default()
        );
    }

    #[test]
    fn default_bpm_range_is_the_shipped_preset() {
        assert_eq!(BpmRange::default().min(), 76);
        assert_eq!(BpmRange::default().max(), 155);
    }

    #[test]
    fn bpm_range_clamps_into_absolute_bounds_and_orders_min_below_max() {
        // Both bounds out of range clamp inward.
        let clamped = BpmRange::new(0, 9_999);
        assert_eq!(clamped.min(), BpmRange::ABSOLUTE_MIN);
        assert_eq!(clamped.max(), BpmRange::ABSOLUTE_MAX);

        // Inverted input is repaired: `max` is lifted strictly above `min`.
        let inverted = BpmRange::new(150, 90);
        assert!(inverted.min() < inverted.max());
        assert_eq!(inverted.min(), 150);
        assert_eq!(inverted.max(), 151);

        // A collapsed point becomes a one-BPM-wide window rather than a
        // degenerate one the octave fold would treat as a no-op.
        let point = BpmRange::new(120, 120);
        assert_eq!(point.min(), 120);
        assert_eq!(point.max(), 121);

        // An in-range, well-ordered window is preserved verbatim.
        let ok = BpmRange::new(76, 155);
        assert_eq!((ok.min(), ok.max()), (76, 155));
    }

    #[test]
    fn encoding_defaults_to_flac() {
        let settings = UserSettings::default();

        assert_eq!(settings.encoding, EncodingSettings::default());
        assert_eq!(settings.encoding.cd_profile, CdEncodingProfile::Flac);
        assert_eq!(CdEncodingProfile::default(), CdEncodingProfile::Flac);
    }

    #[test]
    fn cd_read_mode_defaults_to_balanced_and_bundles_paranoia_with_speed() {
        assert_eq!(CdReadMode::default(), CdReadMode::Balanced);
        assert_eq!(
            UserSettings::default().encoding.cd_read_mode,
            CdReadMode::Balanced
        );

        // Fast: raw read, full drive speed.
        assert_eq!(CdReadMode::Fast.paranoia_mode_nick(), "disable");
        assert_eq!(CdReadMode::Fast.read_speed(), -1);
        // Balanced: fragment + overlap jitter correction, full drive speed.
        assert_eq!(
            CdReadMode::Balanced.paranoia_mode_nick(),
            "fragment+overlap"
        );
        assert_eq!(CdReadMode::Balanced.read_speed(), -1);
        // Paranoid: maximum correction, drive capped to 1×.
        assert_eq!(CdReadMode::Paranoid.paranoia_mode_nick(), "full");
        assert_eq!(CdReadMode::Paranoid.read_speed(), 1);
    }

    #[test]
    fn cd_encoding_profile_reports_extension_and_bitrate() {
        assert_eq!(CdEncodingProfile::Flac.file_extension(), "flac");
        assert_eq!(CdEncodingProfile::Flac.mp3_bitrate_kbps(), None);
        assert_eq!(CdEncodingProfile::Mp3Cbr256.file_extension(), "mp3");
        assert_eq!(CdEncodingProfile::Mp3Cbr256.mp3_bitrate_kbps(), Some(256));
        assert_eq!(CdEncodingProfile::Mp3Cbr320.file_extension(), "mp3");
        assert_eq!(CdEncodingProfile::Mp3Cbr320.mp3_bitrate_kbps(), Some(320));
    }

    #[test]
    fn background_jobs_default_to_balanced() {
        let settings = UserSettings::default();

        assert_eq!(settings.background_jobs, BackgroundJobsSettings::default());
        assert_eq!(
            settings.background_jobs.resource_usage,
            BackgroundResourceUsage::Balanced
        );
    }

    #[test]
    fn background_resource_usage_worker_count_matches_preset() {
        // 32 cores (Ryzen AI Max+ 395 with SMT): Balanced is half the
        // box minus 2 headroom cores = 14; Aggressive is the box
        // minus 2 headroom cores = 30. Even Aggressive leaves room
        // for playback + UI.
        assert_eq!(BackgroundResourceUsage::Innocuous.worker_count(32), 1);
        assert_eq!(BackgroundResourceUsage::Balanced.worker_count(32), 14);
        assert_eq!(BackgroundResourceUsage::Aggressive.worker_count(32), 30);

        // 24 cores (Ryzen 7900 with SMT): same formula.
        assert_eq!(BackgroundResourceUsage::Balanced.worker_count(24), 10);
        assert_eq!(BackgroundResourceUsage::Aggressive.worker_count(24), 22);

        // 16 cores: half = 8, minus 2 = 6.
        assert_eq!(BackgroundResourceUsage::Balanced.worker_count(16), 6);
        assert_eq!(BackgroundResourceUsage::Aggressive.worker_count(16), 14);

        // 12 cores: half = 6, minus 2 = 4. Aggressive = 10.
        assert_eq!(BackgroundResourceUsage::Innocuous.worker_count(12), 1);
        assert_eq!(BackgroundResourceUsage::Balanced.worker_count(12), 4);
        assert_eq!(BackgroundResourceUsage::Aggressive.worker_count(12), 10);

        // 8 cores: half = 4, minus 2 = 2. Aggressive = 6.
        assert_eq!(BackgroundResourceUsage::Balanced.worker_count(8), 2);
        assert_eq!(BackgroundResourceUsage::Aggressive.worker_count(8), 6);

        // 4 cores: half = 2, minus 2 = 0, clamped to 1. Aggressive
        // = 4 - 2 = 2 (still leaves the headroom).
        assert_eq!(BackgroundResourceUsage::Balanced.worker_count(4), 1);
        assert_eq!(BackgroundResourceUsage::Aggressive.worker_count(4), 2);

        // 3 cores: every non-Innocuous preset clamps to 1 — Balanced's
        // (3/2)=1 minus 2 saturates to 0, Aggressive's 3-2=1.
        assert_eq!(BackgroundResourceUsage::Balanced.worker_count(3), 1);
        assert_eq!(BackgroundResourceUsage::Aggressive.worker_count(3), 1);

        // 1 core: every preset collapses to 1.
        assert_eq!(BackgroundResourceUsage::Innocuous.worker_count(1), 1);
        assert_eq!(BackgroundResourceUsage::Balanced.worker_count(1), 1);
        assert_eq!(BackgroundResourceUsage::Aggressive.worker_count(1), 1);

        // 0 cores (defensive — `available_parallelism` is documented to
        // never return zero, but the helper still has to round up to a
        // usable worker).
        assert_eq!(BackgroundResourceUsage::Innocuous.worker_count(0), 1);
        assert_eq!(BackgroundResourceUsage::Balanced.worker_count(0), 1);
        assert_eq!(BackgroundResourceUsage::Aggressive.worker_count(0), 1);
    }
}

// Sustain300e: preferencias DAAP; la contraseña vive exclusivamente en libsecret.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SharingSettings {
    pub enabled: bool,
    pub name: String,
    pub selected_only: bool,
    pub playlists: Vec<i64>,
    pub password_required: bool,
}
impl Default for SharingSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            name: "Music Library".into(),
            selected_only: false,
            playlists: Vec::new(),
            password_required: false,
        }
    }
}

// Sustain300e: ajustes de iTunes DJ (Party Shuffle) estilo iTunes 8-10.
pub const ITUNES_DJ_UPCOMING_CHOICES: [u8; 3] = [10, 15, 25];
pub const ITUNES_DJ_RECENT_CHOICES: [u8; 4] = [0, 5, 10, 15];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ItunesDjSource {
    #[default]
    Library,
    Playlist(crate::PlaylistId),
    SmartPlaylist(crate::SmartPlaylistId),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ItunesDjSettings {
    pub source: ItunesDjSource,
    pub recent_count: u8,
    pub upcoming_count: u8,
    pub prefer_higher_rated: bool,
}

impl Default for ItunesDjSettings {
    fn default() -> Self {
        Self {
            source: ItunesDjSource::Library,
            recent_count: 5,
            upcoming_count: 15,
            prefer_higher_rated: false,
        }
    }
}

impl ItunesDjSettings {
    pub fn normalized(self) -> Self {
        let recent_count = if ITUNES_DJ_RECENT_CHOICES.contains(&self.recent_count) {
            self.recent_count
        } else {
            5
        };
        let upcoming_count = if ITUNES_DJ_UPCOMING_CHOICES.contains(&self.upcoming_count) {
            self.upcoming_count
        } else {
            15
        };
        Self {
            source: self.source,
            recent_count,
            upcoming_count,
            prefer_higher_rated: self.prefer_higher_rated,
        }
    }
}
