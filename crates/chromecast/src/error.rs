// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e: errores del módulo Google Cast.

use std::fmt;

pub type CastResult<T> = Result<T, CastError>;

#[derive(Debug)]
pub enum CastError {
    Discovery(String),
    Io(std::io::Error),
    Tls(String),
    Protocol(String),
    Json(serde_json::Error),
    HttpServer(String),
    Transcode(String),
    UnsupportedFormat(String),
    Timeout(String),
    Disconnected,
}

impl fmt::Display for CastError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Discovery(msg) => write!(f, "mDNS discovery failed: {msg}"),
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::Tls(msg) => write!(f, "TLS error: {msg}"),
            Self::Protocol(msg) => write!(f, "Cast protocol error: {msg}"),
            Self::Json(err) => write!(f, "JSON error: {err}"),
            Self::HttpServer(msg) => write!(f, "local HTTP server error: {msg}"),
            Self::Transcode(msg) => write!(f, "ALAC transcode error: {msg}"),
            Self::UnsupportedFormat(msg) => write!(f, "unsupported audio format: {msg}"),
            Self::Timeout(msg) => write!(f, "Cast timeout: {msg}"),
            Self::Disconnected => write!(f, "Cast device disconnected"),
        }
    }
}

impl std::error::Error for CastError {}

impl From<std::io::Error> for CastError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<serde_json::Error> for CastError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}
