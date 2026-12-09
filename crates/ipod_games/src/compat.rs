//! Compatibilidad por generación de iPod.
//!
//! Evidencia (docs/IPOD-GAMES.md §5): `Manifest.plist` → `Platforms[].PlatformID`. Los paquetes antiguos de 2006
//! (Tetris 1.0, Vortex 1.0…) solo traen `PlatformID 1` y existen versiones posteriores (Tetris 1.2, GUID 66686)
//! con 1, 2 y 3; todos los juegos de 2007 añaden 2 y 3 con el mismo ejecutable; los de 2008 añaden 4 con
//! carátula de lanzamiento `N58` (código interno del nano 4G). De ahí la correspondencia **inferida**:
//! 1 = iPod video 5G/5.5G, 2–3 = Classic y nano 3G (pantalla 320×240, mismo SDK), 4 = nano 4G. El firmware
//! elige entre las variantes; Sustain copia todas, como iTunes.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Familia {
    Video5G,
    Classic,
    Nano3G,
    Nano4G,
    Nano5G,
    /// Familias sin juegos Click Wheel (nano 6G/7G, shuffle, mini…).
    SinJuegos,
}

impl Familia {
    /// Desde el `FamilyID` de SysInfo/SysInfoExtended (iOpenPod, `_TESTED_RELEASES`).
    pub fn desde_family_id(id: u32) -> Self {
        match id {
            13 | 20 | 25 => Self::Video5G,
            24 | 33 | 35 | 38 => Self::Classic,
            26 => Self::Nano3G,
            31 => Self::Nano4G,
            34 => Self::Nano5G,
            _ => Self::SinJuegos,
        }
    }

    pub fn nombre(self) -> &'static str {
        match self {
            Self::Video5G => "iPod video (5G/5.5G)",
            Self::Classic => "iPod classic",
            Self::Nano3G => "iPod nano 3G",
            Self::Nano4G => "iPod nano 4G",
            Self::Nano5G => "iPod nano 5G",
            Self::SinJuegos => "sin juegos Click Wheel",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Veredicto {
    /// Tiene un ejecutable para la plataforma de este iPod.
    Compatible,
    /// No hay ejecutable conocido para esta plataforma (p. ej. paquete de 2006 solo para 5G).
    Incompatible,
    /// La correspondencia no está comprobada para esta familia (nano 4G/5G con paquetes sin `PlatformID 4`).
    Dudoso,
}

/// Plataformas que sirven a cada familia, la primera es la preferida.
fn plataformas(f: Familia) -> &'static [u32] {
    match f {
        Familia::Video5G => &[1],
        Familia::Classic | Familia::Nano3G => &[2, 3],
        Familia::Nano4G | Familia::Nano5G => &[4],
        Familia::SinJuegos => &[],
    }
}

pub fn veredicto(familia: Familia, ids_plataforma: &[u32]) -> Veredicto {
    if plataformas(familia)
        .iter()
        .any(|p| ids_plataforma.contains(p))
    {
        return Veredicto::Compatible;
    }
    match familia {
        // iOpenPod da por compatibles con nano 4G/5G los paquetes "All" (con 2/3), sin prueba física publicada.
        Familia::Nano4G | Familia::Nano5G if ids_plataforma.iter().any(|p| matches!(p, 2 | 3)) => {
            Veredicto::Dudoso
        }
        _ => Veredicto::Incompatible,
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn classic_necesita_2_o_3() {
        assert_eq!(veredicto(Familia::Classic, &[1]), Veredicto::Incompatible);
        assert_eq!(
            veredicto(Familia::Classic, &[1, 2, 3]),
            Veredicto::Compatible
        );
        assert_eq!(veredicto(Familia::Video5G, &[1]), Veredicto::Compatible);
        assert_eq!(veredicto(Familia::Nano4G, &[1, 2, 3]), Veredicto::Dudoso);
        assert_eq!(
            veredicto(Familia::Nano4G, &[1, 2, 3, 4]),
            Veredicto::Compatible
        );
        assert_eq!(
            veredicto(Familia::SinJuegos, &[1, 2, 3, 4]),
            Veredicto::Incompatible
        );
        assert_eq!(Familia::desde_family_id(33), Familia::Classic);
    }
}
