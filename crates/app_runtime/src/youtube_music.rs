// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Sustain300e: búsqueda, streaming de solo audio y descarga a la carpeta de
//! entrada para YouTube Music usando `yt-dlp` bajo demanda (sin cuentas ni
//! trabajo en reposo).

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

use serde_json::Value;
use sha2::{Digest, Sha256};
use sustain_domain::{
    PlayableId, PlaybackQueue, PlaybackQueueSource, PlaybackSource, TrackMetadata,
};

const DEFAULT_SEARCH_LIMIT: usize = 15;
const MAX_FILENAME_CHARS: usize = 120;

// Sustain300e: una petición pública por búsqueda, sin cookies ni claves privadas.
fn innertube(endpoint: &str, mut body: Value) -> Result<Value, YoutubeMusicError> {
    body["context"] = serde_json::json!({"client": {
        "clientName": "WEB_REMIX", "clientVersion": "1.20261123.01.00", "hl": "en", "gl": "US"
    }});
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(12)))
        .build()
        .into();
    agent
        .post(format!(
            "https://music.youtube.com/youtubei/v1/{endpoint}?prettyPrint=false"
        ))
        .header("Origin", "https://music.youtube.com")
        .send_json(&body)
        .and_then(|mut response| response.body_mut().read_json::<Value>())
        .map_err(|error| YoutubeMusicError::SearchFailed(error.to_string()))
}

fn clock_duration(text: &str) -> Option<Duration> {
    let parts: Vec<_> = text.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let mut seconds = 0u64;
    for (index, part) in parts.iter().enumerate() {
        let n = part.parse::<u64>().ok()?;
        if index > 0 && n >= 60 {
            return None;
        }
        seconds = seconds.checked_mul(60)?.checked_add(n)?;
    }
    Some(Duration::from_secs(seconds))
}

/// Sustain300e: parsea filas de búsqueda y navegación sin confundir menús con canciones.
pub fn parse_innertube_entries(value: &Value) -> Vec<YoutubeMusicEntry> {
    fn visit(value: &Value, entries: &mut Vec<YoutubeMusicEntry>) {
        if let Some(row) = value
            .get("musicResponsiveListItemRenderer")
            .or_else(|| value.get("musicTwoRowItemRenderer"))
        {
            if let Some(entry) = parse_music_row(row) {
                entries.push(entry);
            }
            return;
        }
        match value {
            Value::Object(map) => {
                for child in map.values() {
                    visit(child, entries);
                }
            }
            Value::Array(items) => {
                for child in items {
                    visit(child, entries);
                }
            }
            _ => {}
        }
    }
    let mut entries = Vec::new();
    visit(value, &mut entries);
    let mut seen = std::collections::HashSet::new();
    entries.retain(|entry| seen.insert(entry.video_id.clone()));
    entries
}

fn parse_music_row(row: &Value) -> Option<YoutubeMusicEntry> {
    let title_run = row
        .pointer("/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text/runs/0")
        .or_else(|| row.pointer("/title/runs/0"))?;
    let title = title_run.get("text")?.as_str()?.trim();
    if title.is_empty() {
        return None;
    }
    let video = row.pointer("/playlistItemData/videoId")
        .or_else(|| title_run.pointer("/navigationEndpoint/watchEndpoint/videoId"))
        .or_else(|| row.pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId"))
        .and_then(Value::as_str).filter(|id| is_youtube_video_id(id));
    let browse = row
        .pointer("/navigationEndpoint/browseEndpoint/browseId")
        .or_else(|| title_run.pointer("/navigationEndpoint/browseEndpoint/browseId"))
        .and_then(Value::as_str);
    let id = video.or(browse)?;
    let mut artist = Vec::new();
    let mut album = None;
    let mut duration = None;
    fn runs(value: &Value, out: &mut Vec<Value>) {
        if let Some(items) = value.get("runs").and_then(Value::as_array) {
            out.extend(items.iter().cloned());
            return;
        }
        match value {
            Value::Array(items) => {
                for item in items {
                    runs(item, out);
                }
            }
            Value::Object(map) => {
                for item in map.values() {
                    runs(item, out);
                }
            }
            _ => {}
        }
    }
    let mut metadata_runs = Vec::new();
    if let Some(columns) = row.get("flexColumns").and_then(Value::as_array) {
        for column in columns.iter().skip(1) {
            runs(column, &mut metadata_runs);
        }
    }
    for key in ["fixedColumns", "subtitle"] {
        if let Some(value) = row.get(key) {
            runs(value, &mut metadata_runs);
        }
    }
    for run in metadata_runs {
        let text = run.get("text").and_then(Value::as_str).unwrap_or_default();
        let linked = run
            .pointer("/navigationEndpoint/browseEndpoint/browseId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if linked.starts_with("UC") || linked.starts_with("MPLA") {
            if !artist.contains(&text.to_owned()) {
                artist.push(text.to_owned());
            }
        } else if linked.starts_with("MPRE") {
            album = Some(text.to_owned());
        }
        if let Some(parsed) = clock_duration(text) {
            duration = Some(parsed);
        }
    }
    if video.is_none() && (id.starts_with("UC") || id.starts_with("MPLA")) {
        artist = vec![title.to_owned()];
    }
    if id.starts_with("MPRE") {
        album = Some(title.to_owned());
    }
    let thumbnail_url = row
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail")
        .or_else(|| row.pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail"))
        .and_then(extract_thumbnail_url)
        .or_else(|| video.map(|id| format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")));
    Some(YoutubeMusicEntry {
        video_id: id.to_owned(),
        title: title.to_owned(),
        artist: artist.join(", "),
        album,
        duration,
        thumbnail_url,
        watch_url: if video.is_some() {
            format!("https://music.youtube.com/watch?v={id}")
        } else {
            format!("https://music.youtube.com/browse/{id}")
        },
    })
}

fn search_innertube(
    query: &str,
    kind: YoutubeMusicSearchKind,
) -> Result<Vec<YoutubeMusicEntry>, YoutubeMusicError> {
    let (endpoint, body) = if let Some(id) = query.strip_prefix("https://music.youtube.com/browse/")
    {
        ("browse", serde_json::json!({"browseId": id}))
    } else {
        let filter = match kind {
            YoutubeMusicSearchKind::Songs => "II",
            YoutubeMusicSearchKind::Albums => "IY",
            YoutubeMusicSearchKind::Artists => "Ig",
        };
        (
            "search",
            serde_json::json!({"query": query, "params": format!("EgWKAQ{filter}AWoMEA4QChADEAQQCRAF")}),
        )
    };
    Ok(parse_innertube_entries(&innertube(endpoint, body)?)
        .into_iter()
        .take(30)
        .collect())
}

/// Filtro de búsqueda en YouTube Music.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum YoutubeMusicSearchKind {
    #[default]
    Songs,
    Albums,
    Artists,
}

/// Resultado público devuelto por `yt-dlp` para YouTube Music.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct YoutubeMusicEntry {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration: Option<Duration>,
    pub thumbnail_url: Option<String>,
    pub watch_url: String,
}

/// Pista de YouTube Music cargada en la sesión actual de reproducción.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlayingYoutubeMusic {
    pub id: u64,
    pub entry: YoutubeMusicEntry,
    pub stream_url: String,
    pub metadata: TrackMetadata,
}

/// Errores de búsqueda, resolución de stream o descarga de YouTube Music.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum YoutubeMusicError {
    EmptyQuery,
    YtDlpUnavailable,
    SearchFailed(String),
    StreamResolutionFailed(String),
    DownloadFailed(String),
    IncomingDirUnavailable(String),
}

impl YoutubeMusicEntry {
    /// Metadatos para el LCD, la cola y MPRIS/scrobble.
    pub fn to_track_metadata(&self) -> TrackMetadata {
        TrackMetadata {
            title: Some(self.title.clone()),
            artist: (!self.artist.trim().is_empty()).then(|| self.artist.clone()),
            album: self
                .album
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(ToOwned::to_owned),
            duration: self.duration,
            ..TrackMetadata::default()
        }
    }
}

/// Ruta al binario `yt-dlp` (prioriza `/usr/local/bin/yt-dlp` como en la 300e).
pub fn yt_dlp_binary() -> PathBuf {
    let local = Path::new("/usr/local/bin/yt-dlp");
    if local.is_file() {
        local.to_path_buf()
    } else {
        PathBuf::from("yt-dlp")
    }
}

/// Construye la URL de búsqueda de YouTube Music (`music.youtube.com/search?q=...`)
/// con la pestaña correspondiente (Canciones, Álbumes o Artistas).
pub fn build_music_search_url(query: &str, kind: YoutubeMusicSearchKind) -> String {
    let encoded = percent_encode_query(query.trim());
    let fragment = match kind {
        YoutubeMusicSearchKind::Songs => "songs",
        YoutubeMusicSearchKind::Albums => "albums",
        YoutubeMusicSearchKind::Artists => "artists",
    };
    format!("https://music.youtube.com/search?q={encoded}#{fragment}")
}

fn percent_encode_query(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            _ => {
                use std::fmt::Write as _;
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

/// Construye los argumentos de `yt-dlp` para buscar primero en el catálogo de
/// YouTube Music (`https://music.youtube.com/search?q=...`) o consultar una URL
/// pública de YouTube / YouTube Music.
pub fn build_search_args(
    query: &str,
    kind: YoutubeMusicSearchKind,
    limit: usize,
) -> Result<Vec<String>, YoutubeMusicError> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Err(YoutubeMusicError::EmptyQuery);
    }
    let limit = limit.clamp(1, 30);
    let target = if is_supported_youtube_url(trimmed) {
        trimmed.to_owned()
    } else {
        build_music_search_url(trimmed, kind)
    };
    Ok(yt_dlp_flat_search_args(target, limit))
}

/// Argumentos de respaldo con `ytsearch` si la búsqueda directa en
/// `music.youtube.com` no devuelve resultados o falla.
pub fn build_fallback_search_args(
    query: &str,
    kind: YoutubeMusicSearchKind,
    limit: usize,
) -> Result<Vec<String>, YoutubeMusicError> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Err(YoutubeMusicError::EmptyQuery);
    }
    let limit = limit.clamp(1, 30);
    let qualified = match kind {
        YoutubeMusicSearchKind::Songs => format!("{trimmed} topic"),
        YoutubeMusicSearchKind::Albums => format!("{trimmed} album"),
        YoutubeMusicSearchKind::Artists => format!("{trimmed} artist"),
    };
    Ok(yt_dlp_flat_search_args(
        format!("ytsearch{limit}:{qualified}"),
        limit,
    ))
}

fn yt_dlp_flat_search_args(target: String, limit: usize) -> Vec<String> {
    vec![
        "--dump-json".to_owned(),
        "--flat-playlist".to_owned(),
        "--skip-download".to_owned(),
        "--no-warnings".to_owned(),
        "--playlist-end".to_owned(),
        limit.to_string(),
        target,
    ]
}

#[derive(Clone, Debug)]
struct ParsedCandidate {
    entry: YoutubeMusicEntry,
    is_music_youtube: bool,
    is_topic_channel: bool,
    has_explicit_artist: bool,
    is_non_catalog_video: bool,
}

/// Parsea la salida JSONL de `yt-dlp --dump-json --flat-playlist`, priorizando
/// el catálogo de YouTube Music y filtrando videos de letra/en vivo/fan salvo
/// que no haya otra cosa.
pub fn parse_yt_dlp_search_jsonl(stdout: &str) -> Vec<YoutubeMusicEntry> {
    parse_yt_dlp_search_jsonl_for_query(stdout, "")
}

/// Igual que [`parse_yt_dlp_search_jsonl`], teniendo en cuenta la consulta del
/// usuario para no descartar resultados si pidió explícitamente "en vivo" o "letra".
pub fn parse_yt_dlp_search_jsonl_for_query(stdout: &str, query: &str) -> Vec<YoutubeMusicEntry> {
    let query_lower = query.to_lowercase();
    let mut candidates = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();

    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        if let Some(candidate) = parse_yt_dlp_candidate(&value, &query_lower)
            && seen_ids.insert(candidate.entry.video_id.clone())
        {
            candidates.push(candidate);
        }
    }

    rank_and_filter_candidates(candidates)
}

fn rank_and_filter_candidates(candidates: Vec<ParsedCandidate>) -> Vec<YoutubeMusicEntry> {
    let (mut clean, mut fallback): (Vec<_>, Vec<_>) = candidates
        .into_iter()
        .partition(|candidate| !candidate.is_non_catalog_video);

    let chosen = if !clean.is_empty() {
        &mut clean
    } else {
        &mut fallback
    };

    chosen.sort_by_key(|candidate| std::cmp::Reverse(catalog_score(candidate)));
    chosen.drain(..).map(|candidate| candidate.entry).collect()
}

fn catalog_score(candidate: &ParsedCandidate) -> i32 {
    let mut score = 0;
    if candidate.is_music_youtube {
        score += 50;
    }
    if candidate.entry.album.is_some() {
        score += 30;
    }
    if candidate.is_topic_channel {
        score += 25;
    }
    if candidate.has_explicit_artist {
        score += 20;
    }
    if !candidate.is_non_catalog_video {
        score += 20;
    } else {
        score -= 40;
    }
    score
}

fn parse_yt_dlp_candidate(value: &Value, query_lower: &str) -> Option<ParsedCandidate> {
    let id = value
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())?
        .to_owned();
    let raw_title = value
        .get("track")
        .and_then(Value::as_str)
        .or_else(|| value.get("title").and_then(Value::as_str))
        .map(str::trim)
        .filter(|title| !title.is_empty())?;
    let (artist, has_explicit_artist, is_topic_channel) = extract_official_artist(value);
    let album = extract_album(value);
    let duration = parse_duration_seconds(value.get("duration"));
    let thumbnail_url = extract_thumbnail_url(value).or_else(|| {
        is_youtube_video_id(&id).then(|| format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"))
    });
    let is_music_youtube = is_music_youtube_source(value);
    let watch_url = extract_watch_url(value, &id);
    let is_non_catalog_video =
        is_non_catalog_video_title(raw_title, query_lower) && !is_music_youtube && album.is_none();

    Some(ParsedCandidate {
        entry: YoutubeMusicEntry {
            video_id: id,
            title: raw_title.to_owned(),
            artist,
            album,
            duration,
            thumbnail_url,
            watch_url,
        },
        is_music_youtube,
        is_topic_channel,
        has_explicit_artist,
        is_non_catalog_video,
    })
}

fn extract_official_artist(value: &Value) -> (String, bool, bool) {
    if let Some(artist) = value
        .get("artist")
        .and_then(Value::as_str)
        .map(clean_artist_name)
        .filter(|name| !name.is_empty())
    {
        return (artist, true, false);
    }
    if let Some(artists) = value.get("artists").and_then(Value::as_array) {
        let joined: Vec<String> = artists
            .iter()
            .filter_map(Value::as_str)
            .map(clean_artist_name)
            .filter(|name| !name.is_empty())
            .collect();
        if !joined.is_empty() {
            return (joined.join(", "), true, false);
        }
    }
    if let Some(creator) = value
        .get("creator")
        .and_then(Value::as_str)
        .map(clean_artist_name)
        .filter(|name| !name.is_empty())
    {
        return (creator, true, false);
    }

    let raw_channel = value
        .get("uploader")
        .and_then(Value::as_str)
        .or_else(|| value.get("channel").and_then(Value::as_str))
        .map(str::trim)
        .unwrap_or_default();
    let is_topic = raw_channel.ends_with(" - Topic") || raw_channel.ends_with(" - Tema");
    (clean_artist_name(raw_channel), false, is_topic)
}

fn clean_artist_name(raw: &str) -> String {
    let trimmed = raw.trim();
    for suffix in [" - Topic", " - Tema"] {
        if let Some(stripped) = trimmed.strip_suffix(suffix) {
            return stripped.trim().to_owned();
        }
    }
    trimmed.to_owned()
}

fn extract_album(value: &Value) -> Option<String> {
    value
        .get("album")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|album| !album.is_empty())
        .map(ToOwned::to_owned)
}

fn is_music_youtube_source(value: &Value) -> bool {
    for key in ["webpage_url", "url", "original_url"] {
        if let Some(url) = value.get(key).and_then(Value::as_str)
            && url.to_ascii_lowercase().contains("music.youtube.com/")
        {
            return true;
        }
    }
    for key in ["ie_key", "extractor", "extractor_key"] {
        if let Some(ext) = value.get(key).and_then(Value::as_str)
            && ext.to_ascii_lowercase().contains("youtubemusic")
        {
            return true;
        }
    }
    false
}

fn is_non_catalog_video_title(title: &str, query_lower: &str) -> bool {
    let lower = title.to_lowercase();
    let lyric_markers = [
        "letra",
        "lyric",
        "lyrics",
        "karaoke",
        "subtitulad",
        "sub español",
        "sub. español",
        "traducida",
    ];
    if lyric_markers
        .iter()
        .any(|marker| lower.contains(marker) && !query_lower.contains(marker))
    {
        return true;
    }

    let live_markers = [
        "en vivo",
        "(live",
        "[live",
        "live at",
        "live version",
        "dvd",
        "concierto",
        "concert",
        "recital",
        "unplugged",
    ];
    if live_markers
        .iter()
        .any(|marker| lower.contains(marker) && !query_lower.contains(marker))
    {
        return true;
    }

    let video_or_fan_markers = [
        "video oficial",
        "official video",
        "official music video",
        "music video",
        "videoclip",
        "video clip",
        "fan made",
        "fanmade",
        "fan video",
        "reaccion",
        "reacción",
        "reaction",
        "tributo",
    ];
    video_or_fan_markers
        .iter()
        .any(|marker| lower.contains(marker) && !query_lower.contains(marker))
}

fn parse_duration_seconds(value: Option<&Value>) -> Option<Duration> {
    let seconds = value.and_then(|v| {
        v.as_u64().or_else(|| {
            v.as_f64()
                .filter(|f| f.is_finite() && *f > 0.0)
                .map(|f| f.round() as u64)
        })
    })?;
    (seconds > 0).then(|| Duration::from_secs(seconds))
}

fn extract_thumbnail_url(value: &Value) -> Option<String> {
    if let Some(url) = value
        .get("thumbnail")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
    {
        return Some(url.to_owned());
    }
    let thumbnails = value.get("thumbnails").and_then(Value::as_array)?;
    thumbnails
        .iter()
        .rev()
        .filter_map(|item| item.get("url").and_then(Value::as_str))
        .map(str::trim)
        .find(|u| u.starts_with("https://") || u.starts_with("http://"))
        .map(ToOwned::to_owned)
}

fn extract_watch_url(value: &Value, id: &str) -> String {
    if is_youtube_video_id(id) {
        return format!("https://music.youtube.com/watch?v={id}");
    }
    if let Some(url) = value
        .get("webpage_url")
        .and_then(Value::as_str)
        .or_else(|| value.get("url").and_then(Value::as_str))
        .map(str::trim)
        .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
    {
        return url.to_owned();
    }
    format!("https://music.youtube.com/watch?v={id}")
}

fn is_youtube_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn is_supported_youtube_url(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://"))
        && (lower.contains("youtube.com/") || lower.contains("youtu.be/"))
}

/// Parsea la URL directa de solo audio devuelta por `yt-dlp -g`.
pub fn parse_stream_url_output(stdout: &str) -> Result<String, YoutubeMusicError> {
    stdout
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("https://") || line.starts_with("http://"))
        .map(ToOwned::to_owned)
        .ok_or_else(|| {
            YoutubeMusicError::StreamResolutionFailed("No audio stream URL returned".to_owned())
        })
}

/// Nombre de archivo seguro para guardar en la carpeta de canciones nuevas.
pub fn incoming_filename(entry: &YoutubeMusicEntry, extension: &str) -> String {
    let ext = sanitize_component(extension).to_ascii_lowercase();
    let ext = if ext.is_empty() { "m4a" } else { ext.as_str() };
    let artist = sanitize_component(&entry.artist);
    let title = sanitize_component(&entry.title);
    let stem = match (artist.is_empty(), title.is_empty()) {
        (false, false) => format!("{artist} - {title}"),
        (true, false) => title,
        (false, true) => artist,
        (true, true) => sanitize_component(&entry.video_id),
    };
    let stem: String = stem.chars().take(MAX_FILENAME_CHARS).collect();
    let stem = stem.trim().trim_end_matches('.');
    let stem = if stem.is_empty() {
        "youtube-music"
    } else {
        stem
    };
    format!("{stem}.{ext}")
}

fn sanitize_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = false;
    for ch in raw.chars() {
        let invalid =
            ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|');
        if invalid || ch.is_whitespace() {
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out.trim().to_owned()
}

/// Calcula una ruta disponible dentro de `dir` sin sobrescribir archivos existentes.
pub fn unique_destination_path(dir: &Path, filename: &str) -> PathBuf {
    let candidate = dir.join(filename);
    if !candidate.exists() {
        return candidate;
    }
    let path = Path::new(filename);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("youtube-music");
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("m4a");
    for index in 2..=999 {
        let next = dir.join(format!("{stem} ({index}).{ext}"));
        if !next.exists() {
            return next;
        }
    }
    dir.join(format!("{stem}-{}.{}", std::process::id(), ext))
}

fn run_yt_dlp_search(
    args: &[String],
    query: &str,
) -> Result<Vec<YoutubeMusicEntry>, YoutubeMusicError> {
    let output = Command::new(yt_dlp_binary())
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                YoutubeMusicError::YtDlpUnavailable
            } else {
                YoutubeMusicError::SearchFailed(error.to_string())
            }
        })?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(YoutubeMusicError::SearchFailed(detail));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_yt_dlp_search_jsonl_for_query(&stdout, query))
}

/// Busca en YouTube Music ejecutando `yt-dlp` bajo demanda.
/// Usa primero `https://music.youtube.com/search?q=...` y solo recurre a
/// `ytsearch` si la búsqueda en YouTube Music falla o no devuelve resultados.
pub fn search_youtube_music(
    query: &str,
    kind: YoutubeMusicSearchKind,
) -> Result<Vec<YoutubeMusicEntry>, YoutubeMusicError> {
    let args = build_search_args(query, kind, DEFAULT_SEARCH_LIMIT)?;
    if (!is_supported_youtube_url(query.trim()) || query.contains("/browse/"))
        && let Ok(entries) = search_innertube(query.trim(), kind)
        && !entries.is_empty()
    {
        return Ok(entries);
    }
    let primary = run_yt_dlp_search(&args, query);
    if is_supported_youtube_url(query.trim()) {
        return primary;
    }
    match primary {
        Ok(entries) if !entries.is_empty() => Ok(entries),
        Err(YoutubeMusicError::YtDlpUnavailable) => Err(YoutubeMusicError::YtDlpUnavailable),
        primary_result => {
            let fallback_args = build_fallback_search_args(query, kind, DEFAULT_SEARCH_LIMIT)?;
            match run_yt_dlp_search(&fallback_args, query) {
                Ok(entries) if !entries.is_empty() => Ok(entries),
                Ok(_) => primary_result.or_else(|_| Ok(Vec::new())),
                Err(_) => primary_result,
            }
        }
    }
}

/// Resuelve la URL directa de solo audio para streaming con `yt-dlp -f bestaudio/best -g`.
pub fn resolve_youtube_music_stream(watch_url: &str) -> Result<String, YoutubeMusicError> {
    resolve_audio_details(watch_url).map(|(url, _)| url)
}

// Sustain300e: resolver y completar metadatos en la misma extracción, fuera de GTK.
fn resolve_audio_details(watch_url: &str) -> Result<(String, Value), YoutubeMusicError> {
    let trimmed = watch_url.trim();
    if !is_supported_youtube_url(trimmed) {
        return Err(YoutubeMusicError::StreamResolutionFailed(
            "Invalid YouTube URL".to_owned(),
        ));
    }
    let output = Command::new(yt_dlp_binary())
        .args([
            "-f",
            "bestaudio/best",
            "--dump-single-json",
            "--skip-download",
            "--no-playlist",
            "--no-warnings",
            trimmed,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                YoutubeMusicError::YtDlpUnavailable
            } else {
                YoutubeMusicError::StreamResolutionFailed(error.to_string())
            }
        })?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(YoutubeMusicError::StreamResolutionFailed(detail));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let value: Value = serde_json::from_str(&stdout)
        .map_err(|error| YoutubeMusicError::StreamResolutionFailed(error.to_string()))?;
    let url = value
        .get("url")
        .and_then(Value::as_str)
        .ok_or_else(|| YoutubeMusicError::StreamResolutionFailed("No audio URL".to_owned()))?;
    Ok((parse_stream_url_output(url)?, value))
}

fn merge_details(mut entry: YoutubeMusicEntry, value: &Value) -> YoutubeMusicEntry {
    if let Some(details) = parse_yt_dlp_candidate(value, "")
        && details.entry.video_id == entry.video_id
    {
        let details = details.entry;
        // Sustain300e: si el catálogo ya dio artista y álbum, se respeta: «artist» de yt-dlp suele traer
        // también a los compositores y eso iría al LCD y al scrobble.
        if !details.artist.is_empty()
            && (entry.artist.is_empty()
                || (entry.album.is_none()
                    && (value.get("artist").is_some() || value.get("artists").is_some())))
        {
            entry.artist = details.artist;
        }
        entry.album = details.album.or(entry.album);
        entry.duration = details.duration.or(entry.duration);
        entry.thumbnail_url = entry.thumbnail_url.or(details.thumbnail_url);
    }
    entry
}

// Sustain300e: yt-dlp separa estos argumentos con shlex; no se ejecuta un shell.
fn download_metadata_args(entry: &YoutubeMusicEntry) -> Vec<String> {
    let mut args = String::from("Metadata+ffmpeg_o:");
    for (key, value) in [
        ("title", entry.title.as_str()),
        ("artist", entry.artist.as_str()),
        ("album", entry.album.as_deref().unwrap_or_default()),
    ] {
        if !value.trim().is_empty() {
            args.push_str(&format!(
                " -metadata '{}={}'",
                key,
                value.replace('\'', "'\"'\"'")
            ));
        }
    }
    if args == "Metadata+ffmpeg_o:" {
        Vec::new()
    } else {
        vec!["--postprocessor-args".to_owned(), args]
    }
}

/// Resuelve audio y metadatos para LCD, MPRIS y cola con una sola extracción.
pub fn resolve_youtube_music_entry(
    entry: YoutubeMusicEntry,
) -> Result<(YoutubeMusicEntry, String), YoutubeMusicError> {
    let (url, value) = resolve_audio_details(&entry.watch_url)?;
    let entry = merge_details(entry, &value);
    // Sustain300e: este resolver se ejecuta fuera de GTK; un fallo de portada no impide escuchar.
    if let Some(thumbnail) = entry.thumbnail_url.as_deref() {
        let _ = fetch_thumbnail_bytes(thumbnail);
    }
    Ok((entry, url))
}

/// Descarga el audio de `entry` a la carpeta de entrada de canciones nuevas
/// (`incoming_dir`), nunca directo a la biblioteca.
pub fn download_youtube_music_to_incoming(
    entry: &YoutubeMusicEntry,
    incoming_dir: &Path,
) -> Result<PathBuf, YoutubeMusicError> {
    if !is_supported_youtube_url(&entry.watch_url) {
        return Err(YoutubeMusicError::DownloadFailed(
            "Invalid YouTube URL".to_owned(),
        ));
    }
    fs::create_dir_all(incoming_dir)
        .map_err(|error| YoutubeMusicError::IncomingDirUnavailable(error.to_string()))?;
    let staging = tempfile::tempdir()
        .map_err(|error| YoutubeMusicError::DownloadFailed(error.to_string()))?;
    let template = staging.path().join("track.%(ext)s");
    // Sustain300e: la extracción de descarga proporciona también los datos finales.
    let output = Command::new(yt_dlp_binary())
        .args([
            "-f",
            "bestaudio[ext=m4a]/bestaudio/best",
            "--no-playlist",
            "--no-warnings",
            "--add-metadata",
            "--embed-thumbnail",
            "--print-json",
            "--output",
        ])
        .arg(&template)
        .args(download_metadata_args(entry))
        .arg(&entry.watch_url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                YoutubeMusicError::YtDlpUnavailable
            } else {
                YoutubeMusicError::DownloadFailed(error.to_string())
            }
        })?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(YoutubeMusicError::DownloadFailed(detail));
    }
    let details = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .next_back();
    let completed = details
        .as_ref()
        .map(|value| merge_details(entry.clone(), value));
    let entry = completed.as_ref().unwrap_or(entry);
    let downloaded = fs::read_dir(staging.path())
        .map_err(|error| YoutubeMusicError::DownloadFailed(error.to_string()))?
        .filter_map(Result::ok)
        .map(|item| item.path())
        .find(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| {
                        matches!(ext, "m4a" | "webm" | "opus" | "mp3" | "ogg" | "mp4")
                    })
        })
        .ok_or_else(|| {
            YoutubeMusicError::DownloadFailed("No audio file produced by yt-dlp".to_owned())
        })?;
    let ext = downloaded
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("m4a");
    let filename = incoming_filename(entry, ext);
    let destination = unique_destination_path(incoming_dir, &filename);
    if fs::rename(&downloaded, &destination).is_err() {
        fs::copy(&downloaded, &destination)
            .map_err(|error| YoutubeMusicError::DownloadFailed(error.to_string()))?;
        let _ = fs::remove_file(&downloaded);
    }
    Ok(destination)
}

/// Descarga y cachea la carátula bajo demanda (al buscar o resolver audio,
/// sin trabajo en reposo). Limitado a 2 MiB y 8 s.
pub fn fetch_thumbnail_bytes(url: &str) -> Option<Vec<u8>> {
    let path = youtube_music_artwork_path(url)?;
    cached_thumbnail(&path, || download_thumbnail_bytes(url))
}

/// Sustain300e: archivo compartido por búsqueda, LCD, minirreproductor y MPRIS.
/// Solo calcula la ruta; la descarga corresponde al trabajador del resolver.
pub fn youtube_music_artwork_path(url: &str) -> Option<PathBuf> {
    let url = url.trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return None;
    }
    let key: String = Sha256::digest(url.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Some(
        directories::BaseDirs::new()?
            .cache_dir()
            .join("sustain/youtube-music-artwork")
            .join(format!("{key}.img")),
    )
}

const MAX_THUMBNAIL_BYTES: u64 = 2_097_152;

fn cached_thumbnail(path: &Path, fetch: impl FnOnce() -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    use std::io::{Read, Write};

    if let Ok(file) = fs::File::open(path) {
        let mut bytes = Vec::new();
        if file
            .take(MAX_THUMBNAIL_BYTES + 1)
            .read_to_end(&mut bytes)
            .is_ok()
            && !bytes.is_empty()
            && bytes.len() as u64 <= MAX_THUMBNAIL_BYTES
        {
            return Some(bytes);
        }
    }
    let bytes = fetch()?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_THUMBNAIL_BYTES {
        return None;
    }
    // Sustain300e: publicación atómica para búsquedas/reproducciones simultáneas.
    // Si no se puede escribir la caché, la búsqueda todavía puede mostrar los bytes.
    if let Some(dir) = path.parent()
        && fs::create_dir_all(dir).is_ok()
        && let Ok(mut temporary) = tempfile::NamedTempFile::new_in(dir)
        && temporary.write_all(&bytes).is_ok()
    {
        let _ = temporary.persist(path);
    }
    Some(bytes)
}

fn download_thumbnail_bytes(url: &str) -> Option<Vec<u8>> {
    use std::io::Read;

    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return None;
    }
    let mut child = Command::new("curl")
        .args([
            "-fsSL",
            "--proto",
            "=http,https",
            "--proto-redir",
            "=http,https",
            "--max-time",
            "8",
            "--max-filesize",
            "2097152",
            trimmed,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()?
        .take(MAX_THUMBNAIL_BYTES + 1)
        .read_to_end(&mut bytes);
    if read.is_err() || bytes.len() as u64 > MAX_THUMBNAIL_BYTES {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    if child.wait().ok()?.success() && !bytes.is_empty() {
        Some(bytes)
    } else {
        None
    }
}

impl crate::ApplicationRuntime {
    /// Devuelve la pista de YouTube Music registrada en la sesión con `id`.
    pub fn youtube_music_track(&self, id: u64) -> Option<&PlayingYoutubeMusic> {
        self.youtube_music_tracks.get(&id)
    }

    /// Reproduce en streaming de solo audio una pista de YouTube Music a través
    /// del reproductor normal (cola, LCD, MPRIS/scrobble).
    pub fn play_youtube_music(
        &mut self,
        entry: YoutubeMusicEntry,
        stream_url: String,
    ) -> crate::ApplicationRuntimeResult<PlayableId> {
        let id = self.register_youtube_music_track(entry, stream_url);
        let playable = PlayableId::YoutubeMusic { id };
        self.playback_queue = PlaybackQueue::new(
            PlaybackQueueSource::YoutubeMusic,
            vec![playable],
            playable,
            self.playback_queue.options(),
            0,
        );
        self.resume_youtube_music(id)?;
        Ok(playable)
    }

    /// Encola una pista de YouTube Music (siguiente o al final de la cola).
    pub fn enqueue_youtube_music(
        &mut self,
        entry: YoutubeMusicEntry,
        stream_url: String,
        play_next: bool,
    ) -> crate::ApplicationRuntimeResult<PlayableId> {
        if self.playback_queue.current_track_id().is_none() {
            return self.play_youtube_music(entry, stream_url);
        }
        let id = self.register_youtube_music_track(entry, stream_url);
        let playable = PlayableId::YoutubeMusic { id };
        if play_next {
            let _ = self.playback_queue.enqueue_after_current(&[playable]);
        } else {
            let _ = self.playback_queue.enqueue_at_end(&[playable]);
        }
        Ok(playable)
    }

    fn register_youtube_music_track(
        &mut self,
        entry: YoutubeMusicEntry,
        stream_url: String,
    ) -> u64 {
        self.next_youtube_music_id = self.next_youtube_music_id.saturating_add(1).max(1);
        let id = self.next_youtube_music_id;
        let metadata = entry.to_track_metadata();
        self.youtube_music_tracks.insert(
            id,
            PlayingYoutubeMusic {
                id,
                entry,
                stream_url,
                metadata,
            },
        );
        id
    }

    pub(crate) fn resume_youtube_music(&mut self, id: u64) -> crate::ApplicationRuntimeResult<()> {
        use crate::ApplicationRuntimeError as E;
        let stream_url = self
            .youtube_music_track(id)
            .ok_or(E::TrackUnavailable)?
            .stream_url
            .clone();
        self.settle_current_playing_session();
        self.apply_equalizer(None)?;
        let service = self.playback_service.as_ref().ok_or(E::PlaybackFailed)?;
        service
            .play_track(PlaybackSource::url(
                PlayableId::YoutubeMusic { id },
                stream_url,
            ))
            .map_err(|_| E::PlaybackFailed)?;
        self.playback_session = None;
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use sustain_domain::PlaybackState;

    fn synthetic_row(id: &str, browse: bool) -> Value {
        let endpoint = if browse {
            serde_json::json!({"browseEndpoint": {"browseId": id}})
        } else {
            serde_json::json!({"watchEndpoint": {"videoId": id}})
        };
        serde_json::json!({"musicResponsiveListItemRenderer": {
            "navigationEndpoint": endpoint,
            "flexColumns": [
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [
                    {"text": "Synthetic title", "navigationEndpoint": endpoint}
                ]}}},
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [
                    {"text": "Test Artist", "navigationEndpoint": {"browseEndpoint": {"browseId": "UCsynthetic"}}},
                    {"text": " • "},
                    {"text": "Test Album", "navigationEndpoint": {"browseEndpoint": {"browseId": "MPREsynthetic"}}},
                    {"text": " • "}, {"text": "3:21"}
                ]}}}
            ],
            "thumbnail": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [
                {"url": "https://example.test/small.jpg"}, {"url": "https://example.test/large.jpg"}
            ]}}}
        }})
    }

    #[test]
    fn cache_reuses_download_and_separates_urls() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("covers/test.img");
        let bytes = b"synthetic thumbnail".to_vec();
        assert_eq!(
            cached_thumbnail(&path, || Some(bytes.clone())),
            Some(bytes.clone())
        );
        assert_eq!(
            cached_thumbnail(&path, || panic!("no debe descargar de nuevo")),
            Some(bytes)
        );
        assert_ne!(
            youtube_music_artwork_path("https://example.test/a"),
            youtube_music_artwork_path("https://example.test/b")
        );
        assert_eq!(youtube_music_artwork_path("file:///tmp/cover"), None);
    }

    #[test]
    fn cache_rejects_empty_oversized_and_failed_downloads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cover.img");
        assert_eq!(cached_thumbnail(&path, || None), None);
        assert_eq!(cached_thumbnail(&path, || Some(Vec::new())), None);
        assert_eq!(
            cached_thumbnail(&path, || Some(vec![0; MAX_THUMBNAIL_BYTES as usize + 1])),
            None
        );
        assert!(!path.exists());
        let valid = vec![1; MAX_THUMBNAIL_BYTES as usize];
        assert_eq!(cached_thumbnail(&path, || Some(valid.clone())), Some(valid));
    }

    #[test]
    fn invalid_cached_file_is_replaced_and_failure_can_be_retried() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cover.img");
        fs::write(&path, []).unwrap();
        assert_eq!(cached_thumbnail(&path, || None), None);
        fs::write(&path, vec![0; MAX_THUMBNAIL_BYTES as usize + 1]).unwrap();
        assert_eq!(
            cached_thumbnail(&path, || Some(vec![1, 2, 3])),
            Some(vec![1, 2, 3])
        );
        assert_eq!(fs::read(&path).unwrap(), vec![1, 2, 3]);
    }

    #[test]
    fn innertube_search_and_browse_extract_metadata_and_deduplicate() {
        let song = synthetic_row("testSong001", false);
        let response = serde_json::json!({"contents": {"musicShelfRenderer": {"contents": [
            song.clone(), {}, song,
            synthetic_row("MPREsynthetic", true), synthetic_row("UCsynthetic", true)
        ]}}});
        let entries = parse_innertube_entries(&response);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].artist, "Test Artist");
        assert_eq!(entries[0].album.as_deref(), Some("Test Album"));
        assert_eq!(entries[0].duration, Some(Duration::from_secs(201)));
        assert_eq!(
            entries[0].thumbnail_url.as_deref(),
            Some("https://example.test/large.jpg")
        );
        assert_eq!(
            entries[0].watch_url,
            "https://music.youtube.com/watch?v=testSong001"
        );
        assert_eq!(
            entries[1].watch_url,
            "https://music.youtube.com/browse/MPREsynthetic"
        );
        assert_eq!(entries[2].artist, "Synthetic title");
        assert!(parse_innertube_entries(&serde_json::json!({"error": {}})).is_empty());
    }

    #[test]
    fn sparse_flat_results_get_thumbnail_and_playback_details() {
        let sparse = r#"{"_type":"url","id":"testSong001","ie_key":"Youtube","title":"Synthetic title","url":"https://music.youtube.com/watch?v=testSong001"}"#;
        let entries = parse_yt_dlp_search_jsonl(sparse);
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0].thumbnail_url.as_deref(),
            Some("https://i.ytimg.com/vi/testSong001/hqdefault.jpg")
        );
        let details = serde_json::json!({"id":"testSong001", "title":"Synthetic title",
            "artist":"Test Artist", "album":"Test Album", "duration":201});
        let completed = merge_details(entries[0].clone(), &details);
        let metadata = completed.to_track_metadata();
        assert_eq!(metadata.artist.as_deref(), Some("Test Artist"));
        assert_eq!(metadata.album.as_deref(), Some("Test Album"));
        assert_eq!(metadata.duration, Some(Duration::from_secs(201)));
        assert_eq!(
            merge_details(completed.clone(), &serde_json::json!({})),
            completed
        );
        let creditos = serde_json::json!({"id":"testSong001", "title":"Synthetic title",
            "artist":"Test Artist, Composer One, Composer Two"});
        assert_eq!(
            merge_details(completed.clone(), &creditos).artist,
            "Test Artist"
        );
        assert_eq!(clock_duration("1:02:03"), Some(Duration::from_secs(3723)));
        assert_eq!(clock_duration("3:99"), None);
        assert_eq!(clock_duration("2026"), None);
    }

    #[test]
    fn parse_yt_dlp_jsonl_extracts_song_album_artist_duration_and_thumbnail() {
        let jsonl = concat!(
            r#"{"id":"dQw4w9WgXcQ","title":"Never Gonna Give You Up","artist":"Rick Astley","album":"Whenever You Need Somebody","duration":213.4,"thumbnails":[{"url":"https://i.ytimg.com/vi/dQw4w9WgXcQ/default.jpg"},{"url":"https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg"}]}"#,
            "\n",
            r#"{"id":"abc12345678","title":"Solo Piano","uploader":"Chilly Gonzales","duration":185,"thumbnail":"https://lh3.googleusercontent.com/cover.jpg"}"#,
            "\n",
            "not-json\n",
            r#"{"id":"","title":"Sin id"}"#,
            "\n"
        );
        let entries = parse_yt_dlp_search_jsonl(jsonl);
        assert_eq!(entries.len(), 2);

        assert_eq!(entries[0].video_id, "dQw4w9WgXcQ");
        assert_eq!(entries[0].title, "Never Gonna Give You Up");
        assert_eq!(entries[0].artist, "Rick Astley");
        assert_eq!(
            entries[0].album.as_deref(),
            Some("Whenever You Need Somebody")
        );
        assert_eq!(entries[0].duration, Some(Duration::from_secs(213)));
        assert_eq!(
            entries[0].thumbnail_url.as_deref(),
            Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg")
        );
        assert_eq!(
            entries[0].watch_url,
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ"
        );

        assert_eq!(entries[1].artist, "Chilly Gonzales");
        assert_eq!(entries[1].album, None);
        assert_eq!(entries[1].duration, Some(Duration::from_secs(185)));
        assert_eq!(
            entries[1].thumbnail_url.as_deref(),
            Some("https://lh3.googleusercontent.com/cover.jpg")
        );
    }

    #[test]
    fn parse_yt_dlp_flat_playlist_real_output_example() {
        // Ejemplo realista mezclando YouTube Music oficial con videos de YouTube
        // (video oficial, DVD en vivo, video con letra, canal de fan):
        // prioriza el catálogo de música, limpia "- Topic", muestra álbum y artista oficial,
        // y filtra los videos de letra/en vivo/fan.
        let jsonl = concat!(
            r#"{"_type":"url","ie_key":"Youtube","id":"3y4m9xP8k2A","url":"https://www.youtube.com/watch?v=3y4m9xP8k2A","title":"Los Caligaris - Frijoles (Video Oficial)","duration":214.0,"channel":"PopArt Discos and Los Caligaris","uploader":"PopArt Discos","thumbnails":[{"url":"https://i.ytimg.com/vi/3y4m9xP8k2A/hq720.jpg"}]}"#,
            "\n",
            r#"{"_type":"url","ie_key":"Youtube","id":"fanLyric001","url":"https://www.youtube.com/watch?v=fanLyric001","title":"Frijoles-Los Caligaris- Video Con letra","duration":202,"channel":"Marco Mota","uploader":"Marco Mota"}"#,
            "\n",
            r#"{"_type":"url","ie_key":"Youtube","id":"dvdLive0002","url":"https://www.youtube.com/watch?v=dvdLive0002","title":"Los Caligaris - Frijoles (DVD El Show Más Feliz)","duration":210,"channel":"PopArt Discos","uploader":"PopArt Discos"}"#,
            "\n",
            r#"{"_type":"url","ie_key":"Youtube","id":"9kLm2nQ5v8B","url":"https://www.youtube.com/watch?v=9kLm2nQ5v8B","title":"Frijoles","duration":209,"channel":"Los Caligaris - Topic","uploader":"Los Caligaris - Topic","thumbnails":[{"url":"https://i.ytimg.com/vi/9kLm2nQ5v8B/hqdefault.jpg"}]}"#,
            "\n",
            r#"{"_type":"url","ie_key":"YoutubeMusic","id":"ytmSong0003","webpage_url":"https://music.youtube.com/watch?v=ytmSong0003","title":"Frijoles","artists":["Los Caligaris"],"album":"Bailarín Apocalíptico","duration":208,"thumbnails":[{"url":"https://lh3.googleusercontent.com/frijoles-cover"}]}"#,
            "\n"
        );
        let entries = parse_yt_dlp_search_jsonl_for_query(jsonl, "caligaris frijoles");
        assert_eq!(entries.len(), 2);

        // Primero: resultado directo del catálogo de YouTube Music con álbum y artista oficial
        assert_eq!(entries[0].video_id, "ytmSong0003");
        assert_eq!(entries[0].title, "Frijoles");
        assert_eq!(entries[0].artist, "Los Caligaris");
        assert_eq!(entries[0].album.as_deref(), Some("Bailarín Apocalíptico"));
        assert_eq!(entries[0].duration, Some(Duration::from_secs(208)));
        assert_eq!(
            entries[0].watch_url,
            "https://music.youtube.com/watch?v=ytmSong0003"
        );

        // Segundo: Art Track de canal "- Topic" con nombre de artista limpio
        assert_eq!(entries[1].video_id, "9kLm2nQ5v8B");
        assert_eq!(entries[1].title, "Frijoles");
        assert_eq!(entries[1].artist, "Los Caligaris");
        assert_eq!(entries[1].duration, Some(Duration::from_secs(209)));
    }

    #[test]
    fn keeps_lyric_or_live_videos_only_when_nothing_else_or_explicitly_requested() {
        let only_videos = concat!(
            r#"{"id":"fanLyric001","url":"https://www.youtube.com/watch?v=fanLyric001","title":"Frijoles (Video Con Letra)","uploader":"Marco Mota","duration":202}"#,
            "\n",
            r#"{"id":"live0000002","url":"https://www.youtube.com/watch?v=live0000002","title":"Frijoles (En Vivo)","uploader":"Los Caligaris","duration":215}"#,
            "\n"
        );
        let fallback = parse_yt_dlp_search_jsonl_for_query(only_videos, "caligaris frijoles");
        assert_eq!(fallback.len(), 2);

        let mixed = concat!(
            r#"{"id":"live0000002","url":"https://www.youtube.com/watch?v=live0000002","title":"Frijoles (En Vivo)","uploader":"Los Caligaris","duration":215}"#,
            "\n",
            r#"{"id":"ytmSong0003","webpage_url":"https://music.youtube.com/watch?v=ytmSong0003","title":"Frijoles","artists":["Los Caligaris"],"album":"Bailarín Apocalíptico","duration":208}"#,
            "\n"
        );
        let requested_live =
            parse_yt_dlp_search_jsonl_for_query(mixed, "caligaris frijoles en vivo");
        assert_eq!(requested_live.len(), 2);
    }

    #[test]
    fn build_search_args_handles_kinds_urls_and_empty_query() {
        assert_eq!(
            build_search_args("   ", YoutubeMusicSearchKind::Songs, 15),
            Err(YoutubeMusicError::EmptyQuery)
        );
        let songs = build_search_args("soda stereo", YoutubeMusicSearchKind::Songs, 10)
            .expect("songs args");
        assert_eq!(
            songs.last().map(String::as_str),
            Some("https://music.youtube.com/search?q=soda+stereo#songs")
        );

        let albums = build_search_args("canción animal", YoutubeMusicSearchKind::Albums, 10)
            .expect("albums args");
        assert_eq!(
            albums.last().map(String::as_str),
            Some("https://music.youtube.com/search?q=canci%C3%B3n+animal#albums")
        );

        let artists =
            build_search_args("cerati", YoutubeMusicSearchKind::Artists, 10).expect("artists args");
        assert_eq!(
            artists.last().map(String::as_str),
            Some("https://music.youtube.com/search?q=cerati#artists")
        );

        let fallback = build_fallback_search_args("cerati", YoutubeMusicSearchKind::Albums, 10)
            .expect("fallback args");
        assert_eq!(
            fallback.last().map(String::as_str),
            Some("ytsearch10:cerati album")
        );

        let direct = build_search_args(
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ",
            YoutubeMusicSearchKind::Songs,
            10,
        )
        .expect("url args");
        assert_eq!(
            direct.last().map(String::as_str),
            Some("https://music.youtube.com/watch?v=dQw4w9WgXcQ")
        );
    }

    #[test]
    fn parse_stream_url_and_safe_incoming_filename() {
        let url = parse_stream_url_output(
            "\nhttps://rr1---sn.googlevideo.com/videoplayback?mime=audio%2Fmp4\n",
        )
        .expect("stream url");
        assert!(url.starts_with("https://rr1---sn.googlevideo.com/"));
        assert!(parse_stream_url_output("not a url").is_err());

        let entry = YoutubeMusicEntry {
            video_id: "dQw4w9WgXcQ".to_owned(),
            title: "Track: Live / Remastered?".to_owned(),
            artist: "AC/DC".to_owned(),
            album: None,
            duration: Some(Duration::from_secs(200)),
            thumbnail_url: None,
            watch_url: "https://music.youtube.com/watch?v=dQw4w9WgXcQ".to_owned(),
        };
        assert_eq!(
            incoming_filename(&entry, "m4a"),
            "AC DC - Track Live Remastered.m4a"
        );

        let dir = tempfile::tempdir().expect("tempdir");
        let first = unique_destination_path(dir.path(), "song.m4a");
        assert_eq!(first, dir.path().join("song.m4a"));
        fs::write(&first, b"audio").expect("write");
        let second = unique_destination_path(dir.path(), "song.m4a");
        assert_eq!(second, dir.path().join("song (2).m4a"));
    }

    #[test]
    fn play_youtube_music_drives_normal_playback_queue_and_now_playing() {
        let mut runtime = crate::ApplicationRuntime::new()
            .with_playback_service(Box::new(sustain_playback::NullPlaybackService::new()));

        let entry = YoutubeMusicEntry {
            video_id: "dQw4w9WgXcQ".to_owned(),
            title: "De Música Ligera".to_owned(),
            artist: "Soda Stereo".to_owned(),
            album: Some("Canción Animal".to_owned()),
            duration: Some(Duration::from_secs(212)),
            thumbnail_url: None,
            watch_url: "https://music.youtube.com/watch?v=dQw4w9WgXcQ".to_owned(),
        };
        let stream_url = "https://rr1---sn.googlevideo.com/audio.m4a".to_owned();
        let playable = runtime
            .play_youtube_music(entry.clone(), stream_url)
            .expect("play");

        assert_eq!(
            runtime.playback_state(),
            PlaybackState::Playing {
                track_id: playable,
                position: Duration::ZERO,
            }
        );

        let now_playing = runtime.now_playing();
        assert!(matches!(
            now_playing.item,
            Some(crate::NowPlayingItem::YoutubeMusic(_))
        ));
        if let Some(crate::NowPlayingItem::YoutubeMusic(playing)) = now_playing.item {
            assert_eq!(playing.entry.title, "De Música Ligera");
            assert_eq!(playing.metadata.artist.as_deref(), Some("Soda Stereo"));
            assert_eq!(playing.metadata.album.as_deref(), Some("Canción Animal"));
            assert_eq!(playing.metadata.duration, Some(Duration::from_secs(212)));
        }

        let second_entry = YoutubeMusicEntry {
            video_id: "abc12345678".to_owned(),
            title: "Persiana Americana".to_owned(),
            artist: "Soda Stereo".to_owned(),
            album: Some("Signos".to_owned()),
            duration: Some(Duration::from_secs(291)),
            thumbnail_url: None,
            watch_url: "https://music.youtube.com/watch?v=abc12345678".to_owned(),
        };
        let queued = runtime
            .enqueue_youtube_music(
                second_entry,
                "https://rr1---sn.googlevideo.com/audio2.m4a".to_owned(),
                false,
            )
            .expect("enqueue");
        assert_eq!(runtime.playback_queue.upcoming_track_ids(), vec![queued]);
    }

    #[test]
    fn download_metadata_args_includes_title_artist_album_and_escapes_quotes() {
        let entry = YoutubeMusicEntry {
            video_id: "dQw4w9WgXcQ".to_owned(),
            title: "Don't Stop Me Now".to_owned(),
            artist: "Queen".to_owned(),
            album: Some("Jazz".to_owned()),
            duration: Some(Duration::from_secs(209)),
            thumbnail_url: None,
            watch_url: "https://music.youtube.com/watch?v=dQw4w9WgXcQ".to_owned(),
        };
        let args = download_metadata_args(&entry);
        assert_eq!(
            args,
            vec![
                "--postprocessor-args".to_owned(),
                "Metadata+ffmpeg_o: -metadata 'title=Don'\"'\"'t Stop Me Now' -metadata 'artist=Queen' -metadata 'album=Jazz'".to_owned(),
            ]
        );

        let empty = YoutubeMusicEntry {
            video_id: "dQw4w9WgXcQ".to_owned(),
            title: "   ".to_owned(),
            artist: String::new(),
            album: None,
            duration: None,
            thumbnail_url: None,
            watch_url: "https://music.youtube.com/watch?v=dQw4w9WgXcQ".to_owned(),
        };
        assert!(download_metadata_args(&empty).is_empty());
    }
}
