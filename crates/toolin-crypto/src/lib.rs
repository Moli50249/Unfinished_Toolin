//! Pairing, request authentication, replay protection, and redaction.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use base64::{
    engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD},
    Engine,
};
use data_encoding::BASE32_NOPAD;
use hmac::{Hmac, Mac};
use rand::TryRngCore;
use sha1::Sha1;
use sha2::Sha256;
use subtle::ConstantTimeEq;
use toolin_core::ErrorCode;
use toolin_protocol::Envelope;
use uuid::Uuid;
use zeroize::Zeroizing;

const PAIRING_MS: u64 = 300_000;
const SESSION_MS: u64 = 30 * 24 * 60 * 60 * 1000;
const MAX_PAIR_ATTEMPTS: u8 = 5;
const SKEW_MS: u64 = 60_000;
const REPLAY_TTL: Duration = Duration::from_secs(300);
const MAX_NONCES: usize = 16_384;

pub fn random_bytes<const N: usize>() -> Result<[u8; N], ErrorCode> {
    let mut bytes = [0; N];
    rand::rngs::OsRng
        .try_fill_bytes(&mut bytes)
        .map_err(|_| ErrorCode::BridgeDegraded)?;
    Ok(bytes)
}

pub fn nonce() -> Result<String, ErrorCode> {
    Ok(STANDARD_NO_PAD.encode(random_bytes::<16>()?))
}

pub fn totp(secret_b32: &str, now_ms: u64) -> Result<String, ErrorCode> {
    let seed = Zeroizing::new(
        BASE32_NOPAD
            .decode(secret_b32.as_bytes())
            .map_err(|_| ErrorCode::AuthTotpFailed)?,
    );
    if seed.len() < 16 || seed.len() > 64 {
        return Err(ErrorCode::AuthTotpFailed);
    }
    Ok(format!("{:06}", totp_at(&seed, now_ms / 30_000)?))
}

fn totp_at(seed: &[u8], step: u64) -> Result<u32, ErrorCode> {
    let mut h = <Hmac<Sha1>>::new_from_slice(seed).map_err(|_| ErrorCode::AuthTotpFailed)?;
    h.update(&step.to_be_bytes());
    let raw = h.finalize().into_bytes();
    let i = usize::from(raw[19] & 15);
    Ok(
        (u32::from_be_bytes([raw[i], raw[i + 1], raw[i + 2], raw[i + 3]]) & 0x7fff_ffff)
            % 1_000_000,
    )
}

struct PairSecrets {
    token: Zeroizing<String>,
    seed: Zeroizing<[u8; 20]>,
}

pub struct PairingWindow {
    secrets: Option<PairSecrets>,
    failures: u8,
    issued_at: u64,
    expires_at: u64,
}

impl PairingWindow {
    pub fn issue(now: u64) -> Result<Self, ErrorCode> {
        Ok(Self {
            secrets: Some(PairSecrets {
                token: Zeroizing::new(
                    URL_SAFE_NO_PAD.encode(Zeroizing::new(random_bytes::<32>()?).as_ref()),
                ),
                seed: Zeroizing::new(random_bytes::<20>()?),
            }),
            failures: 0,
            issued_at: now,
            expires_at: now
                .checked_add(PAIRING_MS)
                .ok_or(ErrorCode::BridgeDegraded)?,
        })
    }

    pub fn expires_at(&self) -> u64 {
        self.expires_at
    }

    pub fn credentials(&self) -> Option<(String, String)> {
        self.secrets.as_ref().map(|secret| {
            (
                secret.token.to_string(),
                BASE32_NOPAD.encode(secret.seed.as_ref()),
            )
        })
    }

    pub fn exchange(
        &mut self,
        request_token: &str,
        code: &str,
        now: u64,
    ) -> Result<SessionCredential, ErrorCode> {
        if self.failures >= MAX_PAIR_ATTEMPTS {
            return Err(ErrorCode::RateLimited);
        }
        if now < self.issued_at || now >= self.expires_at {
            self.secrets = None;
            return Err(ErrorCode::PairTokenExpired);
        }
        let secrets = self.secrets.as_ref().ok_or(ErrorCode::PairTokenExpired)?;
        if !bool::from(secrets.token.as_bytes().ct_eq(request_token.as_bytes())) {
            return Err(ErrorCode::AuthInvalidToken);
        }
        let step = now / 30_000;
        let mut valid = subtle::Choice::from(0);
        for offset in [step.saturating_sub(1), step, step.saturating_add(1)] {
            let expected = format!("{:06}", totp_at(secrets.seed.as_ref(), offset)?);
            valid |= expected.as_bytes().ct_eq(code.as_bytes());
        }
        if !bool::from(valid) {
            self.failures += 1;
            if self.failures == MAX_PAIR_ATTEMPTS {
                self.secrets = None;
            }
            return Err(ErrorCode::AuthTotpFailed);
        }
        let token =
            Zeroizing::new(URL_SAFE_NO_PAD.encode(Zeroizing::new(random_bytes::<32>()?).as_ref()));
        let key = derive_key(secrets.seed.as_ref(), &token)?;
        let expires_at = now
            .checked_add(SESSION_MS)
            .ok_or(ErrorCode::BridgeDegraded)?;
        self.secrets = None;
        Ok(SessionCredential {
            token,
            key,
            expires_at,
        })
    }
}

pub struct SessionCredential {
    token: Zeroizing<String>,
    key: Zeroizing<[u8; 32]>,
    expires_at: u64,
}

impl SessionCredential {
    pub fn token(&self) -> &str {
        &self.token
    }
    pub fn signer(&self) -> &[u8; 32] {
        &self.key
    }
    pub fn expires_at(&self) -> u64 {
        self.expires_at
    }

    pub fn from_parts(token: String, key: [u8; 32], expires_at: u64) -> Result<Self, ErrorCode> {
        let valid = decode_32(&token)?;
        if URL_SAFE_NO_PAD.encode(valid.as_ref()) != token {
            return Err(ErrorCode::AuthInvalidToken);
        }
        Ok(Self {
            token: Zeroizing::new(token),
            key: Zeroizing::new(key),
            expires_at,
        })
    }
}

fn decode_32(token: &str) -> Result<Zeroizing<[u8; 32]>, ErrorCode> {
    let mut result = Zeroizing::new([0; 32]);
    if URL_SAFE_NO_PAD.decode_slice(token, result.as_mut()).ok() != Some(32) {
        return Err(ErrorCode::AuthInvalidToken);
    }
    Ok(result)
}

pub fn derive_key_from_base32(
    secret_b32: &str,
    token: &str,
) -> Result<Zeroizing<[u8; 32]>, ErrorCode> {
    let seed = Zeroizing::new(
        BASE32_NOPAD
            .decode(secret_b32.as_bytes())
            .map_err(|_| ErrorCode::AuthTotpFailed)?,
    );
    if seed.len() < 16 || seed.len() > 64 {
        return Err(ErrorCode::AuthTotpFailed);
    }
    derive_key(&seed, token)
}

fn derive_key(seed: &[u8], token: &str) -> Result<Zeroizing<[u8; 32]>, ErrorCode> {
    let token = decode_32(token)?;
    let mut h = <Hmac<Sha256>>::new_from_slice(seed).map_err(|_| ErrorCode::AuthTotpFailed)?;
    h.update(b"toolin/v1/session\0");
    h.update(token.as_ref());
    Ok(Zeroizing::new(h.finalize().into_bytes().into()))
}

#[derive(Debug, Copy, Clone)]
pub enum Direction {
    Client,
    Server,
}

fn envelope_mac(
    key: &[u8; 32],
    direction: Direction,
    frame: &Envelope,
) -> Result<Hmac<Sha256>, ErrorCode> {
    let mut h = <Hmac<Sha256>>::new_from_slice(key).map_err(|_| ErrorCode::AuthTotpFailed)?;
    h.update(match direction {
        Direction::Client => b"toolin/v1/c2s\0",
        Direction::Server => b"toolin/v1/s2c\0",
    });
    h.update(
        &frame
            .signing_bytes()
            .map_err(|_| ErrorCode::AuthTotpFailed)?,
    );
    Ok(h)
}

pub fn sign(key: &[u8; 32], direction: Direction, frame: &mut Envelope) -> Result<(), ErrorCode> {
    frame.hmac =
        Some(STANDARD_NO_PAD.encode(envelope_mac(key, direction, frame)?.finalize().into_bytes()));
    Ok(())
}

pub fn verify_signature(
    key: &[u8; 32],
    direction: Direction,
    frame: &Envelope,
) -> Result<(), ErrorCode> {
    let supplied = STANDARD_NO_PAD
        .decode(frame.hmac.as_deref().ok_or(ErrorCode::AuthTotpFailed)?)
        .map_err(|_| ErrorCode::AuthTotpFailed)?;
    envelope_mac(key, direction, frame)?
        .verify_slice(&supplied)
        .map_err(|_| ErrorCode::AuthTotpFailed)
}

#[derive(Default)]
pub struct ReplayWindow {
    seen: HashMap<[u8; 16], Instant>,
}

impl ReplayWindow {
    pub fn verify(
        &mut self,
        credential: &SessionCredential,
        device: Uuid,
        frame: &Envelope,
        now: u64,
        instant: Instant,
    ) -> Result<(), ErrorCode> {
        let token = frame
            .session_token
            .as_deref()
            .ok_or(ErrorCode::AuthInvalidToken)?;
        if now >= credential.expires_at
            || frame.device_id != device
            || !bool::from(credential.token.as_bytes().ct_eq(token.as_bytes()))
        {
            return Err(ErrorCode::AuthInvalidToken);
        }
        if now.abs_diff(frame.ts) > SKEW_MS {
            return Err(ErrorCode::AuthReplay);
        }
        verify_signature(credential.signer(), Direction::Client, frame)?;
        self.record(&frame.nonce, instant)
    }

    fn record(&mut self, nonce: &str, instant: Instant) -> Result<(), ErrorCode> {
        let mut value = [0; 16];
        if STANDARD_NO_PAD.decode_slice(nonce, &mut value).ok() != Some(16) {
            return Err(ErrorCode::AuthReplay);
        }
        self.seen
            .retain(|_, seen| instant.saturating_duration_since(*seen) < REPLAY_TTL);
        if self.seen.contains_key(&value) {
            return Err(ErrorCode::AuthReplay);
        }
        if self.seen.len() >= MAX_NONCES {
            return Err(ErrorCode::RateLimited);
        }
        self.seen.insert(value, instant);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use toolin_protocol::Kind;

    #[test]
    fn totp_sha1_rfc6238_vector() {
        assert_eq!(
            totp("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", 59_000).unwrap(),
            "287082"
        );
    }

    #[test]
    fn exchange_expires_is_single_use_and_limits_failures() {
        let mut window = PairingWindow::issue(60_000).unwrap();
        let (token, seed) = window.credentials().unwrap();
        let valid = totp(&seed, 60_000).unwrap();
        assert!(matches!(
            window.exchange(&token, "n/a", 60_000),
            Err(ErrorCode::AuthTotpFailed)
        ));
        let c = window.exchange(&token, &valid, 60_500).unwrap();
        assert_eq!(
            c.signer(),
            derive_key_from_base32(&seed, c.token()).unwrap().as_ref()
        );
        assert!(matches!(
            window.exchange(&token, &valid, 60_501),
            Err(ErrorCode::PairTokenExpired)
        ));
        let mut stale = PairingWindow::issue(10).unwrap();
        assert!(matches!(
            stale.exchange("anything", "000000", 300_010),
            Err(ErrorCode::PairTokenExpired)
        ));
        let mut limited = PairingWindow::issue(60_000).unwrap();
        let (t, _) = limited.credentials().unwrap();
        for _ in 0..MAX_PAIR_ATTEMPTS {
            assert!(matches!(
                limited.exchange(&t, "n/a", 60_000),
                Err(ErrorCode::AuthTotpFailed)
            ));
        }
        assert!(matches!(
            limited.exchange(&t, "n/a", 60_000),
            Err(ErrorCode::RateLimited)
        ));
    }

    #[test]
    fn tampered_replayed_reflected_and_stale_requests_do_not_pass() {
        let device = Uuid::new_v4();
        let c = SessionCredential::from_parts(URL_SAFE_NO_PAD.encode([1; 32]), [2; 32], 900_000)
            .unwrap();
        let mut frame = Envelope::new(
            Kind::Heartbeat,
            100_000,
            device,
            nonce().unwrap(),
            json!({}),
        );
        frame.session_token = Some(c.token().into());
        sign(c.signer(), Direction::Client, &mut frame).unwrap();
        let mut cache = ReplayWindow::default();
        let tick = Instant::now();
        frame.payload = json!({"tampered":true});
        assert_eq!(
            cache.verify(&c, device, &frame, 100_000, tick),
            Err(ErrorCode::AuthTotpFailed)
        );
        frame.payload = json!({});
        assert_eq!(
            verify_signature(c.signer(), Direction::Server, &frame),
            Err(ErrorCode::AuthTotpFailed)
        );
        assert_eq!(
            cache.verify(&c, device, &frame, 160_001, tick),
            Err(ErrorCode::AuthReplay)
        );
        assert_eq!(cache.verify(&c, device, &frame, 100_000, tick), Ok(()));
        assert_eq!(
            cache.verify(&c, device, &frame, 100_000, tick),
            Err(ErrorCode::AuthReplay)
        );
        assert_eq!(
            cache.record(&frame.nonce, tick + Duration::from_secs(299)),
            Err(ErrorCode::AuthReplay)
        );
        assert_eq!(
            cache.record(&frame.nonce, tick + Duration::from_secs(300)),
            Ok(())
        );
    }
}
