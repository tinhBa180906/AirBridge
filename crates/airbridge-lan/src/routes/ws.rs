//! `GET /api/v1/ws` authenticated WebSocket event stream for live portal updates.

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::header::AUTHORIZATION;
use axum::http::HeaderMap;
use axum::response::Response;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::error::ApiError;
use crate::server::LanAppState;

/// Events pushed from the desktop server to connected iOS Safari portals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WsServerEvent {
    NewPendingFiles { session_id: Uuid, file_count: usize },
    TransferCancelled { session_id: Uuid },
    Ping,
}

#[derive(Debug, Deserialize)]
pub struct WsAuthQuery {
    pub token: Option<String>,
}

/// Authenticated WebSocket upgrade handler (`Authorization: Bearer` or `?token=`).
pub async fn ws_handler(
    State(state): State<LanAppState>,
    headers: HeaderMap,
    Query(query): Query<WsAuthQuery>,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let raw_token = extract_ws_token(&headers, query.token.as_deref())
        .ok_or_else(|| ApiError::invalid_token("missing WebSocket bearer token"))?;

    state
        .pairing
        .authenticate_token(Utc::now(), raw_token)
        .await
        .map_err(|_| ApiError::invalid_token("invalid or revoked WebSocket token"))?;

    let rx = state.ws_tx.subscribe();
    Ok(ws.on_upgrade(move |socket| handle_socket(socket, rx)))
}

fn extract_ws_token<'a>(headers: &'a HeaderMap, query_token: Option<&'a str>) -> Option<&'a str> {
    if let Some(hdr) = headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(tok) = hdr
            .strip_prefix("Bearer ")
            .or_else(|| hdr.strip_prefix("bearer "))
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            return Some(tok);
        }
    }
    query_token.map(str::trim).filter(|t| !t.is_empty())
}

async fn handle_socket(mut socket: WebSocket, mut rx: broadcast::Receiver<WsServerEvent>) {
    loop {
        tokio::select! {
            recv = rx.recv() => {
                match recv {
                    Ok(event) => {
                        let Ok(json) = serde_json::to_string(&event) else {
                            continue;
                        };
                        if socket.send(Message::Text(json.into())).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            msg = socket.recv() => {
                match msg {
                    Some(Ok(Message::Ping(bytes))) => {
                        if socket.send(Message::Pong(bytes)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    Some(Ok(_)) => {}
                }
            }
        }
    }
}
