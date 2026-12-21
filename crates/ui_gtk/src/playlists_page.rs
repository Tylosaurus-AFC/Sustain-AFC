// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! The playlists page (#464; port of 849d4aeb): keeps the playlist header at
//! the top and switches its body between the track table (`ViewAs::List`) and
//! an [`AlbumsView`] scoped to the playlist's tracks (`ViewAs::Albums` and
//! Sustain300e's own Cover Flow for `ViewAs::CoverFlow`).

use std::{cell::Cell, rc::Rc};

use gtk::prelude::*;
use sustain_app_runtime::{TrackId, ViewAs};

use crate::albums::AlbumsView;
use crate::playlists_header::PlaylistsHeader;
use crate::track_table::TrackTable;

const LIST_CHILD: &str = "list";
const ALBUMS_CHILD: &str = "albums";

// Sustain300e: accesores de la página para pruebas y usos futuros.
#[allow(dead_code)]
#[derive(Clone)]
pub(crate) struct PlaylistsPage {
    root: gtk::Box,
    body: gtk::Stack,
    header: PlaylistsHeader,
    table: TrackTable,
    albums: AlbumsView,
    view_as: Rc<Cell<ViewAs>>,
    shown: Rc<Cell<bool>>,
}

// Sustain300e: accesores de la página para pruebas y usos futuros.
#[allow(dead_code)]
impl PlaylistsPage {
    pub(crate) fn new(
        header: PlaylistsHeader,
        table: TrackTable,
        albums: AlbumsView,
        initial: ViewAs,
    ) -> Self {
        let body = gtk::Stack::new();
        body.set_hexpand(true);
        body.set_vexpand(true);
        body.set_transition_type(gtk::StackTransitionType::None);
        body.add_named(&table.widget(), Some(LIST_CHILD));
        body.add_named(&albums.widget(), Some(ALBUMS_CHILD));

        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.set_hexpand(true);
        root.set_vexpand(true);
        root.append(header.widget());
        root.append(&body);

        let page = Self {
            root,
            body,
            header,
            table,
            albums,
            view_as: Rc::new(Cell::new(initial)),
            shown: Rc::new(Cell::new(false)),
        };
        page.apply_view_as(initial);
        page
    }

    pub(crate) fn widget(&self) -> gtk::Box {
        self.root.clone()
    }

    pub(crate) fn header(&self) -> &PlaylistsHeader {
        &self.header
    }

    pub(crate) fn table(&self) -> &TrackTable {
        &self.table
    }

    pub(crate) fn albums(&self) -> &AlbumsView {
        &self.albums
    }

    pub(crate) fn view_as(&self) -> ViewAs {
        self.view_as.get()
    }

    pub(crate) fn shows_list(&self) -> bool {
        self.view_as.get() == ViewAs::List
    }

    pub(crate) fn set_view_as(&self, view_as: ViewAs) {
        if self.view_as.replace(view_as) == view_as {
            return;
        }
        self.apply_view_as(view_as);
    }

    pub(crate) fn set_shown(&self, shown: bool) {
        self.shown.set(shown);
        self.albums
            .set_shown(shown && self.view_as.get() != ViewAs::List);
    }

    pub(crate) fn set_tracks(&self, track_ids: impl IntoIterator<Item = TrackId>) {
        self.albums.set_tracks(track_ids);
    }

    fn apply_view_as(&self, view_as: ViewAs) {
        match view_as {
            ViewAs::List => {
                self.body.set_visible_child_name(LIST_CHILD);
                self.albums.set_shown(false);
            }
            ViewAs::Albums => {
                self.albums.set_cover_flow_enabled(false);
                self.body.set_visible_child_name(ALBUMS_CHILD);
                self.albums.set_shown(self.shown.get());
            }
            ViewAs::CoverFlow => {
                self.albums.set_cover_flow_enabled(true);
                self.body.set_visible_child_name(ALBUMS_CHILD);
                self.albums.set_shown(self.shown.get());
            }
        }
    }
}
