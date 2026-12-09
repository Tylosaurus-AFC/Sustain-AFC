// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e

//! Sustain300e: pone el reloj del iPod a la hora de la laptop al terminar la sincronización, como hacía iTunes
//! para que las listas relativas a fechas no queden fuera de periodo por un reloj desajustado.
//!
//! Mismo mecanismo que `ipod-time-sync` de libgpod (`tools/ipod-scsi.c`): un `WRITE BUFFER` SCSI (modo 1, búfer 0,
//! desplazamiento 0x0C0000) con 12 bytes: año (u16 BE), día del año desde 0 (u16 BE), zona horaria en cuartos de
//! hora al este de UTC (i8 efectivo, incluyendo DST), hora, minuto, segundo, indicador de horario de verano (0/1)
//! y 3 de relleno. Verificado también en el firmware Classic 2.0.4 (rutinas `0x080efed0`/`0x080ca460`): exige modo 1,
//! buffer 0, offset alto >= 0x0c y longitud exacta 12. Se envía con `sg_raw` (sg3-utils; la regla udev del paquete da
//! acceso a `/dev/sgN`). Un shuffle no tiene reloj; si falla, se registra el detalle y la sincronización continúa.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn escape_mount_field(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        match byte {
            b' ' => out.push_str("\\040"),
            b'\t' => out.push_str("\\011"),
            b'\n' => out.push_str("\\012"),
            b'\\' => out.push_str("\\134"),
            other => out.push(char::from(other)),
        }
    }
    out
}

fn mount_source_from_proc_mounts(mounts: &str, mount: &Path) -> Option<String> {
    let normalized = mount.to_string_lossy();
    let trimmed = if normalized.len() > 1 {
        normalized.trim_end_matches('/')
    } else {
        normalized.as_ref()
    };
    let target = escape_mount_field(trimmed);
    mounts.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let source = parts.next()?;
        (parts.next()? == target).then(|| source.replace("\\040", " "))
    })
}

fn strip_partition_suffix(path: &str) -> &str {
    let without_digits = path.trim_end_matches(|c: char| c.is_ascii_digit());
    if without_digits.len() == path.len() {
        return path;
    }
    if let Some(stem) = without_digits.strip_suffix('p')
        && (stem.contains("nvme") || stem.contains("mmcblk") || stem.contains("loop"))
    {
        return stem;
    }
    without_digits
}

fn parent_disk_from_sysfs(dev_name: &str) -> Option<PathBuf> {
    let sys_dev = PathBuf::from("/sys/class/block").join(dev_name);
    if !sys_dev.join("partition").exists() {
        return Some(PathBuf::from("/dev").join(dev_name));
    }
    let canonical = std::fs::canonicalize(&sys_dev).ok()?;
    let parent_name = canonical.parent()?.file_name()?.to_str()?;
    Some(PathBuf::from("/dev").join(parent_name))
}

/// El dispositivo de bloque (`/dev/sdb`) del volumen montado en `mount`.
fn block_device(mount: &Path) -> Option<PathBuf> {
    let mounts = std::fs::read_to_string("/proc/mounts").ok()?;
    let source = mount_source_from_proc_mounts(&mounts, mount)?;
    let resolved = std::fs::canonicalize(&source).unwrap_or_else(|_| PathBuf::from(&source));
    let resolved_str = resolved.to_string_lossy();
    if let Some(name) = resolved.file_name().and_then(|n| n.to_str())
        && let Some(disk) = parent_disk_from_sysfs(name)
    {
        return Some(disk);
    }
    Some(PathBuf::from(strip_partition_suffix(&resolved_str)))
}

/// Los 12 bytes de la hora local actual usando GLib (sin depender de subprocesos), o `None` si falla.
pub(crate) fn payload_now() -> Option<[u8; 12]> {
    let now = glib::DateTime::now_local().ok()?;
    let year = u16::try_from(now.year()).ok()?;
    let yday0 = u16::try_from(now.day_of_year().checked_sub(1)?).ok()?;
    let quarters = i8::try_from(now.utc_offset().as_minutes() / 15).ok()?;
    let hour = u8::try_from(now.hour()).ok()?;
    let minute = u8::try_from(now.minute()).ok()?;
    let second = u8::try_from(now.second()).ok()?;
    let dst = u8::from(now.is_daylight_savings());
    Some(payload_parts(
        year, yday0, quarters, hour, minute, second, dst,
    ))
}

fn payload_parts(
    year: u16,
    yday0: u16,
    effective_quarters: i8,
    hour: u8,
    minute: u8,
    second: u8,
    dst: u8,
) -> [u8; 12] {
    let mut out = [0u8; 12];
    out[0..2].copy_from_slice(&year.to_be_bytes());
    out[2..4].copy_from_slice(&yday0.to_be_bytes());
    out[4] = effective_quarters as u8;
    out[5] = hour;
    out[6] = minute;
    out[7] = second;
    out[8] = dst;
    out
}

/// `zone` como `+HHMM`/`-HHMM` (p. ej. `-0600`).
#[cfg(test)]
fn payload(
    year: u16,
    yday0: u16,
    hour: u8,
    minute: u8,
    second: u8,
    zone: &str,
    dst: u8,
) -> [u8; 12] {
    let sign: i32 = if zone.starts_with('-') { -1 } else { 1 };
    let digits = zone.trim_start_matches(['+', '-']);
    let hours: i32 = digits.get(..2).and_then(|h| h.parse().ok()).unwrap_or(0);
    let minutes: i32 = digits.get(2..4).and_then(|m| m.parse().ok()).unwrap_or(0);
    let quarters = (sign * (hours * 60 + minutes) / 15) as i8;
    payload_parts(year, yday0, quarters, hour, minute, second, dst)
}

/// Decodifica una respuesta de 12 bytes del reloj del iPod (`READ BUFFER` modo 1).
#[cfg(test)]
fn decode_payload(bytes: &[u8; 12]) -> (u16, u16, i8, u8, u8, u8, u8) {
    (
        u16::from_be_bytes([bytes[0], bytes[1]]),
        u16::from_be_bytes([bytes[2], bytes[3]]),
        bytes[4] as i8,
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
    )
}

/// Pone el reloj del iPod montado en `mount`. Devuelve si el iPod aceptó el comando.
pub(crate) fn sync(mount: &Path) -> bool {
    let (Some(device), Some(data)) = (block_device(mount), payload_now()) else {
        return false;
    };
    // Solo a un iPod: un WRITE BUFFER de fabricante no se manda a otra memoria USB.
    let name = device
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let vendor =
        std::fs::read_to_string(format!("/sys/block/{name}/device/vendor")).unwrap_or_default();
    if vendor.trim() != "Apple" {
        return false;
    }
    // El genérico (/dev/sgN) del mismo disco: ahí el usuario puede mandar el comando (regla udev del paquete).
    let generic = std::fs::read_dir(format!("/sys/block/{name}/device/scsi_generic"))
        .ok()
        .and_then(|mut entries| entries.next())
        .and_then(Result::ok)
        .map(|entry| PathBuf::from("/dev").join(entry.file_name()));
    let target = match generic {
        Some(sg) => sg,
        None => {
            eprintln!(
                "Sustain300e: reloj del iPod: sin /dev/sgN para {name} (¿falta módulo sg?), se intenta {}",
                device.display()
            );
            device
        }
    };
    let child = Command::new("sg_raw")
        // Sustain300e: sg_raw 0.4.x no acepta "-" como entrada; se lee de /dev/stdin.
        .args(["-s", "12", "-i", "/dev/stdin"])
        .arg(&target)
        .args(["3b", "01", "00", "0c", "00", "00", "00", "00", "0c", "00"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(error) => {
            eprintln!(
                "Sustain300e: reloj del iPod ({}): no se pudo ejecutar sg_raw: {error}",
                target.display()
            );
            return false;
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(&data);
    }
    match child.wait_with_output() {
        Ok(out) if out.status.success() => {
            eprintln!(
                "Sustain300e: reloj del iPod ({}) puesto en hora",
                target.display()
            );
            true
        }
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr);
            eprintln!(
                "Sustain300e: reloj del iPod ({}) sin cambio ({}): {}",
                target.display(),
                out.status,
                err.trim()
            );
            false
        }
        Err(error) => {
            eprintln!(
                "Sustain300e: reloj del iPod ({}) sin cambio: {error}",
                target.display()
            );
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{
        decode_payload, mount_source_from_proc_mounts, payload, payload_now, strip_partition_suffix,
    };

    #[test]
    fn mismo_formato_que_libgpod() {
        // 27 nov 2026 15:40:05, UTC−6: día 331 del año (desde 0 = 330), −24 cuartos de hora.
        let p = payload(2026, 330, 15, 40, 5, "-0600", 0);
        assert_eq!(p, [0x07, 0xea, 0x01, 0x4a, 0xe8, 15, 40, 5, 0, 0, 0, 0]);
        assert_eq!(decode_payload(&p), (2026, 330, -24, 15, 40, 5, 0));
    }

    #[test]
    fn payload_con_horario_de_verano_y_desfase_positivo() {
        let p = payload(2024, 199, 9, 5, 30, "+0200", 1);
        assert_eq!(decode_payload(&p), (2024, 199, 8, 9, 5, 30, 1));
    }

    #[test]
    fn payload_now_genera_fecha_valida_con_glib() {
        let p = payload_now().expect("payload_now");
        let (year, yday0, quarters, hour, minute, second, dst) = decode_payload(&p);
        assert!(year >= 2020);
        assert!(yday0 < 366);
        assert!((-48..=56).contains(&quarters));
        assert!(hour < 24 && minute < 60 && second < 60);
        assert!(dst <= 1);
    }

    #[test]
    fn proc_mounts_con_espacios_y_barra_final() {
        let mounts = "/dev/sdb1 /media/usuario/IPOD\\040CLASSIC vfat rw 0 0\n\
                      /dev/nvme0n1p2 / ext4 rw 0 0\n";
        assert_eq!(
            mount_source_from_proc_mounts(mounts, Path::new("/media/usuario/IPOD CLASSIC/")),
            Some("/dev/sdb1".into())
        );
        assert_eq!(strip_partition_suffix("/dev/sdb1"), "/dev/sdb");
        assert_eq!(strip_partition_suffix("/dev/nvme0n1p2"), "/dev/nvme0n1");
    }
}
