// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: escritura del formato de fotos del iPod Classic
//! (`Photos/Photo Database` y `Photos/Thumbs/F10xx_n.ithmb`).
//!
//! La estructura binaria sigue el formato `mhfd` / `mhsd` / `mhli` / `mhii` /
//! `mhla` / `mhba` / `mhia` / `mhlf` / `mhif` documentado en libgpod
//! (`db-artwork-writer.c`, `itdb_device.c`), sin depender de libgpod.
//! Las miniaturas se codifican en RGB565 little-endian para los dos tamaños
//! del iPod Classic: cuadrícula 64×64 (`F1066`) y pantalla completa 320×240
//! (`F1024`).

use std::collections::BTreeMap;
use std::ops::Range;

use image::imageops::{self, FilterType};
use image::{DynamicImage, RgbImage};
use sustain_artwork::decode_static_artwork;

use crate::record::{Header, Open, Out, WriteError, u32_len};

/// Ruta de la base de datos de fotos relativa a la raíz del iPod.
pub const PHOTO_DB_RELATIVE_PATH: &str = "Photos/Photo Database";
/// Carpeta de las miniaturas `.ithmb` relativa a la raíz del iPod.
pub const PHOTO_THUMBS_DIRECTORY: &str = "Photos/Thumbs";

/// Primer id de imagen (`mhii`), igual que en `ArtworkDB` / libgpod.
const FIRST_IMAGE_ID: u32 = 0x64;
/// Primer id de álbum (`mhba`).
const FIRST_ALBUM_ID: u32 = 0x64;
/// Tamaño máximo de cada archivo `.ithmb` (32 MiB, igual que en `artwork.rs`).
const MAX_SHARD_BYTES: u32 = 32 * 1024 * 1024;

// Tamaños de cabecera (formato libgpod / Apple).
const MHFD_LEN: u32 = 0x84;
const MHSD_LEN: u32 = 0x60;
const LIST_LEN: u32 = 0x5c;
const MHII_LEN: u32 = 0x98;
const MHOD_LEN: u32 = 0x18;
const MHNI_LEN: u32 = 0x4c;
const MHBA_LEN: u32 = 0x94;
const MHIA_LEN: u32 = 0x28;
const MHIF_LEN: u32 = 0x7c;
const STRING_MHOD_FIELDS: usize = 0x24;

const MHOD_ALBUM_NAME: u16 = 1;
const MHOD_THUMBNAIL: u16 = 2;
const MHOD_FILE_NAME: u16 = 3;

/// Tipo de álbum maestro ("Photo Library").
const ALBUM_TYPE_MASTER: u8 = 1;
/// Tipo de álbum creado por el usuario (subcarpeta).
const ALBUM_TYPE_USER: u8 = 2;

/// Un formato de miniatura de foto del iPod Classic (RGB565 little-endian).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PhotoFormat {
    pub id: u32,
    pub width: u16,
    pub height: u16,
    pub row_bytes: u16,
}

impl PhotoFormat {
    const fn tight(id: u32, width: u16, height: u16) -> Self {
        Self {
            id,
            width,
            height,
            row_bytes: width * 2,
        }
    }

    /// Bytes que ocupa una foto en este formato.
    pub const fn image_bytes(self) -> u32 {
        self.row_bytes as u32 * self.height as u32
    }
}

/// Formatos de foto del iPod Classic (6G/6.5G/7G):
/// - `1066`: 64×64 RGB565 LE (cuadrícula de miniaturas).
/// - `1024`: 320×240 RGB565 LE (pantalla completa del Classic).
pub const CLASSIC_PHOTO_FORMATS: [PhotoFormat; 2] = [
    PhotoFormat::tight(1066, 64, 64),
    PhotoFormat::tight(1024, 320, 240),
];

/// Entrada de una foto preparada en memoria para generar `.ithmb` y `Photo Database`.
struct PreparedPhoto {
    id: u32,
    source_bytes: u32,
    image: DynamicImage,
}

/// Álbum de fotos (maestro o subcarpeta).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PhotoAlbum {
    pub name: String,
    pub is_master: bool,
    pub photo_ids: Vec<u32>,
}

/// Conjunto de fotos y álbumes listos para escribir en el iPod Classic.
#[derive(Default)]
pub struct PhotoLibrary {
    photos: Vec<PreparedPhoto>,
    albums: BTreeMap<String, Vec<u32>>,
}

impl PhotoLibrary {
    pub fn new() -> Self {
        Self::default()
    }

    /// Añade una foto decodificando sus bytes originales. Si `album` es `Some`,
    /// la foto se asocia además a ese álbum (subcarpeta). Devuelve el `image_id`
    /// asignado o `None` si los bytes no son una imagen decodificable.
    pub fn add_photo(&mut self, encoded: &[u8], album: Option<&str>) -> Option<u32> {
        let source_bytes = u32::try_from(encoded.len()).ok()?;
        let index = u32::try_from(self.photos.len()).ok()?;
        let id = FIRST_IMAGE_ID.checked_add(index)?;
        let image = decode_static_artwork(encoded).ok()?;
        self.photos.push(PreparedPhoto {
            id,
            source_bytes,
            image,
        });
        if let Some(album_name) = album {
            let trimmed = album_name.trim();
            if !trimmed.is_empty() {
                self.albums.entry(trimmed.to_owned()).or_default().push(id);
            }
        }
        Some(id)
    }

    pub fn photo_count(&self) -> usize {
        self.photos.len()
    }

    pub fn is_empty(&self) -> bool {
        self.photos.is_empty()
    }

    /// Lista completa de álbumes: primero el maestro "Photo Library" con todas
    /// las fotos, luego los álbumes por subcarpeta en orden alfabético.
    pub fn albums(&self) -> Vec<PhotoAlbum> {
        let mut out = Vec::with_capacity(1 + self.albums.len());
        out.push(PhotoAlbum {
            name: "Photo Library".to_owned(),
            is_master: true,
            photo_ids: self.photos.iter().map(|p| p.id).collect(),
        });
        for (name, ids) in &self.albums {
            out.push(PhotoAlbum {
                name: name.clone(),
                is_master: false,
                photo_ids: ids.clone(),
            });
        }
        out
    }

    /// Genera los fragmentos `.ithmb` necesarios para todos los formatos del Classic.
    pub fn shards(&self) -> Vec<PhotoShard> {
        let Ok(count) = u32::try_from(self.photos.len()) else {
            return Vec::new();
        };
        let mut shards = Vec::new();
        for format in CLASSIC_PHOTO_FORMATS {
            let per_shard = photos_per_shard(format);
            let mut start = 0;
            while start < count {
                let end = count.min(start.saturating_add(per_shard));
                shards.push(PhotoShard {
                    format,
                    number: start / per_shard + 1,
                    photos: start..end,
                });
                start = end;
            }
        }
        shards
    }

    /// Serializa el archivo `Photos/Photo Database`.
    pub fn database(&self) -> Result<Vec<u8>, WriteError> {
        let albums = self.albums();
        let next_id = self
            .photos
            .last()
            .map_or(FIRST_IMAGE_ID, |p| p.id.saturating_add(1));

        let mut out = Out::default();
        let mut root = Header::new(b"mhfd", MHFD_LEN);
        root.u32(0x10, 2)
            .u32(0x14, 3)
            .u32(0x1c, next_id)
            .u8(0x30, 2);
        let root = out.open_record(&root.0);

        // Dataset 1: imágenes (mhli -> mhii)
        let ds1 = open_dataset(&mut out, 1);
        out.extend(&list_header(b"mhli", self.photos.len())?);
        for (index, photo) in self.photos.iter().enumerate() {
            write_photo(&mut out, u32_len(index)?, photo)?;
        }
        out.close_record(ds1)?;

        // Dataset 2: álbumes (mhla -> mhba -> mhod(1) + mhia...)
        let ds2 = open_dataset(&mut out, 2);
        out.extend(&list_header(b"mhla", albums.len())?);
        for (index, album) in albums.iter().enumerate() {
            let album_id = FIRST_ALBUM_ID
                .checked_add(u32_len(index)?)
                .ok_or(WriteError::TooLarge)?;
            write_album(&mut out, album_id, album)?;
        }
        out.close_record(ds2)?;

        // Dataset 3: formatos de archivo (mhlf -> mhif)
        let ds3 = open_dataset(&mut out, 3);
        out.extend(&list_header(b"mhlf", CLASSIC_PHOTO_FORMATS.len())?);
        for format in CLASSIC_PHOTO_FORMATS {
            let mut file = Header::new(b"mhif", MHIF_LEN);
            file.u32(0x08, MHIF_LEN)
                .u32(0x10, format.id)
                .u32(0x14, format.image_bytes());
            out.extend(&file.0);
        }
        out.close_record(ds3)?;

        out.close_record(root)?;
        Ok(out.bytes)
    }
}

/// Un archivo `.ithmb` en `Photos/Thumbs/`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PhotoShard {
    pub format: PhotoFormat,
    pub number: u32,
    pub photos: Range<u32>,
}

impl PhotoShard {
    /// Nombre del archivo dentro de [`PHOTO_THUMBS_DIRECTORY`].
    pub fn file_name(&self) -> String {
        shard_name(self.format, self.number)
    }

    /// Renderiza los píxeles RGB565 little-endian de todas las fotos del shard.
    pub fn render(&self, library: &PhotoLibrary) -> Vec<u8> {
        let format = self.format;
        let mut bytes = Vec::with_capacity(self.photos.len() * format.image_bytes() as usize);
        let padding = usize::from(format.row_bytes - format.width * 2);
        for index in self.photos.clone() {
            let Some(photo) = library.photos.get(index as usize) else {
                continue;
            };
            let fitted = fit_centered(
                &photo.image,
                u32::from(format.width),
                u32::from(format.height),
            );
            for row in fitted.rows() {
                for pixel in row {
                    bytes.extend_from_slice(&rgb565(pixel.0).to_le_bytes());
                }
                bytes.extend(std::iter::repeat_n(0, padding));
            }
        }
        bytes
    }
}

/// Ajusta `image` dentro de `width`×`height` manteniendo relación de aspecto,
/// centrada sobre fondo negro.
fn fit_centered(image: &DynamicImage, width: u32, height: u32) -> RgbImage {
    let fitted = image.resize(width, height, FilterType::Lanczos3).to_rgb8();
    let mut canvas = RgbImage::new(width, height);
    imageops::overlay(
        &mut canvas,
        &fitted,
        i64::from((width - fitted.width()) / 2),
        i64::from((height - fitted.height()) / 2),
    );
    canvas
}

fn rgb565([red, green, blue]: [u8; 3]) -> u16 {
    (u16::from(red >> 3) << 11) | (u16::from(green >> 2) << 5) | u16::from(blue >> 3)
}

fn photos_per_shard(format: PhotoFormat) -> u32 {
    MAX_SHARD_BYTES / format.image_bytes()
}

fn slot(format: PhotoFormat, photo_index: u32) -> (u32, u32) {
    let per_shard = photos_per_shard(format);
    (
        photo_index / per_shard + 1,
        (photo_index % per_shard) * format.image_bytes(),
    )
}

fn shard_name(format: PhotoFormat, number: u32) -> String {
    format!("F{}_{number}.ithmb", format.id)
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

fn write_photo(out: &mut Out, index: u32, photo: &PreparedPhoto) -> Result<(), WriteError> {
    let mut header = Header::new(b"mhii", MHII_LEN);
    header
        .u32(0x0c, u32_len(CLASSIC_PHOTO_FORMATS.len())?)
        .u32(0x10, photo.id)
        .u64(0x14, u64::from(photo.id))
        .u32(0x30, photo.source_bytes);
    let record = out.open_record(&header.0);
    for format in CLASSIC_PHOTO_FORMATS {
        let (shard, offset) = slot(format, index);
        let mut container = Header::new(b"mhod", MHOD_LEN);
        container.u16(0x0c, MHOD_THUMBNAIL);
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
        out.extend(&utf16_string_mhod(
            MHOD_FILE_NAME,
            &format!(":{}", shard_name(format, shard)),
        )?);
        out.close_record(thumbnail)?;
        out.close_record(container)?;
    }
    out.close_record(record)
}

fn write_album(out: &mut Out, album_id: u32, album: &PhotoAlbum) -> Result<(), WriteError> {
    let mut header = Header::new(b"mhba", MHBA_LEN);
    header
        .u32(0x0c, 1) // 1 mhod (nombre del álbum)
        .u32(0x10, u32_len(album.photo_ids.len())?)
        .u32(0x14, album_id)
        .u8(
            0x1e,
            if album.is_master {
                ALBUM_TYPE_MASTER
            } else {
                ALBUM_TYPE_USER
            },
        )
        .u32(0x24, 3) // slide_duration: 3 s
        .u32(0x28, 1000); // transition_duration: 1000 ms
    let record = out.open_record(&header.0);
    out.extend(&utf8_string_mhod(MHOD_ALBUM_NAME, &album.name)?);
    for &image_id in &album.photo_ids {
        let mut item = Header::new(b"mhia", MHIA_LEN);
        item.u32(0x08, MHIA_LEN).u32(0x10, image_id);
        out.extend(&item.0);
    }
    out.close_record(record)
}

fn utf16_string_mhod(kind: u16, value: &str) -> Result<Vec<u8>, WriteError> {
    let text: Vec<u8> = value.encode_utf16().flat_map(u16::to_le_bytes).collect();
    string_mhod(kind, 2, &text)
}

fn utf8_string_mhod(kind: u16, value: &str) -> Result<Vec<u8>, WriteError> {
    string_mhod(kind, 1, value.as_bytes())
}

fn string_mhod(kind: u16, encoding: u8, text: &[u8]) -> Result<Vec<u8>, WriteError> {
    let padding = (4 - (STRING_MHOD_FIELDS + text.len()) % 4) % 4;
    let total = STRING_MHOD_FIELDS + text.len() + padding;
    let mut header = Header::new(b"mhod", u32_len(STRING_MHOD_FIELDS)?);
    header
        .u32(0x04, MHOD_LEN)
        .u32(0x08, u32_len(total)?)
        .u16(0x0c, kind)
        .u8(0x0f, padding as u8)
        .u32(0x18, u32_len(text.len())?)
        .u8(0x1c, encoding);
    let mut bytes = header.0;
    bytes.extend_from_slice(text);
    bytes.resize(total, 0);
    Ok(bytes)
}

// ---------------------------------------------------------------------
// Lector ligero para verificación / pruebas de ida y vuelta
// ---------------------------------------------------------------------

/// Resumen leído de un `Photo Database` (útil en pruebas de ida y vuelta).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParsedPhotoDatabase {
    pub images: Vec<ParsedPhotoImage>,
    pub albums: Vec<PhotoAlbum>,
    pub formats: Vec<(u32, u32)>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParsedPhotoImage {
    pub id: u32,
    pub source_bytes: u32,
    pub thumbs: Vec<ParsedPhotoThumb>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParsedPhotoThumb {
    pub format_id: u32,
    pub offset: u32,
    pub size: u32,
    pub width: u16,
    pub height: u16,
    pub file_name: String,
}

/// Analiza un `Photos/Photo Database` generado por [`PhotoLibrary::database`].
pub fn parse_database(data: &[u8]) -> Option<ParsedPhotoDatabase> {
    if data.len() < MHFD_LEN as usize || &data[0..4] != b"mhfd" {
        return None;
    }
    let root_header = read_u32(data, 0x04)? as usize;
    let root_total = read_u32(data, 0x08)? as usize;
    if root_total != data.len() || root_header > root_total {
        return None;
    }

    let mut images = Vec::new();
    let mut albums = Vec::new();
    let mut formats = Vec::new();

    let mut pos = root_header;
    while pos < root_total {
        if &data[pos..pos + 4] != b"mhsd" {
            return None;
        }
        let ds_header = read_u32(data, pos + 0x04)? as usize;
        let ds_total = read_u32(data, pos + 0x08)? as usize;
        let ds_kind = read_u16(data, pos + 0x0c)?;
        let ds_end = pos.checked_add(ds_total)?;
        if ds_end > root_total || ds_header > ds_total {
            return None;
        }
        let list_pos = pos + ds_header;
        let list_header_len = read_u32(data, list_pos + 0x04)? as usize;
        let list_count = read_u32(data, list_pos + 0x08)? as usize;
        let mut cur = list_pos + list_header_len;

        match ds_kind {
            1 => {
                if &data[list_pos..list_pos + 4] != b"mhli" {
                    return None;
                }
                for _ in 0..list_count {
                    if &data[cur..cur + 4] != b"mhii" {
                        return None;
                    }
                    let h = read_u32(data, cur + 0x04)? as usize;
                    let total = read_u32(data, cur + 0x08)? as usize;
                    let child_count = read_u32(data, cur + 0x0c)? as usize;
                    let id = read_u32(data, cur + 0x10)?;
                    let source_bytes = read_u32(data, cur + 0x30)?;
                    let mut thumbs = Vec::with_capacity(child_count);
                    let mut cpos = cur + h;
                    for _ in 0..child_count {
                        if &data[cpos..cpos + 4] != b"mhod" {
                            return None;
                        }
                        let ch = read_u32(data, cpos + 0x04)? as usize;
                        let ctotal = read_u32(data, cpos + 0x08)? as usize;
                        let mhni_pos = cpos + ch;
                        if &data[mhni_pos..mhni_pos + 4] != b"mhni" {
                            return None;
                        }
                        let nh = read_u32(data, mhni_pos + 0x04)? as usize;
                        let format_id = read_u32(data, mhni_pos + 0x10)?;
                        let offset = read_u32(data, mhni_pos + 0x14)?;
                        let size = read_u32(data, mhni_pos + 0x18)?;
                        let height = read_u16(data, mhni_pos + 0x20)?;
                        let width = read_u16(data, mhni_pos + 0x22)?;
                        let fname_pos = mhni_pos + nh;
                        let file_name = parse_string_mhod(data, fname_pos)?;
                        thumbs.push(ParsedPhotoThumb {
                            format_id,
                            offset,
                            size,
                            width,
                            height,
                            file_name,
                        });
                        cpos += ctotal;
                    }
                    images.push(ParsedPhotoImage {
                        id,
                        source_bytes,
                        thumbs,
                    });
                    cur += total;
                }
            }
            2 => {
                if &data[list_pos..list_pos + 4] != b"mhla" {
                    return None;
                }
                for _ in 0..list_count {
                    if &data[cur..cur + 4] != b"mhba" {
                        return None;
                    }
                    let h = read_u32(data, cur + 0x04)? as usize;
                    let total = read_u32(data, cur + 0x08)? as usize;
                    let mhod_count = read_u32(data, cur + 0x0c)? as usize;
                    let mhia_count = read_u32(data, cur + 0x10)? as usize;
                    let is_master = *data.get(cur + 0x1e)? == ALBUM_TYPE_MASTER;
                    let mut cpos = cur + h;
                    let mut name = String::new();
                    for _ in 0..mhod_count {
                        let mtotal = read_u32(data, cpos + 0x08)? as usize;
                        if read_u16(data, cpos + 0x0c)? == MHOD_ALBUM_NAME {
                            name = parse_string_mhod(data, cpos)?;
                        }
                        cpos += mtotal;
                    }
                    let mut photo_ids = Vec::with_capacity(mhia_count);
                    for _ in 0..mhia_count {
                        if &data[cpos..cpos + 4] != b"mhia" {
                            return None;
                        }
                        let itotal = read_u32(data, cpos + 0x08)? as usize;
                        photo_ids.push(read_u32(data, cpos + 0x10)?);
                        cpos += itotal;
                    }
                    albums.push(PhotoAlbum {
                        name,
                        is_master,
                        photo_ids,
                    });
                    cur += total;
                }
            }
            3 => {
                if &data[list_pos..list_pos + 4] != b"mhlf" {
                    return None;
                }
                for _ in 0..list_count {
                    if &data[cur..cur + 4] != b"mhif" {
                        return None;
                    }
                    let total = read_u32(data, cur + 0x08)? as usize;
                    let format_id = read_u32(data, cur + 0x10)?;
                    let image_bytes = read_u32(data, cur + 0x14)?;
                    formats.push((format_id, image_bytes));
                    cur += total;
                }
            }
            _ => {}
        }
        pos = ds_end;
    }

    Some(ParsedPhotoDatabase {
        images,
        albums,
        formats,
    })
}

fn parse_string_mhod(data: &[u8], pos: usize) -> Option<String> {
    if &data.get(pos..pos + 4)? != b"mhod" {
        return None;
    }
    let byte_len = read_u32(data, pos + 0x18)? as usize;
    let encoding = *data.get(pos + 0x1c)?;
    let start = pos + STRING_MHOD_FIELDS;
    let raw = data.get(start..start + byte_len)?;
    match encoding {
        1 => String::from_utf8(raw.to_vec()).ok(),
        2 => {
            if !raw.len().is_multiple_of(2) {
                return None;
            }
            let units: Vec<u16> = raw
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16(&units).ok()
        }
        _ => None,
    }
}

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    let slice: [u8; 2] = data.get(offset..offset + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(slice))
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    let slice: [u8; 4] = data.get(offset..offset + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(slice))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::jpeg::JpegEncoder;
    use image::{ExtendedColorType, ImageEncoder};

    fn sample_jpeg(width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
        let mut img = RgbImage::new(width, height);
        for pixel in img.pixels_mut() {
            *pixel = image::Rgb(color);
        }
        let mut out = Vec::new();
        JpegEncoder::new_with_quality(&mut out, 90)
            .write_image(img.as_raw(), width, height, ExtendedColorType::Rgb8)
            .expect("jpeg");
        out
    }

    #[test]
    fn classic_photo_formats_have_expected_sizes() {
        assert_eq!(CLASSIC_PHOTO_FORMATS.len(), 2);
        assert_eq!(CLASSIC_PHOTO_FORMATS[0].id, 1066);
        assert_eq!(CLASSIC_PHOTO_FORMATS[0].image_bytes(), 64 * 64 * 2);
        assert_eq!(CLASSIC_PHOTO_FORMATS[1].id, 1024);
        assert_eq!(CLASSIC_PHOTO_FORMATS[1].image_bytes(), 320 * 240 * 2);
    }

    #[test]
    fn photo_database_roundtrip_with_master_and_subfolders() {
        let mut lib = PhotoLibrary::new();
        let p1 = sample_jpeg(400, 300, [255, 0, 0]);
        let p2 = sample_jpeg(200, 400, [0, 255, 0]);
        let p3 = sample_jpeg(100, 100, [0, 0, 255]);

        let id1 = lib.add_photo(&p1, None).expect("p1");
        let id2 = lib.add_photo(&p2, Some("Vacaciones")).expect("p2");
        let id3 = lib.add_photo(&p3, Some("Familia")).expect("p3");
        assert_eq!([id1, id2, id3], [100, 101, 102]);
        assert_eq!(lib.photo_count(), 3);

        let bytes = lib.database().expect("serialize");
        let parsed = parse_database(&bytes).expect("parse");

        assert_eq!(parsed.images.len(), 3);
        assert_eq!(parsed.images[0].id, 100);
        assert_eq!(parsed.images[0].source_bytes, p1.len() as u32);
        assert_eq!(parsed.images[0].thumbs.len(), 2);
        assert_eq!(parsed.images[0].thumbs[0].format_id, 1066);
        assert_eq!(parsed.images[0].thumbs[0].offset, 0);
        assert_eq!(parsed.images[0].thumbs[0].size, 8_192);
        assert_eq!(parsed.images[0].thumbs[0].file_name, ":F1066_1.ithmb");
        assert_eq!(parsed.images[1].thumbs[0].offset, 8_192);
        assert_eq!(parsed.images[1].thumbs[1].format_id, 1024);
        assert_eq!(parsed.images[1].thumbs[1].offset, 153_600);
        assert_eq!(parsed.images[1].thumbs[1].file_name, ":F1024_1.ithmb");

        assert_eq!(parsed.albums.len(), 3);
        assert!(parsed.albums[0].is_master);
        assert_eq!(parsed.albums[0].name, "Photo Library");
        assert_eq!(parsed.albums[0].photo_ids, vec![100, 101, 102]);
        assert!(!parsed.albums[1].is_master);
        assert_eq!(parsed.albums[1].name, "Familia");
        assert_eq!(parsed.albums[1].photo_ids, vec![102]);
        assert_eq!(parsed.albums[2].name, "Vacaciones");
        assert_eq!(parsed.albums[2].photo_ids, vec![101]);

        assert_eq!(parsed.formats, vec![(1066, 8_192), (1024, 153_600)]);
    }

    #[test]
    fn shards_render_exact_byte_sizes() {
        let mut lib = PhotoLibrary::new();
        lib.add_photo(&sample_jpeg(160, 120, [200, 100, 50]), None);
        lib.add_photo(&sample_jpeg(80, 160, [50, 100, 200]), Some("Retratos"));

        let shards = lib.shards();
        assert_eq!(shards.len(), 2);
        assert_eq!(shards[0].file_name(), "F1066_1.ithmb");
        assert_eq!(shards[0].render(&lib).len(), 2 * 64 * 64 * 2);
        assert_eq!(shards[1].file_name(), "F1024_1.ithmb");
        assert_eq!(shards[1].render(&lib).len(), 2 * 320 * 240 * 2);
    }
}
