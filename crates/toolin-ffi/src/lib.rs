//! Bind shared protocol and authentication primitives for Android.

use toolin_crypto::{derive_key_from_base32, sign, totp, verify_signature, Direction};
use toolin_protocol::{Envelope, VERSION};

uniffi::setup_scaffolding!();

#[uniffi::export]
pub fn protocol_version() -> u16 {
    VERSION
}

#[uniffi::export]
pub fn current_totp(secret_b32: String, time_ms: u64) -> Option<String> {
    totp(&secret_b32, time_ms).ok()
}

#[uniffi::export]
pub fn sign_client_frame(
    frame_json: String,
    secret_b32: String,
    session_token: String,
) -> Option<String> {
    let mut frame = Envelope::decode(&frame_json).ok()?;
    let key = derive_key_from_base32(&secret_b32, &session_token).ok()?;
    frame.session_token = Some(session_token);
    sign(&key, Direction::Client, &mut frame).ok()?;
    frame.encode().ok()
}

#[uniffi::export]
pub fn verify_server_frame(frame_json: String, secret_b32: String, session_token: String) -> bool {
    let result = Envelope::decode(&frame_json)
        .ok()
        .zip(derive_key_from_base32(&secret_b32, &session_token).ok());
    result.is_some_and(|(frame, key)| verify_signature(&key, Direction::Server, &frame).is_ok())
}
