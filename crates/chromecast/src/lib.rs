// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e: reproducción de música en dispositivos Google Cast / Android TV (SU-04).

#![forbid(unsafe_code)]

pub mod client;
pub mod discovery;
pub mod error;
pub mod media_server;
pub mod playback_service;
pub mod protocol;
pub mod transcode;

pub use client::{CastClient, CastEvent, CastEventCallback, CastPlayerState, CastStatusSnapshot};
pub use discovery::{CastDevice, DEFAULT_CAST_PORT, GOOGLE_CAST_SERVICE_TYPE, discover_devices};
pub use error::{CastError, CastResult};
pub use media_server::{LocalMediaServer, local_ip_for_target};
pub use playback_service::{CastPlaybackService, PendingTrackMetadata};
pub use protocol::{CastMediaMetadata, CastMessage, DEFAULT_MEDIA_RECEIVER_APP_ID};
pub use transcode::{PreparedMedia, is_alac_mp4, prepare_media};
