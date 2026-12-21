// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! View As (#464; port of d22af8b9, 849d4aeb, f0d2fd88): how a pane shows
//! its set of tracks, as a list, as albums, or in Sustain300e's own Cover Flow.
//! Music (the whole library) and Playlists (every playlist, smart playlist,
//! and folder) offer it; each remembers its own choice ([`ViewAsPane`]).
//!
//! One stateful action, `app.view-as`, holds the shown pane's choice. Its
//! switch on the status bar and its items in the main menu
//! ([`menu_section`]) are radios on the action, so they follow it on their
//! own. Where the page shown offers no View As, the action is disabled,
//! which hides both ([`ViewAsChoice::follow_page`]).

use std::cell::{Cell, OnceCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};
use sustain_app_runtime::ViewAs;
use sustain_i18n::gettext;

use crate::{ALBUMS_VIEW, PLAYLISTS_VIEW, SONGS_VIEW};

/// The action holding the shown pane's choice, its state the choice's
/// [`target`].
pub(crate) const VIEW_AS_ACTION: &str = "view-as";

/// Every choice, in the order the switch and the menu offer them.
// Sustain300e: ofrece nuestro Cover Flow propio como tercera opción.
const CHOICES: [ViewAs; 3] = [ViewAs::List, ViewAs::Albums, ViewAs::CoverFlow];

/// The action target naming `view_as`.
pub(crate) fn target(view_as: ViewAs) -> &'static str {
    match view_as {
        ViewAs::List => "list",
        ViewAs::Albums => "albums",
        ViewAs::CoverFlow => "cover-flow",
    }
}

fn from_target(target: &str) -> Option<ViewAs> {
    CHOICES
        .into_iter()
        .find(|view_as| self::target(*view_as) == target)
}

/// The choice's label on the switch.
fn label(view_as: ViewAs) -> String {
    match view_as {
        ViewAs::List => gettext("List"),
        ViewAs::Albums => gettext("Albums"),
        ViewAs::CoverFlow => gettext("Cover Flow"),
    }
}

/// The choice's item in the main menu, and its button's tooltip.
fn menu_label(view_as: ViewAs) -> String {
    match view_as {
        ViewAs::List => gettext("View as list"),
        ViewAs::Albums => gettext("View as albums"),
        ViewAs::CoverFlow => gettext("View as Cover Flow"),
    }
}

/// The main menu's View As items, hidden where the shown pane offers none.
pub(crate) fn menu_section() -> gio::Menu {
    let section = gio::Menu::new();
    for view_as in CHOICES {
        let item = gio::MenuItem::new(Some(&menu_label(view_as)), None);
        item.set_action_and_target_value(
            Some(&format!("app.{VIEW_AS_ACTION}")),
            Some(&target(view_as).to_variant()),
        );
        item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
        section.append_item(&item);
    }
    section
}

/// A pane offering View As, remembering its own choice.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ViewAsPane {
    /// The whole library: list on `SONGS_VIEW`, albums/Cover Flow on `ALBUMS_VIEW`.
    Music,
    /// Every playlist, smart playlist and folder, on the playlists page.
    Playlists,
}

impl ViewAsPane {
    /// The pane `page`, the content stack's page, shows, if it offers View As.
    fn showing(page: Option<&str>) -> Option<Self> {
        match page? {
            SONGS_VIEW | ALBUMS_VIEW => Some(Self::Music),
            PLAYLISTS_VIEW => Some(Self::Playlists),
            _ => None,
        }
    }
}

/// Called with the pane whose choice changed, and its new choice.
type ChangedCallback = Rc<dyn Fn(ViewAsPane, ViewAs)>;

#[derive(Clone)]
pub(crate) struct ViewAsChoice {
    inner: Rc<ViewAsChoiceInner>,
}

struct ViewAsChoiceInner {
    action: gio::SimpleAction,
    music: Cell<ViewAs>,
    playlists: Cell<ViewAs>,
    /// The pane the page shown shows, if it offers View As.
    shown: Cell<Option<ViewAsPane>>,
    switch: gtk::Box,
    on_change: OnceCell<ChangedCallback>,
}

impl ViewAsChoiceInner {
    fn choice(&self, pane: ViewAsPane) -> &Cell<ViewAs> {
        match pane {
            ViewAsPane::Music => &self.music,
            ViewAsPane::Playlists => &self.playlists,
        }
    }

    /// Makes `view_as` `pane`'s choice, announcing it if new. Returns
    /// whether it was.
    fn choose(&self, pane: ViewAsPane, view_as: ViewAs) -> bool {
        if self.choice(pane).replace(view_as) == view_as {
            return false;
        }
        if self.shown.get() == Some(pane) {
            self.action.set_state(&target(view_as).to_variant());
        }
        if let Some(callback) = self.on_change.get() {
            callback(pane, view_as);
        }
        true
    }
}

impl ViewAsChoice {
    pub(crate) fn new(app: &gtk::Application, music: ViewAs, playlists: ViewAs) -> Self {
        let action = gio::SimpleAction::new_stateful(
            VIEW_AS_ACTION,
            Some(glib::VariantTy::STRING),
            &target(music).to_variant(),
        );
        action.set_enabled(false);

        let switch = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        switch.add_css_class("view-as-switch");
        switch.set_valign(gtk::Align::Center);
        switch.set_visible(false);
        for view_as in CHOICES {
            let button = gtk::ToggleButton::with_label(&label(view_as));
            button.set_action_name(Some(&format!("app.{VIEW_AS_ACTION}")));
            button.set_action_target_value(Some(&target(view_as).to_variant()));
            button.set_tooltip_text(Some(&menu_label(view_as)));
            button.set_focus_on_click(false);
            switch.append(&button);
        }
        action
            .bind_property("enabled", &switch, "visible")
            .sync_create()
            .build();

        let inner = Rc::new(ViewAsChoiceInner {
            action: action.clone(),
            music: Cell::new(music),
            playlists: Cell::new(playlists),
            shown: Cell::new(None),
            switch,
            on_change: OnceCell::new(),
        });

        {
            let weak = Rc::downgrade(&inner);
            action.connect_change_state(move |_, value| {
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                let Some(pane) = inner.shown.get() else {
                    return;
                };
                let Some(view_as) = value.and_then(|value| value.str()).and_then(from_target)
                else {
                    return;
                };
                inner.choose(pane, view_as);
            });
        }
        app.add_action(&action);

        Self { inner }
    }

    pub(crate) fn switch(&self) -> &gtk::Box {
        &self.inner.switch
    }

    pub(crate) fn choice(&self, pane: ViewAsPane) -> ViewAs {
        self.inner.choice(pane).get()
    }

    pub(crate) fn connect_changed(&self, callback: impl Fn(ViewAsPane, ViewAs) + 'static) {
        let _ = self.inner.on_change.set(Rc::new(callback));
    }

    /// The page showing Music as its choice says.
    // Sustain300e: Cover Flow vive dentro de ALBUMS_VIEW (nuestro Cover Flow propio).
    pub(crate) fn music_page(&self) -> &'static str {
        match self.choice(ViewAsPane::Music) {
            ViewAs::List => SONGS_VIEW,
            ViewAs::Albums | ViewAs::CoverFlow => ALBUMS_VIEW,
        }
    }

    /// Offers the choice of the pane `page`, the content stack's shown
    /// page, shows, if it offers View As.
    pub(crate) fn follow_page(&self, page: Option<&str>) {
        let shown = ViewAsPane::showing(page);
        self.inner.shown.set(shown);
        if let Some(pane) = shown {
            self.inner
                .action
                .set_state(&target(self.choice(pane)).to_variant());
        }
        self.inner.action.set_enabled(shown.is_some());
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    fn app() -> gtk::Application {
        gtk::Application::builder()
            .application_id("io.github.open_sustain.sustain.ViewAsTest")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build()
    }

    fn choose(choice: &ViewAsChoice, view_as: ViewAs) {
        choice
            .inner
            .action
            .change_state(&target(view_as).to_variant());
    }

    #[test]
    fn a_new_choice_is_the_shown_pane_s_and_announced_once() {
        crate::test_support::with_gtk(|| {
            let app = app();
            let choice = ViewAsChoice::new(&app, ViewAs::List, ViewAs::List);
            let announced = Rc::new(RefCell::new(Vec::new()));
            {
                let announced = announced.clone();
                choice.connect_changed(move |pane, view_as| {
                    announced.borrow_mut().push((pane, view_as));
                });
            }
            choice.follow_page(Some(SONGS_VIEW));
            assert_eq!(choice.music_page(), SONGS_VIEW);

            choose(&choice, ViewAs::Albums);
            assert_eq!(choice.choice(ViewAsPane::Music), ViewAs::Albums);
            assert_eq!(choice.choice(ViewAsPane::Playlists), ViewAs::List);
            assert_eq!(choice.music_page(), ALBUMS_VIEW);
            // Choosing what is already chosen announces nothing.
            choose(&choice, ViewAs::Albums);
            assert_eq!(*announced.borrow(), [(ViewAsPane::Music, ViewAs::Albums)]);
            // Sustain300e: Cover Flow uses ALBUMS_VIEW.
            choose(&choice, ViewAs::CoverFlow);
            assert_eq!(choice.choice(ViewAsPane::Music), ViewAs::CoverFlow);
            assert_eq!(choice.music_page(), ALBUMS_VIEW);

            choice.follow_page(Some(PLAYLISTS_VIEW));
            choose(&choice, ViewAs::Albums);
            assert_eq!(choice.choice(ViewAsPane::Playlists), ViewAs::Albums);
            assert_eq!(
                announced.borrow().last(),
                Some(&(ViewAsPane::Playlists, ViewAs::Albums))
            );
            choose(&choice, ViewAs::CoverFlow);
            assert_eq!(choice.choice(ViewAsPane::Playlists), ViewAs::CoverFlow);
        });
    }

    #[test]
    fn each_pane_shows_its_own_choice_and_others_none() {
        crate::test_support::with_gtk(|| {
            let app = app();
            let choice = ViewAsChoice::new(&app, ViewAs::Albums, ViewAs::List);
            let shown_choice = || {
                choice
                    .inner
                    .action
                    .state()
                    .and_then(|state| state.get::<String>())
            };

            choice.follow_page(Some(crate::DUPLICATES_VIEW));
            assert!(!choice.inner.action.is_enabled());
            assert!(!choice.switch().is_visible());

            choice.follow_page(Some(ALBUMS_VIEW));
            assert!(choice.inner.action.is_enabled());
            assert!(choice.switch().is_visible());
            assert_eq!(shown_choice(), Some(target(ViewAs::Albums).to_owned()));

            choice.follow_page(Some(PLAYLISTS_VIEW));
            assert_eq!(shown_choice(), Some(target(ViewAs::List).to_owned()));
        });
    }
}
