//! Lector ZIP mínimo y defensivo para paquetes `.ipg`.
//!
//! Los paquetes son datos no confiables: se valida cada nombre (sin rutas absolutas, `..`, barras invertidas,
//! letras de unidad ni caracteres de control), se limita el número de entradas, el tamaño descomprimido y la
//! razón de compresión, se rechazan entradas cifradas y ZIP64, y cada lectura comprueba tamaño y CRC-32.
//! Solo métodos 0 (guardado) y 8 (deflate), que son los que usan todos los `.ipg` conocidos.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use flate2::Crc;
use flate2::read::DeflateDecoder;

use crate::Error;

/// Máximo de entradas por paquete (el más grande conocido tiene ~1,300).
pub const MAX_ENTRADAS: usize = 20_000;
/// Máximo descomprimido por entrada.
pub const MAX_ENTRADA: u64 = 512 * 1024 * 1024;
/// Máximo descomprimido por paquete.
pub const MAX_TOTAL: u64 = 2 * 1024 * 1024 * 1024;
/// Razón de compresión máxima admitida (bomba ZIP).
const MAX_RAZON: u64 = 400;

#[derive(Debug, Clone)]
pub struct Entrada {
    /// Componentes ya validados de la ruta (sin vacíos).
    pub componentes: Vec<String>,
    pub es_carpeta: bool,
    pub metodo: u16,
    pub crc32: u32,
    pub comprimido: u64,
    pub tamano: u64,
    desplazamiento_local: u64,
}

impl Entrada {
    pub fn ruta(&self) -> String {
        self.componentes.join("/")
    }
}

pub struct Zip {
    archivo: File,
    pub entradas: Vec<Entrada>,
}

fn u16le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// Valida un nombre de entrada y lo parte en componentes. `None` si no es seguro.
pub fn ruta_segura(nombre: &str) -> Option<(Vec<String>, bool)> {
    if nombre.is_empty() || nombre.len() > 1024 {
        return None;
    }
    if nombre.starts_with('/') || nombre.contains('\\') || nombre.chars().any(|c| c.is_control()) {
        return None;
    }
    let es_carpeta = nombre.ends_with('/');
    let mut partes = Vec::new();
    for parte in nombre.trim_end_matches('/').split('/') {
        if parte.is_empty()
            || parte == "."
            || parte == ".."
            || parte.contains(':')
            || parte.len() > 255
        {
            return None;
        }
        // FAT32 no admite estos caracteres; un paquete que los use no es instalable tal cual.
        if parte
            .chars()
            .any(|c| matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
        {
            return None;
        }
        partes.push(parte.to_owned());
    }
    if partes.is_empty() {
        return None;
    }
    Some((partes, es_carpeta))
}

/// Basura de empaquetado de macOS que nunca se instala.
pub fn es_basura(componentes: &[String]) -> bool {
    componentes
        .iter()
        .any(|c| c == "__MACOSX" || c == ".DS_Store" || c.starts_with("._"))
}

impl Zip {
    pub fn abrir(ruta: &Path) -> Result<Self, Error> {
        let mut archivo = File::open(ruta)?;
        let largo = archivo.metadata()?.len();
        if largo < 22 {
            return Err(Error::Paquete("no es un ZIP (demasiado corto)".into()));
        }
        let cola = largo.min(65_557);
        archivo.seek(SeekFrom::Start(largo - cola))?;
        let mut fin = vec![0u8; cola as usize];
        archivo.read_exact(&mut fin)?;
        let pos = (0..=fin.len() - 22)
            .rev()
            .find(|&i| fin[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])
            .ok_or_else(|| Error::Paquete("no es un ZIP (sin directorio central)".into()))?;
        let total = u16le(&fin, pos + 10) as usize;
        let tam_dir = u64::from(u32le(&fin, pos + 12));
        let off_dir = u64::from(u32le(&fin, pos + 16));
        if total == 0xFFFF || off_dir == 0xFFFF_FFFF {
            return Err(Error::Paquete("ZIP64 no admitido".into()));
        }
        if total > MAX_ENTRADAS {
            return Err(Error::Paquete(format!("demasiadas entradas ({total})")));
        }
        if off_dir + tam_dir > largo || tam_dir > 64 * 1024 * 1024 {
            return Err(Error::Paquete(
                "directorio central fuera del archivo".into(),
            ));
        }
        archivo.seek(SeekFrom::Start(off_dir))?;
        let mut dir = vec![0u8; tam_dir as usize];
        archivo.read_exact(&mut dir)?;

        let mut entradas = Vec::with_capacity(total);
        let mut o = 0usize;
        let mut suma = 0u64;
        for _ in 0..total {
            if o + 46 > dir.len() || u32le(&dir, o) != 0x0201_4b50 {
                return Err(Error::Paquete("directorio central dañado".into()));
            }
            let banderas = u16le(&dir, o + 8);
            let metodo = u16le(&dir, o + 10);
            let crc32 = u32le(&dir, o + 16);
            let comprimido = u64::from(u32le(&dir, o + 20));
            let tamano = u64::from(u32le(&dir, o + 24));
            let n = u16le(&dir, o + 28) as usize;
            let extra = u16le(&dir, o + 30) as usize;
            let coment = u16le(&dir, o + 32) as usize;
            let local = u64::from(u32le(&dir, o + 42));
            if o + 46 + n + extra + coment > dir.len() {
                return Err(Error::Paquete("directorio central dañado".into()));
            }
            let crudo = &dir[o + 46..o + 46 + n];
            // Bandera 11 = UTF-8; sin ella, CP437. Los `.ipg` usan ASCII; lo no ASCII se lee con pérdida.
            let nombre = String::from_utf8_lossy(crudo).into_owned();
            o += 46 + n + extra + coment;
            if banderas & 1 != 0 {
                return Err(Error::Paquete(format!("entrada cifrada: {nombre}")));
            }
            if comprimido == 0xFFFF_FFFF || tamano == 0xFFFF_FFFF || local == 0xFFFF_FFFF {
                return Err(Error::Paquete("ZIP64 no admitido".into()));
            }
            let (componentes, es_carpeta) =
                ruta_segura(&nombre).ok_or_else(|| Error::RutaInsegura(nombre.clone()))?;
            if !es_carpeta && metodo != 0 && metodo != 8 {
                return Err(Error::Paquete(format!(
                    "método de compresión {metodo} no admitido: {nombre}"
                )));
            }
            if tamano > MAX_ENTRADA {
                return Err(Error::Paquete(format!(
                    "entrada demasiado grande: {nombre}"
                )));
            }
            if metodo == 8 && tamano > comprimido.saturating_mul(MAX_RAZON) + 1024 * 1024 {
                return Err(Error::Paquete(format!(
                    "razón de compresión sospechosa: {nombre}"
                )));
            }
            suma += tamano;
            if suma > MAX_TOTAL {
                return Err(Error::Paquete(
                    "el paquete descomprimido excede el máximo".into(),
                ));
            }
            if local + comprimido > largo {
                return Err(Error::Paquete(format!(
                    "entrada fuera del archivo: {nombre}"
                )));
            }
            entradas.push(Entrada {
                componentes,
                es_carpeta,
                metodo,
                crc32,
                comprimido,
                tamano,
                desplazamiento_local: local,
            });
        }
        // Dos entradas que acaben en la misma ruta (o que solo difieran en mayúsculas, que en FAT32 es lo mismo)
        // harían que una pise a otra al instalar.
        let mut vistas = std::collections::HashSet::new();
        for e in entradas.iter().filter(|e| !e.es_carpeta) {
            if !vistas.insert(e.ruta().to_lowercase()) {
                return Err(Error::Paquete(format!("entrada duplicada: {}", e.ruta())));
            }
        }
        Ok(Self { archivo, entradas })
    }

    /// Copia la entrada descomprimida a `destino`, comprobando tamaño y CRC. Devuelve los bytes escritos.
    pub fn copiar(&mut self, e: &Entrada, destino: &mut dyn Write) -> Result<u64, Error> {
        self.archivo.seek(SeekFrom::Start(e.desplazamiento_local))?;
        let mut cab = [0u8; 30];
        self.archivo.read_exact(&mut cab)?;
        if u32le(&cab, 0) != 0x0403_4b50 {
            return Err(Error::Paquete(format!(
                "cabecera local dañada: {}",
                e.ruta()
            )));
        }
        let saltar = u64::from(u16le(&cab, 26)) + u64::from(u16le(&cab, 28));
        self.archivo.seek(SeekFrom::Current(saltar as i64))?;
        let datos = (&mut self.archivo).take(e.comprimido);
        let mut lector: Box<dyn Read + '_> = if e.metodo == 8 {
            Box::new(DeflateDecoder::new(datos))
        } else {
            Box::new(datos)
        };
        let mut crc = Crc::new();
        let mut buf = vec![0u8; 64 * 1024];
        let mut total = 0u64;
        loop {
            let n = lector.read(&mut buf)?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > e.tamano {
                return Err(Error::Paquete(format!(
                    "la entrada crece más de lo declarado: {}",
                    e.ruta()
                )));
            }
            crc.update(&buf[..n]);
            destino.write_all(&buf[..n])?;
        }
        if total != e.tamano || crc.sum() != e.crc32 {
            return Err(Error::Paquete(format!(
                "CRC o tamaño incorrecto: {}",
                e.ruta()
            )));
        }
        Ok(total)
    }

    /// Lee una entrada pequeña a memoria (con tope).
    pub fn leer(&mut self, e: &Entrada, tope: u64) -> Result<Vec<u8>, Error> {
        if e.tamano > tope {
            return Err(Error::Paquete(format!("{} excede {tope} bytes", e.ruta())));
        }
        let mut v = Vec::with_capacity(e.tamano as usize);
        self.copiar(e, &mut v)?;
        Ok(v)
    }

    pub fn buscar(&self, ruta: &str) -> Option<Entrada> {
        self.entradas
            .iter()
            .find(|e| !e.es_carpeta && e.ruta().eq_ignore_ascii_case(ruta))
            .cloned()
    }
}

/// Envoltorio para descartar la salida (verificar sin escribir).
pub struct Sumidero<'a>(pub &'a mut dyn FnMut(&[u8]));
impl Write for Sumidero<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        (self.0)(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
