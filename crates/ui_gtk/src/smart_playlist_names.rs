// SPDX-License-Identifier: GPL-3.0-or-later

//! Sustain300e: nombres de las listas inteligentes predefinidas en el idioma de la app.
//!
//! La base guarda el conjunto inicial con sus nombres en inglés
//! (`sustain_domain::default_smart_playlists`). Al mostrarlos se traducen; una lista que el
//! usuario renombró conserva su nombre tal cual.

use sustain_i18n::pgettext;

/// El nombre con el que se muestra una lista inteligente.
pub(crate) fn smart_playlist_display_name(name: &str) -> String {
    match name {
        "Recently Added" => pgettext("default smart playlist", "Recently Added"),
        "Recently Played" => pgettext("default smart playlist", "Recently Played"),
        "Top 25 Most Played" => pgettext("default smart playlist", "Top 25 Most Played"),
        "4+ Stars" => pgettext("default smart playlist", "4+ Stars"),
        "Unplayed" => pgettext("default smart playlist", "Unplayed"),
        "Missing Tags" => pgettext("default smart playlist", "Missing Tags"),
        "Missing Files" => pgettext("default smart playlist", "Missing Files"),
        other => other.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::smart_playlist_display_name;

    #[test]
    fn los_nombres_propios_no_cambian() {
        assert_eq!(smart_playlist_display_name("Mi lista"), "Mi lista");
        assert_eq!(
            smart_playlist_display_name("recently added"),
            "recently added"
        );
    }

    #[test]
    fn el_conjunto_inicial_pasa_por_la_traduccion() {
        // Sin catálogo cargado, gettext devuelve el original.
        for smart in sustain_domain::default_smart_playlists(1) {
            assert_eq!(smart_playlist_display_name(&smart.name), smart.name);
        }
    }
}
