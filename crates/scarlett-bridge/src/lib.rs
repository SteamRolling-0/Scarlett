//! Versioned, typed message envelope for the desktop/plugin boundary.
//! Transport (named pipes, sockets, etc.) is intentionally selected later.

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const PROTOCOL_VERSION: u16 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope<T> {
    pub protocol_version: u16,
    pub request_id: u64,
    pub payload: T,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ClientCommand {
    GetCapabilities,
    SetCameraPose(scarlett_core::CameraPose),
    SetCameraEnabled(bool),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum HostEvent {
    Ready { runtime_id: String, runtime_version: Option<String> },
    Capabilities { supported: Vec<scarlett_core::Capability>, unverified: Vec<scarlett_core::Capability> },
    CameraPose(scarlett_core::CameraPose),
    Error { code: String, message: String },
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ProtocolError {
    #[error("unsupported protocol version {0}")]
    UnsupportedVersion(u16),
    #[error("invalid message: {0}")]
    InvalidMessage(String),
}

pub fn encode<T: Serialize>(message: &Envelope<T>) -> Result<Vec<u8>, ProtocolError> {
    serde_json::to_vec(message).map_err(|error| ProtocolError::InvalidMessage(error.to_string()))
}

pub fn decode<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<Envelope<T>, ProtocolError> {
    let message: Envelope<T> = serde_json::from_slice(bytes)
        .map_err(|error| ProtocolError::InvalidMessage(error.to_string()))?;
    if message.protocol_version != PROTOCOL_VERSION {
        return Err(ProtocolError::UnsupportedVersion(message.protocol_version));
    }
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_round_trips() {
        let message = Envelope { protocol_version: PROTOCOL_VERSION, request_id: 7, payload: ClientCommand::SetCameraEnabled(true) };
        let bytes = encode(&message).unwrap();
        let decoded: Envelope<ClientCommand> = decode(&bytes).unwrap();
        assert_eq!(decoded, message);
    }

    #[test]
    fn rejects_unknown_protocol_version() {
        let message = Envelope { protocol_version: PROTOCOL_VERSION + 1, request_id: 1, payload: ClientCommand::GetCapabilities };
        let bytes = encode(&message).unwrap();
        assert_eq!(decode::<ClientCommand>(&bytes), Err(ProtocolError::UnsupportedVersion(PROTOCOL_VERSION + 1)));
    }
}
