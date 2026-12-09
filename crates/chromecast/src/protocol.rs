// SPDX-License-Identifier: GPL-3.0-or-later
// Sustain300e: protocolo Google Cast v2 (framing + protobuf CastMessage + payloads JSON).

use std::io::{Read, Write};

use prost::Message;
use serde_json::{Value, json};

use crate::error::{CastError, CastResult};

pub const DEFAULT_MEDIA_RECEIVER_APP_ID: &str = "CC1AD845";
pub const RECEIVER_ID: &str = "receiver-0";
pub const DEFAULT_SENDER_ID: &str = "sender-0";

pub const NS_CONNECTION: &str = "urn:x-cast:com.google.cast.tp.connection";
pub const NS_HEARTBEAT: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
pub const NS_RECEIVER: &str = "urn:x-cast:com.google.cast.receiver";
pub const NS_MEDIA: &str = "urn:x-cast:com.google.cast.media";

pub const PROTOCOL_VERSION_CASTV2_1_0: i32 = 0;
pub const PAYLOAD_TYPE_STRING: i32 = 0;
pub const PAYLOAD_TYPE_BINARY: i32 = 1;

/// Límite defensivo por mensaje Cast v2 (1 MiB) para evitar asignaciones descontroladas.
const MAX_MESSAGE_BYTES: usize = 1024 * 1024;

/// Definición protobuf de `extensions.api.cast_channel.CastMessage`.
#[derive(Clone, PartialEq, Message)]
pub struct CastMessage {
    #[prost(int32, tag = "1")]
    pub protocol_version: i32,
    #[prost(string, tag = "2")]
    pub source_id: String,
    #[prost(string, tag = "3")]
    pub destination_id: String,
    #[prost(string, tag = "4")]
    pub namespace: String,
    #[prost(int32, tag = "5")]
    pub payload_type: i32,
    #[prost(string, optional, tag = "6")]
    pub payload_utf8: Option<String>,
    #[prost(bytes = "vec", optional, tag = "7")]
    pub payload_binary: Option<Vec<u8>>,
}

impl CastMessage {
    pub fn utf8(
        source_id: impl Into<String>,
        destination_id: impl Into<String>,
        namespace: impl Into<String>,
        payload: impl Into<String>,
    ) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION_CASTV2_1_0,
            source_id: source_id.into(),
            destination_id: destination_id.into(),
            namespace: namespace.into(),
            payload_type: PAYLOAD_TYPE_STRING,
            payload_utf8: Some(payload.into()),
            payload_binary: None,
        }
    }

    pub fn json(
        source_id: impl Into<String>,
        destination_id: impl Into<String>,
        namespace: impl Into<String>,
        payload: &Value,
    ) -> Self {
        Self::utf8(source_id, destination_id, namespace, payload.to_string())
    }

    pub fn payload_json(&self) -> CastResult<Value> {
        let text = self
            .payload_utf8
            .as_deref()
            .ok_or_else(|| CastError::Protocol("missing UTF-8 payload".to_owned()))?;
        Ok(serde_json::from_str(text)?)
    }
}

/// Escribe un `CastMessage` con su prefijo de longitud de 4 bytes en big-endian.
pub fn write_message<W: Write>(writer: &mut W, msg: &CastMessage) -> CastResult<()> {
    let encoded = msg.encode_to_vec();
    let len = u32::try_from(encoded.len())
        .map_err(|_| CastError::Protocol("CastMessage exceeds u32 length".to_owned()))?;
    writer.write_all(&len.to_be_bytes())?;
    writer.write_all(&encoded)?;
    writer.flush()?;
    Ok(())
}

/// Lee un `CastMessage` precedido por 4 bytes big-endian de longitud.
pub fn read_message<R: Read>(reader: &mut R) -> CastResult<CastMessage> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf)?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len == 0 || len > MAX_MESSAGE_BYTES {
        return Err(CastError::Protocol(format!(
            "invalid CastMessage length: {len}"
        )));
    }
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body)?;
    CastMessage::decode(body.as_slice())
        .map_err(|err| CastError::Protocol(format!("protobuf decode failed: {err}")))
}

/// Metadatos de música enviados al Default Media Receiver (`metadataType: 3` = MusicTrack).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CastMediaMetadata {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub artwork_url: Option<String>,
}

pub fn msg_connect(source_id: &str, destination_id: &str) -> CastMessage {
    CastMessage::json(
        source_id,
        destination_id,
        NS_CONNECTION,
        &json!({ "type": "CONNECT" }),
    )
}

pub fn msg_close(source_id: &str, destination_id: &str) -> CastMessage {
    CastMessage::json(
        source_id,
        destination_id,
        NS_CONNECTION,
        &json!({ "type": "CLOSE" }),
    )
}

pub fn msg_ping(source_id: &str) -> CastMessage {
    CastMessage::json(
        source_id,
        RECEIVER_ID,
        NS_HEARTBEAT,
        &json!({ "type": "PING" }),
    )
}

pub fn msg_pong(source_id: &str) -> CastMessage {
    CastMessage::json(
        source_id,
        RECEIVER_ID,
        NS_HEARTBEAT,
        &json!({ "type": "PONG" }),
    )
}

pub fn msg_launch(source_id: &str, request_id: u64, app_id: &str) -> CastMessage {
    CastMessage::json(
        source_id,
        RECEIVER_ID,
        NS_RECEIVER,
        &json!({
            "type": "LAUNCH",
            "requestId": request_id,
            "appId": app_id,
        }),
    )
}

pub fn msg_get_receiver_status(source_id: &str, request_id: u64) -> CastMessage {
    CastMessage::json(
        source_id,
        RECEIVER_ID,
        NS_RECEIVER,
        &json!({
            "type": "GET_STATUS",
            "requestId": request_id,
        }),
    )
}

pub fn msg_set_volume(source_id: &str, request_id: u64, level: f32) -> CastMessage {
    let clamped = level.clamp(0.0, 1.0);
    CastMessage::json(
        source_id,
        RECEIVER_ID,
        NS_RECEIVER,
        &json!({
            "type": "SET_VOLUME",
            "requestId": request_id,
            "volume": {
                "level": clamped,
                "muted": false,
            }
        }),
    )
}

pub fn msg_stop_app(source_id: &str, request_id: u64, session_id: &str) -> CastMessage {
    CastMessage::json(
        source_id,
        RECEIVER_ID,
        NS_RECEIVER,
        &json!({
            "type": "STOP",
            "requestId": request_id,
            "sessionId": session_id,
        }),
    )
}

pub fn msg_load(
    source_id: &str,
    transport_id: &str,
    request_id: u64,
    content_url: &str,
    content_type: &str,
    metadata: &CastMediaMetadata,
    start_seconds: f64,
) -> CastMessage {
    let mut meta = serde_json::Map::new();
    // metadataType 3 = MusicTrackMediaMetadata en la especificación Cast.
    meta.insert("metadataType".to_owned(), json!(3));
    if let Some(title) = metadata.title.as_deref().filter(|s| !s.is_empty()) {
        meta.insert("title".to_owned(), json!(title));
    }
    if let Some(artist) = metadata.artist.as_deref().filter(|s| !s.is_empty()) {
        meta.insert("artist".to_owned(), json!(artist));
    }
    if let Some(album) = metadata.album.as_deref().filter(|s| !s.is_empty()) {
        meta.insert("albumName".to_owned(), json!(album));
    }
    if let Some(art) = metadata.artwork_url.as_deref().filter(|s| !s.is_empty()) {
        meta.insert("images".to_owned(), json!([{ "url": art }]));
    }

    CastMessage::json(
        source_id,
        transport_id,
        NS_MEDIA,
        &json!({
            "type": "LOAD",
            "requestId": request_id,
            "autoplay": true,
            "currentTime": start_seconds.max(0.0),
            "media": {
                "contentId": content_url,
                "streamType": "BUFFERED",
                "contentType": content_type,
                "metadata": Value::Object(meta),
            }
        }),
    )
}

pub fn msg_media_play(
    source_id: &str,
    transport_id: &str,
    request_id: u64,
    media_session_id: i64,
) -> CastMessage {
    CastMessage::json(
        source_id,
        transport_id,
        NS_MEDIA,
        &json!({
            "type": "PLAY",
            "requestId": request_id,
            "mediaSessionId": media_session_id,
        }),
    )
}

pub fn msg_media_pause(
    source_id: &str,
    transport_id: &str,
    request_id: u64,
    media_session_id: i64,
) -> CastMessage {
    CastMessage::json(
        source_id,
        transport_id,
        NS_MEDIA,
        &json!({
            "type": "PAUSE",
            "requestId": request_id,
            "mediaSessionId": media_session_id,
        }),
    )
}

pub fn msg_media_stop(
    source_id: &str,
    transport_id: &str,
    request_id: u64,
    media_session_id: i64,
) -> CastMessage {
    CastMessage::json(
        source_id,
        transport_id,
        NS_MEDIA,
        &json!({
            "type": "STOP",
            "requestId": request_id,
            "mediaSessionId": media_session_id,
        }),
    )
}

pub fn msg_media_seek(
    source_id: &str,
    transport_id: &str,
    request_id: u64,
    media_session_id: i64,
    position_seconds: f64,
) -> CastMessage {
    CastMessage::json(
        source_id,
        transport_id,
        NS_MEDIA,
        &json!({
            "type": "SEEK",
            "requestId": request_id,
            "mediaSessionId": media_session_id,
            "currentTime": position_seconds.max(0.0),
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn roundtrip_cast_message() {
        let msg = msg_launch(DEFAULT_SENDER_ID, 7, DEFAULT_MEDIA_RECEIVER_APP_ID);
        let mut buf = Vec::new();
        write_message(&mut buf, &msg).expect("write");

        let mut cursor = Cursor::new(buf);
        let decoded = read_message(&mut cursor).expect("read");
        assert_eq!(decoded, msg);
        let payload = decoded.payload_json().expect("json");
        assert_eq!(payload["type"], "LAUNCH");
        assert_eq!(payload["appId"], DEFAULT_MEDIA_RECEIVER_APP_ID);
    }
}
