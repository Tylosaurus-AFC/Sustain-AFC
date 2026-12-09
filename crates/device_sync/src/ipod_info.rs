// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: sincronización de contactos (`Contacts/`), calendarios (`Calendars/`)
//! y notas (`Notes/`) hacia un iPod Classic montado como disco.
//!
//! Reglas de seguridad:
//! - Nunca toca `iPod_Control/`.
//! - Solo administra los archivos que Sustain escribió, registrados en un manifiesto
//!   propio (`.sustain-info-manifest` en la raíz del iPod).
//! - Nunca borra ni sobrescribe archivos ajenos en el iPod.
//! - Respeta los límites del firmware del iPod Classic: notas de hasta 4 KB (4096 bytes,
//!   truncadas en límite de carácter UTF-8 con aviso en la vista previa) y nombres FAT32.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::{DeviceRoot, DeviceTransport, sanitize};
use sustain_domain::DeviceRelativePath;

/// Nombre del archivo de manifiesto propio en la raíz del iPod (fuera de `iPod_Control`).
pub const IPOD_INFO_MANIFEST_FILE: &str = ".sustain-info-manifest";

/// Versión de cabecera del manifiesto propio.
const MANIFEST_HEADER: &str = "sustain-ipod-info-v1";

/// Límite de tamaño por nota en el firmware del iPod Classic (4 KB).
pub const IPOD_NOTE_MAX_BYTES: usize = 4096;

/// Longitud máxima segura para nombres de archivo FAT32 en las carpetas de información.
const FAT32_MAX_FILENAME_CHARS: usize = 120;

/// Categorías de información personal que admite el iPod Classic.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum IpodInfoCategory {
    Contacts,
    Calendars,
    Notes,
}

impl IpodInfoCategory {
    /// Todas las categorías en orden fijo.
    pub const ALL: [Self; 3] = [Self::Contacts, Self::Calendars, Self::Notes];

    /// Carpeta destino en la raíz del iPod.
    pub const fn ipod_dir(self) -> &'static str {
        match self {
            Self::Contacts => "Contacts",
            Self::Calendars => "Calendars",
            Self::Notes => "Notes",
        }
    }

    /// Clave estable en el manifiesto propio.
    const fn manifest_key(self) -> &'static str {
        match self {
            Self::Contacts => "contacts",
            Self::Calendars => "calendars",
            Self::Notes => "notes",
        }
    }

    fn from_manifest_key(key: &str) -> Option<Self> {
        match key {
            "contacts" => Some(Self::Contacts),
            "calendars" => Some(Self::Calendars),
            "notes" => Some(Self::Notes),
            _ => None,
        }
    }

    /// Extensiones aceptadas (en minúsculas, sin punto) para esta categoría.
    pub const fn accepted_extensions(self) -> &'static [&'static str] {
        match self {
            Self::Contacts => &["vcf", "vcard"],
            Self::Calendars => &["ics", "vcs"],
            Self::Notes => &["txt"],
        }
    }

    fn accepts_extension(self, ext: &str) -> bool {
        self.accepted_extensions()
            .iter()
            .any(|allowed| ext.eq_ignore_ascii_case(allowed))
    }
}

/// Carpetas locales elegidas por el usuario para sincronizar con el iPod.
/// `None` significa que la categoría está desactivada (los archivos previamente
/// gestionados por Sustain en esa categoría se marcan para retirar).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct IpodInfoSyncConfig {
    pub contacts_folder: Option<PathBuf>,
    pub calendars_folder: Option<PathBuf>,
    pub notes_folder: Option<PathBuf>,
}

impl IpodInfoSyncConfig {
    /// Devuelve la carpeta origen configurada para `category`, si está activa.
    pub fn folder_for(&self, category: IpodInfoCategory) -> Option<&Path> {
        match category {
            IpodInfoCategory::Contacts => self.contacts_folder.as_deref(),
            IpodInfoCategory::Calendars => self.calendars_folder.as_deref(),
            IpodInfoCategory::Notes => self.notes_folder.as_deref(),
        }
    }
}

/// Acción prevista para un archivo gestionado en el iPod.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IpodInfoAction {
    Add,
    Update,
    Remove,
}

/// Elemento individual de la vista previa.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IpodInfoPlanItem {
    pub category: IpodInfoCategory,
    /// Ruta relativa a la raíz del iPod (p. ej. `Notes/compras.txt`).
    pub device_path: String,
    pub action: IpodInfoAction,
    pub bytes: u64,
    /// `true` si es una nota que supera 4 KB y se truncará al escribirla.
    pub truncated: bool,
}

/// Aviso de nota que excede el límite de 4 KB del iPod Classic.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TruncatedNoteWarning {
    pub device_path: String,
    pub original_bytes: usize,
    pub written_bytes: usize,
}

/// Vista previa completa antes de escribir en el iPod.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct IpodInfoPlan {
    pub items: Vec<IpodInfoPlanItem>,
    pub unchanged: usize,
    pub foreign_preserved: usize,
    pub truncated_notes: Vec<TruncatedNoteWarning>,
    pub missing_source_folders: Vec<(IpodInfoCategory, PathBuf)>,
}

impl IpodInfoPlan {
    pub fn to_add(&self) -> usize {
        self.items
            .iter()
            .filter(|item| item.action == IpodInfoAction::Add)
            .count()
    }

    pub fn to_update(&self) -> usize {
        self.items
            .iter()
            .filter(|item| item.action == IpodInfoAction::Update)
            .count()
    }

    pub fn to_remove(&self) -> usize {
        self.items
            .iter()
            .filter(|item| item.action == IpodInfoAction::Remove)
            .count()
    }

    pub fn has_changes(&self) -> bool {
        !self.items.is_empty()
    }
}

/// Resultado de ejecutar la sincronización de contactos, calendarios y notas.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct IpodInfoOutcome {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub unchanged: usize,
    pub truncated_notes: usize,
}

/// Entrada del manifiesto propio: clave `(categoría, nombre_archivo_en_ipod)` → `sha256_hex`.
type ManifestMap = BTreeMap<(IpodInfoCategory, String), String>;

struct PreparedFile {
    category: IpodInfoCategory,
    file_name: String,
    payload: Vec<u8>,
    sha256: String,
}

/// Calcula la vista previa de sincronización sin modificar ningún archivo en el iPod.
pub fn plan_ipod_info_sync(
    ipod_root: &Path,
    config: &IpodInfoSyncConfig,
) -> io::Result<IpodInfoPlan> {
    let device = DeviceRoot::open(ipod_root)?;
    let manifest = read_manifest(&device)?;
    let computed = compute_sync_plan(&device, config, &manifest)?;
    Ok(computed.plan)
}

/// Ejecuta la sincronización de contactos, calendarios y notas sobre `ipod_root`,
/// actualizando `.sustain-info-manifest`. Nunca toca `iPod_Control/` ni archivos ajenos.
pub fn sync_ipod_info(
    ipod_root: &Path,
    config: &IpodInfoSyncConfig,
) -> io::Result<IpodInfoOutcome> {
    let device = DeviceRoot::open(ipod_root)?;
    let manifest = read_manifest(&device)?;
    let computed = compute_sync_plan(&device, config, &manifest)?;

    let mut next_manifest = manifest.clone();
    let mut outcome = IpodInfoOutcome {
        unchanged: computed.plan.unchanged,
        truncated_notes: computed.plan.truncated_notes.len(),
        ..IpodInfoOutcome::default()
    };

    // 1. Escribir archivos nuevos y actualizados.
    for file in &computed.to_write {
        let dest = info_path(file.category, &file.file_name)?;
        device.write_file(&dest, &file.payload)?;
        let key = (file.category, file.file_name.clone());
        if manifest.contains_key(&key) {
            outcome.updated += 1;
        } else {
            outcome.added += 1;
        }
        next_manifest.insert(key, file.sha256.clone());
    }

    // 2. Eliminar únicamente archivos que estaban en nuestro manifiesto.
    for (category, file_name) in &computed.to_remove {
        device.remove_file_if_exists(&info_path(*category, file_name)?)?;
        next_manifest.remove(&(*category, file_name.clone()));
        outcome.removed += 1;
    }

    // 3. Sustain300e: publicar también el manifiesto mediante renombrado atómico.
    write_manifest(&device, &next_manifest)?;

    Ok(outcome)
}

struct ComputedSync {
    plan: IpodInfoPlan,
    to_write: Vec<PreparedFile>,
    to_remove: Vec<(IpodInfoCategory, String)>,
}

fn compute_sync_plan(
    device: &DeviceRoot,
    config: &IpodInfoSyncConfig,
    manifest: &ManifestMap,
) -> io::Result<ComputedSync> {
    let mut plan = IpodInfoPlan::default();
    let mut to_write = Vec::new();
    let mut to_remove = Vec::new();

    for category in IpodInfoCategory::ALL {
        let managed_in_cat: BTreeMap<String, String> = manifest
            .iter()
            .filter(|((cat, _), _)| *cat == category)
            .map(|((_, name), hash)| (name.clone(), hash.clone()))
            .collect();
        let managed_lower: BTreeSet<String> = managed_in_cat
            .keys()
            .map(|name| name.to_lowercase())
            .collect();

        // Detectar archivos ajenos presentes en la carpeta del iPod (nunca se tocan ni se pisan).
        let foreign_lower = scan_foreign_files_lower(device, category, &managed_lower)?;
        plan.foreign_preserved += foreign_lower.len();

        let Some(source_dir) = config.folder_for(category) else {
            // Categoría desactivada: retirar solo los archivos gestionados por Sustain.
            for file_name in managed_in_cat.keys() {
                let device_path = format!("{}/{file_name}", category.ipod_dir());
                plan.items.push(IpodInfoPlanItem {
                    category,
                    device_path,
                    action: IpodInfoAction::Remove,
                    bytes: 0,
                    truncated: false,
                });
                to_remove.push((category, file_name.clone()));
            }
            continue;
        };

        if !source_dir.is_dir() {
            plan.missing_source_folders
                .push((category, source_dir.to_path_buf()));
            continue;
        }

        let source_files = scan_source_files(source_dir, category)?;
        let mut used_lower = foreign_lower;
        let mut desired_names: BTreeSet<String> = BTreeSet::new();

        for source_path in source_files {
            let raw_bytes = fs::read(&source_path)?;
            let (payload, truncated) = prepare_payload(category, raw_bytes);
            let sha256 = sha256_hex(&payload);
            let allocated = allocate_fat32_filename(&source_path, &mut used_lower);
            // Sustain300e: FAT32 ignora mayúsculas; no añadir y después borrar el mismo archivo.
            let file_name = managed_in_cat
                .keys()
                .find(|name| name.to_lowercase() == allocated.to_lowercase())
                .cloned()
                .unwrap_or(allocated);
            desired_names.insert(file_name.clone());

            let device_path = format!("{}/{file_name}", category.ipod_dir());
            if let Some((original_bytes, written_bytes)) = truncated {
                plan.truncated_notes.push(TruncatedNoteWarning {
                    device_path: device_path.clone(),
                    original_bytes,
                    written_bytes,
                });
            }

            let dest_path = info_path(category, &file_name)?;
            let previous_hash = managed_in_cat.get(&file_name);
            let already_synced = previous_hash.is_some_and(|prev| prev == &sha256)
                && device.regular_file_len(&dest_path)? == Some(payload.len() as u64)
                && sha256_hex(&device.read_file(&dest_path, payload.len() as u64)?) == sha256;

            if already_synced {
                plan.unchanged += 1;
            } else {
                let action = if previous_hash.is_some() {
                    IpodInfoAction::Update
                } else {
                    IpodInfoAction::Add
                };
                plan.items.push(IpodInfoPlanItem {
                    category,
                    device_path,
                    action,
                    bytes: payload.len() as u64,
                    truncated: truncated.is_some(),
                });
                to_write.push(PreparedFile {
                    category,
                    file_name,
                    payload,
                    sha256,
                });
            }
        }

        for file_name in managed_in_cat.keys() {
            if !desired_names.contains(file_name) {
                let device_path = format!("{}/{file_name}", category.ipod_dir());
                plan.items.push(IpodInfoPlanItem {
                    category,
                    device_path,
                    action: IpodInfoAction::Remove,
                    bytes: 0,
                    truncated: false,
                });
                to_remove.push((category, file_name.clone()));
            }
        }
    }

    Ok(ComputedSync {
        plan,
        to_write,
        to_remove,
    })
}

fn scan_foreign_files_lower(
    device: &DeviceRoot,
    category: IpodInfoCategory,
    managed_lower: &BTreeSet<String>,
) -> io::Result<BTreeSet<String>> {
    let dir = DeviceRelativePath::new(category.ipod_dir()).expect("categoría fija");
    let mut foreign = BTreeSet::new();
    for name in device.child_names(&dir)? {
        let name = name.to_lowercase();
        if !managed_lower.contains(&name) {
            foreign.insert(name);
        }
    }
    Ok(foreign)
}

// Sustain300e: el manifiesto no puede ampliar el ámbito de estas tres carpetas.
fn info_path(category: IpodInfoCategory, name: &str) -> io::Result<DeviceRelativePath> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
        || name.ends_with(['.', ' '])
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid info filename",
        ));
    }
    DeviceRelativePath::new(format!("{}/{name}", category.ipod_dir()))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid info path"))
}

fn scan_source_files(source_dir: &Path, category: IpodInfoCategory) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(source_dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if category.accepts_extension(ext) {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

fn allocate_fat32_filename(source_path: &Path, used_lower: &mut BTreeSet<String>) -> String {
    let stem = source_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("item");
    let ext = source_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let candidate = sanitize::filename(stem, &ext, FAT32_MAX_FILENAME_CHARS);
    if used_lower.insert(candidate.to_lowercase()) {
        return candidate;
    }

    let mut suffix_index = 2usize;
    loop {
        let suffix = format!(" ({suffix_index})");
        let disambiguated =
            sanitize::filename_with_suffix(stem, &suffix, &ext, FAT32_MAX_FILENAME_CHARS);
        if used_lower.insert(disambiguated.to_lowercase()) {
            return disambiguated;
        }
        suffix_index += 1;
    }
}

/// Prepara los bytes finales: para notas (`Notes/`), trunca a 4 KB respetando límites UTF-8.
fn prepare_payload(category: IpodInfoCategory, raw: Vec<u8>) -> (Vec<u8>, Option<(usize, usize)>) {
    if category != IpodInfoCategory::Notes || raw.len() <= IPOD_NOTE_MAX_BYTES {
        return (raw, None);
    }
    let original_len = raw.len();
    let truncated = truncate_note_bytes(&raw, IPOD_NOTE_MAX_BYTES);
    let written_len = truncated.len();
    (truncated, Some((original_len, written_len)))
}

/// Trunca `bytes` a como máximo `max_bytes`. Si es UTF-8 válido, corta en un límite
/// de carácter UTF-8 para no partir caracteres multibyte.
fn truncate_note_bytes(bytes: &[u8], max_bytes: usize) -> Vec<u8> {
    if bytes.len() <= max_bytes {
        return bytes.to_vec();
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        let mut end = 0;
        for (idx, ch) in text.char_indices() {
            let next = idx + ch.len_utf8();
            if next > max_bytes {
                break;
            }
            end = next;
        }
        return text.as_bytes()[..end].to_vec();
    }
    bytes[..max_bytes].to_vec()
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn read_manifest(device: &DeviceRoot) -> io::Result<ManifestMap> {
    let path = DeviceRelativePath::new(IPOD_INFO_MANIFEST_FILE).expect("manifiesto fijo");
    let content = match device.read_to_string(&path, 4 * 1024 * 1024) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(ManifestMap::new()),
        Err(error) => return Err(error),
    };
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid info manifest");
    let mut lines = content.lines();
    if lines.next() != Some(MANIFEST_HEADER) {
        return Err(invalid());
    }
    let mut map = ManifestMap::new();
    let mut seen = BTreeSet::new();
    for line in lines {
        let parts: Vec<_> = line.split('\t').collect();
        if parts.len() != 3 {
            return Err(invalid());
        }
        let category = IpodInfoCategory::from_manifest_key(parts[0]).ok_or_else(invalid)?;
        info_path(category, parts[1])?;
        let hash = parts[2];
        if hash.len() != 64
            || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            || !seen.insert((category, parts[1].to_lowercase()))
        {
            return Err(invalid());
        }
        map.insert((category, parts[1].to_owned()), hash.to_owned());
    }
    Ok(map)
}

fn write_manifest(device: &DeviceRoot, manifest: &ManifestMap) -> io::Result<()> {
    let mut content = String::from(MANIFEST_HEADER);
    content.push('\n');
    for ((category, file_name), hash) in manifest {
        content.push_str(category.manifest_key());
        content.push('\t');
        content.push_str(file_name);
        content.push('\t');
        content.push_str(hash);
        content.push('\n');
    }
    let path = DeviceRelativePath::new(IPOD_INFO_MANIFEST_FILE).expect("manifiesto fijo");
    device.write_file(&path, content.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_only_source_rename_does_not_remove_updated_fat32_file() {
        let ipod = tempfile::tempdir().expect("ipod");
        let source = tempfile::tempdir().expect("source");
        fs::write(source.path().join("Note.txt"), b"old").expect("write");
        let config = IpodInfoSyncConfig {
            notes_folder: Some(source.path().into()),
            ..Default::default()
        };
        sync_ipod_info(ipod.path(), &config).expect("initial");
        fs::rename(
            source.path().join("Note.txt"),
            source.path().join("note.txt"),
        )
        .expect("rename");
        fs::write(source.path().join("note.txt"), b"new").expect("write");
        let plan = plan_ipod_info_sync(ipod.path(), &config).expect("plan");
        assert_eq!(plan.to_remove(), 0);
        assert_eq!(plan.to_add(), 0);
        assert_eq!(plan.to_update(), 1);
        sync_ipod_info(ipod.path(), &config).expect("update");
        assert_eq!(
            fs::read(ipod.path().join("Notes/Note.txt")).expect("read"),
            b"new"
        );
    }

    #[test]
    fn rejects_corrupt_manifest_before_any_mutation() {
        let ipod = tempfile::tempdir().expect("ipod");
        fs::create_dir_all(ipod.path().join("iPod_Control")).expect("mkdir");
        let protected = ipod.path().join("iPod_Control/keep");
        fs::write(&protected, b"protected").expect("write");
        for name in [
            "..",
            ".",
            "../iPod_Control/keep",
            "/tmp/keep",
            "C:\\keep",
            "a/b",
            "a\\b",
            "a:",
            "a.",
        ] {
            let content = format!("{MANIFEST_HEADER}\nnotes\t{name}\t{}\n", "0".repeat(64));
            fs::write(ipod.path().join(IPOD_INFO_MANIFEST_FILE), &content).expect("manifest");
            assert!(
                sync_ipod_info(ipod.path(), &IpodInfoSyncConfig::default()).is_err(),
                "{name}"
            );
            assert_eq!(fs::read(&protected).expect("read"), b"protected");
            assert_eq!(
                fs::read_to_string(ipod.path().join(IPOD_INFO_MANIFEST_FILE)).expect("read"),
                content
            );
        }
        for content in [
            "garbage",
            "notes\ta.txt\tbad",
            "sustain-ipod-info-v1\nnotes\ta.txt\tbad\n",
            "sustain-ipod-info-v1\nunknown\ta.txt\tbad\n",
        ] {
            fs::write(ipod.path().join(IPOD_INFO_MANIFEST_FILE), content).expect("manifest");
            assert!(plan_ipod_info_sync(ipod.path(), &IpodInfoSyncConfig::default()).is_err());
        }
    }

    #[test]
    fn missing_source_preserves_files_and_manifest() {
        let ipod = tempfile::tempdir().expect("ipod");
        let source = tempfile::tempdir().expect("source");
        fs::write(source.path().join("keep.txt"), b"keep").expect("write");
        let mut config = IpodInfoSyncConfig {
            notes_folder: Some(source.path().into()),
            ..Default::default()
        };
        sync_ipod_info(ipod.path(), &config).expect("initial sync");
        let manifest = fs::read(ipod.path().join(IPOD_INFO_MANIFEST_FILE)).expect("manifest");
        config.notes_folder = Some(source.path().join("absent"));
        let plan = plan_ipod_info_sync(ipod.path(), &config).expect("plan");
        assert_eq!(plan.missing_source_folders.len(), 1);
        assert!(!plan.has_changes());
        sync_ipod_info(ipod.path(), &config).expect("sync");
        assert_eq!(
            fs::read(ipod.path().join("Notes/keep.txt")).expect("read"),
            b"keep"
        );
        assert_eq!(
            fs::read(ipod.path().join(IPOD_INFO_MANIFEST_FILE)).expect("manifest"),
            manifest
        );
    }

    #[test]
    fn rejects_symlinks_in_category_file_and_manifest() {
        use std::os::unix::fs::symlink;
        let source = tempfile::tempdir().expect("source");
        fs::write(source.path().join("keep.txt"), b"new").expect("write");
        let config = IpodInfoSyncConfig {
            notes_folder: Some(source.path().into()),
            ..Default::default()
        };
        for target in ["Notes", "Notes/keep.txt", IPOD_INFO_MANIFEST_FILE] {
            let ipod = tempfile::tempdir().expect("ipod");
            let outside = tempfile::tempdir().expect("outside");
            let protected = outside.path().join("keep.txt");
            fs::write(&protected, b"keep").expect("write");
            let link_target = if target == "Notes" {
                outside.path()
            } else {
                &protected
            };
            if target == "Notes/keep.txt" {
                fs::create_dir(ipod.path().join("Notes")).expect("mkdir");
            }
            symlink(link_target, ipod.path().join(target)).expect("symlink");
            if target == "Notes/keep.txt" {
                let manifest = format!(
                    "{MANIFEST_HEADER}\nnotes\tkeep.txt\t{}\n",
                    sha256_hex(b"keep")
                );
                fs::write(ipod.path().join(IPOD_INFO_MANIFEST_FILE), manifest).expect("manifest");
            }
            assert!(sync_ipod_info(ipod.path(), &config).is_err(), "{target}");
            assert!(
                sync_ipod_info(ipod.path(), &IpodInfoSyncConfig::default()).is_err(),
                "{target}"
            );
            assert_eq!(fs::read(&protected).expect("read"), b"keep");
        }
    }

    #[test]
    fn updates_are_atomic_for_open_readers() {
        use std::io::Read;
        let ipod = tempfile::tempdir().expect("ipod");
        let source = tempfile::tempdir().expect("source");
        fs::write(source.path().join("keep.txt"), b"old").expect("write");
        let config = IpodInfoSyncConfig {
            notes_folder: Some(source.path().into()),
            ..Default::default()
        };
        sync_ipod_info(ipod.path(), &config).expect("initial");
        let mut reader = fs::File::open(ipod.path().join("Notes/keep.txt")).expect("open");
        let mut manifest_reader =
            fs::File::open(ipod.path().join(IPOD_INFO_MANIFEST_FILE)).expect("open");
        fs::write(source.path().join("keep.txt"), b"new").expect("write");
        sync_ipod_info(ipod.path(), &config).expect("update");
        let mut old = String::new();
        reader.read_to_string(&mut old).expect("read");
        assert_eq!(old, "old");
        let mut old_manifest = String::new();
        manifest_reader
            .read_to_string(&mut old_manifest)
            .expect("read");
        assert!(old_manifest.contains(&sha256_hex(b"old")));
        assert_eq!(
            fs::read(ipod.path().join("Notes/keep.txt")).expect("read"),
            b"new"
        );
    }

    #[test]
    fn cl29_fictitious_fixture_copies_exact_bytes_to_fake_device() {
        // Sustain300e: los mismos ocho archivos preparados para la revisión física CL-29.
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/prueba-info");
        let ipod = tempfile::tempdir().expect("dispositivo falso");
        let config = IpodInfoSyncConfig {
            contacts_folder: Some(source.join("contactos")),
            calendars_folder: Some(source.join("calendarios")),
            notes_folder: Some(source.join("notas")),
        };
        let plan = plan_ipod_info_sync(ipod.path(), &config).expect("vista previa");
        assert_eq!(
            (plan.to_add(), plan.to_update(), plan.to_remove()),
            (8, 0, 0)
        );
        assert!(plan.missing_source_folders.is_empty());
        assert!(plan.truncated_notes.is_empty());
        assert!(!ipod.path().join("Contacts").exists());
        let outcome = sync_ipod_info(ipod.path(), &config).expect("sincronizar copia falsa");
        assert_eq!((outcome.added, outcome.updated, outcome.removed), (8, 0, 0));
        for category in IpodInfoCategory::ALL {
            let folder = config.folder_for(category).expect("carpeta configurada");
            for entry in fs::read_dir(folder).expect("leer origen") {
                let entry = entry.expect("archivo");
                let expected = fs::read(entry.path()).expect("contenido original");
                let actual = fs::read(
                    ipod.path()
                        .join(category.ipod_dir())
                        .join(entry.file_name()),
                )
                .expect("archivo destino");
                assert_eq!(actual, expected);
                assert!(std::str::from_utf8(&actual).is_ok());
                if category == IpodInfoCategory::Notes {
                    assert!(actual.len() < IPOD_NOTE_MAX_BYTES);
                }
            }
        }
        assert!(!ipod.path().join("iPod_Control").exists());
        let second = sync_ipod_info(ipod.path(), &config).expect("segunda sincronización");
        assert_eq!((second.added, second.updated, second.removed), (0, 0, 0));
        assert_eq!(second.unchanged, 8);
    }

    #[test]
    fn syncs_contacts_calendars_and_notes_without_touching_ipod_control() {
        let ipod = tempfile::tempdir().expect("ipod dir");
        let src_contacts = tempfile::tempdir().expect("contacts dir");
        let src_calendars = tempfile::tempdir().expect("calendars dir");
        let src_notes = tempfile::tempdir().expect("notes dir");

        // Simular iPod_Control existente para comprobar que nunca se toca.
        let ipod_control = ipod.path().join("iPod_Control/iTunes");
        fs::create_dir_all(&ipod_control).expect("mkdir iPod_Control");
        let itunes_db = ipod_control.join("iTunesDB");
        fs::write(&itunes_db, b"original-db").expect("write iTunesDB");

        fs::write(
            src_contacts.path().join("Ana.vcf"),
            "BEGIN:VCARD\nFN:Ana\nEND:VCARD\n",
        )
        .expect("write vcf");
        // Archivo ignorado por extensión no admitida.
        fs::write(src_contacts.path().join("readme.md"), "ignored").expect("write md");
        fs::write(
            src_calendars.path().join("Trabajo.ics"),
            "BEGIN:VCALENDAR\nEND:VCALENDAR\n",
        )
        .expect("write ics");
        fs::write(src_notes.path().join("Lista.txt"), "Leche y pan").expect("write txt");

        let config = IpodInfoSyncConfig {
            contacts_folder: Some(src_contacts.path().to_path_buf()),
            calendars_folder: Some(src_calendars.path().to_path_buf()),
            notes_folder: Some(src_notes.path().to_path_buf()),
        };

        let plan = plan_ipod_info_sync(ipod.path(), &config).expect("plan");
        assert_eq!(plan.to_add(), 3);
        assert_eq!(plan.to_update(), 0);
        assert_eq!(plan.to_remove(), 0);

        let outcome = sync_ipod_info(ipod.path(), &config).expect("sync");
        assert_eq!(outcome.added, 3);
        assert_eq!(outcome.updated, 0);
        assert_eq!(outcome.removed, 0);
        assert!(ipod.path().join("Contacts/Ana.vcf").is_file());
        assert!(!ipod.path().join("Contacts/readme.md").exists());
        assert!(ipod.path().join("Calendars/Trabajo.ics").is_file());
        assert!(ipod.path().join("Notes/Lista.txt").is_file());
        assert_eq!(fs::read(&itunes_db).expect("read db"), b"original-db");

        // Segunda sincronización sin cambios: todo intacto.
        let plan2 = plan_ipod_info_sync(ipod.path(), &config).expect("plan 2");
        assert!(!plan2.has_changes());
        assert_eq!(plan2.unchanged, 3);
    }

    #[test]
    fn preserves_foreign_files_and_disambiguates_collisions() {
        let ipod = tempfile::tempdir().expect("ipod dir");
        let src_notes = tempfile::tempdir().expect("notes dir");

        // Archivo ajeno en el iPod (no está en el manifiesto de Sustain).
        let notes_dir = ipod.path().join("Notes");
        fs::create_dir_all(&notes_dir).expect("mkdir Notes");
        fs::write(notes_dir.join("Ideas.txt"), "ajeno").expect("write foreign");
        fs::write(notes_dir.join("Otro.txt"), "tambien ajeno").expect("write foreign 2");

        // Origen con el mismo nombre que el archivo ajeno.
        fs::write(src_notes.path().join("Ideas.txt"), "desde sustain").expect("write src");

        let config = IpodInfoSyncConfig {
            notes_folder: Some(src_notes.path().to_path_buf()),
            ..IpodInfoSyncConfig::default()
        };

        let plan = plan_ipod_info_sync(ipod.path(), &config).expect("plan");
        assert_eq!(plan.foreign_preserved, 2);
        assert_eq!(plan.to_add(), 1);
        assert_eq!(plan.items[0].device_path, "Notes/Ideas (2).txt");

        sync_ipod_info(ipod.path(), &config).expect("sync");
        assert_eq!(
            fs::read_to_string(notes_dir.join("Ideas.txt")).expect("read foreign"),
            "ajeno"
        );
        assert_eq!(
            fs::read_to_string(notes_dir.join("Ideas (2).txt")).expect("read managed"),
            "desde sustain"
        );

        // Al desactivar Notas, solo borra el archivo gestionado y conserva los ajenos.
        let disabled = IpodInfoSyncConfig::default();
        let outcome = sync_ipod_info(ipod.path(), &disabled).expect("disable sync");
        assert_eq!(outcome.removed, 1);
        assert!(notes_dir.join("Ideas.txt").is_file());
        assert!(notes_dir.join("Otro.txt").is_file());
        assert!(!notes_dir.join("Ideas (2).txt").exists());
    }

    #[test]
    fn truncates_notes_over_4kb_on_utf8_boundary_and_reports_warning() {
        let ipod = tempfile::tempdir().expect("ipod dir");
        let src_notes = tempfile::tempdir().expect("notes dir");

        // Cada 'á' ocupa 2 bytes en UTF-8; 2500 repeticiones = 5000 bytes (> 4096).
        let big_note = "á".repeat(2500);
        fs::write(src_notes.path().join("Larga.txt"), &big_note).expect("write big note");

        let config = IpodInfoSyncConfig {
            notes_folder: Some(src_notes.path().to_path_buf()),
            ..IpodInfoSyncConfig::default()
        };

        let plan = plan_ipod_info_sync(ipod.path(), &config).expect("plan");
        assert_eq!(plan.truncated_notes.len(), 1);
        assert_eq!(plan.truncated_notes[0].original_bytes, 5000);
        assert_eq!(plan.truncated_notes[0].written_bytes, 4096);

        let outcome = sync_ipod_info(ipod.path(), &config).expect("sync");
        assert_eq!(outcome.truncated_notes, 1);

        let written = fs::read(ipod.path().join("Notes/Larga.txt")).expect("read written");
        assert!(written.len() <= IPOD_NOTE_MAX_BYTES);
        assert!(std::str::from_utf8(&written).is_ok());
    }

    #[test]
    fn sanitizes_fat32_filenames() {
        let ipod = tempfile::tempdir().expect("ipod dir");
        let src_notes = tempfile::tempdir().expect("notes dir");

        // En Linux, ':' y '?' son válidos en ext4 pero ilegales en FAT32.
        fs::write(src_notes.path().join("Nota: 1?.txt"), "hola").expect("write note");

        let config = IpodInfoSyncConfig {
            notes_folder: Some(src_notes.path().to_path_buf()),
            ..IpodInfoSyncConfig::default()
        };

        let plan = plan_ipod_info_sync(ipod.path(), &config).expect("plan");
        assert_eq!(plan.items.len(), 1);
        assert_eq!(plan.items[0].device_path, "Notes/Nota_ 1_.txt");
    }
}
