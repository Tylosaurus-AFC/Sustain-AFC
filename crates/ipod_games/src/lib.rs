//! Juegos Click Wheel del iPod (`.ipg`) para Sustain300e. Ver `docs/IPOD-GAMES.md`.
//!
//! - [`paquete`]: análisis seguro de un `.ipg` (ZIP no confiable) → [`paquete::Paquete`].
//! - [`dispositivo`]: lo que el iPod ya tiene (`Games_RO`, partidas, `IC-Info.sidb`).
//! - [`operaciones`]: instalar (atómico, `Manifest.plist` al final), desinstalar (las partidas se quedan),
//!   respaldar y restaurar.
//! - [`huella`]: foto SHA-256 de las zonas protegidas, para comprobar que nada ajeno cambió.
//!
//! Nunca se ejecuta un binario de un paquete, nunca se escribe la iTunesDB, nunca se toca el firmware y
//! `IC-Info.sidb` solo se lee (para respaldo) y se compara: Sustain no lo genera ni lo modifica.

pub mod autorizacion;
pub mod biblioteca;
pub mod compat;
pub mod dispositivo;
pub mod huella;
pub mod operaciones;
pub mod paquete;
pub mod zip;

/// Rutas relativas a la raíz del iPod.
pub const GAMES_RO: &str = "iPod_Control/Games_RO";
pub const GAMEDATA_RW: &str = "iPod_Control/GameData_RW";
pub const GAMESTATS_WO: &str = "iPod_Control/GameStats_WO";
pub const IC_INFO: &str = "iPod_Control/iTunes/IC-Info.sidb";

/// Zonas que la sincronización musical nunca debe alterar.
pub const ZONAS_PROTEGIDAS: [&str; 4] = [GAMES_RO, GAMEDATA_RW, GAMESTATS_WO, IC_INFO];

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("paquete no válido: {0}")]
    Paquete(String),
    #[error("ruta insegura en el paquete: {0:?}")]
    RutaInsegura(String),
    #[error("Manifest.plist no válido: {0}")]
    Manifest(String),
    #[error("ya instalado: {0}")]
    YaInstalado(String),
    #[error("no compatible con este iPod: {0}")]
    Incompatible(String),
    #[error("espacio insuficiente: faltan {faltan} bytes")]
    SinEspacio { faltan: u64 },
    #[error("no instalado: {0}")]
    NoInstalado(String),
    #[error("respaldo no válido: {0}")]
    Respaldo(String),
    #[error("operación cancelada")]
    Cancelado,
}

pub type Resultado<T> = Result<T, Error>;

/// GUID de un juego tal como lo usa `Games_RO/<GUID>`: hexadecimal, 1–8 caracteres, en mayúsculas.
pub fn guid_valido(guid: &str) -> Option<String> {
    let g = guid.trim();
    (!g.is_empty() && g.len() <= 8 && g.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| g.to_ascii_uppercase())
}
