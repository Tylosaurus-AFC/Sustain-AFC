// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

// Sustain300e: curvas persistentes, independientes del motor de audio y de GTK.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const EQ_FREQUENCIES: [f64; 10] = [
    32., 64., 125., 250., 500., 1000., 2000., 4000., 8000., 16000.,
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EqualizerCurve {
    /// Décimas de dB; evita NaN y conserva exactamente los ajustes en TOML.
    pub preamp: i16,
    pub bands: [i16; 10],
}

impl EqualizerCurve {
    pub fn normalized(mut self) -> Self {
        self.preamp = self.preamp.clamp(-120, 120);
        self.bands = self.bands.map(|gain| gain.clamp(-120, 120));
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EqualizerSettings {
    pub enabled: bool,
    pub curve: EqualizerCurve,
    pub preset: Option<String>,
    pub custom: BTreeMap<String, EqualizerCurve>,
}

impl EqualizerSettings {
    pub fn preset_curve(&self, name: &str) -> Option<EqualizerCurve> {
        builtin_eq_presets()
            .into_iter()
            .find(|(id, _)| *id == name)
            .map(|(_, curve)| curve)
            .or_else(|| self.custom.get(name).cloned())
    }

    pub fn effective_curve(&self, track_preset: Option<&str>) -> EqualizerCurve {
        if !self.enabled {
            return EqualizerCurve::default();
        }
        track_preset
            .and_then(|name| self.preset_curve(name))
            .unwrap_or_else(|| self.curve.clone())
            .normalized()
    }

    pub fn save_preset(&mut self, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty()
            || name.len() > 128
            || builtin_eq_presets().iter().any(|(id, _)| *id == name)
        {
            return false;
        }
        self.custom
            .insert(name.to_owned(), self.curve.clone().normalized());
        self.preset = Some(name.to_owned());
        true
    }

    pub fn normalized(mut self) -> Self {
        self.curve = self.curve.normalized();
        self.custom = self
            .custom
            .into_iter()
            .map(|(name, curve)| (name, curve.normalized()))
            .collect();
        self
    }
}

/// Sustain300e: curvas clásicas de diez bandas, redondeadas a 0,1 dB.
/// Referencia pública de valores: <https://www.everappz.com/es/docs/howto/how-to-use-the-audio-equalizer-on-your-iphone-ipad-mac-with-evermusic-and-flacbox/>
/// Nombres estables en inglés para la base; traducidos solo al mostrar.
pub fn builtin_eq_presets() -> Vec<(&'static str, EqualizerCurve)> {
    const PRESETS: [(&str, [i16; 10]); 22] = [
        ("Acoustic", [50, 49, 40, 11, 22, 18, 35, 41, 36, 22]),
        ("Bass Booster", [55, 43, 35, 25, 13, 0, 0, 0, 0, 0]),
        ("Bass Reducer", [-55, -43, -35, -25, -13, 0, 0, 0, 0, 0]),
        ("Classical", [48, 38, 30, 25, -15, -15, 0, 23, 33, 38]),
        ("Dance", [36, 66, 50, 0, 19, 37, 52, 45, 36, 0]),
        ("Deep", [50, 36, 18, 10, 29, 25, 15, -22, -36, -46]),
        ("Electronic", [43, 38, 12, 0, -22, 23, 9, 13, 40, 48]),
        ("Flat", [0; 10]),
        ("Hip-Hop", [50, 43, 15, 30, -10, -10, 15, -5, 20, 30]),
        ("Jazz", [40, 30, 15, 23, -15, -15, 0, 15, 30, 38]),
        ("Latin", [45, 30, 0, 0, -15, -15, -15, 0, 30, 45]),
        ("Loudness", [60, 40, 0, 0, -20, 0, -10, -50, 50, 10]),
        ("Lounge", [-30, -15, -5, 15, 40, 25, 0, -15, 20, 10]),
        ("Piano", [30, 20, 0, 25, 30, 15, 35, 45, 30, 35]),
        ("Pop", [-15, -10, 0, 20, 40, 40, 20, 0, -10, -15]),
        ("R&B", [26, 69, 57, 13, -22, -15, 23, 27, 30, 38]),
        ("Rock", [50, 40, 30, 15, -5, -10, 5, 25, 35, 45]),
        (
            "Small Speakers",
            [55, 43, 35, 25, 13, 0, -13, -25, -35, -43],
        ),
        ("Spoken Word", [-35, -5, 0, 7, 35, 46, 48, 43, 25, 0]),
        ("Treble Booster", [0, 0, 0, 0, 0, 13, 25, 35, 43, 55]),
        ("Treble Reducer", [0, 0, 0, 0, 0, -13, -25, -35, -43, -55]),
        ("Vocal Booster", [-15, -30, -30, 15, 38, 38, 30, 15, 0, -15]),
    ];
    PRESETS
        .into_iter()
        .map(|(name, bands)| (name, EqualizerCurve { preamp: 0, bands }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets_and_track_priority() {
        let presets = builtin_eq_presets();
        assert_eq!(presets.len(), 22);
        assert_eq!(presets[1].1.bands, [55, 43, 35, 25, 13, 0, 0, 0, 0, 0]);
        let settings = EqualizerSettings {
            enabled: true,
            curve: presets[1].1.clone(),
            ..Default::default()
        };
        assert_eq!(
            settings.effective_curve(Some("Flat")),
            EqualizerCurve::default()
        );
        assert_eq!(settings.effective_curve(None), presets[1].1);
        assert_eq!(settings.effective_curve(Some("missing")), presets[1].1);
        assert_eq!(
            EqualizerSettings::default().effective_curve(Some("Rock")),
            EqualizerCurve::default()
        );
    }
    #[test]
    fn custom_presets_protect_factory_names_and_normalize() {
        let mut settings = EqualizerSettings::default();
        settings.curve.preamp = 300;
        assert!(!settings.save_preset("Rock"));
        assert!(!settings.save_preset("  "));
        assert!(settings.save_preset(" My preset "));
        assert_eq!(
            settings
                .preset_curve("My preset")
                .expect("dato de prueba válido")
                .preamp,
            120
        );
    }
}
