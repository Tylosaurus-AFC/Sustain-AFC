// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

// Sustain300e: cabecera común a Álbumes, Artistas y Cover Flow.
use crate::{
    SharedRuntime, command_controller::SharedCommandController, rating_stars::RatingStars,
};
use gtk::prelude::*;
use sustain_app_runtime::{ApplicationCommand, TrackId};
use sustain_i18n::gettext;

pub(crate) fn album_rating_widget(
    runtime: &SharedRuntime,
    controller: &SharedCommandController,
    track_id: TrackId,
) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    row.add_css_class("album-rating");
    row.set_halign(gtk::Align::Start);
    let rating = {
        let runtime = runtime.borrow();
        runtime
            .library_track(track_id)
            .map(|track| runtime.album_rating(&track.metadata))
            .unwrap_or_default()
    };
    let stars = RatingStars::keyboard_operable();
    stars.set_album_rating(rating);
    stars.set_height_request(32);
    stars.set_tooltip_text(Some(&if rating.explicit {
        gettext("Album Rating")
    } else {
        gettext("Calculated Album Rating")
    }));
    let controller = controller.clone();
    stars.connect_rating_chosen(move |_, rating| {
        let _ = controller.dispatch(ApplicationCommand::SetAlbumRating {
            track_id,
            rating: (rating.stars() > 0).then_some(rating),
        });
    });
    row.append(&stars);
    row
}
