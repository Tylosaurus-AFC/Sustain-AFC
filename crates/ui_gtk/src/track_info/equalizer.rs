// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

use crate::equalizer::{active_id, append, clear, new_selector, select};
use crate::{SharedRuntime, command_controller::SharedCommandController};
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use sustain_domain::TrackId;
use sustain_i18n::gettext;

// Sustain300e: el preset se confirma junto con los demÃ¡s datos de la ficha.
pub(super) struct EqualizerPage {
    pub widget: gtk::Box,
    selector: gtk::DropDown,
    runtime: SharedRuntime,
    commands: SharedCommandController,
    track_id: Cell<TrackId>,
    baseline: RefCell<Option<String>>,
}

impl EqualizerPage {
    pub fn new(runtime: &SharedRuntime, commands: &SharedCommandController, id: TrackId) -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let label = gtk::Label::new(Some(&gettext("Equalizer preset")));
        label.set_halign(gtk::Align::Start);
        widget.append(&label);
        let selector = new_selector(&gettext("Use global equalizer"));
        widget.append(&selector);
        let page = Self {
            widget,
            selector,
            runtime: runtime.clone(),
            commands: commands.clone(),
            track_id: Cell::new(id),
            baseline: RefCell::new(None),
        };
        page.reload(id);
        page
    }

    pub fn reload(&self, id: TrackId) {
        self.track_id.set(id);
        clear(&self.selector);
        append(&self.selector, "");
        let runtime = self.runtime.borrow();
        crate::equalizer::fill_presets(&self.selector, &runtime.settings().equalizer);
        match runtime.track_eq_preset(id) {
            Ok(preset) => {
                if let Some(name) = preset.as_deref()
                    && runtime.settings().equalizer.preset_curve(name).is_none()
                {
                    append(&self.selector, name);
                }
                select(&self.selector, preset.as_deref().unwrap_or(""));
                self.baseline.replace(preset);
                self.selector.set_sensitive(true);
            }
            Err(_) => {
                self.selector.set_sensitive(false);
                drop(runtime);
                self.commands
                    .report_command_warning(gettext("Could not load the song's equalizer preset."));
            }
        }
    }

    pub fn commit(&self) -> bool {
        if !self.selector.is_sensitive() {
            return false;
        }
        let preset = active_id(&self.selector).filter(|s| !s.is_empty());
        if *self.baseline.borrow() == preset {
            return true;
        }
        let result = self
            .runtime
            .borrow_mut()
            .set_track_eq_preset(self.track_id.get(), preset.as_deref());
        if result.is_err() {
            self.commands
                .report_command_warning(gettext("Could not save the song's equalizer preset."));
            return false;
        }
        self.baseline.replace(preset);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command_controller::UiCommandController;
    use std::rc::Rc;

    #[test]
    fn song_preset_waits_for_commit_and_navigation_reloads_it() {
        crate::test_support::with_gtk(|| {
            let runtime = crate::test_support::runtime_with_tracks(vec![
                crate::test_support::track(1, "One"),
                crate::test_support::track(2, "Two"),
            ]);
            let commands = Rc::new(UiCommandController::new(runtime.clone()));
            let one = TrackId::new(1).expect("id de prueba");
            let two = TrackId::new(2).expect("id de prueba");
            let page = EqualizerPage::new(&runtime, &commands, one);
            select(&page.selector, "Rock");
            assert_eq!(
                runtime.borrow().track_eq_preset(one).expect("leer preset"),
                None
            );
            assert!(page.commit());
            assert_eq!(
                runtime
                    .borrow()
                    .track_eq_preset(one)
                    .expect("leer preset")
                    .as_deref(),
                Some("Rock")
            );
            page.reload(two);
            assert_eq!(active_id(&page.selector).as_deref(), Some(""));
            select(&page.selector, "Jazz");
            drop(page);
            assert_eq!(
                runtime.borrow().track_eq_preset(two).expect("leer preset"),
                None
            );
            let page = EqualizerPage::new(&runtime, &commands, one);
            assert_eq!(active_id(&page.selector).as_deref(), Some("Rock"));
            select(&page.selector, "");
            assert!(page.commit());
            assert_eq!(
                runtime.borrow().track_eq_preset(one).expect("leer preset"),
                None
            );
        });
    }
}
