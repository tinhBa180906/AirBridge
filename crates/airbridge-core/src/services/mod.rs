//! Core application services.

pub mod pairing;
pub mod retention;

pub use pairing::{
    constant_time_eq_str, generate_auth_token, generate_pairing_pin, hash_token,
    PairedDeviceCredentials, PairingService, PairingSessionInfo, MAX_DEVICE_NAME_LEN,
    PAIRING_PIN_TTL_SECONDS,
};
pub use retention::{RetentionReport, RetentionService};
