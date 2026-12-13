//! Core application services.

pub mod filter_engine;
pub mod notification_pipeline;
pub mod otp_parser;
pub mod pairing;
pub mod retention;
pub mod transfer;

pub use filter_engine::{
    derive_friendly_app_name, evaluate_notification_filter, FilterDecision, GlobalFilterMode,
};
pub use notification_pipeline::{NotificationPipelineService, PipelineOutcome};
pub use otp_parser::extract_otp;
pub use pairing::{
    constant_time_eq_str, generate_auth_token, generate_pairing_pin, hash_token,
    PairedDeviceCredentials, PairingService, PairingSessionInfo, MAX_DEVICE_NAME_LEN,
    PAIRING_PIN_TTL_SECONDS,
};
pub use retention::{RetentionReport, RetentionService};
pub use transfer::{
    detect_image_mime, ensure_path_within_root, resolve_target_directory, resolve_unique_filepath,
    sanitize_filename, OutboundFileDescriptor, OutboundTransferService,
    DEFAULT_MAX_FILE_SIZE_BYTES, MIN_REQUIRED_FREE_DISK_BYTES,
};
