//! Toolin Protocol v1 messages, framing, and version negotiation.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use toolin_core::{ApprovalMode, ErrorCode, SessionSummary};
use uuid::Uuid;

pub const VERSION: u16 = 1;
pub const MAX_FRAME_BYTES: usize = 256 * 1024;
pub const DEFAULT_PORT: u16 = 18945;
pub const HEARTBEAT_MS: u64 = 15_000;
pub const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[serde(rename = "pair.request")]
    PairRequest,
    #[serde(rename = "pair.accept")]
    PairAccept,
    #[serde(rename = "pair.reject")]
    PairReject,
    #[serde(rename = "auth.challenge")]
    AuthChallenge,
    #[serde(rename = "auth.verify")]
    AuthVerify,
    #[serde(rename = "heartbeat")]
    Heartbeat,
    #[serde(rename = "capability.report")]
    CapabilityReport,
    #[serde(rename = "session.list.req")]
    SessionListReq,
    #[serde(rename = "session.list.res")]
    SessionListRes,
    #[serde(rename = "session.history.req")]
    SessionHistoryReq,
    #[serde(rename = "session.history.res")]
    SessionHistoryRes,
    #[serde(rename = "session.subscribe")]
    SessionSubscribe,
    #[serde(rename = "message.in")]
    MessageIn,
    #[serde(rename = "message.out")]
    MessageOut,
    #[serde(rename = "message.delta")]
    MessageDelta,
    #[serde(rename = "assistant.status")]
    AssistantStatus,
    #[serde(rename = "session.cache")]
    SessionCache,
    #[serde(rename = "exec.request")]
    ExecRequest,
    #[serde(rename = "exec.accepted")]
    ExecAccepted,
    #[serde(rename = "exec.status")]
    ExecStatus,
    #[serde(rename = "exec.output")]
    ExecOutput,
    #[serde(rename = "exec.result")]
    ExecResult,
    #[serde(rename = "exec.error")]
    ExecError,
    #[serde(rename = "exec.cancel")]
    ExecCancel,
    #[serde(rename = "confirm.request")]
    ConfirmRequest,
    #[serde(rename = "confirm.response")]
    ConfirmResponse,
    #[serde(rename = "confirm.resolved")]
    ConfirmResolved,
    #[serde(rename = "file.list.req")]
    FileListReq,
    #[serde(rename = "file.list.res")]
    FileListRes,
    #[serde(rename = "file.meta.req")]
    FileMetaReq,
    #[serde(rename = "file.meta.res")]
    FileMetaRes,
    #[serde(rename = "file.download.init")]
    FileDownloadInit,
    #[serde(rename = "file.download.chunk")]
    FileDownloadChunk,
    #[serde(rename = "file.download.complete")]
    FileDownloadComplete,
    #[serde(rename = "file.upload.init")]
    FileUploadInit,
    #[serde(rename = "file.upload.chunk")]
    FileUploadChunk,
    #[serde(rename = "file.upload.complete")]
    FileUploadComplete,
    #[serde(rename = "file.diff.req")]
    FileDiffReq,
    #[serde(rename = "file.diff.res")]
    FileDiffRes,
    #[serde(rename = "file.conflict")]
    FileConflict,
    #[serde(rename = "file.write.authorize")]
    FileWriteAuthorize,
    #[serde(rename = "device.status")]
    DeviceStatus,
    #[serde(rename = "workspace.switch")]
    WorkspaceSwitch,
    #[serde(rename = "channel.info")]
    ChannelInfo,
    #[serde(rename = "error")]
    Error,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    pub v: u16,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub id: Uuid,
    pub ts: u64,
    pub device_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_token: Option<String>,
    pub nonce: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hmac: Option<String>,
    pub payload: Value,
}

impl Envelope {
    pub fn new(kind: Kind, ts: u64, device_id: Uuid, nonce: String, payload: Value) -> Self {
        Self {
            v: VERSION,
            kind,
            id: Uuid::new_v4(),
            ts,
            device_id,
            session_token: None,
            nonce,
            hmac: None,
            payload,
        }
    }

    pub fn decode(text: &str) -> Result<Self, WireError> {
        if text.len() > MAX_FRAME_BYTES {
            return Err(WireError::FrameTooLarge);
        }
        let msg: Self = serde_json::from_str(text).map_err(|_| WireError::Malformed)?;
        msg.validate()?;
        Ok(msg)
    }

    pub fn encode(&self) -> Result<String, WireError> {
        self.validate()?;
        let value = serde_json::to_string(self).map_err(|_| WireError::Malformed)?;
        if value.len() > MAX_FRAME_BYTES {
            return Err(WireError::FrameTooLarge);
        }
        Ok(value)
    }

    pub fn signing_bytes(&self) -> Result<Vec<u8>, WireError> {
        self.validate()?;
        let mut fields = serde_json::to_value(self).map_err(|_| WireError::Malformed)?;
        if let Some(map) = fields.as_object_mut() {
            map.remove("hmac");
        }
        serde_json_canonicalizer::to_vec(&fields).map_err(|_| WireError::Malformed)
    }

    fn validate(&self) -> Result<(), WireError> {
        if self.v != VERSION {
            return Err(WireError::Version);
        }
        if self.ts > 9_007_199_254_740_991
            || self.id.get_version_num() != 4
            || self.device_id.get_version_num() != 4
            || self.id.get_variant() != uuid::Variant::RFC4122
            || self.device_id.get_variant() != uuid::Variant::RFC4122
            || !self.payload.is_object()
            || !valid_numbers(&self.payload)
            || self.nonce.is_empty()
            || self.nonce.len() > 64
            || self.session_token.as_ref().is_some_and(|s| s.len() > 128)
            || self.hmac.as_ref().is_some_and(|s| s.len() > 64)
        {
            return Err(WireError::Malformed);
        }
        Ok(())
    }
}

fn valid_numbers(value: &Value) -> bool {
    match value {
        Value::Array(array) => array.iter().all(valid_numbers),
        Value::Object(map) => map.values().all(valid_numbers),
        Value::Number(number) => {
            number
                .as_i64()
                .is_none_or(|n| n.unsigned_abs() <= 9_007_199_254_740_991)
                && number.as_u64().is_none_or(|n| n <= 9_007_199_254_740_991)
        }
        _ => true,
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WireError {
    #[error("invalid protocol envelope")]
    Malformed,
    #[error("frame too large")]
    FrameTooLarge,
    #[error("protocol version unsupported")]
    Version,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Versions {
    pub protocol_version: u16,
    pub min_supported: u16,
}

impl Default for Versions {
    fn default() -> Self {
        Self {
            protocol_version: VERSION,
            min_supported: VERSION,
        }
    }
}

pub fn negotiate(client: Versions, server: Versions) -> Result<u16, ErrorCode> {
    if client.protocol_version == VERSION
        && server.protocol_version == VERSION
        && (1..=VERSION).contains(&client.min_supported)
        && (1..=VERSION).contains(&server.min_supported)
    {
        Ok(VERSION)
    } else {
        Err(ErrorCode::VersionUnsupported)
    }
}

#[derive(Serialize, Deserialize)]
pub struct PairingCode {
    pub device_id: Uuid,
    pub device_name: String,
    pub lan_addr: Option<String>,
    pub tailscale_addr: Option<String>,
    pub port: u16,
    pub pairing_token: String,
    pub secret_b32: String,
    pub expires_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls_cert_sha256: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct PairRequest {
    pub pairing_token: String,
    pub totp_code: String,
    pub client_pub_info: Value,
    #[serde(flatten)]
    pub versions: Versions,
}

#[derive(Serialize, Deserialize)]
pub struct PairAccept {
    pub session_token: String,
    pub device_id: Uuid,
    #[serde(flatten)]
    pub versions: Versions,
    pub capabilities: CapabilityReport,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilityReport {
    #[serde(flatten)]
    pub versions: Versions,
    pub workspace_readonly: bool,
    pub write_requires_authorization: bool,
    pub max_file_size: u64,
    pub confirm_mode_supported: bool,
    pub tailscale_available: bool,
    pub lan_available: bool,
    pub features: Vec<String>,
}

#[derive(Serialize, Deserialize)]
pub struct SessionListResponse {
    pub sessions: Vec<SessionSummary>,
}

#[derive(Serialize, Deserialize)]
pub struct ExecRequest {
    pub session_id: String,
    pub workspace_id: String,
    pub prompt: String,
    #[serde(default)]
    pub attachments: Vec<Value>,
    #[serde(default)]
    pub mode: ApprovalMode,
    pub request_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Failure {
    pub code: ErrorCode,
    pub message: String,
}

impl From<ErrorCode> for Failure {
    fn from(code: ErrorCode) -> Self {
        Self {
            code,
            message: code.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn round_trip_uses_wire_names_and_canonical_bytes() {
        let mut msg = Envelope::new(
            Kind::ConfirmResponse,
            500,
            Uuid::new_v4(),
            "nonce".into(),
            json!({"z":2,"a":"value"}),
        );
        let bytes = msg.signing_bytes().unwrap();
        msg.hmac = Some("signature".into());
        let wire = msg.encode().unwrap();
        assert!(wire.contains("\"type\":\"confirm.response\""));
        assert_eq!(
            bytes,
            Envelope::decode(&wire).unwrap().signing_bytes().unwrap()
        );
    }

    #[test]
    fn rejects_incompatible_versions_and_out_of_range_numbers() {
        assert_eq!(
            negotiate(
                Versions {
                    protocol_version: 2,
                    min_supported: 1
                },
                Versions::default()
            ),
            Err(ErrorCode::VersionUnsupported)
        );
        let msg = Envelope::new(
            Kind::Heartbeat,
            5,
            Uuid::new_v4(),
            "n".into(),
            json!({"n": 9_007_199_254_740_992_u64}),
        );
        assert_eq!(msg.encode().unwrap_err(), WireError::Malformed);
        assert!(matches!(
            Envelope::decode(&"x".repeat(MAX_FRAME_BYTES + 1)),
            Err(WireError::FrameTooLarge)
        ));
    }
}
