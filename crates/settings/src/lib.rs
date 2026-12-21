// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

#![forbid(unsafe_code)]

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

pub use sustain_domain::{
    AnalysisSettings, Appearance, BackgroundJobsSettings, BackgroundResourceUsage, BpmRange,
    CdEncodingProfile, CdReadMode, DEFAULT_PLAYBACK_VOLUME_PERCENT, EncodingSettings,
    ITUNES_DJ_RECENT_CHOICES, ITUNES_DJ_UPCOMING_CHOICES, ItunesDjSettings, ItunesDjSource,
    LibraryManagementMode, LibrarySettings, ListSize, OnlineSettings, PlaybackSettings,
    PlaylistFolderId, PlaylistId, PlaylistItem, ShuffleMode, SmartPlaylistId, SmartShuffleEntropy,
    UiSettings, UiSidebarSelection, UiWindowSize, UserSettings, ViewAs, VolumePercent,
};

pub type SettingsResult<T> = Result<T, SettingsError>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SettingsError {
    ConfigDirectoryUnavailable,
    LoadFailed,
    SaveFailed,
    StoreUnavailable,
}

pub trait SettingsStore {
    fn load_settings(&self) -> SettingsResult<UserSettings>;
    fn save_settings(&self, settings: UserSettings) -> SettingsResult<()>;
}

#[derive(Debug)]
pub struct InMemorySettingsStore {
    settings: Mutex<UserSettings>,
}

impl InMemorySettingsStore {
    pub fn new(settings: UserSettings) -> Self {
        Self {
            settings: Mutex::new(settings),
        }
    }

    fn settings_guard(&self) -> SettingsResult<MutexGuard<'_, UserSettings>> {
        self.settings
            .lock()
            .map_err(|_| SettingsError::StoreUnavailable)
    }
}

impl Default for InMemorySettingsStore {
    fn default() -> Self {
        Self::new(UserSettings::default())
    }
}

impl SettingsStore for InMemorySettingsStore {
    fn load_settings(&self) -> SettingsResult<UserSettings> {
        Ok(self.settings_guard()?.clone())
    }

    fn save_settings(&self, settings: UserSettings) -> SettingsResult<()> {
        *self.settings_guard()? = settings;
        Ok(())
    }
}

#[derive(Debug)]
pub struct TomlSettingsStore {
    path: PathBuf,
}

/// Resolve the default XDG settings-file path Sustain reads from when no
/// explicit override is supplied: `<config_dir>/sustain/settings.toml`.
/// Returns `None` when the platform config directory cannot be derived
/// (no `XDG_CONFIG_HOME` and no `HOME`), mirroring
/// `sustain_library_store::default_database_path`. Exposed so the
/// application composition root can resolve, log, and override every
/// on-disk location in one place.
pub fn default_settings_path() -> Option<PathBuf> {
    Some(sustain_domain::identity::config_dir()?.join("settings.toml"))
}

impl TomlSettingsStore {
    pub fn open_default() -> SettingsResult<Self> {
        Ok(Self::new(
            default_settings_path().ok_or(SettingsError::ConfigDirectoryUnavailable)?,
        ))
    }

    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The document at [`Self::path`], or an empty one when there is no
    /// file. A file that does not parse fails: settings are only saved
    /// after they loaded, so another writer changed it since, and a save
    /// would erase that change.
    fn document_on_disk(&self) -> SettingsResult<SettingsDocument> {
        match fs::read_to_string(&self.path) {
            Ok(document) => toml::from_str(&document).map_err(|_| SettingsError::SaveFailed),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Ok(SettingsDocument::default())
            }
            Err(_) => Err(SettingsError::SaveFailed),
        }
    }
}

impl SettingsStore for TomlSettingsStore {
    fn load_settings(&self) -> SettingsResult<UserSettings> {
        if !self.path.exists() {
            return Ok(UserSettings::default());
        }

        let document = fs::read_to_string(&self.path).map_err(|_| SettingsError::LoadFailed)?;
        toml::from_str::<SettingsDocument>(&document)
            .map(SettingsDocument::into_settings)
            .map_err(|_| SettingsError::LoadFailed)
    }

    fn save_settings(&self, settings: UserSettings) -> SettingsResult<()> {
        let document = SettingsDocument::from_settings(settings, self.document_on_disk()?);
        let serialized =
            toml::to_string_pretty(&document).map_err(|_| SettingsError::SaveFailed)?;
        atomic_replace(&self.path, |file| file.write_all(serialized.as_bytes()))
            .map_err(|_| SettingsError::SaveFailed)
    }
}

/// Atomically replace the file at `path` with the bytes produced by
/// `write_body`, so a crash, disk-full condition, or I/O error can never
/// truncate or corrupt the previous file. `settings.toml` carries the
/// library path and every preference, and a partial write would turn the
/// next launch's load into a hard failure rather than a recoverable prior
/// version.
///
/// The bytes land in an exclusive sibling temp file that is flushed and
/// `sync_all`'d, renamed over the destination (the atomic publish step),
/// and finally made durable by an fsync of the containing directory. A
/// failure before rename removes the owned temp file and leaves the prior
/// file untouched. Once rename succeeds, the new bytes are visible; a
/// subsequent directory-sync failure means publication durability is
/// uncertain and cannot be rolled back safely.
fn atomic_replace(
    path: &Path,
    write_body: impl FnOnce(&mut File) -> io::Result<()>,
) -> Result<(), AtomicReplaceError> {
    let parent = path.parent().ok_or_else(|| {
        AtomicReplaceError::BeforePublication(io::Error::new(
            io::ErrorKind::InvalidInput,
            "settings path has no parent directory",
        ))
    })?;
    fs::create_dir_all(parent).map_err(AtomicReplaceError::BeforePublication)?;

    let (temp_path, mut file) = create_temporary_sibling_file(|| temporary_sibling_path(path))?;
    let write_result = (|| -> io::Result<()> {
        // The replacement keeps the mode of the file it replaces: a user who
        // made their settings private keeps them private.
        match fs::metadata(path) {
            Ok(existing) => file.set_permissions(existing.permissions())?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        write_body(&mut file)?;
        file.flush()?;
        file.sync_all()
    })();
    if let Err(error) = write_result {
        let _ = fs::remove_file(&temp_path);
        return Err(AtomicReplaceError::BeforePublication(error));
    }

    if let Err(error) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(AtomicReplaceError::BeforePublication(error));
    }

    // fsync the directory so the rename itself is durable: without it a
    // crash right after `rename` could lose the directory entry update and
    // leave neither the old nor the new inode reachable.
    File::open(parent)
        .and_then(|directory| directory.sync_all())
        .map_err(AtomicReplaceError::PublicationDurabilityUncertain)
}

#[derive(Debug)]
enum AtomicReplaceError {
    /// The prior pathname is still intact. Any staging pathname created by
    /// this process has been removed best-effort.
    BeforePublication(io::Error),
    /// Rename published the replacement, but syncing the containing
    /// directory failed. The visible bytes are new while crash durability
    /// is unknown; attempting rollback would only add another unsafe
    /// namespace mutation.
    PublicationDurabilityUncertain(io::Error),
}

impl std::fmt::Display for AtomicReplaceError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BeforePublication(error) => write!(formatter, "before publication: {error}"),
            Self::PublicationDurabilityUncertain(error) => {
                write!(formatter, "publication durability uncertain: {error}")
            }
        }
    }
}

impl std::error::Error for AtomicReplaceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::BeforePublication(error) | Self::PublicationDurabilityUncertain(error) => {
                Some(error)
            }
        }
    }
}

/// Create an exclusive sibling temp file, retrying name collisions without
/// deleting entries this process does not own.
fn create_temporary_sibling_file(
    mut next_path: impl FnMut() -> PathBuf,
) -> Result<(PathBuf, File), AtomicReplaceError> {
    const MAX_ATTEMPTS: usize = 100;

    for _ in 0..MAX_ATTEMPTS {
        let temp_path = next_path();
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
        {
            Ok(file) => return Ok((temp_path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(AtomicReplaceError::BeforePublication(error)),
        }
    }

    Err(AtomicReplaceError::BeforePublication(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not allocate an exclusive settings staging file",
    )))
}

/// A hidden, process-unique sibling of `path` to stage an atomic write in.
/// The pid, a monotonic-ish nanosecond stamp, and a process-local counter
/// together make collisions unlikely. `create_new` in
/// [`create_temporary_sibling_file`] is the hard guard, and collisions are
/// retried without deleting the pre-existing entry.
fn temporary_sibling_path(path: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "settings".to_owned());
    let temp_name = format!(".{file_name}.{}.{nanos}.{sequence}.tmp", std::process::id());
    match path.parent() {
        Some(parent) => parent.join(temp_name),
        None => PathBuf::from(temp_name),
    }
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct SettingsDocument {
    #[serde(default)]
    safety: sustain_domain::SafetySettings,
    #[serde(default)]
    lastfm: sustain_domain::LastfmSettings,
    #[serde(default)]
    koito: sustain_domain::KoitoSettings,
    #[serde(default)]
    sharing: sustain_domain::SharingSettings,
    #[serde(default)]
    podcast_defaults: sustain_domain::PodcastDefaults,
    #[serde(default)]
    incoming_directory: Option<PathBuf>,
    #[serde(default)]
    podcast_download_directory: Option<PathBuf>,
    #[serde(default)]
    equalizer: sustain_domain::equalizer::EqualizerSettings,
    /// Sections and top-level keys this build does not know, kept as they are (#360).
    #[serde(flatten)]
    unknown: toml::Table,
    #[serde(default)]
    library: LibrarySettingsDocument,
    #[serde(default)]
    playback: PlaybackSettingsDocument,
    #[serde(default)]
    ui: UiSettingsDocument,
    #[serde(default)]
    analysis: AnalysisSettingsDocument,
    #[serde(default)]
    online: OnlineSettingsDocument,
    #[serde(default)]
    background_jobs: BackgroundJobsSettingsDocument,
    #[serde(default)]
    encoding: EncodingSettingsDocument,
    /// Sustain300e: preferencias de iTunes DJ.
    #[serde(default)]
    itunes_dj: ItunesDjSettingsDocument,
}

#[derive(Debug, Deserialize, Serialize)]
struct LibrarySettingsDocument {
    #[serde(default = "LibrarySettings::default_excluded_folders")]
    excluded_folders: Vec<PathBuf>,
    /// Keys this build does not know, kept as they are (#360).
    #[serde(flatten)]
    unknown: toml::Table,
    path: Option<PathBuf>,
    #[serde(default)]
    management_mode: LibraryManagementModeDocument,
    #[serde(default = "default_honor_sort_tags")]
    honor_sort_tags: bool,
}

impl Default for LibrarySettingsDocument {
    fn default() -> Self {
        Self {
            unknown: toml::Table::new(),
            path: None,
            management_mode: LibraryManagementModeDocument::default(),
            honor_sort_tags: default_honor_sort_tags(),
            excluded_folders: LibrarySettings::default_excluded_folders(),
        }
    }
}

fn default_honor_sort_tags() -> bool {
    true
}

#[derive(Debug, Deserialize, Serialize)]
struct PlaybackSettingsDocument {
    #[serde(default)]
    sound_check: bool,
    #[serde(default)]
    crossfade: bool,
    #[serde(default = "default_crossfade_seconds")]
    crossfade_seconds: u8,
    /// Keys this build does not know, kept as they are (#360).
    #[serde(flatten)]
    unknown: toml::Table,
    /// Percent (0..=100). Defaults to [`DEFAULT_PLAYBACK_VOLUME_PERCENT`]
    /// when absent from disk, and is clamped on read so a hand-edited TOML
    /// with an out-of-range value can never crash the app at startup.
    #[serde(default = "default_volume_percent")]
    volume_percent: u8,
    #[serde(default)]
    shuffle_mode: ShuffleModeDocument,
    #[serde(default)]
    smart_shuffle_entropy: SmartShuffleEntropyDocument,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ShuffleModeDocument {
    #[default]
    Off,
    Pure,
    Smart,
}

impl ShuffleModeDocument {
    fn from_domain(mode: ShuffleMode) -> Self {
        match mode {
            ShuffleMode::Off => Self::Off,
            ShuffleMode::Pure => Self::Pure,
            ShuffleMode::Smart => Self::Smart,
        }
    }

    fn into_domain(self) -> ShuffleMode {
        match self {
            Self::Off => ShuffleMode::Off,
            Self::Pure => ShuffleMode::Pure,
            Self::Smart => ShuffleMode::Smart,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum SmartShuffleEntropyDocument {
    Focused,
    #[default]
    Balanced,
    Adventurous,
}

impl SmartShuffleEntropyDocument {
    fn from_domain(value: SmartShuffleEntropy) -> Self {
        match value {
            SmartShuffleEntropy::Focused => Self::Focused,
            SmartShuffleEntropy::Balanced => Self::Balanced,
            SmartShuffleEntropy::Adventurous => Self::Adventurous,
        }
    }

    fn into_domain(self) -> SmartShuffleEntropy {
        match self {
            Self::Focused => SmartShuffleEntropy::Focused,
            Self::Balanced => SmartShuffleEntropy::Balanced,
            Self::Adventurous => SmartShuffleEntropy::Adventurous,
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
struct UiSettingsDocument {
    #[serde(default)]
    albums_cover_flow: bool,
    #[serde(default)]
    device_convert_kbps: std::collections::BTreeMap<String, u32>,
    #[serde(default)]
    device_manual_manage: std::collections::BTreeMap<String, bool>,
    #[serde(default)]
    device_manual_tracks: std::collections::BTreeMap<String, Vec<i64>>,
    #[serde(default)]
    device_photos_folder: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    device_sync_movies: std::collections::BTreeMap<String, bool>,
    #[serde(default)]
    device_sync_unwatched_tv_shows: std::collections::BTreeMap<String, bool>,
    #[serde(default)]
    device_voiceover_enabled: std::collections::BTreeMap<String, bool>,
    #[serde(default)]
    device_voiceover_language: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    device_disk_use: std::collections::BTreeMap<String, bool>,
    #[serde(default)]
    device_volume_limit: std::collections::BTreeMap<String, u8>,
    #[serde(default)]
    cover_flow_height: Option<u32>,
    /// Keys this build does not know, kept as they are (#360).
    #[serde(flatten)]
    unknown: toml::Table,
    #[serde(default)]
    search_text: String,
    #[serde(default)]
    sidebar_selection: UiSidebarSelectionDocument,
    #[serde(default)]
    music_view_as: Option<ViewAsDocument>,
    #[serde(default)]
    playlists_view_as: ViewAsDocument,
    #[serde(default)]
    sidebar_collapsed: bool,
    #[serde(default)]
    sidebar_width: Option<u32>,
    #[serde(default)]
    artist_list_width: Option<u32>,
    #[serde(default)]
    column_browser_visible: bool,
    #[serde(default)]
    column_browser_height: Option<u32>,
    #[serde(default)]
    genius_sidebar_visible: bool,
    #[serde(default)]
    library_section_collapsed: bool,
    #[serde(default)]
    playlists_section_collapsed: bool,
    #[serde(default = "default_view_visible")]
    sidebar_show_duplicates: bool,
    #[serde(default = "default_view_visible")]
    sidebar_show_statistics: bool,
    #[serde(default = "default_view_visible")]
    sidebar_show_counts: bool,
    #[serde(default = "default_view_visible")]
    status_bar_visible: bool,
    // Sustain300e: oculta por defecto en la barra lateral (de 173baa0d).
    #[serde(default)]
    sidebar_show_history: bool,
    #[serde(default)]
    now_playing_waveform: bool,
    #[serde(default)]
    appearance: AppearanceDocument,
    #[serde(default = "default_song_list_size")]
    song_list_size: ListSizeDocument,
    #[serde(default = "default_sidebar_size")]
    sidebar_size: ListSizeDocument,
    #[serde(default)]
    window_width: Option<u32>,
    #[serde(default)]
    mini_player_width: Option<u32>,
    #[serde(default)]
    mini_player_height: Option<u32>,
    #[serde(default)]
    window_height: Option<u32>,
    #[serde(default)]
    window_maximized: bool,
    // Sustain300e: opciones detalladas de pestañas iPod al final para evitar tablas antes de escalares en TOML.
    #[serde(default)]
    device_sync_options: std::collections::BTreeMap<String, sustain_domain::DeviceSyncOptions>,
}

impl Default for UiSettingsDocument {
    fn default() -> Self {
        Self {
            unknown: toml::Table::new(),
            search_text: String::new(),
            sidebar_selection: UiSidebarSelectionDocument::default(),
            music_view_as: None,
            playlists_view_as: ViewAsDocument::default(),
            sidebar_collapsed: false,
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
            cover_flow_height: None,
            sidebar_width: None,
            artist_list_width: None,
            column_browser_visible: false,
            column_browser_height: None,
            genius_sidebar_visible: false,
            library_section_collapsed: false,
            playlists_section_collapsed: false,
            sidebar_show_duplicates: default_view_visible(),
            sidebar_show_statistics: default_view_visible(),
            sidebar_show_counts: default_view_visible(),
            status_bar_visible: default_view_visible(),
            sidebar_show_history: false,
            now_playing_waveform: false,
            appearance: AppearanceDocument::default(),
            song_list_size: default_song_list_size(),
            sidebar_size: default_sidebar_size(),
            window_width: None,
            mini_player_width: None,
            mini_player_height: None,
            window_height: None,
            window_maximized: false,
            device_sync_options: std::collections::BTreeMap::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum AppearanceDocument {
    #[default]
    FollowSystem,
    Light,
    Dark,
}

impl AppearanceDocument {
    fn from_domain(appearance: Appearance) -> Self {
        match appearance {
            Appearance::FollowSystem => Self::FollowSystem,
            Appearance::Light => Self::Light,
            Appearance::Dark => Self::Dark,
        }
    }

    fn into_domain(self) -> Appearance {
        match self {
            Self::FollowSystem => Appearance::FollowSystem,
            Self::Light => Appearance::Light,
            Self::Dark => Appearance::Dark,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ViewAsDocument {
    #[default]
    List,
    Albums,
    #[serde(alias = "carousel")]
    CoverFlow,
}

impl ViewAsDocument {
    fn from_domain(view_as: ViewAs) -> Self {
        match view_as {
            ViewAs::List => Self::List,
            ViewAs::Albums => Self::Albums,
            ViewAs::CoverFlow => Self::CoverFlow,
        }
    }

    fn into_domain(self) -> ViewAs {
        match self {
            Self::List => ViewAs::List,
            Self::Albums => ViewAs::Albums,
            Self::CoverFlow => ViewAs::CoverFlow,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ListSizeDocument {
    Small,
    Medium,
    Large,
}

impl ListSizeDocument {
    fn from_domain(size: ListSize) -> Self {
        match size {
            ListSize::Small => Self::Small,
            ListSize::Medium => Self::Medium,
            ListSize::Large => Self::Large,
        }
    }

    fn into_domain(self) -> ListSize {
        match self {
            Self::Small => ListSize::Small,
            Self::Medium => ListSize::Medium,
            Self::Large => ListSize::Large,
        }
    }
}

fn default_song_list_size() -> ListSizeDocument {
    ListSizeDocument::from_domain(UiSettings::default().song_list_size)
}

fn default_sidebar_size() -> ListSizeDocument {
    ListSizeDocument::from_domain(UiSettings::default().sidebar_size)
}

fn default_view_visible() -> bool {
    true
}

#[derive(Debug, Deserialize, Serialize)]
struct AnalysisSettingsDocument {
    /// Keys this build does not know, kept as they are (#360).
    #[serde(flatten)]
    unknown: toml::Table,
    #[serde(default)]
    bpm: bool,
    #[serde(default)]
    key: bool,
    #[serde(default)]
    audio: bool,
    #[serde(default = "default_min_bpm")]
    min_bpm: u16,
    #[serde(default = "default_max_bpm")]
    max_bpm: u16,
}

impl Default for AnalysisSettingsDocument {
    fn default() -> Self {
        Self {
            unknown: toml::Table::new(),
            bpm: false,
            key: false,
            audio: false,
            min_bpm: default_min_bpm(),
            max_bpm: default_max_bpm(),
        }
    }
}

fn default_min_bpm() -> u16 {
    BpmRange::default().min()
}

fn default_max_bpm() -> u16 {
    BpmRange::default().max()
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct OnlineSettingsDocument {
    /// Keys this build does not know, kept as they are (#360).
    #[serde(flatten)]
    unknown: toml::Table,
    #[serde(default)]
    artwork: bool,
    #[serde(default)]
    tags: bool,
    #[serde(default)]
    lyrics: bool,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct BackgroundJobsSettingsDocument {
    /// Keys this build does not know, kept as they are (#360).
    #[serde(flatten)]
    unknown: toml::Table,
    #[serde(default)]
    resource_usage: BackgroundResourceUsageDocument,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum BackgroundResourceUsageDocument {
    Innocuous,
    #[default]
    Balanced,
    Aggressive,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct EncodingSettingsDocument {
    /// Keys this build does not know, kept as they are (#360).
    #[serde(flatten)]
    unknown: toml::Table,
    #[serde(default)]
    cd_profile: CdEncodingProfileDocument,
    #[serde(default)]
    cd_read_mode: CdReadModeDocument,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum CdEncodingProfileDocument {
    #[default]
    Flac,
    Mp3Cbr256,
    Mp3Cbr320,
}

impl CdEncodingProfileDocument {
    fn from_domain(profile: CdEncodingProfile) -> Self {
        match profile {
            CdEncodingProfile::Flac => Self::Flac,
            CdEncodingProfile::Mp3Cbr256 => Self::Mp3Cbr256,
            CdEncodingProfile::Mp3Cbr320 => Self::Mp3Cbr320,
        }
    }

    fn into_domain(self) -> CdEncodingProfile {
        match self {
            Self::Flac => CdEncodingProfile::Flac,
            Self::Mp3Cbr256 => CdEncodingProfile::Mp3Cbr256,
            Self::Mp3Cbr320 => CdEncodingProfile::Mp3Cbr320,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
enum ItunesDjSourceDocument {
    #[default]
    Library,
    Playlist(i64),
    SmartPlaylist(i64),
}

impl ItunesDjSourceDocument {
    fn from_domain(source: ItunesDjSource) -> Self {
        match source {
            ItunesDjSource::Library => Self::Library,
            ItunesDjSource::Playlist(id) => Self::Playlist(id.get()),
            ItunesDjSource::SmartPlaylist(id) => Self::SmartPlaylist(id.get()),
        }
    }

    fn into_domain(self) -> ItunesDjSource {
        match self {
            Self::Library => ItunesDjSource::Library,
            Self::Playlist(id) => PlaylistId::new(id)
                .map(ItunesDjSource::Playlist)
                .unwrap_or_default(),
            Self::SmartPlaylist(id) => SmartPlaylistId::new(id)
                .map(ItunesDjSource::SmartPlaylist)
                .unwrap_or_default(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
struct ItunesDjSettingsDocument {
    /// Claves desconocidas conservadas al guardar (#360).
    #[serde(flatten)]
    unknown: toml::Table,
    #[serde(default)]
    source: ItunesDjSourceDocument,
    #[serde(default = "default_itunes_dj_recent_count")]
    recent_count: u8,
    #[serde(default = "default_itunes_dj_upcoming_count")]
    upcoming_count: u8,
    #[serde(default)]
    prefer_higher_rated: bool,
}

impl Default for ItunesDjSettingsDocument {
    fn default() -> Self {
        let defaults = ItunesDjSettings::default();
        Self {
            unknown: toml::Table::new(),
            source: ItunesDjSourceDocument::Library,
            recent_count: defaults.recent_count,
            upcoming_count: defaults.upcoming_count,
            prefer_higher_rated: defaults.prefer_higher_rated,
        }
    }
}

fn default_itunes_dj_recent_count() -> u8 {
    ItunesDjSettings::default().recent_count
}

fn default_itunes_dj_upcoming_count() -> u8 {
    ItunesDjSettings::default().upcoming_count
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum CdReadModeDocument {
    Fast,
    #[default]
    Balanced,
    Paranoid,
}

impl CdReadModeDocument {
    fn from_domain(mode: CdReadMode) -> Self {
        match mode {
            CdReadMode::Fast => Self::Fast,
            CdReadMode::Balanced => Self::Balanced,
            CdReadMode::Paranoid => Self::Paranoid,
        }
    }

    fn into_domain(self) -> CdReadMode {
        match self {
            Self::Fast => CdReadMode::Fast,
            Self::Balanced => CdReadMode::Balanced,
            Self::Paranoid => CdReadMode::Paranoid,
        }
    }
}

impl Default for PlaybackSettingsDocument {
    fn default() -> Self {
        Self {
            unknown: toml::Table::new(),
            sound_check: false,
            crossfade: false,
            crossfade_seconds: default_crossfade_seconds(),
            volume_percent: DEFAULT_PLAYBACK_VOLUME_PERCENT,
            shuffle_mode: ShuffleModeDocument::default(),
            smart_shuffle_entropy: SmartShuffleEntropyDocument::default(),
        }
    }
}

fn default_crossfade_seconds() -> u8 {
    6
}

fn default_volume_percent() -> u8 {
    DEFAULT_PLAYBACK_VOLUME_PERCENT
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum LibraryManagementModeDocument {
    #[default]
    ReferenceFilesInPlace,
    CopyAddedFilesIntoLibrary,
}

/// Persisted form of [`UiSidebarSelection`]. Serialised as a tagged
/// table with a `kind` discriminant; playlist-typed selections carry
/// the numeric id under `id`. Unknown or missing tables fall back to
/// the default Music selection on load.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
enum UiSidebarSelectionDocument {
    #[default]
    Music,
    Albums,
    Statistics,
    Playlist(i64),
    SmartPlaylist(i64),
    Folder(i64),
}

impl SettingsDocument {
    /// `previous`, the document on disk, holding `settings`: each value
    /// the model owns is the model's, and what `previous` holds that this
    /// build does not know stays as it is.
    fn from_settings(settings: UserSettings, previous: Self) -> Self {
        Self {
            sharing: *settings.sharing,
            lastfm: settings.lastfm,
            koito: settings.koito,
            safety: settings.safety,
            podcast_defaults: settings.podcast_defaults,
            incoming_directory: settings.incoming_directory,
            podcast_download_directory: settings.podcast_download_directory,
            equalizer: settings.equalizer,
            unknown: previous.unknown,
            library: LibrarySettingsDocument {
                unknown: previous.library.unknown,
                path: settings.library.path,
                management_mode: LibraryManagementModeDocument::from_domain(
                    settings.library.management_mode,
                ),
                honor_sort_tags: settings.library.honor_sort_tags,
                excluded_folders: settings.library.excluded_folders,
            },
            playback: PlaybackSettingsDocument {
                unknown: previous.playback.unknown,
                sound_check: settings.playback.sound_check,
                crossfade: settings.playback.crossfade,
                crossfade_seconds: settings.playback.crossfade_seconds.clamp(1, 12),
                volume_percent: settings.playback.volume.get(),
                shuffle_mode: ShuffleModeDocument::from_domain(settings.playback.shuffle_mode),
                smart_shuffle_entropy: SmartShuffleEntropyDocument::from_domain(
                    settings.playback.smart_shuffle_entropy,
                ),
            },
            ui: UiSettingsDocument {
                unknown: previous.ui.unknown,
                search_text: settings.ui.search_text,
                sidebar_selection: UiSidebarSelectionDocument::from_domain(
                    settings.ui.sidebar_selection,
                ),
                music_view_as: Some(ViewAsDocument::from_domain(settings.ui.music_view_as)),
                playlists_view_as: ViewAsDocument::from_domain(settings.ui.playlists_view_as),
                sidebar_collapsed: settings.ui.sidebar_collapsed,
                albums_cover_flow: settings.ui.albums_cover_flow,
                device_convert_kbps: settings.ui.device_convert_kbps.clone(),
                device_manual_manage: settings.ui.device_manual_manage.clone(),
                device_manual_tracks: settings.ui.device_manual_tracks.clone(),
                device_photos_folder: settings.ui.device_photos_folder.clone(),
                device_sync_movies: settings.ui.device_sync_movies.clone(),
                device_sync_unwatched_tv_shows: settings.ui.device_sync_unwatched_tv_shows.clone(),
                device_voiceover_enabled: settings.ui.device_voiceover_enabled.clone(),
                device_voiceover_language: settings.ui.device_voiceover_language.clone(),
                device_disk_use: settings.ui.device_disk_use.clone(),
                device_volume_limit: settings.ui.device_volume_limit.clone(),
                device_sync_options: settings.ui.device_sync_options.clone(),
                cover_flow_height: settings.ui.cover_flow_height,
                sidebar_width: settings.ui.sidebar_width,
                artist_list_width: settings.ui.artist_list_width,
                column_browser_visible: settings.ui.column_browser_visible,
                column_browser_height: settings.ui.column_browser_height,
                genius_sidebar_visible: settings.ui.genius_sidebar_visible,
                library_section_collapsed: settings.ui.library_section_collapsed,
                playlists_section_collapsed: settings.ui.playlists_section_collapsed,
                sidebar_show_duplicates: settings.ui.sidebar_show_duplicates,
                sidebar_show_statistics: settings.ui.sidebar_show_statistics,
                sidebar_show_counts: settings.ui.sidebar_show_counts,
                status_bar_visible: settings.ui.status_bar_visible,
                sidebar_show_history: settings.ui.sidebar_show_history,
                now_playing_waveform: settings.ui.now_playing_waveform,
                appearance: AppearanceDocument::from_domain(settings.ui.appearance),
                song_list_size: ListSizeDocument::from_domain(settings.ui.song_list_size),
                sidebar_size: ListSizeDocument::from_domain(settings.ui.sidebar_size),
                mini_player_width: settings.ui.mini_player_width,
                mini_player_height: settings.ui.mini_player_height,
                window_width: settings.ui.window_size.map(|size| size.width),
                window_height: settings.ui.window_size.map(|size| size.height),
                window_maximized: settings.ui.window_maximized,
            },
            analysis: AnalysisSettingsDocument {
                unknown: previous.analysis.unknown,
                bpm: settings.analysis.bpm,
                key: settings.analysis.key,
                audio: settings.analysis.audio,
                min_bpm: settings.analysis.bpm_range.min(),
                max_bpm: settings.analysis.bpm_range.max(),
            },
            online: OnlineSettingsDocument {
                unknown: previous.online.unknown,
                artwork: settings.online.artwork,
                tags: settings.online.tags,
                lyrics: settings.online.lyrics,
            },
            background_jobs: BackgroundJobsSettingsDocument {
                unknown: previous.background_jobs.unknown,
                resource_usage: BackgroundResourceUsageDocument::from_domain(
                    settings.background_jobs.resource_usage,
                ),
            },
            encoding: EncodingSettingsDocument {
                unknown: previous.encoding.unknown,
                cd_profile: CdEncodingProfileDocument::from_domain(settings.encoding.cd_profile),
                cd_read_mode: CdReadModeDocument::from_domain(settings.encoding.cd_read_mode),
            },
            itunes_dj: ItunesDjSettingsDocument {
                unknown: previous.itunes_dj.unknown,
                source: ItunesDjSourceDocument::from_domain(settings.itunes_dj.source),
                recent_count: settings.itunes_dj.recent_count,
                upcoming_count: settings.itunes_dj.upcoming_count,
                prefer_higher_rated: settings.itunes_dj.prefer_higher_rated,
            },
        }
    }

    fn into_settings(self) -> UserSettings {
        UserSettings {
            sharing: Box::new(self.sharing),
            lastfm: self.lastfm,
            koito: self.koito,
            safety: self.safety,
            podcast_defaults: self.podcast_defaults.normalized(),
            incoming_directory: self.incoming_directory,
            podcast_download_directory: self.podcast_download_directory,
            equalizer: self.equalizer.normalized(),
            library: LibrarySettings {
                path: self.library.path,
                management_mode: self.library.management_mode.into_domain(),
                honor_sort_tags: self.library.honor_sort_tags,
                excluded_folders: self.library.excluded_folders,
            },
            playback: PlaybackSettings {
                sound_check: self.playback.sound_check,
                crossfade: self.playback.crossfade,
                crossfade_seconds: self.playback.crossfade_seconds.clamp(1, 12),
                volume: VolumePercent::from_clamped(self.playback.volume_percent),
                shuffle_mode: self.playback.shuffle_mode.into_domain(),
                smart_shuffle_entropy: self.playback.smart_shuffle_entropy.into_domain(),
            },
            ui: UiSettings {
                search_text: self.ui.search_text,
                music_view_as: self
                    .ui
                    .music_view_as
                    .map_or(ViewAs::List, ViewAsDocument::into_domain),
                playlists_view_as: self.ui.playlists_view_as.into_domain(),
                sidebar_selection: self.ui.sidebar_selection.into_domain(),
                sidebar_collapsed: self.ui.sidebar_collapsed,
                albums_cover_flow: self.ui.albums_cover_flow,
                device_convert_kbps: self.ui.device_convert_kbps,
                device_manual_manage: self.ui.device_manual_manage,
                device_manual_tracks: self.ui.device_manual_tracks,
                device_photos_folder: self.ui.device_photos_folder,
                device_sync_movies: self.ui.device_sync_movies,
                device_sync_unwatched_tv_shows: self.ui.device_sync_unwatched_tv_shows,
                device_voiceover_enabled: self.ui.device_voiceover_enabled,
                device_voiceover_language: self.ui.device_voiceover_language,
                device_disk_use: self.ui.device_disk_use,
                device_volume_limit: self.ui.device_volume_limit,
                device_sync_options: self.ui.device_sync_options,
                cover_flow_height: self.ui.cover_flow_height,
                sidebar_width: self.ui.sidebar_width,
                artist_list_width: self.ui.artist_list_width,
                column_browser_visible: self.ui.column_browser_visible,
                column_browser_height: self.ui.column_browser_height,
                genius_sidebar_visible: self.ui.genius_sidebar_visible,
                library_section_collapsed: self.ui.library_section_collapsed,
                playlists_section_collapsed: self.ui.playlists_section_collapsed,
                sidebar_show_duplicates: self.ui.sidebar_show_duplicates,
                sidebar_show_statistics: self.ui.sidebar_show_statistics,
                sidebar_show_counts: self.ui.sidebar_show_counts,
                status_bar_visible: self.ui.status_bar_visible,
                sidebar_show_history: self.ui.sidebar_show_history,
                now_playing_waveform: self.ui.now_playing_waveform,
                appearance: self.ui.appearance.into_domain(),
                song_list_size: self.ui.song_list_size.into_domain(),
                sidebar_size: self.ui.sidebar_size.into_domain(),
                // A size is restored only whole and positive; anything
                // else falls back to the default size.
                mini_player_width: self.ui.mini_player_width,
                mini_player_height: self.ui.mini_player_height,
                window_size: match (self.ui.window_width, self.ui.window_height) {
                    (Some(width @ 1..), Some(height @ 1..)) => Some(UiWindowSize { width, height }),
                    _ => None,
                },
                window_maximized: self.ui.window_maximized,
            },
            // Normalize on load so a hand-edited config with
            // `audio = true, bpm = false` reaches the runtime as the
            // valid all-on state — `audio` always implies bpm + key.
            // `BpmRange::new` likewise repairs an out-of-range or
            // inverted hand-edited window into a valid one.
            analysis: AnalysisSettings {
                bpm: self.analysis.bpm,
                key: self.analysis.key,
                audio: self.analysis.audio,
                bpm_range: BpmRange::new(self.analysis.min_bpm, self.analysis.max_bpm),
            }
            .normalized(),
            online: OnlineSettings {
                artwork: self.online.artwork,
                tags: self.online.tags,
                lyrics: self.online.lyrics,
            },
            background_jobs: BackgroundJobsSettings {
                resource_usage: self.background_jobs.resource_usage.into_domain(),
            },
            encoding: EncodingSettings {
                cd_profile: self.encoding.cd_profile.into_domain(),
                cd_read_mode: self.encoding.cd_read_mode.into_domain(),
            },
            itunes_dj: ItunesDjSettings {
                source: self.itunes_dj.source.into_domain(),
                recent_count: self.itunes_dj.recent_count,
                upcoming_count: self.itunes_dj.upcoming_count,
                prefer_higher_rated: self.itunes_dj.prefer_higher_rated,
            }
            .normalized(),
        }
    }
}

impl BackgroundResourceUsageDocument {
    fn from_domain(usage: BackgroundResourceUsage) -> Self {
        match usage {
            BackgroundResourceUsage::Innocuous => Self::Innocuous,
            BackgroundResourceUsage::Balanced => Self::Balanced,
            BackgroundResourceUsage::Aggressive => Self::Aggressive,
        }
    }

    fn into_domain(self) -> BackgroundResourceUsage {
        match self {
            Self::Innocuous => BackgroundResourceUsage::Innocuous,
            Self::Balanced => BackgroundResourceUsage::Balanced,
            Self::Aggressive => BackgroundResourceUsage::Aggressive,
        }
    }
}

impl LibraryManagementModeDocument {
    fn from_domain(mode: LibraryManagementMode) -> Self {
        match mode {
            LibraryManagementMode::ReferenceFilesInPlace => Self::ReferenceFilesInPlace,
            LibraryManagementMode::CopyAddedFilesIntoLibrary => Self::CopyAddedFilesIntoLibrary,
        }
    }

    fn into_domain(self) -> LibraryManagementMode {
        match self {
            Self::ReferenceFilesInPlace => LibraryManagementMode::ReferenceFilesInPlace,
            Self::CopyAddedFilesIntoLibrary => LibraryManagementMode::CopyAddedFilesIntoLibrary,
        }
    }
}

impl UiSidebarSelectionDocument {
    fn from_domain(selection: UiSidebarSelection) -> Self {
        match selection {
            UiSidebarSelection::Music => Self::Music,
            UiSidebarSelection::Albums => Self::Albums,
            UiSidebarSelection::Statistics => Self::Statistics,
            UiSidebarSelection::Playlist(PlaylistItem::Playlist(id)) => Self::Playlist(id.get()),
            UiSidebarSelection::Playlist(PlaylistItem::SmartPlaylist(id)) => {
                Self::SmartPlaylist(id.get())
            }
            UiSidebarSelection::Playlist(PlaylistItem::Folder(id)) => Self::Folder(id.get()),
        }
    }

    /// Lossy in one direction: a persisted playlist/smart/folder id that
    /// no longer exists in the library (deleted between sessions) is
    /// silently demoted to the default Music selection rather than
    /// surfaced as an error. The caller has no UI affordance for "your
    /// last selection is gone" and falling back to Music is the same
    /// place a fresh install lands.
    fn into_domain(self) -> UiSidebarSelection {
        match self {
            Self::Music => UiSidebarSelection::Music,
            Self::Albums => UiSidebarSelection::Albums,
            Self::Statistics => UiSidebarSelection::Statistics,
            Self::Playlist(id) => PlaylistId::new(id)
                .map(PlaylistItem::Playlist)
                .map(UiSidebarSelection::Playlist)
                .unwrap_or_default(),
            Self::SmartPlaylist(id) => SmartPlaylistId::new(id)
                .map(PlaylistItem::SmartPlaylist)
                .map(UiSidebarSelection::Playlist)
                .unwrap_or_default(),
            Self::Folder(id) => PlaylistFolderId::new(id)
                .map(PlaylistItem::Folder)
                .map(UiSidebarSelection::Playlist)
                .unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn safety_is_opt_in_and_round_trips() {
        let defaults: super::SettingsDocument = toml::from_str("").expect("TOML vacío");
        assert!(!defaults.safety.allow_ipod_writes);
        assert!(!defaults.safety.write_file_tags);
        let path = unique_settings_path();
        let store = super::TomlSettingsStore::new(&path);
        let mut settings = UserSettings::default();
        settings.safety.allow_ipod_writes = true;
        settings.safety.write_file_tags = true;
        store
            .save_settings(settings.clone())
            .expect("guardar permiso");
        assert_eq!(
            store.load_settings().expect("leer permiso").safety,
            settings.safety
        );
        remove_settings_tree(&path);
    }

    #[test]
    fn incoming_directory_roundtrip() {
        use super::SettingsDocument;
        let settings = UserSettings {
            incoming_directory: Some(PathBuf::from("/tmp/sustain-incoming-test")),
            ..UserSettings::default()
        };
        let document =
            SettingsDocument::from_settings(settings.clone(), SettingsDocument::default());
        let encoded = toml::to_string(&document).expect("datos de prueba");
        let decoded: SettingsDocument = toml::from_str(&encoded).expect("datos de prueba");
        assert_eq!(
            decoded.into_settings().incoming_directory,
            settings.incoming_directory
        );
    }

    #[test]
    fn lastfm_options_roundtrip_and_default_without_credentials() {
        use super::SettingsDocument;
        let mut settings = UserSettings::default();
        settings.lastfm.enabled = false;
        settings.lastfm.now_playing = false;
        settings.lastfm.skip_muted = false;
        let document =
            SettingsDocument::from_settings(settings.clone(), SettingsDocument::default());
        let text = toml::to_string(&document).expect("TOML");
        let decoded: SettingsDocument = toml::from_str(&text).expect("opciones");
        assert_eq!(decoded.into_settings().lastfm, settings.lastfm);
        let old: SettingsDocument = toml::from_str("").expect("configuración anterior");
        assert_eq!(
            old.into_settings().lastfm,
            sustain_domain::LastfmSettings::default()
        );
        assert!(!text.contains("session_key"));
        assert!(!text.contains("shared_secret"));
    }

    #[test]
    fn sharing_round_trip_and_old_settings_default_off() {
        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);
        let mut settings = store.load_settings().expect("ajustes vacíos");
        assert!(!settings.sharing.enabled);
        settings.sharing.enabled = true;
        settings.sharing.name = "Biblioteca de prueba".into();
        settings.sharing.selected_only = true;
        settings.sharing.playlists = vec![2, 5];
        settings.sharing.password_required = true;
        store.save_settings(settings.clone()).expect("guardar");
        assert_eq!(
            store.load_settings().expect("leer").sharing,
            settings.sharing
        );
        let text = fs::read_to_string(&path).expect("TOML");
        assert!(!text.contains("password ="));
        assert!(!text.contains("secret ="));
        fs::remove_file(path).expect("limpieza");
    }
    #[test]
    fn fundido_predeterminado_y_limites_del_toml() {
        let old: super::SettingsDocument = toml::from_str("").expect("config antigua");
        let old = old.into_settings();
        assert!(!old.playback.crossfade);
        assert_eq!(old.playback.crossfade_seconds, 6);
        for (raw, expected) in [(0, 1), (1, 1), (12, 12), (255, 12)] {
            let doc: super::SettingsDocument = toml::from_str(&format!(
                "[playback]\ncrossfade = true\ncrossfade_seconds = {raw}"
            ))
            .expect("config");
            let settings = doc.into_settings();
            assert!(settings.playback.crossfade);
            assert_eq!(settings.playback.crossfade_seconds, expected);
        }
    }

    use std::{
        fs,
        io::{self, Write},
        path::{Path, PathBuf},
    };

    use super::{
        AnalysisSettings, Appearance, BackgroundJobsSettings, BackgroundResourceUsage, BpmRange,
        CdEncodingProfile, CdReadMode, DEFAULT_PLAYBACK_VOLUME_PERCENT, EncodingSettings,
        InMemorySettingsStore, LibraryManagementMode, ListSize, OnlineSettings, PlaylistId,
        PlaylistItem, SettingsStore, ShuffleMode, SmartShuffleEntropy, TomlSettingsStore,
        UiSettings, UiSidebarSelection, UiWindowSize, UserSettings, ViewAs, VolumePercent,
        atomic_replace, create_temporary_sibling_file,
    };

    #[test]
    fn in_memory_settings_store_defaults_to_no_library_path() {
        let store = InMemorySettingsStore::default();

        assert_eq!(store.load_settings(), Ok(UserSettings::default()));
    }

    #[test]
    fn in_memory_settings_store_saves_settings() {
        let store = InMemorySettingsStore::default();
        let settings = UserSettings::with_library_path(Some(PathBuf::from("/music")));

        assert_eq!(store.save_settings(settings.clone()), Ok(()));

        assert_eq!(store.load_settings(), Ok(settings));
    }

    #[test]
    fn toml_settings_store_defaults_when_file_is_missing() {
        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);

        assert_eq!(store.load_settings(), Ok(UserSettings::default()));
    }

    #[test]
    fn toml_settings_store_saves_and_loads_library_path() {
        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);
        let mut settings = UserSettings::with_library_path(Some(PathBuf::from("/music")));
        settings.library.management_mode = LibraryManagementMode::CopyAddedFilesIntoLibrary;
        settings.library.excluded_folders = vec![
            PathBuf::from("relative/Podcasts"),
            PathBuf::from("/tmp/absolute"),
        ];

        assert_eq!(store.save_settings(settings.clone()), Ok(()));
        assert_eq!(store.load_settings(), Ok(settings));

        let root = path
            .parent()
            .and_then(|parent| parent.parent())
            .expect("test path has two parents");
        fs::remove_dir_all(root).expect("remove test settings directory");
    }

    // Sustain300e: omisión y lista vacía tienen significados distintos.
    #[test]
    fn excluded_folders_default_for_old_settings_and_empty_list_round_trips() {
        let old: super::SettingsDocument =
            toml::from_str("[library]\npath = '/music'\n").expect("datos de prueba");
        assert_eq!(
            old.into_settings().library.excluded_folders,
            super::LibrarySettings::default_excluded_folders()
        );
        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);
        let mut settings = UserSettings::default();
        settings.library.excluded_folders.clear();
        store
            .save_settings(settings.clone())
            .expect("datos de prueba");
        assert_eq!(store.load_settings().expect("datos de prueba"), settings);
        fs::remove_dir_all(
            path.parent()
                .expect("datos de prueba")
                .parent()
                .expect("datos de prueba"),
        )
        .expect("datos de prueba");
    }

    #[test]
    fn toml_settings_store_round_trips_playback_volume() {
        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);
        let mut settings = UserSettings::default();
        settings.playback.volume = VolumePercent::from_clamped(37);

        assert_eq!(store.save_settings(settings.clone()), Ok(()));
        assert_eq!(store.load_settings(), Ok(settings));

        let root = path
            .parent()
            .and_then(|parent| parent.parent())
            .expect("test path has two parents");
        fs::remove_dir_all(root).expect("remove test settings directory");
    }

    #[test]
    fn podcast_folder_defaults_and_round_trips_without_changing_library() {
        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);
        let mut settings = store
            .load_settings()
            .expect("configuración anterior o nueva");
        assert!(settings.podcast_download_directory.is_none());
        let library = settings.library.clone();
        settings.podcast_defaults = sustain_domain::PodcastDefaults {
            refresh_minutes: 1440,
            auto_download: 1,
            keep_limit: -1,
        };
        settings.podcast_download_directory =
            Some(path.parent().expect("carpeta temporal").join("Podcasts"));
        store
            .save_settings(settings.clone())
            .expect("guardar carpeta");
        assert_eq!(store.load_settings(), Ok(settings));
        assert_eq!(store.load_settings().expect("leer").library, library);
        fs::remove_dir_all(
            path.parent()
                .and_then(Path::parent)
                .expect("raíz de prueba"),
        )
        .expect("limpiar prueba");
    }

    #[test]
    fn toml_settings_store_round_trips_playback_shuffle() {
        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);
        let mut settings = UserSettings::default();
        settings.playback.shuffle_mode = ShuffleMode::Smart;
        settings.playback.smart_shuffle_entropy = SmartShuffleEntropy::Adventurous;

        assert_eq!(store.save_settings(settings.clone()), Ok(()));
        assert_eq!(store.load_settings(), Ok(settings));

        let root = path
            .parent()
            .and_then(|parent| parent.parent())
            .expect("test path has two parents");
        fs::remove_dir_all(root).expect("remove test settings directory");
    }

    #[test]
    fn a_save_keeps_the_keys_this_build_does_not_know() {
        let path = unique_settings_path();
        fs::create_dir_all(path.parent().expect("settings parent")).expect("create parent");
        fs::write(
            &path,
            "former = 1\n\
             [library]\npath = \"/music\"\n\
             [ui]\nview_mode = \"albums\"\nwindow_width = 800\nwindow_height = 600\n\
             [playback]\nshuffle_enabled = true\n\
             [future]\nflag = \"on\"\n",
        )
        .expect("write settings");
        let store = TomlSettingsStore::new(&path);
        let mut settings = store.load_settings().expect("load");

        // A value the model owns and clears leaves the file with it.
        settings.library.path = None;
        settings.ui.window_size = None;
        assert_eq!(store.save_settings(settings.clone()), Ok(()));

        let saved: toml::Table = toml::from_str(&fs::read_to_string(&path).expect("read"))
            .expect("parse saved settings");
        assert_eq!(saved["former"].as_integer(), Some(1));
        assert_eq!(saved["ui"]["view_mode"].as_str(), Some("albums"));
        assert_eq!(saved["playback"]["shuffle_enabled"].as_bool(), Some(true));
        assert_eq!(saved["future"]["flag"].as_str(), Some("on"));
        assert!(
            !saved["library"]
                .as_table()
                .expect("library")
                .contains_key("path")
        );
        assert!(
            !saved["ui"]
                .as_table()
                .expect("ui")
                .contains_key("window_width")
        );
        assert_eq!(store.load_settings(), Ok(settings));
        fs::remove_dir_all(
            path.parent()
                .and_then(Path::parent)
                .expect("test path has two parents"),
        )
        .expect("remove test settings directory");
    }

    #[test]
    fn a_save_over_a_file_changed_into_unparseable_text_leaves_it() {
        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);
        assert_eq!(store.save_settings(UserSettings::default()), Ok(()));
        fs::write(&path, "[library\n").expect("break settings");

        assert_eq!(
            store.save_settings(UserSettings::default()),
            Err(super::SettingsError::SaveFailed)
        );
        assert_eq!(fs::read_to_string(&path).expect("read"), "[library\n");
        fs::remove_dir_all(
            path.parent()
                .and_then(Path::parent)
                .expect("test path has two parents"),
        )
        .expect("remove test settings directory");
    }

    #[test]
    fn loading_audio_without_bpm_key_normalizes_to_all_on() {
        // A hand-edited config that turns audio analysis on but leaves
        // bpm/key off (their default) is contradictory — audio yields
        // all three off one decode — so the loader normalizes it.
        let path = unique_settings_path();
        fs::create_dir_all(path.parent().expect("settings path has parent"))
            .expect("create settings dir");
        fs::write(&path, "[analysis]\naudio = true\n").expect("write hand-edited config");

        let store = TomlSettingsStore::new(&path);
        let loaded = store.load_settings().expect("load settings");
        assert!(loaded.analysis.audio);
        assert!(loaded.analysis.bpm, "audio on must imply bpm on");
        assert!(loaded.analysis.key, "audio on must imply key on");
        assert_eq!(
            loaded.analysis.bpm_range,
            BpmRange::default(),
            "a section that omits the BPM range falls back to the preset"
        );

        let root = path
            .parent()
            .and_then(|parent| parent.parent())
            .expect("test path has two parents");
        fs::remove_dir_all(root).expect("remove test settings directory");
    }

    #[test]
    fn toml_settings_store_round_trips_ui_state() {
        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);
        let settings = UserSettings {
            ui: UiSettings {
                search_text: "radiohead".to_owned(),
                sidebar_selection: UiSidebarSelection::Playlist(PlaylistItem::Playlist(
                    PlaylistId::new(7).expect("positive playlist id"),
                )),
                music_view_as: ViewAs::CoverFlow,
                playlists_view_as: ViewAs::Albums,
                sidebar_collapsed: true,
                albums_cover_flow: true,
                device_convert_kbps: Default::default(),
                device_manual_manage: std::collections::BTreeMap::from([(
                    "dev-1".to_owned(),
                    true,
                )]),
                device_manual_tracks: std::collections::BTreeMap::from([(
                    "dev-1".to_owned(),
                    vec![10, 20],
                )]),
                device_photos_folder: std::collections::BTreeMap::from([(
                    "dev-1".to_owned(),
                    "/tmp/fotos".to_owned(),
                )]),
                device_sync_movies: std::collections::BTreeMap::from([("dev-1".to_owned(), true)]),
                device_sync_unwatched_tv_shows: std::collections::BTreeMap::from([(
                    "dev-1".to_owned(),
                    true,
                )]),
                device_voiceover_enabled: std::collections::BTreeMap::from([(
                    "shuffle-1".to_owned(),
                    true,
                )]),
                device_voiceover_language: std::collections::BTreeMap::from([(
                    "shuffle-1".to_owned(),
                    "es_MX".to_owned(),
                )]),
                device_disk_use: std::collections::BTreeMap::from([("shuffle-1".to_owned(), true)]),
                device_volume_limit: std::collections::BTreeMap::from([(
                    "shuffle-1".to_owned(),
                    75,
                )]),
                device_sync_options: std::collections::BTreeMap::from([(
                    "dev-1".to_owned(),
                    sustain_domain::DeviceSyncOptions {
                        sync_music: false,
                        entire_music_library: true,
                        include_music_videos: true,
                        fill_free_space: true,
                        selected_genres: vec!["Rock".to_owned()],
                        podcasts_selected_only: true,
                        selected_podcast_ids: vec![1, 2],
                        movies_mode: sustain_domain::DeviceVideoSyncMode::Selected,
                        selected_movie_ids: vec![10],
                        tv_shows_mode: sustain_domain::DeviceVideoSyncMode::All,
                        selected_tv_shows: vec!["Show A".to_owned()],
                        photos_selected_only: true,
                        selected_photo_folders: vec!["Viaje".to_owned()],
                        sync_contacts: true,
                        contacts_folder: Some("/datos/contactos".into()),
                        sync_calendars: true,
                        calendars_folder: Some("/datos/calendarios".into()),
                        sync_notes: true,
                        notes_folder: Some("/datos/notas".into()),
                        selected_albums: vec![sustain_domain::DeviceAlbumSelection {
                            album: "Album".to_owned(),
                            artist: "Artist".to_owned(),
                        }],
                    },
                )]),
                cover_flow_height: Some(380),
                sidebar_width: Some(248),
                artist_list_width: Some(320),
                column_browser_visible: true,
                column_browser_height: Some(193),
                genius_sidebar_visible: true,
                library_section_collapsed: false,
                playlists_section_collapsed: true,
                // Non-default values so the round-trip proves these
                // persist rather than silently falling back to defaults.
                sidebar_show_duplicates: false,
                sidebar_show_statistics: false,
                sidebar_show_counts: false,
                status_bar_visible: false,
                sidebar_show_history: true,
                now_playing_waveform: true,
                appearance: Appearance::Dark,
                song_list_size: ListSize::Large,
                sidebar_size: ListSize::Small,
                mini_player_width: Some(420),
                mini_player_height: Some(120),
                window_size: Some(UiWindowSize {
                    width: 1440,
                    height: 900,
                }),
                window_maximized: true,
            },
            ..UserSettings::default()
        };

        assert_eq!(store.save_settings(settings.clone()), Ok(()));
        assert_eq!(store.load_settings(), Ok(settings));

        let root = path
            .parent()
            .and_then(|parent| parent.parent())
            .expect("test path has two parents");
        fs::remove_dir_all(root).expect("remove test settings directory");
    }

    #[test]
    fn a_settings_file_older_than_appearance_and_list_sizes_loads_their_defaults() {
        let path = unique_settings_path();
        fs::create_dir_all(path.parent().expect("settings path has parent"))
            .expect("create settings dir");
        fs::write(&path, "[ui]\nsidebar_collapsed = true\n").expect("write older config");

        let loaded = TomlSettingsStore::new(&path)
            .load_settings()
            .expect("load settings");
        assert!(loaded.ui.sidebar_collapsed);
        assert_eq!(loaded.ui.appearance, Appearance::FollowSystem);
        assert_eq!(loaded.ui.song_list_size, ListSize::Small);
        assert_eq!(loaded.ui.sidebar_size, ListSize::Medium);

        let root = path
            .parent()
            .and_then(|parent| parent.parent())
            .expect("test path has two parents");
        fs::remove_dir_all(root).expect("remove test settings directory");
    }

    #[test]
    fn toml_settings_store_defaults_volume_when_section_is_missing() {
        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);
        fs::create_dir_all(path.parent().expect("settings path has parent"))
            .expect("create settings dir");
        fs::write(&path, "[library]\npath = \"/music\"\n").expect("write settings");

        let settings = store.load_settings().expect("settings load");

        assert_eq!(
            settings.playback.volume,
            VolumePercent::from_clamped(DEFAULT_PLAYBACK_VOLUME_PERCENT)
        );

        let root = path
            .parent()
            .and_then(|parent| parent.parent())
            .expect("test path has two parents");
        fs::remove_dir_all(root).expect("remove test settings directory");
    }

    #[test]
    fn toml_settings_store_clamps_out_of_range_volume_on_load() {
        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);
        fs::create_dir_all(path.parent().expect("settings path has parent"))
            .expect("create settings dir");
        fs::write(&path, "[playback]\nvolume_percent = 250\n").expect("write settings");

        let settings = store.load_settings().expect("settings load");

        assert_eq!(settings.playback.volume, VolumePercent::from_clamped(100));

        let root = path
            .parent()
            .and_then(|parent| parent.parent())
            .expect("test path has two parents");
        fs::remove_dir_all(root).expect("remove test settings directory");
    }

    #[test]
    fn toml_settings_store_defaults_management_mode_when_missing() {
        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);
        fs::create_dir_all(path.parent().expect("settings path has parent"))
            .expect("create settings dir");
        fs::write(&path, "[library]\npath = \"/music\"\n").expect("write settings");

        let settings = store.load_settings().expect("settings load");

        assert_eq!(
            settings.library.management_mode,
            LibraryManagementMode::ReferenceFilesInPlace
        );

        let root = path
            .parent()
            .and_then(|parent| parent.parent())
            .expect("test path has two parents");
        fs::remove_dir_all(root).expect("remove test settings directory");
    }

    #[test]
    fn toml_settings_store_round_trips_analysis_and_online_toggles() {
        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);
        // A valid combination that round-trips unchanged: audio off, so
        // the load-time normalization (audio ⇒ bpm + key) leaves these
        // exactly as written. The normalization itself is covered by
        // `loading_audio_without_bpm_key_normalizes_to_all_on`.
        let settings = UserSettings {
            analysis: AnalysisSettings {
                bpm: true,
                key: false,
                audio: false,
                // A non-preset, in-range window so the round-trip proves
                // the BPM range is persisted, not silently reset.
                bpm_range: BpmRange::new(60, 180),
            },
            online: OnlineSettings {
                artwork: true,
                tags: true,
                lyrics: false,
            },
            ..UserSettings::default()
        };

        assert_eq!(store.save_settings(settings.clone()), Ok(()));
        assert_eq!(store.load_settings(), Ok(settings));

        let root = path
            .parent()
            .and_then(|parent| parent.parent())
            .expect("test path has two parents");
        fs::remove_dir_all(root).expect("remove test settings directory");
    }

    #[test]
    fn toml_settings_store_round_trips_background_jobs_resource_usage() {
        for usage in [
            BackgroundResourceUsage::Innocuous,
            BackgroundResourceUsage::Balanced,
            BackgroundResourceUsage::Aggressive,
        ] {
            let path = unique_settings_path();
            let store = TomlSettingsStore::new(&path);
            let settings = UserSettings {
                background_jobs: BackgroundJobsSettings {
                    resource_usage: usage,
                },
                ..UserSettings::default()
            };

            assert_eq!(store.save_settings(settings.clone()), Ok(()));
            assert_eq!(store.load_settings(), Ok(settings));

            let root = path
                .parent()
                .and_then(|parent| parent.parent())
                .expect("test path has two parents");
            fs::remove_dir_all(root).expect("remove test settings directory");
        }
    }

    #[test]
    fn toml_settings_store_round_trips_encoding_profile() {
        for profile in CdEncodingProfile::ALL {
            let path = unique_settings_path();
            let store = TomlSettingsStore::new(&path);
            let settings = UserSettings {
                encoding: EncodingSettings {
                    cd_profile: profile,
                    ..EncodingSettings::default()
                },
                ..UserSettings::default()
            };

            assert_eq!(store.save_settings(settings.clone()), Ok(()));
            assert_eq!(store.load_settings(), Ok(settings));

            let root = path
                .parent()
                .and_then(|parent| parent.parent())
                .expect("test path has two parents");
            fs::remove_dir_all(root).expect("remove test settings directory");
        }
    }

    #[test]
    fn toml_settings_store_round_trips_cd_read_mode() {
        for mode in CdReadMode::ALL {
            let path = unique_settings_path();
            let store = TomlSettingsStore::new(&path);
            let settings = UserSettings {
                encoding: EncodingSettings {
                    cd_read_mode: mode,
                    ..EncodingSettings::default()
                },
                ..UserSettings::default()
            };

            assert_eq!(store.save_settings(settings.clone()), Ok(()));
            assert_eq!(store.load_settings(), Ok(settings));

            let root = path
                .parent()
                .and_then(|parent| parent.parent())
                .expect("test path has two parents");
            fs::remove_dir_all(root).expect("remove test settings directory");
        }
    }

    #[test]
    fn toml_settings_store_defaults_encoding_to_flac_when_section_missing() {
        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);
        fs::create_dir_all(path.parent().expect("settings path has parent"))
            .expect("create settings dir");
        fs::write(&path, "[library]\npath = \"/music\"\n").expect("write settings");

        let settings = store.load_settings().expect("settings load");

        assert_eq!(
            settings.encoding,
            EncodingSettings::default(),
            "missing section must fall back to the FLAC default"
        );
        assert_eq!(settings.encoding.cd_profile, CdEncodingProfile::Flac);
        assert_eq!(settings.encoding.cd_read_mode, CdReadMode::Balanced);

        let root = path
            .parent()
            .and_then(|parent| parent.parent())
            .expect("test path has two parents");
        fs::remove_dir_all(root).expect("remove test settings directory");
    }

    #[test]
    fn toml_settings_store_defaults_background_jobs_when_section_missing() {
        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);
        fs::create_dir_all(path.parent().expect("settings path has parent"))
            .expect("create settings dir");
        fs::write(&path, "[library]\npath = \"/music\"\n").expect("write settings");

        let settings = store.load_settings().expect("settings load");

        assert_eq!(
            settings.background_jobs,
            BackgroundJobsSettings::default(),
            "missing section must fall back to Balanced default"
        );
        assert_eq!(
            settings.background_jobs.resource_usage,
            BackgroundResourceUsage::Balanced
        );

        let root = path
            .parent()
            .and_then(|parent| parent.parent())
            .expect("test path has two parents");
        fs::remove_dir_all(root).expect("remove test settings directory");
    }

    #[test]
    fn toml_settings_store_defaults_analysis_and_online_when_sections_missing() {
        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);
        fs::create_dir_all(path.parent().expect("settings path has parent"))
            .expect("create settings dir");
        fs::write(&path, "[library]\npath = \"/music\"\n").expect("write settings");

        let settings = store.load_settings().expect("settings load");

        assert_eq!(settings.analysis, AnalysisSettings::default());
        assert_eq!(settings.online, OnlineSettings::default());

        let root = path
            .parent()
            .and_then(|parent| parent.parent())
            .expect("test path has two parents");
        fs::remove_dir_all(root).expect("remove test settings directory");
    }

    #[test]
    fn toml_settings_store_save_publishes_durably_without_temp_litter() {
        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);
        let settings = UserSettings::with_library_path(Some(PathBuf::from("/music")));

        assert_eq!(store.save_settings(settings.clone()), Ok(()));
        // A successful return means the bytes are published and loadable...
        assert_eq!(store.load_settings(), Ok(settings));
        // ...and the staging temp file is gone, not orphaned beside it.
        assert_no_temp_litter(&path);

        remove_settings_tree(&path);
    }

    #[test]
    fn atomic_replace_failure_preserves_previous_file() {
        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);
        let good = UserSettings::with_library_path(Some(PathBuf::from("/music")));
        assert_eq!(store.save_settings(good.clone()), Ok(()));
        let published = fs::read(&path).expect("read published settings");

        // A write that fails midway (disk full, I/O error) must not touch
        // the already-published file: the bytes go to the temp sibling,
        // which is discarded before the rename ever happens.
        let outcome = atomic_replace(&path, |file| {
            file.write_all(b"# corrupt partial settings\n")?;
            Err(io::Error::other("injected write failure"))
        });
        assert!(outcome.is_err(), "injected failure must propagate");

        let after_failure = fs::read(&path).expect("read settings after failed save");
        assert_eq!(
            published, after_failure,
            "a failed save must not truncate or replace the last valid file"
        );
        assert_eq!(store.load_settings(), Ok(good));
        assert_no_temp_litter(&path);

        remove_settings_tree(&path);
    }

    #[test]
    fn saving_keeps_the_mode_the_user_gave_the_settings_file() {
        use std::os::unix::fs::PermissionsExt;
        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);
        let settings = UserSettings::with_library_path(Some(PathBuf::from("/music")));
        assert_eq!(store.save_settings(settings.clone()), Ok(()));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("restrict settings");

        assert_eq!(store.save_settings(settings), Ok(()));

        let mode = fs::metadata(&path)
            .expect("settings metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        remove_settings_tree(&path);
    }

    #[test]
    fn temporary_file_collision_is_retried_without_deleting_the_existing_entry() {
        let path = unique_settings_path();
        let parent = path.parent().expect("settings path has parent");
        fs::create_dir_all(parent).expect("create settings directory");
        let occupied = parent.join(".occupied.tmp");
        let available = parent.join(".available.tmp");
        fs::write(&occupied, b"belongs to another writer").expect("seed occupied temp path");
        let mut candidates = [occupied.clone(), available.clone()].into_iter();

        let (created_path, file) = create_temporary_sibling_file(|| {
            candidates.next().expect("enough temp-path candidates")
        })
        .expect("retry occupied temp path");
        drop(file);

        assert_eq!(created_path, available);
        assert_eq!(
            fs::read(&occupied).expect("occupied path survives"),
            b"belongs to another writer"
        );
        fs::remove_file(created_path).expect("remove created temp path");
        remove_settings_tree(&path);
    }

    fn assert_no_temp_litter(settings_path: &Path) {
        let dir = settings_path.parent().expect("settings path has parent");
        for entry in fs::read_dir(dir).expect("read settings directory") {
            let name = entry.expect("settings directory entry").file_name();
            assert!(
                !name.to_string_lossy().ends_with(".tmp"),
                "atomic write left a temp file behind: {}",
                name.to_string_lossy()
            );
        }
    }

    fn remove_settings_tree(path: &Path) {
        let root = path
            .parent()
            .and_then(Path::parent)
            .expect("test path has two parents");
        fs::remove_dir_all(root).expect("remove test settings directory");
    }

    #[test]
    fn equalizer_custom_presets_round_trip_and_old_settings_default_to_off() {
        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);
        assert!(
            !store
                .load_settings()
                .expect("dato de prueba válido")
                .equalizer
                .enabled
        );
        let mut settings = UserSettings::default();
        settings.playback.sound_check = true;
        settings.playback.crossfade = true;
        settings.playback.crossfade_seconds = 12;
        settings.equalizer.enabled = true;
        settings.equalizer.curve.preamp = -35;
        settings.equalizer.curve.bands[2] = 45;
        assert!(settings.equalizer.save_preset("Prueba"));
        store
            .save_settings(settings.clone())
            .expect("dato de prueba válido");
        assert_eq!(
            TomlSettingsStore::new(&path)
                .load_settings()
                .expect("dato de prueba válido"),
            settings
        );
        fs::remove_dir_all(
            path.parent()
                .expect("dato de prueba válido")
                .parent()
                .expect("dato de prueba válido"),
        )
        .expect("dato de prueba válido");
    }

    #[test]
    fn itunes_dj_settings_round_trip_and_normalize() {
        use super::{ItunesDjSettings, ItunesDjSource, SmartPlaylistId};

        let path = unique_settings_path();
        let store = TomlSettingsStore::new(&path);
        assert_eq!(
            store.load_settings().expect("ajustes iniciales").itunes_dj,
            ItunesDjSettings::default()
        );

        let mut settings = UserSettings {
            itunes_dj: ItunesDjSettings {
                source: ItunesDjSource::Playlist(PlaylistId::new(4).expect("id")),
                recent_count: 10,
                upcoming_count: 25,
                prefer_higher_rated: true,
            },
            ..UserSettings::default()
        };
        store
            .save_settings(settings.clone())
            .expect("guardar lista");
        assert_eq!(
            store.load_settings().expect("leer lista").itunes_dj,
            settings.itunes_dj
        );

        settings.itunes_dj.source =
            ItunesDjSource::SmartPlaylist(SmartPlaylistId::new(9).expect("id"));
        store
            .save_settings(settings.clone())
            .expect("guardar inteligente");
        assert_eq!(
            store.load_settings().expect("leer inteligente").itunes_dj,
            settings.itunes_dj
        );

        // Valores fuera de rango vuelven a los permitidos (0/5/10/15 y 10/15/25).
        let doc: super::SettingsDocument = toml::from_str(
            "[itunes_dj]\nrecent_count = 99\nupcoming_count = 3\nprefer_higher_rated = true\n",
        )
        .expect("toml");
        let normalized = doc.into_settings().itunes_dj;
        assert_eq!(normalized.recent_count, 5);
        assert_eq!(normalized.upcoming_count, 15);
        assert!(normalized.prefer_higher_rated);

        remove_settings_tree(&path);
    }

    // Sustain300e: la fila Álbumes sigue existiendo, así que su selección se conserva.
    #[test]
    fn an_albums_selection_is_kept_and_view_as_defaults_to_list() {
        let doc: super::SettingsDocument = toml::from_str(
            "[ui]
albums_cover_flow = true
[ui.sidebar_selection]
kind = \"albums\"
",
        )
        .expect("toml");
        let ui = doc.into_settings().ui;
        assert_eq!(ui.sidebar_selection, UiSidebarSelection::Albums);
        assert_eq!(ui.music_view_as, ViewAs::List);
        assert_eq!(ui.playlists_view_as, ViewAs::List);

        let alias_doc: super::SettingsDocument = toml::from_str(
            "[ui]\nmusic_view_as = \"carousel\"\nplaylists_view_as = \"cover_flow\"\n",
        )
        .expect("toml");
        let alias_ui = alias_doc.into_settings().ui;
        assert_eq!(alias_ui.music_view_as, ViewAs::CoverFlow);
        assert_eq!(alias_ui.playlists_view_as, ViewAs::CoverFlow);
    }

    fn unique_settings_path() -> PathBuf {
        // The process id and a monotonic process-wide counter, not the
        // wall clock: two tests running in parallel can read
        // `SystemTime::now()` at the same instant, collide on the
        // directory, and one's teardown (`remove_dir_all`) then nukes the
        // other's dir mid-write. The counter separates the tests of one
        // run, the process id separates concurrent runs.
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let unique_suffix = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir()
            .join(format!(
                "sustain_settings_test_{}_{unique_suffix}",
                std::process::id()
            ))
            .join("sustain")
            .join("settings.toml")
    }
}
