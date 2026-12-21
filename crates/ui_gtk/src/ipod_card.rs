// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Cabecera del iPod en el panel del dispositivo, como la de iTunes: un dibujo
//! del iPod según su modelo y color, y modelo, generación, canciones,
//! capacidad y última sincronización.
//!
//! El modelo sale de `iPod_Control/Device/SysInfo` (`ModelNumStr`, p. ej.
//! `xC297`); el dibujo es propio (SVG), no una imagen de Apple.

use std::path::Path;
use std::time::SystemTime;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use sustain_i18n::{gettext, tr_format};

#[path = "ipod_models.rs"]
mod models;

/// Colores de iPod (todos los de la tabla de modelos).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum IpodColor {
    Black,
    Blue,
    Gold,
    Graphite,
    Green,
    Orange,
    Pink,
    Purple,
    Red,
    Silver,
    SpaceGray,
    U2,
    White,
    Yellow,
}

impl IpodColor {
    /// La parte de color del nombre de su imagen (`nano6-silver.png`).
    fn image_key(self) -> &'static str {
        match self {
            Self::Black => "black",
            Self::Blue => "blue",
            Self::Gold => "gold",
            Self::Graphite => "graphite",
            Self::Green => "green",
            Self::Orange => "orange",
            Self::Pink => "pink",
            Self::Purple => "purple",
            Self::Red => "red",
            Self::Silver => "silver",
            Self::SpaceGray => "spacegray",
            Self::U2 => "u2",
            Self::White => "white",
            Self::Yellow => "yellow",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct IpodModel {
    pub(crate) name: &'static str,
    pub(crate) generation: &'static str,
    pub(crate) nominal: &'static str,
    pub(crate) color: IpodColor,
    /// Familia de imagen (`classic7`, `nano6`, `shuffle4`…).
    pub(crate) family: &'static str,
}

/// Cualquier modelo de la era iTunes por número de modelo, sin la letra
/// inicial (`MC297` → `C297`). Tabla generada de libgpod + posteriores.
pub(crate) fn model_for(model_number: &str) -> Option<IpodModel> {
    let code = model_number.trim();
    let code = code
        .strip_prefix(['x', 'M', 'P'])
        .unwrap_or(code)
        .to_ascii_uppercase();
    let code = code.get(..4).unwrap_or(&code);
    models::MODELS
        .iter()
        .find(|(number, ..)| *number == code)
        .map(|&(_, name, generation, nominal, color, family)| IpodModel {
            name,
            generation,
            nominal,
            color,
            family,
        })
}

/// El número de modelo por los 3 últimos caracteres del número de serie.
pub(crate) fn model_for_serial(serial: &str) -> Option<&'static str> {
    let suffix = serial.trim().get(serial.trim().len().saturating_sub(3)..)?;
    models::SERIAL_SUFFIXES
        .iter()
        .find(|(end, _)| end.eq_ignore_ascii_case(suffix))
        .map(|(_, number)| *number)
}

/// Sustain300e: categoría de modelo del iPod para elegir pestañas, opciones e ilustración.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum IpodKind {
    Classic,
    Nano,
    Shuffle,
    Other,
}

impl IpodKind {
    /// Clasifica una clave de familia de `ipod_models.rs` (`classic7`, `nano6`, `shuffle4`…).
    pub(crate) fn from_family(family: &str) -> Self {
        if family.starts_with("shuffle") {
            Self::Shuffle
        } else if family.starts_with("nano") {
            Self::Nano
        } else if family.starts_with("classic")
            || matches!(family, "video" | "photo" | "mini")
            || family.starts_with("ipod")
        {
            Self::Classic
        } else {
            Self::Other
        }
    }

    /// Respaldo a partir de los catálogos presentes en el punto de montaje cuando no hay
    /// `SysInfo` ni identidad USB (útil para nano 6G/7G, shuffle 3G/4G y pruebas sintéticas).
    fn from_mount_files(mount: &Path) -> Self {
        let itunes = mount.join("iPod_Control/iTunes");
        if itunes.join("iTunesSD").is_file()
            && !itunes.join("iTunesCDB").is_file()
            && !itunes
                .join("iTunesDB")
                .metadata()
                .is_ok_and(|m| m.len() > 0)
        {
            return Self::Shuffle;
        }
        if itunes.join("iTunesCDB").is_file() || itunes.join("iTunes Library.itlp").is_dir() {
            return Self::Nano;
        }
        if itunes.join("iTunesDB").is_file() {
            return Self::Classic;
        }
        Self::Other
    }
}

/// Sustain300e: categoría ligera del iPod montado en `mount` (sin contar canciones ni consultar statfs).
pub(crate) fn ipod_kind(mount: &Path) -> IpodKind {
    if let Ok(text) = std::fs::read_to_string(mount.join("iPod_Control/Device/SysInfo"))
        && let Some(model) = text
            .lines()
            .find_map(|line| line.strip_prefix("ModelNumStr:").map(str::trim))
            .and_then(model_for)
    {
        return IpodKind::from_family(model.family);
    }
    if let Some((product, serial)) = usb_identity(mount) {
        if let Some(model) = model_from_table(&serial).and_then(|m| model_for(&m)) {
            return IpodKind::from_family(model.family);
        }
        if let Some((family, ..)) = family_for_usb(product) {
            return IpodKind::from_family(family);
        }
    }
    IpodKind::from_mount_files(mount)
}

/// Sustain300e: indica si el iPod montado en `mount` es un iPod Classic (6G/6.5G/7G).
pub(crate) fn is_classic_ipod(mount: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(mount.join("iPod_Control/Device/SysInfo")) else {
        return false;
    };
    text.lines()
        .find_map(|line| line.strip_prefix("ModelNumStr:").map(str::trim))
        .and_then(model_for)
        .is_some_and(|model| model.family.starts_with("classic"))
}

fn color_name(color: IpodColor) -> String {
    match color {
        IpodColor::Black => gettext("black"),
        IpodColor::Blue => gettext("blue"),
        IpodColor::Gold => gettext("gold"),
        IpodColor::Graphite => gettext("graphite"),
        IpodColor::Green => gettext("green"),
        IpodColor::Orange => gettext("orange"),
        IpodColor::Pink => gettext("pink"),
        IpodColor::Purple => gettext("purple"),
        IpodColor::Red => gettext("red"),
        IpodColor::Silver => gettext("silver"),
        IpodColor::SpaceGray => gettext("space gray"),
        IpodColor::U2 => "U2".to_owned(),
        IpodColor::White => gettext("white"),
        IpodColor::Yellow => gettext("yellow"),
    }
}

/// La familia por el id de producto USB de Apple (lo que da cualquier iPod,
/// iPhone o iPad aunque no tenga `SysInfo`): (familia, nombre, generación).
pub(crate) fn family_for_usb(
    product_id: u16,
) -> Option<(&'static str, &'static str, &'static str)> {
    models::USB_FAMILIES
        .iter()
        .find(|(id, ..)| *id == product_id)
        .map(|&(_, family, name, generation)| (family, name, generation))
}

/// El id de producto USB y el número de serie USB (el GUID FireWire) del
/// iPod montado en `mount`, desde /proc/mounts y sysfs (sin permisos).
fn usb_identity(mount: &Path) -> Option<(u16, String)> {
    let mounts = std::fs::read_to_string("/proc/mounts").ok()?;
    let wanted = mount.to_string_lossy().replace(' ', "\\040");
    let device = mounts.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let device = parts.next()?;
        (parts.next()? == wanted).then(|| device.to_owned())
    })?;
    let name = Path::new(&device)
        .file_name()?
        .to_string_lossy()
        .into_owned();
    let disk: String = name
        .trim_end_matches(|c: char| c.is_ascii_digit())
        .to_owned();
    let mut dir = std::fs::canonicalize(format!("/sys/block/{disk}/device")).ok()?;
    while !dir.join("idProduct").is_file() {
        dir = dir.parent()?.to_path_buf();
    }
    let product = std::fs::read_to_string(dir.join("idProduct")).ok()?;
    let serial = std::fs::read_to_string(dir.join("serial")).unwrap_or_default();
    Some((
        u16::from_str_radix(product.trim(), 16).ok()?,
        serial.trim().to_owned(),
    ))
}

/// Sustain300e: el número de modelo de los iPod sin `SysInfo` (nano 6G en
/// adelante, shuffle), anotado por GUID en `<datos>/ipod/modelos.tsv`
/// (`GUID<TAB>modelo`): lo escribe `remember_model` la primera vez que se
/// lee la información extendida del iPod, o a mano (p. ej. el color de un
/// shuffle que el número de serie no dice).
fn model_from_table(serial: &str) -> Option<String> {
    let table = std::fs::read_to_string(data_dir().join("ipod/modelos.tsv")).ok()?;
    table.lines().find_map(|line| {
        let (guid, model) = line.split_once('\t')?;
        guid.trim()
            .eq_ignore_ascii_case(serial)
            .then(|| model.trim().to_owned())
    })
}

/// El dibujo del iPod (classic/video) en su color: frente de aluminio
/// anodizado con brillo metálico, pantalla con reflejo y rueda de clic.
/// Sustain300e: la información extendida del iPod (páginas SCSI 0xC2…,
/// el plist que también lee libgpod) con `sg_inq`; el paquete instala una
/// regla udev que da acceso al usuario de la sesión a los iPod. Devuelve el
/// número de modelo (`ModelNumStr`, o el del sufijo del número de serie).
fn model_from_extended(mount: &Path) -> Option<String> {
    let device = block_device(mount)?;
    let run = |page: &str| {
        std::process::Command::new("sg_inq")
            .args(["-p", page, "-r"])
            .arg(&device)
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| out.stdout)
    };
    let pages = run("0xc0")?;
    let count = usize::from(*pages.get(3)?);
    let mut xml = Vec::new();
    for page in pages.get(4..4 + count)? {
        let out = run(&format!("0x{page:02x}"))?;
        let len = usize::from(*out.get(3)?);
        xml.extend_from_slice(out.get(4..4 + len)?);
    }
    let text = String::from_utf8_lossy(&xml);
    let value = |key: &str| {
        let after = text.split(&format!("<key>{key}</key>")).nth(1)?;
        let start = after.find('>')? + 1;
        let end = after[start..].find('<')? + start;
        Some(after[start..end].trim().to_owned())
    };
    value("ModelNumStr").or_else(|| {
        value("SerialNumber").and_then(|serial| model_for_serial(&serial).map(str::to_owned))
    })
}

/// El dispositivo de bloque (`/dev/sdb`) del volumen montado en `mount`.
fn block_device(mount: &Path) -> Option<String> {
    let mounts = std::fs::read_to_string("/proc/mounts").ok()?;
    let wanted = mount.to_string_lossy().replace(' ', "\\040");
    let device = mounts.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let device = parts.next()?;
        (parts.next()? == wanted).then(|| device.to_owned())
    })?;
    Some(
        device
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .to_owned(),
    )
}

/// Anota en `modelos.tsv` el modelo leído, para no volver a consultarlo.
fn remember_model(serial: &str, model: &str) {
    let path = data_dir().join("ipod/modelos.tsv");
    let mut table = std::fs::read_to_string(&path).unwrap_or_default();
    if !table.is_empty() && !table.ends_with('\n') {
        table.push('\n');
    }
    table.push_str(&format!("{serial}\t{model}\n"));
    let _ = std::fs::create_dir_all(data_dir().join("ipod"));
    let _ = std::fs::write(path, table);
}

/// La imagen del iPod: la del número de modelo exacto (`C297.png`), la de
/// su familia y color (`nano6-silver.png`), la de su familia (`nano6.png`),
/// la de la familia por USB, o `None` (dibujo).
pub(crate) fn ipod_image(facts: &IpodFacts) -> Option<std::path::PathBuf> {
    let folder = data_dir().join("ipod");
    let mut candidates = Vec::new();
    if let Some(number) = &facts.model_number {
        let code = number
            .trim()
            .trim_start_matches(['x', 'M', 'P'])
            .to_ascii_uppercase();
        candidates.push(folder.join(format!("{code}.png")));
        // `modelos.tsv` puede dar directamente la clave de imagen.
        candidates.push(folder.join(format!("{}.png", number.trim().to_ascii_lowercase())));
    }
    if let Some(model) = facts.model {
        candidates.push(folder.join(format!("{}-{}.png", model.family, model.color.image_key())));
        candidates.push(folder.join(format!("{}.png", model.family)));
        // Sustain300e: para variantes de año (`shuffle4b`, `shuffle4c`, `nano7b`), probar la base.
        let base_family = model
            .family
            .trim_end_matches(|c: char| c.is_ascii_lowercase());
        if base_family != model.family && !base_family.is_empty() {
            candidates.push(folder.join(format!("{base_family}-{}.png", model.color.image_key())));
            candidates.push(folder.join(format!("{base_family}.png")));
        }
    }
    if let Some((family, ..)) = facts.usb_product.and_then(family_for_usb) {
        candidates.push(folder.join(format!("{family}.png")));
    }
    candidates.into_iter().find(|path| path.is_file())
}

pub(crate) fn ipod_svg(color: IpodColor) -> String {
    // (metal claro, metal oscuro, borde, rueda claro, rueda oscuro, centro, marcas)
    let (m1, m2, edge, w1, w2, center, marks) = match color {
        IpodColor::Black | IpodColor::Graphite | IpodColor::SpaceGray | IpodColor::U2 => (
            "#4a4b50", "#1b1c1f", "#0c0c0e", "#2a2b2f", "#141518", "#232428", "#9a9ca3",
        ),
        // El dibujo solo distingue metal oscuro, plateado y blanco; los
        // colores (nano, shuffle) usan su imagen y, si falta, el plateado.
        IpodColor::Silver
        | IpodColor::Gold
        | IpodColor::Yellow
        | IpodColor::Purple
        | IpodColor::Pink
        | IpodColor::Orange
        | IpodColor::Green
        | IpodColor::Blue
        | IpodColor::Red => (
            "#f4f5f7", "#b9bcc2", "#8d9096", "#ffffff", "#e6e7ea", "#d4d6da", "#8a8d93",
        ),
        IpodColor::White => (
            "#ffffff", "#e4e4e4", "#bdbdbd", "#ffffff", "#f1f1f1", "#e9e9e9", "#9a9a9e",
        ),
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="66" height="110" viewBox="0 0 120 200">
<defs>
<linearGradient id="metal" x1="0" y1="0" x2="1" y2="0">
<stop offset="0" stop-color="{m2}"/><stop offset="0.18" stop-color="{m1}"/><stop offset="0.5" stop-color="{m2}"/>
<stop offset="0.82" stop-color="{m1}"/><stop offset="1" stop-color="{m2}"/></linearGradient>
<linearGradient id="cepillado" x1="0" y1="0" x2="0" y2="1">
<stop offset="0" stop-color="#fff" stop-opacity="0.18"/><stop offset="0.45" stop-color="#fff" stop-opacity="0"/>
<stop offset="1" stop-color="#000" stop-opacity="0.12"/></linearGradient>
<linearGradient id="pantalla" x1="0" y1="0" x2="0" y2="1">
<stop offset="0" stop-color="#f4f8fb"/><stop offset="1" stop-color="#c9d8e4"/></linearGradient>
<linearGradient id="barra" x1="0" y1="0" x2="0" y2="1">
<stop offset="0" stop-color="#8fb8e8"/><stop offset="1" stop-color="#3f7fcf"/></linearGradient>
<radialGradient id="rueda" cx="0.5" cy="0.35" r="0.7">
<stop offset="0" stop-color="{w1}"/><stop offset="1" stop-color="{w2}"/></radialGradient>
<linearGradient id="reflejo" x1="0" y1="0" x2="1" y2="1">
<stop offset="0" stop-color="#fff" stop-opacity="0.55"/><stop offset="0.5" stop-color="#fff" stop-opacity="0"/></linearGradient>
</defs>
<rect x="4" y="2" width="112" height="196" rx="14" fill="url(#metal)" stroke="{edge}" stroke-width="1.5"/>
<rect x="4" y="2" width="112" height="196" rx="14" fill="url(#cepillado)"/>
<rect x="15" y="14" width="90" height="70" rx="3" fill="#050506"/>
<rect x="18" y="17" width="84" height="64" rx="1.5" fill="url(#pantalla)"/>
<rect x="18" y="17" width="84" height="7" fill="url(#barra)"/>
<text x="60" y="22.8" font-family="sans-serif" font-size="5" font-weight="bold" fill="#fff" text-anchor="middle">iPod</text>
<rect x="18" y="26" width="84" height="8" fill="url(#barra)" opacity="0.85"/>
<rect x="22" y="28.5" width="30" height="3" rx="1" fill="#fff"/>
<rect x="22" y="38.5" width="40" height="3" rx="1" fill="#46505a"/>
<rect x="22" y="47.5" width="34" height="3" rx="1" fill="#46505a"/>
<rect x="22" y="56.5" width="44" height="3" rx="1" fill="#46505a"/>
<rect x="22" y="65.5" width="28" height="3" rx="1" fill="#46505a"/>
<path d="M18 17 h84 v26 L18 70 z" fill="url(#reflejo)" opacity="0.5"/>
<circle cx="60" cy="142" r="41" fill="url(#rueda)" stroke="{edge}" stroke-width="1"/>
<circle cx="60" cy="142" r="40" fill="none" stroke="#fff" stroke-opacity="0.12" stroke-width="1"/>
<circle cx="60" cy="142" r="15" fill="{center}" stroke="{edge}" stroke-width="1"/>
<circle cx="60" cy="142" r="14" fill="url(#cepillado)"/>
<text x="60" y="114" font-family="sans-serif" font-size="7.5" font-weight="bold" fill="{marks}" text-anchor="middle">MENU</text>
<path d="M30 139 l-5 3 l5 3 z M36 139 l-5 3 l5 3 z M24 139 h1.4 v6 h-1.4 z" fill="{marks}"/>
<path d="M84 139 l5 3 l-5 3 z M90 139 l5 3 l-5 3 z M94.6 139 h1.4 v6 h-1.4 z" fill="{marks}"/>
<path d="M55 169 l4 3 l-4 3 z M61 169 h1.6 v6 h-1.6 z M64 169 h1.6 v6 h-1.6 z" fill="{marks}"/>
</svg>"##
    )
}

/// Sustain300e: paleta de aluminio anodizado por color para los dibujos SVG de nano y shuffle.
fn anodized_palette(color: IpodColor) -> (&'static str, &'static str, &'static str) {
    // (brillo claro, cuerpo base, borde)
    match color {
        IpodColor::Black | IpodColor::U2 => ("#4c4e54", "#1f2024", "#101114"),
        IpodColor::Graphite | IpodColor::SpaceGray => ("#7c8087", "#52555c", "#34363b"),
        IpodColor::Silver => ("#f2f4f7", "#c6c9cf", "#8e9299"),
        IpodColor::White => ("#ffffff", "#e7e8ec", "#b8bbc2"),
        IpodColor::Blue => ("#69b6ef", "#2c82c9", "#1d5d94"),
        IpodColor::Green => ("#98d66c", "#63aa38", "#447b24"),
        IpodColor::Orange => ("#f7a35c", "#df6d22", "#a54a10"),
        IpodColor::Pink => ("#f68db8", "#d84c86", "#9f2e5d"),
        IpodColor::Purple => ("#b48be0", "#7c4eb3", "#563282"),
        IpodColor::Red => ("#ea5d5d", "#bf2323", "#881515"),
        IpodColor::Yellow => ("#f8df67", "#deb926", "#a88912"),
        IpodColor::Gold => ("#edd6a0", "#c9a864", "#96793c"),
    }
}

/// Sustain300e: dibujo SVG del iPod según su categoría (Classic, nano 6G o shuffle 4G) y color.
pub(crate) fn ipod_svg_for_kind(kind: IpodKind, color: IpodColor) -> String {
    match kind {
        IpodKind::Nano => ipod_nano6_svg(color),
        IpodKind::Shuffle => ipod_shuffle4_svg(color),
        IpodKind::Classic | IpodKind::Other => ipod_svg(color),
    }
}

/// Sustain300e: dibujo SVG del iPod nano 6G (cuadrado multitáctil de aluminio anodizado).
fn ipod_nano6_svg(color: IpodColor) -> String {
    let (m1, m2, edge) = anodized_palette(color);
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="84" height="84" viewBox="0 0 120 120">
<defs>
<linearGradient id="nmetal" x1="0" y1="0" x2="1" y2="1">
<stop offset="0" stop-color="{m1}"/><stop offset="0.5" stop-color="{m2}"/><stop offset="1" stop-color="{m1}"/></linearGradient>
<linearGradient id="ngloss" x1="0" y1="0" x2="1" y2="1">
<stop offset="0" stop-color="#fff" stop-opacity="0.32"/><stop offset="0.55" stop-color="#fff" stop-opacity="0"/></linearGradient>
</defs>
<rect x="4" y="4" width="112" height="112" rx="14" fill="url(#nmetal)" stroke="{edge}" stroke-width="2"/>
<rect x="12" y="12" width="96" height="96" rx="8" fill="#101216"/>
<rect x="16" y="16" width="88" height="88" rx="4" fill="#1d222b"/>
<rect x="16" y="16" width="88" height="10" rx="2" fill="#0d1015"/>
<text x="60" y="23.5" font-family="sans-serif" font-size="6.5" font-weight="bold" fill="#d8dee9" text-anchor="middle">12:00</text>
<rect x="24" y="33" width="31" height="31" rx="7" fill="#ef7d22"/>
<circle cx="36" cy="52" r="4" fill="#fff"/>
<rect x="39" y="40" width="2.6" height="12" fill="#fff"/>
<rect x="39" y="40" width="8" height="3" fill="#fff"/>
<rect x="65" y="33" width="31" height="31" rx="7" fill="#3a8ee6"/>
<circle cx="80.5" cy="48.5" r="9" fill="none" stroke="#fff" stroke-width="2"/>
<circle cx="80.5" cy="48.5" r="3" fill="#fff"/>
<rect x="24" y="69" width="31" height="31" rx="7" fill="#8b4bc9"/>
<circle cx="39.5" cy="81" r="4.5" fill="#fff"/>
<path d="M33 93 c1-5 12-5 13 0" fill="none" stroke="#fff" stroke-width="2.5" stroke-linecap="round"/>
<rect x="65" y="69" width="31" height="31" rx="7" fill="#52b346"/>
<circle cx="80.5" cy="84.5" r="7" fill="#ffe066"/>
<circle cx="80.5" cy="84.5" r="3.5" fill="#e67e22"/>
<path d="M16 16 h88 v34 L16 74 z" fill="url(#ngloss)"/>
</svg>"##
    )
}

/// Sustain300e: dibujo SVG del iPod shuffle 4G (cuadrado compacto con anillo de control circular).
fn ipod_shuffle4_svg(color: IpodColor) -> String {
    let (m1, m2, edge) = anodized_palette(color);
    let ring_dark = matches!(color, IpodColor::Silver | IpodColor::White);
    let (ring_bg, ring_stroke, symbol) = if ring_dark {
        ("#ffffff", "#a4a8b0", "#4b4f56")
    } else {
        ("#f7f8fa", edge, "#2f333a")
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="80" viewBox="0 0 120 120">
<defs>
<linearGradient id="smetal" x1="0" y1="0" x2="1" y2="1">
<stop offset="0" stop-color="{m1}"/><stop offset="0.5" stop-color="{m2}"/><stop offset="1" stop-color="{m1}"/></linearGradient>
<linearGradient id="ssheen" x1="0" y1="0" x2="0" y2="1">
<stop offset="0" stop-color="#fff" stop-opacity="0.22"/><stop offset="0.5" stop-color="#fff" stop-opacity="0"/>
<stop offset="1" stop-color="#000" stop-opacity="0.12"/></linearGradient>
</defs>
<rect x="6" y="6" width="108" height="108" rx="14" fill="url(#smetal)" stroke="{edge}" stroke-width="2"/>
<rect x="6" y="6" width="108" height="108" rx="14" fill="url(#ssheen)"/>
<circle cx="60" cy="60" r="40" fill="{ring_bg}" stroke="{ring_stroke}" stroke-width="1.5"/>
<circle cx="60" cy="60" r="19" fill="url(#smetal)" stroke="{ring_stroke}" stroke-width="1.4"/>
<path d="M56 30 h8 M60 26 v8" stroke="{symbol}" stroke-width="2.2" stroke-linecap="round"/>
<path d="M56 90 h8" stroke="{symbol}" stroke-width="2.2" stroke-linecap="round"/>
<path d="M35 56 l-6 4 l6 4 z M41 56 l-6 4 l6 4 z M27.5 56 h1.8 v8 h-1.8 z" fill="{symbol}"/>
<path d="M79 56 l6 4 l-6 4 z M85 56 l6 4 l-6 4 z M90.7 56 h1.8 v8 h-1.8 z" fill="{symbol}"/>
<path d="M53.5 56 l5.5 4 l-5.5 4 z M61 56 h2.2 v8 h-2.2 z M64.8 56 h2.2 v8 h-2.2 z" fill="#ffffff"/>
</svg>"##
    )
}

/// Lo que el panel muestra del iPod montado en `mount`.
pub(crate) struct IpodFacts {
    pub(crate) kind: IpodKind,
    pub(crate) model: Option<IpodModel>,
    pub(crate) model_number: Option<String>,
    /// Sustain300e: id de producto USB (familia), si se pudo leer.
    pub(crate) usb_product: Option<u16>,
    /// Sustain300e: número de serie del iPod (SysInfo o USB).
    pub(crate) serial_number: Option<String>,
    /// Sustain300e: versión de firmware/software si aparece en SysInfo.
    pub(crate) software_version: Option<String>,
    /// Sustain300e: formato del volumen del iPod (p. ej. "Windows" para FAT32, "Macintosh" para HFS+).
    pub(crate) format: Option<String>,
    pub(crate) songs: usize,
    pub(crate) last_sync: Option<SystemTime>,
    pub(crate) total_bytes: u64,
    pub(crate) free_bytes: u64,
}

/// Sustain300e: bytes ocupados por categorías distintas a audio en el iPod
/// (para la barra de capacidad estilo iTunes).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct IpodCategoryBytes {
    pub(crate) video: u64,
    pub(crate) photos: u64,
    pub(crate) games: u64,
}

fn dir_size_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                total = total.saturating_add(meta.len());
            } else if meta.is_dir() {
                total = total.saturating_add(dir_size_bytes(&path));
            }
        }
    }
    total
}

fn is_video_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "mp4" | "m4v" | "mov" | "3gp"
            )
        })
}

fn video_files_size_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() && is_video_extension(&path) {
                total = total.saturating_add(meta.len());
            } else if meta.is_dir() {
                total = total.saturating_add(video_files_size_bytes(&path));
            }
        }
    }
    total
}

/// Sustain300e: mide el espacio ocupado por Video, Fotos y Juegos en el punto de montaje del iPod.
/// En el iPod Classic los videos viven dentro de `iPod_Control/Music/Fxx` como `.mp4`/`.m4v`/`.mov`
/// (y en algunos modelos también bajo `iPod_Control/Video`, `Movies` o `Videos`).
pub(crate) fn measure_ipod_categories(mount: &Path) -> IpodCategoryBytes {
    let video = video_files_size_bytes(&mount.join("iPod_Control/Music"))
        .saturating_add(dir_size_bytes(&mount.join("iPod_Control/Video")))
        .saturating_add(dir_size_bytes(&mount.join("Movies")))
        .saturating_add(dir_size_bytes(&mount.join("Videos")));
    let photos = dir_size_bytes(&mount.join("Photos"));
    let games = dir_size_bytes(&mount.join("iPod_Control/Games_RO"));
    IpodCategoryBytes {
        video,
        photos,
        games,
    }
}

/// Sustain300e: extrae el valor de una clave en un plist XML (p. ej. `SysInfoExtended`).
fn plist_value(xml: &str, key: &str) -> Option<String> {
    let after = xml.split(&format!("<key>{key}</key>")).nth(1)?;
    let start = after.find('>')? + 1;
    let end = after[start..].find('<')? + start;
    let value = after[start..end].trim();
    (!value.is_empty()).then(|| value.to_owned())
}

/// Sustain300e: normaliza la cadena de versión de firmware de `SysInfo` o `SysInfoExtended`.
/// Acepta formatos como `"0x02040000 (2.0.4)"`, `"2.0.4"` o el entero decimal/hex `VisibleBuildID`.
fn parse_firmware_version(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if let (Some(open), Some(close)) = (raw.find('('), raw.rfind(')'))
        && open + 1 < close
    {
        let inner = raw[open + 1..close].trim();
        if !inner.is_empty() {
            return Some(inner.to_owned());
        }
    }
    // Si es un entero decimal o hexadecimal del tipo VisibleBuildID (0x02040000 = 2.0.4),
    // decodificar sus octetos BCD (major.minor.patch).
    let numeric = if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else if raw.chars().all(|c| c.is_ascii_digit()) {
        raw.parse::<u32>().ok()
    } else {
        None
    };
    if let Some(val) = numeric {
        let major = (val >> 24) & 0xff;
        let minor = (val >> 20) & 0x0f;
        let patch = (val >> 16) & 0x0f;
        if major > 0 {
            return Some(format!("{major}.{minor}.{patch}"));
        }
        return None;
    }
    Some(raw.to_owned())
}

/// Sustain300e: formato del sistema de archivos del volumen montado en `mount`,
/// con los nombres clásicos de iTunes ("Windows" para FAT/exFAT, "Macintosh" para HFS/HFS+).
fn filesystem_format(mount: &Path) -> Option<String> {
    let mounts = std::fs::read_to_string("/proc/mounts").ok()?;
    let wanted = mount.to_string_lossy().replace(' ', "\\040");
    let fstype = mounts.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let _device = parts.next()?;
        let target = parts.next()?;
        let fstype = parts.next()?;
        (target == wanted).then(|| fstype.to_owned())
    })?;
    Some(match fstype.as_str() {
        "vfat" | "msdos" | "fat" | "exfat" => "Windows".to_owned(),
        "hfs" | "hfsplus" => "Macintosh".to_owned(),
        other => other.to_uppercase(),
    })
}

pub(crate) fn read_facts(mount: &Path) -> IpodFacts {
    let usb = usb_identity(mount);
    let sysinfo = std::fs::read_to_string(mount.join("iPod_Control/Device/SysInfo")).ok();
    let sysinfo_field = |prefix: &str| {
        sysinfo.as_deref().and_then(|text| {
            text.lines()
                .find_map(|line| line.strip_prefix(prefix).map(|v| v.trim().to_owned()))
                .filter(|v| !v.is_empty())
        })
    };
    let model_number = sysinfo_field("ModelNumStr:")
        .or_else(|| {
            usb.as_ref()
                .and_then(|(_, serial)| model_from_table(serial))
        })
        .or_else(|| {
            let model = model_from_extended(mount)?;
            if let Some((_, serial)) = &usb {
                remember_model(serial, &model);
            }
            Some(model)
        });
    let serial_number = sysinfo_field("pszSerialNumber:")
        .or_else(|| sysinfo_field("SerialNumber:"))
        .or_else(|| {
            usb.as_ref()
                .map(|(_, s)| s.clone())
                .filter(|s| !s.is_empty())
        });
    let sysinfo_extended =
        std::fs::read_to_string(mount.join("iPod_Control/Device/SysInfoExtended")).ok();
    let software_version = sysinfo_field("visibleBuildID:")
        .or_else(|| sysinfo_field("buildID:"))
        .and_then(|raw| parse_firmware_version(&raw))
        .or_else(|| {
            let xml = sysinfo_extended.as_deref()?;
            plist_value(xml, "VisibleBuildID")
                .or_else(|| plist_value(xml, "FirmwareVersion"))
                .or_else(|| plist_value(xml, "ProductVersion"))
                .or_else(|| plist_value(xml, "BuildID"))
                .and_then(|raw| parse_firmware_version(&raw))
        });
    // Las canciones: los archivos de música (sin abrir el iTunesDB, que es grande).
    let songs = std::fs::read_dir(mount.join("iPod_Control/Music"))
        .map(|folders| {
            folders
                .flatten()
                .filter_map(|folder| std::fs::read_dir(folder.path()).ok())
                .map(|files| files.flatten().filter(|f| f.path().is_file()).count())
                .sum()
        })
        .unwrap_or(0);
    // Sustain300e: última sincronización según la base real del modelo (Classic: iTunesDB,
    // nano 6G/7G: iTunesCDB / Library.itdb, shuffle 3G/4G: iTunesSD).
    let last_sync = [
        "iPod_Control/iTunes/iTunesCDB",
        "iPod_Control/iTunes/iTunesSD",
        "iPod_Control/iTunes/iTunes Library.itlp/Library.itdb",
        "iPod_Control/iTunes/iTunesDB",
    ]
    .into_iter()
    .filter_map(|rel| {
        let meta = std::fs::metadata(mount.join(rel)).ok()?;
        (meta.len() > 0).then(|| meta.modified().ok()).flatten()
    })
    .max()
    .or_else(|| {
        std::fs::metadata(mount.join("iPod_Control/iTunes/iTunesDB"))
            .and_then(|metadata| metadata.modified())
            .ok()
    });
    let (total_bytes, free_bytes) = gio::File::for_path(mount)
        .query_filesystem_info(
            "filesystem::size,filesystem::free",
            None::<&gio::Cancellable>,
        )
        .map(|info| {
            (
                info.attribute_uint64("filesystem::size"),
                info.attribute_uint64("filesystem::free"),
            )
        })
        .unwrap_or((0, 0));
    let format = filesystem_format(mount);
    let model = model_number.as_deref().and_then(model_for);
    let usb_product = usb.map(|(product, _)| product);
    let kind = model
        .map(|m| IpodKind::from_family(m.family))
        .or_else(|| {
            usb_product
                .and_then(family_for_usb)
                .map(|(family, ..)| IpodKind::from_family(family))
        })
        .unwrap_or_else(|| IpodKind::from_mount_files(mount));
    IpodFacts {
        kind,
        model,
        model_number,
        usb_product,
        serial_number,
        software_version,
        format,
        songs,
        last_sync,
        total_bytes,
        free_bytes,
    }
}

impl IpodFacts {
    /// Sustain300e: título de la tarjeta superior ("iPod classic", "iPod nano", "iPod shuffle").
    pub(crate) fn section_title(&self) -> String {
        if let Some(model) = self.model {
            return model.name.to_owned();
        }
        if let Some((_, name, _)) = self.usb_product.and_then(family_for_usb) {
            return name.to_owned();
        }
        match self.kind {
            IpodKind::Classic => "iPod classic".to_owned(),
            IpodKind::Nano => "iPod nano".to_owned(),
            IpodKind::Shuffle => "iPod shuffle".to_owned(),
            IpodKind::Other => gettext("iPod"),
        }
    }
}

/// Sustain300e: imagen del iPod (PNG del modelo o dibujo SVG) lista para la tarjeta Resumen.
pub(crate) fn ipod_picture(facts: &IpodFacts) -> gtk::Picture {
    let color = facts.model.map_or(
        match facts.kind {
            IpodKind::Nano | IpodKind::Shuffle => IpodColor::Silver,
            IpodKind::Classic | IpodKind::Other => IpodColor::Black,
        },
        |model| model.color,
    );
    let picture = gtk::Picture::new();
    let texture = ipod_image(facts)
        .and_then(|path| gdk::Texture::from_filename(path).ok())
        .or_else(|| {
            gdk::Texture::from_bytes(&glib::Bytes::from_owned(
                ipod_svg_for_kind(facts.kind, color).into_bytes(),
            ))
            .ok()
        });
    if let Some(texture) = texture {
        picture.set_paintable(Some(&texture));
    }
    let (w, h) = match facts.kind {
        IpodKind::Nano => (86, 86),
        IpodKind::Shuffle => (80, 80),
        IpodKind::Classic | IpodKind::Other => (84, 118),
    };
    picture.set_size_request(w, h);
    picture.set_can_shrink(false);
    picture.set_valign(gtk::Align::Center);
    picture
}

/// Sustain300e: línea descriptiva del modelo (nombre · generación · color · código).
pub(crate) fn model_summary_line(facts: &IpodFacts) -> String {
    match facts.model {
        Some(model) => format!(
            "{} \u{b7} {} \u{b7} {}{}",
            model.name,
            model.generation,
            color_name(model.color),
            facts
                .model_number
                .as_deref()
                .map(|n| format!(" \u{b7} M{}", n.trim_start_matches(['x', 'M', 'P'])))
                .unwrap_or_default()
        ),
        None => match facts.usb_product.and_then(family_for_usb) {
            Some((_, name, "")) => name.to_owned(),
            Some((_, name, generation)) => format!("{name} \u{b7} {generation}"),
            None => gettext("iPod"),
        },
    }
}

/// Sustain300e: estado del respaldo diario (icono, título, detalle).
pub(crate) fn backup_summary() -> (&'static str, String, String) {
    let dir = data_dir();
    let when = std::fs::read_to_string(dir.join("ultimo-respaldo"))
        .ok()
        .and_then(|t| t.trim().parse::<i64>().ok())
        .and_then(|secs| glib::DateTime::from_unix_local(secs).ok());
    let log = std::fs::read_to_string(dir.join("respaldo.log")).unwrap_or_default();
    let last = log.rsplit("== ").next().unwrap_or("");
    let failed = last.contains("FALL");
    let skipped = last.contains("se omite");

    let (icon, state) = match (&when, failed, skipped) {
        (None, ..) => ("dialog-question-symbolic", gettext("No backup yet")),
        (Some(_), true, _) => ("dialog-warning-symbolic", gettext("Last backup failed")),
        (Some(_), _, true) => (
            "network-offline-symbolic",
            gettext("Network disk not mounted"),
        ),
        _ => ("emblem-ok-symbolic", gettext("Backed up")),
    };
    let detail = match when.and_then(|w| w.format("%d/%m/%Y %H:%M").ok()) {
        Some(text) => tr_format!(gettext("Last backup {when}"), when = text.to_string()),
        None => String::new(), // el chip ya lo dice
    };
    (icon, state, detail)
}

/// Sustain300e: formatea bytes en GB con precisión estilo iTunes.
pub(crate) fn human_size_gb(bytes: u64) -> String {
    human_size(bytes)
}

fn human_size(bytes: u64) -> String {
    let gb = bytes as f64 / 1_000_000_000.0;
    if gb >= 10.0 {
        format!("{gb:.0} GB")
    } else if gb >= 1.0 {
        format!("{gb:.2} GB")
    } else {
        let mb = bytes as f64 / 1_000_000.0;
        format!("{mb:.0} MB")
    }
}

/// La carpeta de datos de Sustain300e.
fn data_dir() -> std::path::PathBuf {
    sustain_domain::identity::auxiliary_data_dir()
}

#[cfg(test)]
mod tests {
    use super::{IpodColor, ipod_svg, model_for};

    #[test]
    fn modelo_classic_conocido() {
        let model = model_for("xC297").expect("conocido");
        assert_eq!(model.name, "iPod classic");
        assert_eq!(model.generation, "7.ª generación");
        assert_eq!(model.color, IpodColor::Black);
        assert_eq!(model_for("MB562").map(|m| m.color), Some(IpodColor::Silver));
        assert!(model_for("xZZZZ").is_none());
    }

    #[test]
    fn el_dibujo_es_un_svg_por_color() {
        assert_ne!(ipod_svg(IpodColor::Black), ipod_svg(IpodColor::Silver));
        assert!(ipod_svg(IpodColor::White).starts_with("<svg"));
    }

    #[test]
    fn lee_serie_version_y_categorias_de_ipod_sintetico() {
        let dir =
            std::env::temp_dir().join(format!("sustain300e-ipod-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("iPod_Control/Device")).expect("crear Device");
        std::fs::create_dir_all(dir.join("iPod_Control/Music/F00")).expect("crear Music");
        std::fs::create_dir_all(dir.join("Photos/Thumbs")).expect("crear Photos");
        std::fs::create_dir_all(dir.join("iPod_Control/Games_RO/Game1")).expect("crear Games");
        std::fs::write(
            dir.join("iPod_Control/Device/SysInfo"),
            "ModelNumStr: xC297\npszSerialNumber: TEST0000000\nvisibleBuildID: 0x02040000 (2.0.4)\n",
        )
        .expect("escribir SysInfo");
        std::fs::write(dir.join("iPod_Control/Music/F00/song.mp3"), vec![0u8; 500])
            .expect("escribir mp3");
        std::fs::write(dir.join("iPod_Control/Music/F00/clip.mp4"), vec![0u8; 4096])
            .expect("escribir mp4");
        std::fs::write(
            dir.join("iPod_Control/Music/F00/movie.M4V"),
            vec![0u8; 1024],
        )
        .expect("escribir m4v");
        std::fs::write(dir.join("Photos/Thumbs/a.ithmb"), vec![0u8; 1024]).expect("escribir foto");
        std::fs::write(dir.join("iPod_Control/Games_RO/Game1/bin"), vec![0u8; 2048])
            .expect("escribir juego");

        let facts = super::read_facts(&dir);
        assert_eq!(facts.serial_number.as_deref(), Some("TEST0000000"));
        assert_eq!(facts.software_version.as_deref(), Some("2.0.4"));
        assert_eq!(facts.model.map(|m| m.nominal), Some("160 GB"));

        let cats = super::measure_ipod_categories(&dir);
        assert_eq!(cats.photos, 1024);
        assert_eq!(cats.games, 2048);
        assert_eq!(cats.video, 5120);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lee_firmware_desde_sysinfo_extended_y_omite_si_falta() {
        assert_eq!(
            super::parse_firmware_version("0x02040000 (2.0.4)").as_deref(),
            Some("2.0.4")
        );
        assert_eq!(
            super::parse_firmware_version("0x02040000").as_deref(),
            Some("2.0.4")
        );
        assert_eq!(
            super::parse_firmware_version("33816576").as_deref(),
            Some("2.0.4")
        );
        assert_eq!(
            super::parse_firmware_version("2.0.4").as_deref(),
            Some("2.0.4")
        );
        assert_eq!(super::parse_firmware_version(""), None);

        let dir =
            std::env::temp_dir().join(format!("sustain300e-ipod-ext-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("iPod_Control/Device")).expect("crear Device");
        std::fs::write(
            dir.join("iPod_Control/Device/SysInfoExtended"),
            "<plist><dict><key>VisibleBuildID</key><integer>33816576</integer></dict></plist>",
        )
        .expect("escribir SysInfoExtended");
        let facts = super::read_facts(&dir);
        assert_eq!(facts.software_version.as_deref(), Some("2.0.4"));

        let _ = std::fs::remove_file(dir.join("iPod_Control/Device/SysInfoExtended"));
        let facts_empty = super::read_facts(&dir);
        assert_eq!(facts_empty.software_version, None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detecta_nano6_y_shuffle4_por_modelo_y_archivos_y_genera_svg_distinto() {
        use super::{IpodKind, ipod_svg_for_kind};

        let nano = model_for("MC695").expect("nano 6G azul");
        assert_eq!(IpodKind::from_family(nano.family), IpodKind::Nano);
        let shuffle = model_for("MC584").expect("shuffle 4G plata");
        assert_eq!(IpodKind::from_family(shuffle.family), IpodKind::Shuffle);

        let svg_classic = ipod_svg_for_kind(IpodKind::Classic, IpodColor::Silver);
        let svg_nano = ipod_svg_for_kind(IpodKind::Nano, IpodColor::Blue);
        let svg_shuffle = ipod_svg_for_kind(IpodKind::Shuffle, IpodColor::Pink);
        assert!(svg_nano.starts_with("<svg"));
        assert!(svg_shuffle.starts_with("<svg"));
        assert_ne!(svg_classic, svg_nano);
        assert_ne!(svg_classic, svg_shuffle);
        assert_ne!(svg_nano, svg_shuffle);

        let base = std::env::temp_dir().join(format!(
            "sustain300e-ipod-kinds-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);

        // Nano sintético sin SysInfo (con iTunesCDB e iTunesDB vacío)
        let nano_dir = base.join("nano");
        std::fs::create_dir_all(nano_dir.join("iPod_Control/iTunes")).expect("crear nano");
        std::fs::write(nano_dir.join("iPod_Control/iTunes/iTunesDB"), b"").expect("db vacío");
        std::fs::write(nano_dir.join("iPod_Control/iTunes/iTunesCDB"), b"mhbd").expect("cdb");
        let nano_facts = super::read_facts(&nano_dir);
        assert_eq!(nano_facts.kind, IpodKind::Nano);
        assert_eq!(nano_facts.section_title(), "iPod nano");
        assert!(nano_facts.last_sync.is_some());

        // Shuffle sintético sin SysInfo (con iTunesSD)
        let shuffle_dir = base.join("shuffle");
        std::fs::create_dir_all(shuffle_dir.join("iPod_Control/iTunes")).expect("crear shuffle");
        std::fs::write(shuffle_dir.join("iPod_Control/iTunes/iTunesSD"), b"bdhs").expect("sd");
        let shuffle_facts = super::read_facts(&shuffle_dir);
        assert_eq!(shuffle_facts.kind, IpodKind::Shuffle);
        assert_eq!(shuffle_facts.section_title(), "iPod shuffle");
        assert!(shuffle_facts.last_sync.is_some());

        let _ = std::fs::remove_dir_all(&base);
    }
}
