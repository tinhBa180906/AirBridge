//! Local private LAN HTTP + WebSocket transport adapter (`axum` + `mdns-sd`).

pub mod auth;
pub mod error;
pub mod mdns;
pub mod portal;
pub mod routes;
pub mod server;

pub use auth::{AuthenticatedDevice, PairRateLimiter, MAX_PAIR_FAILURES_PER_MINUTE};
pub use error::ApiError;
pub use mdns::{
    select_best_ipv4_from_interfaces, select_primary_lan_ipv4, MdnsAdvertiser, MDNS_HOST_NAME,
    MDNS_SERVICE_TYPE,
};
pub use routes::ws::WsServerEvent;
pub use server::{build_router, LanAppState, LanServer, LanServerHandle, DEFAULT_LAN_PORT};
