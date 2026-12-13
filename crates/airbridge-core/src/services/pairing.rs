//! Pairing PIN lifecycle, 256-bit Bearer token generation, SHA-256 hashing,
//! constant-time verification, and device revocation service.

use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use chrono::{DateTime, Duration, Utc};
use rand::rngs::OsRng;
use rand::{Rng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use uuid::Uuid;

use crate::domain::entities::{Device, OsType};
use crate::domain::error::{CoreError, CoreResult};
use crate::ports::DeviceRepository;

/// Pairing PIN validity window in seconds (ADR-01).
pub const PAIRING_PIN_TTL_SECONDS: i64 = 120;

/// Maximum allowed length for a paired device display name.
pub const MAX_DEVICE_NAME_LEN: usize = 64;

/// Unambiguous uppercase alphanumeric alphabet (excludes `0`, `O`, `1`, `I`).
const PIN_ALPHABET: &[u8] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";

#[derive(Debug, Clone)]
struct ActivePairingPin {
    pin: String,
    expires_at: DateTime<Utc>,
}

/// Public pairing session metadata returned for QR / PIN display.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingSessionInfo {
    pub pin: String,
    pub expires_at: DateTime<Utc>,
    pub server_url: String,
    pub server_name: String,
}

/// Credentials returned once upon successful pairing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedDeviceCredentials {
    pub device: Device,
    pub auth_token: String,
}

/// Generates an 8-character unambiguous uppercase alphanumeric PIN via `OsRng`.
#[must_use]
pub fn generate_pairing_pin() -> String {
    let mut rng = OsRng;
    let mut pin = String::with_capacity(8);
    for _ in 0..8 {
        let idx = rng.gen_range(0..PIN_ALPHABET.len());
        let ch = PIN_ALPHABET.get(idx).copied().unwrap_or(b'A') as char;
        pin.push(ch);
    }
    pin
}

/// Generates a 256-bit CSPRNG Bearer token encoded as URL-safe base64 (no padding).
#[must_use]
pub fn generate_auth_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Computes the lowercase hex SHA-256 digest of a raw Bearer token.
#[must_use]
pub fn hash_token(raw_token: &str) -> String {
    let digest = Sha256::digest(raw_token.as_bytes());
    let mut hex = String::with_capacity(64);
    for byte in digest {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Constant-time string equality check using `subtle::ConstantTimeEq`.
#[must_use]
pub fn constant_time_eq_str(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

/// Coordinates one-time LAN pairing PINs and Bearer token authentication.
pub struct PairingService {
    devices: Arc<dyn DeviceRepository>,
    active_pin: Mutex<Option<ActivePairingPin>>,
}

impl PairingService {
    /// Creates a new [`PairingService`] backed by `devices`.
    #[must_use]
    pub fn new(devices: Arc<dyn DeviceRepository>) -> Self {
        Self {
            devices,
            active_pin: Mutex::new(None),
        }
    }

    /// Starts a new 120-second single-use pairing session, replacing any prior unused PIN.
    pub fn start_pairing_session(
        &self,
        now: DateTime<Utc>,
        server_url: String,
        server_name: String,
    ) -> CoreResult<PairingSessionInfo> {
        let pin = generate_pairing_pin();
        let expires_at = now + Duration::seconds(PAIRING_PIN_TTL_SECONDS);

        let mut guard = self
            .active_pin
            .lock()
            .map_err(|_| CoreError::Storage("pairing PIN mutex poisoned".into()))?;
        *guard = Some(ActivePairingPin {
            pin: pin.clone(),
            expires_at,
        });

        Ok(PairingSessionInfo {
            pin,
            expires_at,
            server_url,
            server_name,
        })
    }

    /// Verifies a one-time pairing PIN, consumes it, and issues a 256-bit Bearer token.
    pub async fn complete_pairing(
        &self,
        now: DateTime<Utc>,
        pin: &str,
        device_name: String,
        os_type: OsType,
    ) -> CoreResult<PairedDeviceCredentials> {
        let trimmed_name = device_name.trim().to_string();
        if trimmed_name.is_empty() || trimmed_name.chars().count() > MAX_DEVICE_NAME_LEN {
            return Err(CoreError::InvalidInput(format!(
                "device_name must be between 1 and {MAX_DEVICE_NAME_LEN} characters"
            )));
        }

        let trimmed_pin = pin.trim();
        {
            let mut guard = self
                .active_pin
                .lock()
                .map_err(|_| CoreError::Storage("pairing PIN mutex poisoned".into()))?;

            let Some(active) = guard.as_ref() else {
                return Err(CoreError::Unauthorized(
                    "no active pairing session".to_string(),
                ));
            };

            if now > active.expires_at || !constant_time_eq_str(trimmed_pin, &active.pin) {
                return Err(CoreError::Unauthorized(
                    "invalid or expired pairing PIN".to_string(),
                ));
            }

            // Consume single-use PIN immediately on match.
            *guard = None;
        }

        let auth_token = generate_auth_token();
        let auth_token_hash = hash_token(&auth_token);

        let device = Device {
            device_id: Uuid::new_v4(),
            device_name: trimmed_name,
            os_type,
            ble_address: None,
            auth_token_hash,
            is_active: true,
            paired_at: now,
            last_seen_at: now,
        };

        self.devices.upsert_device(&device).await?;

        Ok(PairedDeviceCredentials { device, auth_token })
    }

    /// Authenticates an incoming Bearer token, updates `last_seen_at`, and returns the active [`Device`].
    pub async fn authenticate_token(
        &self,
        now: DateTime<Utc>,
        raw_token: &str,
    ) -> CoreResult<Device> {
        let trimmed = raw_token.trim();
        if trimmed.is_empty() {
            return Err(CoreError::Unauthorized("missing bearer token".to_string()));
        }

        let token_hash = hash_token(trimmed);
        let Some(mut device) = self.devices.find_by_token_hash(&token_hash).await? else {
            return Err(CoreError::Unauthorized(
                "invalid or revoked bearer token".to_string(),
            ));
        };

        if !device.is_active || !constant_time_eq_str(&device.auth_token_hash, &token_hash) {
            return Err(CoreError::Unauthorized(
                "invalid or revoked bearer token".to_string(),
            ));
        }

        self.devices.update_last_seen(device.device_id, now).await?;
        device.last_seen_at = now;
        Ok(device)
    }

    /// Immediately revokes a paired device so its Bearer token is rejected.
    pub async fn revoke_device(&self, device_id: Uuid) -> CoreResult<()> {
        self.devices.deactivate(device_id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repository::{SqliteDatabase, SqliteDeviceRepository};

    #[test]
    fn crypto_helpers_generate_expected_formats() {
        let pin = generate_pairing_pin();
        assert_eq!(pin.len(), 8);
        assert!(pin.bytes().all(|b| PIN_ALPHABET.contains(&b)));
        assert!(
            !pin.contains('0') && !pin.contains('O') && !pin.contains('1') && !pin.contains('I')
        );

        let tok = generate_auth_token();
        // 32 bytes base64url without padding = 43 characters.
        assert_eq!(tok.len(), 43);

        let digest = hash_token(&tok);
        assert_eq!(digest.len(), 64);
        assert!(digest.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(digest, tok);

        assert!(constant_time_eq_str("abc123", "abc123"));
        assert!(!constant_time_eq_str("abc123", "abc124"));
        assert!(!constant_time_eq_str("short", "longer"));
    }

    #[tokio::test]
    async fn pairing_lifecycle_ttl_single_use_and_revocation() {
        let db = SqliteDatabase::open_in_memory().unwrap();
        let dev_repo = Arc::new(SqliteDeviceRepository::new(db));
        let svc = PairingService::new(dev_repo.clone());

        let t0 = Utc::now();
        let session = svc
            .start_pairing_session(t0, "http://192.168.1.10:47832".into(), "Workstation".into())
            .unwrap();

        // Empty or overlong device_name rejected.
        assert!(matches!(
            svc.complete_pairing(t0, &session.pin, "   ".into(), OsType::Ios)
                .await,
            Err(CoreError::InvalidInput(_))
        ));
        assert!(matches!(
            svc.complete_pairing(t0, &session.pin, "x".repeat(65), OsType::Ios)
                .await,
            Err(CoreError::InvalidInput(_))
        ));

        // Wrong PIN rejected.
        assert!(matches!(
            svc.complete_pairing(t0, "WRONGPIN", "iPhone".into(), OsType::Ios)
                .await,
            Err(CoreError::Unauthorized(_))
        ));

        // Expired PIN (> 120s) rejected.
        assert!(matches!(
            svc.complete_pairing(
                t0 + Duration::seconds(121),
                &session.pin,
                "iPhone".into(),
                OsType::Ios
            )
            .await,
            Err(CoreError::Unauthorized(_))
        ));

        // Valid PIN within 120s succeeds and stores only SHA-256 hash.
        let creds = svc
            .complete_pairing(
                t0 + Duration::seconds(30),
                &session.pin,
                "iPhone 15 Pro".into(),
                OsType::Ios,
            )
            .await
            .unwrap();
        assert_eq!(creds.device.auth_token_hash, hash_token(&creds.auth_token));
        assert_ne!(creds.device.auth_token_hash, creds.auth_token);

        // Reusing the same PIN fails immediately (single-use).
        assert!(matches!(
            svc.complete_pairing(
                t0 + Duration::seconds(31),
                &session.pin,
                "iPhone 2".into(),
                OsType::Ios
            )
            .await,
            Err(CoreError::Unauthorized(_))
        ));

        // Authenticating with raw token succeeds.
        let authed = svc
            .authenticate_token(t0 + Duration::seconds(40), &creds.auth_token)
            .await
            .unwrap();
        assert_eq!(authed.device_id, creds.device.device_id);

        // Revoking device invalidates token immediately.
        svc.revoke_device(creds.device.device_id).await.unwrap();
        assert!(matches!(
            svc.authenticate_token(t0 + Duration::seconds(45), &creds.auth_token)
                .await,
            Err(CoreError::Unauthorized(_))
        ));
    }
}
