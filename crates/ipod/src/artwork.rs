// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Album covers: the `iPod_Control/Artwork/ArtworkDB` catalogue and the
//! `.ithmb` files that hold the pixels.
//!
//! A cover is stored once per [`CoverFormat`] of the device, as
//! little-endian RGB565, in files named `F{format}_{n}.ithmb`. The
//! `ArtworkDB` lists images (`mhii`); each names, per format, the file,
//! offset and size of its pixels (`mhod` 2 → `mhni` → `mhod` 3). A track
//! reaches its image through the image id in its own record.
//!
//! On a device with sparse artwork, the tracks that share a cover share
//! one image. On older devices, the firmware looks a cover up by the track
//! that owns it, so each track with a cover has its own image; those
//! images still point at the cover's one copy of the pixels.
//!
//! The layout follows libgpod's writer (`db-artwork-writer.c`), with the
//! classic's F1061 geometry corrected; see `PROVENANCE.md`.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::{DynamicImage, ExtendedColorType, ImageEncoder, ImageFormat, RgbImage};
use sha2::{Digest, Sha256};
use sustain_artwork::decode_static_artwork;

use crate::model::{IpodGeniusMix, IpodTrack};
use crate::profile::{CLASSIC_GENIUS_MIX_COVER, CoverFormat, Family, Profile};
use crate::record::{Header, Open, Out, WriteError, u32_len};

/// Where the artwork catalogue lives, relative to the iPod's root.
pub const ARTWORK_DB_RELATIVE_PATH: &str = "iPod_Control/Artwork/ArtworkDB";
/// The directory of the catalogue and its `.ithmb` files.
pub const ARTWORK_DIRECTORY: &str = "iPod_Control/Artwork";

/// libgpod numbers images from 100.
const FIRST_IMAGE_ID: u32 = 0x64;
/// The largest `.ithmb` file Sustain writes. libgpod stops at 256 MB,
/// after reports of slow devices; Sustain stays well below, because a
/// whole file is rendered in memory before it is written.
const MAX_SHARD_BYTES: u32 = 32 * 1024 * 1024;
/// The prepared covers' JPEG quality, as for Pioneer covers.
const JPEG_QUALITY: u8 = 90;

// ---------------------------------------------------------------------
// Prepared covers
// ---------------------------------------------------------------------

/// A cover registered in a [`CoverSet`]: its place in the set, and the
/// size of the image it was prepared from, which the track record carries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CoverId {
    index: u32,
    source_bytes: u32,
}

impl CoverId {
    pub(crate) const fn source_bytes(self) -> u32 {
        self.source_bytes
    }
}

/// The distinct covers of a sync, each kept as a square JPEG at the edge
/// of the device's largest format, until the `.ithmb` files are rendered
/// from them. Identical source images are prepared once.
pub struct CoverSet {
    edge: u32,
    by_hash: HashMap<[u8; 32], CoverId>,
    covers: Vec<Vec<u8>>,
}

impl CoverSet {
    /// An empty set for covers of `edge` pixels ([`Profile::cover_edge`]).
    pub fn new(edge: u32) -> Self {
        Self {
            edge,
            by_hash: HashMap::new(),
            covers: Vec::new(),
        }
    }

    /// Register a track's embedded cover, returning its id, or `None` when
    /// the bytes are not an image Sustain can decode: the track then shows
    /// no cover.
    pub fn add(&mut self, encoded: &[u8]) -> Option<CoverId> {
        let hash: [u8; 32] = Sha256::digest(encoded).into();
        if let Some(&id) = self.by_hash.get(&hash) {
            return Some(id);
        }
        let source_bytes = u32::try_from(encoded.len()).ok()?;
        // Indices stay below `u32::MAX`, so the count fits too.
        let index = u32::try_from(self.covers.len())
            .ok()
            .filter(|&index| index < u32::MAX)?;
        let image = decode_static_artwork(encoded).ok()?;
        let prepared = prepare(&image, self.edge)?;
        let id = CoverId {
            index,
            source_bytes,
        };
        self.covers.push(prepared);
        self.by_hash.insert(hash, id);
        Some(id)
    }

    /// Sustain300e: registra una carátula ya preparada (JPEG cuadrado de `edge` × `edge`)
    /// desde la caché incremental, sin volver a abrir ni decodificar el archivo de audio.
    pub fn add_prepared(
        &mut self,
        hash: [u8; 32],
        source_bytes: u32,
        prepared: Vec<u8>,
    ) -> Option<CoverId> {
        if let Some(&id) = self.by_hash.get(&hash) {
            return Some(id);
        }
        let index = u32::try_from(self.covers.len())
            .ok()
            .filter(|&index| index < u32::MAX)?;
        let id = CoverId {
            index,
            source_bytes,
        };
        self.covers.push(prepared);
        self.by_hash.insert(hash, id);
        Some(id)
    }

    /// Sustain300e: devuelve `(source_bytes, prepared_jpeg)` asociado a `id`, para guardarlo en caché.
    pub fn prepared_entry(&self, id: CoverId) -> Option<(u32, &[u8])> {
        self.covers
            .get(id.index as usize)
            .map(|bytes| (id.source_bytes, bytes.as_slice()))
    }

    /// Sustain300e: lado en píxeles con el que se preparan las carátulas de este conjunto.
    pub fn edge(&self) -> u32 {
        self.edge
    }

    pub fn len(&self) -> usize {
        self.covers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.covers.is_empty()
    }

    fn count(&self) -> u32 {
        u32::try_from(self.covers.len()).expect("CoverSet::add bounds the count to 32 bits")
    }

    fn contains(&self, id: CoverId) -> bool {
        id.index < self.count()
    }
}

/// `image` fitted, centred, into an `edge` × `edge` square, as a JPEG.
/// Every cover format is square, so each is later a plain resize of it.
fn prepare(image: &DynamicImage, edge: u32) -> Option<Vec<u8>> {
    let fitted = image.resize(edge, edge, FilterType::Lanczos3).to_rgb8();
    let mut square = RgbImage::new(edge, edge);
    imageops::overlay(
        &mut square,
        &fitted,
        i64::from((edge - fitted.width()) / 2),
        i64::from((edge - fitted.height()) / 2),
    );
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY)
        .write_image(square.as_raw(), edge, edge, ExtendedColorType::Rgb8)
        .ok()?;
    Some(jpeg)
}

// ---------------------------------------------------------------------
// Images
// ---------------------------------------------------------------------

/// One `mhii`: an image id, the track it belongs to, and its cover.
struct Image {
    id: u32,
    song_dbid: u64,
    cover: CoverId,
}

/// The catalogue's images and, per track, the id of the image it shows (0
/// for none). The `iTunesDB` and the `ArtworkDB` are written from the same
/// table, so their links agree.
pub(crate) struct Images {
    images: Vec<Image>,
    pub(crate) track_links: Vec<u32>,
}

impl Images {
    pub(crate) fn new(tracks: &[IpodTrack], profile: Profile) -> Result<Self, WriteError> {
        let mut images: Vec<Image> = Vec::new();
        let mut track_links = vec![0; tracks.len()];
        if profile.cover_formats.is_empty() {
            return Ok(Self {
                images,
                track_links,
            });
        }
        let mut by_cover: HashMap<u32, u32> = HashMap::new();
        for (track, link) in tracks.iter().zip(&mut track_links) {
            let Some(cover) = track.cover else {
                continue;
            };
            if profile.sparse_artwork
                && let Some(&id) = by_cover.get(&cover.index)
            {
                *link = id;
                continue;
            }
            let id = u32_len(images.len())?
                .checked_add(FIRST_IMAGE_ID)
                .ok_or(WriteError::TooLarge)?;
            images.push(Image {
                id,
                song_dbid: track.dbid,
                cover,
            });
            by_cover.insert(cover.index, id);
            *link = id;
        }
        Ok(Self {
            images,
            track_links,
        })
    }

    /// The highest image id, which libgpod stores as the catalogue's next
    /// id; 0 when there are none.
    fn last_id(&self) -> u32 {
        self.images.last().map_or(0, |image| image.id)
    }
}

// ---------------------------------------------------------------------
// .ithmb files
// ---------------------------------------------------------------------

/// Where a cover's pixels sit for one format: which file, at what offset.
fn slot(format: CoverFormat, cover: u32) -> (u32, u32) {
    let per_shard = covers_per_shard(format);
    (
        cover / per_shard + 1,
        (cover % per_shard) * format.image_bytes(),
    )
}

fn covers_per_shard(format: CoverFormat) -> u32 {
    MAX_SHARD_BYTES / format.image_bytes()
}

fn shard_name(format: CoverFormat, number: u32) -> String {
    format!("F{}_{number}.ithmb", format.id)
}

/// One `.ithmb` file: a run of covers in one format, back to back.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Shard {
    format: CoverFormat,
    number: u32,
    covers: Range<u32>,
}

impl Shard {
    /// The file's name within [`ARTWORK_DIRECTORY`].
    pub fn file_name(&self) -> String {
        shard_name(self.format, self.number)
    }

    /// The file's bytes: each cover resized to the format and stored as
    /// RGB565 rows, the padding at the end of each row zeroed.
    pub fn render(&self, covers: &CoverSet) -> Result<Vec<u8>, RenderError> {
        let format = self.format;
        let mut bytes = Vec::with_capacity(self.covers.len() * format.image_bytes() as usize);
        for index in self.covers.clone() {
            let jpeg = covers
                .covers
                .get(index as usize)
                .ok_or(RenderError::UnknownCover)?;
            let image = image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg)
                .map_err(|_| RenderError::Decode)?
                .resize_exact(
                    u32::from(format.width),
                    u32::from(format.height),
                    FilterType::Lanczos3,
                )
                .to_rgb8();
            let padding = usize::from(format.row_bytes - format.width * 2);
            for row in image.rows() {
                for pixel in row {
                    bytes.extend_from_slice(&rgb565(pixel.0).to_le_bytes());
                }
                bytes.extend(std::iter::repeat_n(0, padding));
            }
        }
        Ok(bytes)
    }
}

/// Sustain300e: archivo `.ithmb` con los mosaicos 2×2 de Mezclas Genius del Classic (`F1069_n.ithmb`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MixShard {
    format: CoverFormat,
    number: u32,
    mixes: Vec<Vec<CoverId>>,
}

impl MixShard {
    /// Nombre del archivo dentro de [`ARTWORK_DIRECTORY`].
    pub fn file_name(&self) -> String {
        shard_name(self.format, self.number)
    }

    /// Renderiza cada mosaico 2×2 (142×142 RGB565 LE) uno tras otro.
    pub fn render(&self, covers: &CoverSet) -> Result<Vec<u8>, RenderError> {
        let mut bytes = Vec::with_capacity(self.mixes.len() * self.format.image_bytes() as usize);
        for tiles in &self.mixes {
            let image = compose_mix_mosaic(covers, tiles, self.format)?;
            let padding = usize::from(self.format.row_bytes - self.format.width * 2);
            for row in image.rows() {
                for pixel in row {
                    bytes.extend_from_slice(&rgb565(pixel.0).to_le_bytes());
                }
                bytes.extend(std::iter::repeat_n(0, padding));
            }
        }
        Ok(bytes)
    }
}

fn compose_mix_mosaic(
    covers: &CoverSet,
    tiles: &[CoverId],
    format: CoverFormat,
) -> Result<RgbImage, RenderError> {
    let decode = |cover: CoverId| -> Result<DynamicImage, RenderError> {
        let jpeg = covers
            .covers
            .get(cover.index as usize)
            .ok_or(RenderError::UnknownCover)?;
        image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg)
            .map_err(|_| RenderError::Decode)
    };
    if tiles.is_empty() {
        return Err(RenderError::UnknownCover);
    }
    if tiles.len() == 1 {
        return Ok(decode(tiles[0])?
            .resize_exact(
                u32::from(format.width),
                u32::from(format.height),
                FilterType::Lanczos3,
            )
            .to_rgb8());
    }
    let decoded: Vec<DynamicImage> = tiles
        .iter()
        .take(4)
        .copied()
        .map(decode)
        .collect::<Result<_, _>>()?;
    let quad_order: [usize; 4] = match decoded.len() {
        2 => [0, 1, 1, 0],
        3 => [0, 1, 2, 0],
        _ => [0, 1, 2, 3],
    };
    let half_w = u32::from(format.width / 2);
    let half_h = u32::from(format.height / 2);
    let resized: Vec<RgbImage> = decoded
        .iter()
        .map(|img| {
            img.resize_exact(half_w, half_h, FilterType::Lanczos3)
                .to_rgb8()
        })
        .collect();
    let mut canvas = RgbImage::new(u32::from(format.width), u32::from(format.height));
    for (slot_idx, &src_idx) in quad_order.iter().enumerate() {
        let x = i64::from((slot_idx as u32 % 2) * half_w);
        let y = i64::from((slot_idx as u32 / 2) * half_h);
        imageops::overlay(&mut canvas, &resized[src_idx], x, y);
    }
    Ok(canvas)
}

struct MixCover {
    mix_id: u64,
    tiles: Vec<CoverId>,
}

fn collect_mix_covers(
    tracks: &[IpodTrack],
    mixes: &[IpodGeniusMix],
    profile: Profile,
) -> Vec<MixCover> {
    if !profile.family.is_classic() || profile.cover_formats.is_empty() || mixes.is_empty() {
        return Vec::new();
    }
    let track_dbids: HashSet<u64> = tracks.iter().map(|track| track.dbid).collect();
    let mut seen_low32: HashSet<u32> = HashSet::new();
    let mut out = Vec::new();
    for mix in mixes {
        if mix.id == 0 || track_dbids.contains(&mix.id) {
            continue;
        }
        // Sustain300e: el navegador de Mezclas del Classic indexa su caché por los 32 bits bajos del id.
        if !seen_low32.insert(mix.id as u32) {
            continue;
        }
        let mut seen_covers = HashSet::new();
        let mut tiles = Vec::with_capacity(4);
        for &index in &mix.track_indices {
            let Some(cover) = tracks.get(index).and_then(|track| track.cover) else {
                continue;
            };
            if seen_covers.insert(cover.index) {
                tiles.push(cover);
                if tiles.len() == 4 {
                    break;
                }
            }
        }
        if !tiles.is_empty() {
            out.push(MixCover {
                mix_id: mix.id,
                tiles,
            });
        }
    }
    out
}

/// Sustain300e: archivos `F1069_n.ithmb` con los mosaicos 2×2 de Mezclas Genius del Classic.
pub fn mix_shards(
    tracks: &[IpodTrack],
    mixes: &[IpodGeniusMix],
    covers: &CoverSet,
    profile: Profile,
) -> Vec<MixShard> {
    let entries = collect_mix_covers(tracks, mixes, profile);
    if entries.is_empty() {
        return Vec::new();
    }
    let _ = covers;
    let format = CLASSIC_GENIUS_MIX_COVER;
    let per_shard = covers_per_shard(format) as usize;
    entries
        .chunks(per_shard)
        .enumerate()
        .map(|(chunk_idx, chunk)| MixShard {
            format,
            number: chunk_idx as u32 + 1,
            mixes: chunk.iter().map(|entry| entry.tiles.clone()).collect(),
        })
        .collect()
}

/// Why a `.ithmb` file could not be rendered.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RenderError {
    /// The shard names a cover the set does not hold.
    UnknownCover,
    /// A prepared cover could not be decoded.
    Decode,
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownCover => f.write_str("an iPod cover file names an unknown cover"),
            Self::Decode => f.write_str("a prepared iPod cover could not be decoded"),
        }
    }
}

impl std::error::Error for RenderError {}

fn rgb565([red, green, blue]: [u8; 3]) -> u16 {
    (u16::from(red >> 3) << 11) | (u16::from(green >> 2) << 5) | u16::from(blue >> 3)
}

/// The `.ithmb` files for `covers` on a device with `profile`, format by
/// format; none when the device shows no covers.
pub fn shards(covers: &CoverSet, profile: Profile) -> Vec<Shard> {
    let count = covers.count();
    let mut shards = Vec::new();
    for &format in profile.cover_formats {
        let per_shard = covers_per_shard(format);
        let mut start = 0;
        while start < count {
            let end = count.min(start.saturating_add(per_shard));
            shards.push(Shard {
                format,
                number: start / per_shard + 1,
                covers: start..end,
            });
            start = end;
        }
    }
    shards
}

// ---------------------------------------------------------------------
// ArtworkDB
// ---------------------------------------------------------------------

// Header sizes, libgpod's.
const MHFD_LEN: u32 = 0x84;
const MHSD_LEN: u32 = 0x60;
const LIST_LEN: u32 = 0x5c;
const MHII_LEN: u32 = 0x98;
const MHOD_LEN: u32 = 0x18;
const MHNI_LEN: u32 = 0x4c;
const MHIF_LEN: u32 = 0x7c;
/// A string `mhod`'s fields end at `+0x24`, though its header length says
/// 0x18, as iTunes writes it.
const STRING_MHOD_FIELDS: usize = 0x24;
const THUMBNAIL: u16 = 2;
const FILE_NAME: u16 = 3;

/// The `ArtworkDB` for `tracks`, whose covers are in `covers`, on a device
/// with `profile`.
pub fn database(
    tracks: &[IpodTrack],
    covers: &CoverSet,
    profile: Profile,
) -> Result<Vec<u8>, WriteError> {
    database_with_mixes(tracks, &[], covers, profile)
}

/// Sustain300e: `ArtworkDB` con portadas de pistas y, en iPod Classic, mosaicos `F1069`
/// enlazados al `playlist_id` de cada Mezcla Genius (misma tabla de `mhii` y `mhif`).
pub fn database_with_mixes(
    tracks: &[IpodTrack],
    mixes: &[IpodGeniusMix],
    covers: &CoverSet,
    profile: Profile,
) -> Result<Vec<u8>, WriteError> {
    if let Some(index) = tracks
        .iter()
        .position(|track| track.cover.is_some_and(|cover| !covers.contains(cover)))
    {
        return Err(WriteError::UnknownCover { track: index });
    }
    let images = Images::new(tracks, profile)?;
    let mix_covers = collect_mix_covers(tracks, mixes, profile);
    let mix_first_id = images
        .last_id()
        .checked_add(1)
        .map_or(FIRST_IMAGE_ID, |next| next.max(FIRST_IMAGE_ID));
    let last_id = if mix_covers.is_empty() {
        images.last_id()
    } else {
        mix_first_id
            .checked_add(u32_len(mix_covers.len() - 1)?)
            .ok_or(WriteError::TooLarge)?
    };
    let mut out = Out::default();
    let mut root = Header::new(b"mhfd", MHFD_LEN);
    root.u32(
        0x10,
        if profile.family == Family::Nano7 {
            6
        } else {
            2
        },
    )
    .u32(0x14, 3)
    .u32(
        0x1c,
        if profile.family.uses_sqlite() {
            last_id.max(FIRST_IMAGE_ID - 1).saturating_add(1)
        } else {
            last_id
        },
    )
    .u8(0x30, 2);
    let root = out.open_record(&root.0);

    let dataset = open_dataset(&mut out, 1);
    out.extend(&list_header(
        b"mhli",
        images.images.len() + mix_covers.len(),
    )?);
    for image in &images.images {
        write_image(&mut out, image, profile)?;
    }
    for (index, mix) in mix_covers.iter().enumerate() {
        let image_id = mix_first_id
            .checked_add(u32_len(index)?)
            .ok_or(WriteError::TooLarge)?;
        write_mix_image(&mut out, image_id, mix.mix_id, u32_len(index)?)?;
    }
    out.close_record(dataset)?;

    let dataset = open_dataset(&mut out, 2);
    out.extend(&list_header(b"mhla", 0)?);
    out.close_record(dataset)?;

    let dataset = open_dataset(&mut out, 3);
    let format_count = profile.cover_formats.len() + usize::from(!mix_covers.is_empty());
    out.extend(&list_header(b"mhlf", format_count)?);
    for format in profile.cover_formats {
        let mut file = Header::new(b"mhif", MHIF_LEN);
        file.u32(0x08, MHIF_LEN)
            .u32(0x10, format.id)
            .u32(0x14, format.image_bytes());
        out.extend(&file.0);
    }
    if !mix_covers.is_empty() {
        let mut file = Header::new(b"mhif", MHIF_LEN);
        file.u32(0x08, MHIF_LEN)
            .u32(0x10, CLASSIC_GENIUS_MIX_COVER.id)
            .u32(0x14, CLASSIC_GENIUS_MIX_COVER.image_bytes());
        out.extend(&file.0);
    }
    out.close_record(dataset)?;

    out.close_record(root)?;
    Ok(out.bytes)
}

fn write_mix_image(
    out: &mut Out,
    image_id: u32,
    mix_id: u64,
    mix_index: u32,
) -> Result<(), WriteError> {
    let format = CLASSIC_GENIUS_MIX_COVER;
    let (shard, offset) = slot(format, mix_index);
    let mut header = Header::new(b"mhii", MHII_LEN);
    header
        .u32(0x0c, 1)
        .u32(0x10, image_id)
        .u64(0x14, mix_id)
        .u32(0x30, format.image_bytes().saturating_add(1));
    let record = out.open_record(&header.0);
    let mut container = Header::new(b"mhod", MHOD_LEN);
    container.u16(0x0c, THUMBNAIL);
    let container = out.open_record(&container.0);
    let mut thumbnail = Header::new(b"mhni", MHNI_LEN);
    thumbnail
        .u32(0x0c, 1)
        .u32(0x10, format.id)
        .u32(0x14, offset)
        .u32(0x18, format.image_bytes())
        .u16(0x20, format.height)
        .u16(0x22, format.width);
    let thumbnail = out.open_record(&thumbnail.0);
    out.extend(&file_name_record(&format!(
        ":{}",
        shard_name(format, shard)
    ))?);
    out.close_record(thumbnail)?;
    out.close_record(container)?;
    out.close_record(record)
}

fn open_dataset(out: &mut Out, kind: u16) -> Open {
    let mut header = Header::new(b"mhsd", MHSD_LEN);
    header.u16(0x0c, kind);
    out.open_record(&header.0)
}

fn list_header(tag: &[u8; 4], count: usize) -> Result<Vec<u8>, WriteError> {
    let mut header = Header::new(tag, LIST_LEN);
    header.u32(0x08, u32_len(count)?);
    Ok(header.0)
}

fn write_image(out: &mut Out, image: &Image, profile: Profile) -> Result<(), WriteError> {
    // Sustain300e: el nano 7G incluye el mhod 6 con MHAF vacío (iOpenPod).
    let auxiliary = profile.family == Family::Nano7;
    let mut header = Header::new(b"mhii", MHII_LEN);
    header
        .u32(
            0x0c,
            u32_len(profile.cover_formats.len() + usize::from(auxiliary))?,
        )
        .u32(0x10, image.id)
        .u64(0x14, image.song_dbid)
        // libgpod stores the source size plus the track's cover count.
        .u32(
            0x30,
            if profile.family.uses_sqlite() {
                image.cover.source_bytes
            } else {
                image.cover.source_bytes.saturating_add(1)
            },
        );
    let record = out.open_record(&header.0);
    for &format in profile.cover_formats {
        let (shard, offset) = slot(format, image.cover.index);
        let mut container = Header::new(b"mhod", MHOD_LEN);
        container.u16(0x0c, THUMBNAIL);
        let container = out.open_record(&container.0);
        let mut thumbnail = Header::new(b"mhni", MHNI_LEN);
        thumbnail
            .u32(0x0c, 1)
            .u32(0x10, format.id)
            .u32(0x14, offset)
            .u32(0x18, format.image_bytes())
            .u16(0x20, format.height)
            .u16(0x22, format.width);
        let thumbnail = out.open_record(&thumbnail.0);
        out.extend(&file_name_record(&format!(
            ":{}",
            shard_name(format, shard)
        ))?);
        out.close_record(thumbnail)?;
        out.close_record(container)?;
    }
    if auxiliary {
        let mut container = Header::new(b"mhod", MHOD_LEN);
        container.u16(0x0c, 6);
        let container = out.open_record(&container.0);
        let mut body = Header::new(b"mhaf", 96);
        body.u32(0x08, 60);
        out.extend(&body.0);
        out.close_record(container)?;
    }
    out.close_record(record)
}

/// A file-name `mhod`: UTF-16LE, padded to four bytes.
fn file_name_record(name: &str) -> Result<Vec<u8>, WriteError> {
    let text: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let padding = (4 - (STRING_MHOD_FIELDS + text.len()) % 4) % 4;
    let total = STRING_MHOD_FIELDS + text.len() + padding;
    let mut header = Header::new(b"mhod", u32_len(STRING_MHOD_FIELDS)?);
    header
        .u32(0x04, MHOD_LEN)
        .u32(0x08, u32_len(total)?)
        .u16(0x0c, FILE_NAME)
        .u8(0x0f, padding as u8)
        .u32(0x18, u32_len(text.len())?)
        // UTF-16.
        .u8(0x1c, 2);
    let mut bytes = header.0;
    bytes.extend_from_slice(&text);
    bytes.resize(total, 0);
    Ok(bytes)
}

#[cfg(test)]
mod tests;
