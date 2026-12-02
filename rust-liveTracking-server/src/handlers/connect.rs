use std::time::Duration;

use axum::{
    extract::{ws::WebSocketUpgrade, Query, State},
    http::{header::AUTHORIZATION, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use tokio::sync::mpsc;
use tokio::time::Instant;
use uuid::Uuid;

use crate::{
    auth::{validate_driver_role, verify_jwt},
    models::ServerEvent,
    socket::session::{self, SessionAuth},
    state::AppState,
};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectQuery {
    pub token: Option<String>,
    pub auth_token: Option<String>,
    // Kept for compatibility; identity always comes from the verified JWT.
    pub user_id: Option<String>,
}

pub async fn connect(
    ws: WebSocketUpgrade,
    headers: HeaderMap,
    Query(query): Query<ConnectQuery>,
    State(state): State<AppState>,
) -> Result<Response, crate::auth::AuthError> {
    // Acquire a connection permit before upgrading. The permit is moved into the
    // session task and released automatically when that socket disconnects.
    let connection_permit = match state.connection_slots.clone().try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => {
            return Ok((
                StatusCode::SERVICE_UNAVAILABLE,
                axum::Json(serde_json::json!({
                    "success": false,
                    "error": "WebSocket capacity reached; retry shortly"
                })),
            )
                .into_response());
        }
    };

    let header_token = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);

    let token = query.token.or(query.auth_token).or(header_token);
    let session_id = Uuid::new_v4();

    // Bounded channel applies backpressure between Redis room fanout and each
    // socket writer. Capacity is configurable; the default is intentionally small.
    let (tx, rx) = mpsc::channel::<String>(state.settings.socket.outbound_queue_capacity);

    let initial_auth = if let Some(token) = token {
        let claims = verify_jwt(
            &token,
            &state.settings.auth.jwt_secret,
            state.settings.auth.jwt_issuer.as_deref(),
            state.settings.auth.jwt_audience.as_deref(),
        )?;
        validate_driver_role(&claims)?;

        let user_id = claims.user_id.clone();
        let role = claims.role.clone();
        let exp_instant = Instant::now()
            + Duration::from_secs(claims.seconds_until_expiration());

        state.rooms.join_user(&user_id, session_id, tx.clone());
        state.metrics.websocket_connected();
        state.rooms.send_to_user(
            &user_id,
            &ServerEvent::Connected { user_id: &user_id }.to_json(),
        );

        tracing::info!(%user_id, %role, %session_id, "authenticated websocket connected");
        SessionAuth::Authenticated { user_id, role, exp_instant }
    } else {
        state.metrics.websocket_connected();
        SessionAuth::Unauthenticated {
            deadline: Instant::now() + Duration::from_secs(5),
        }
    };

    // Tracking messages are small JSON packets. Explicit frame/message limits prevent
    // clients from forcing large allocations on this memory-constrained service.
    Ok(ws
        .max_message_size(16 * 1024)
        .max_frame_size(16 * 1024)
        .on_upgrade(move |socket| async move {
        session::run(
            state,
            initial_auth,
            session_id,
            socket,
            rx,
            tx,
            connection_permit,
        )
        .await;
    }))
}
