use axum::{extract::State, http::{header::AUTHORIZATION, HeaderMap}, Json};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    auth::{verify_jwt, AuthError},
    errors::AppError,
    models::ServerEvent,
    state::AppState,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TripPayload {
    trip_id: String,
}

pub async fn join_trip(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<TripPayload>,
) -> Result<Json<Value>, AppError> {
    let claims = authenticated_claims(&state, &headers)?;
    let trip_id = payload.trip_id.trim();

    if trip_id.is_empty() {
        return Err(AppError::BadRequest("tripId is required".into()));
    }

    if !state.rooms.join_trip(trip_id, &claims.user_id) {
        return Err(AppError::BadRequest("open /connect WebSocket before joining trip".into()));
    }

    state.rooms.send_to_user(
        &claims.user_id,
        &ServerEvent::TripJoined { trip_id }.to_json(),
    );

    Ok(Json(json!({"success": true, "tripId": trip_id})))
}

pub async fn leave_trip(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<TripPayload>,
) -> Result<Json<Value>, AppError> {
    let claims = authenticated_claims(&state, &headers)?;
    let trip_id = payload.trip_id.trim();

    if trip_id.is_empty() {
        return Err(AppError::BadRequest("tripId is required".into()));
    }

    state.rooms.leave_trip(trip_id, &claims.user_id);
    state.rooms.send_to_user(
        &claims.user_id,
        &ServerEvent::TripLeft { trip_id }.to_json(),
    );

    Ok(Json(json!({"success": true, "tripId": trip_id})))
}

fn authenticated_claims(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<crate::auth::Claims, AuthError> {
    let token = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .ok_or(AuthError::MissingToken)?;

    verify_jwt(
        token,
        &state.settings.auth.jwt_secret,
        state.settings.auth.jwt_issuer.as_deref(),
        state.settings.auth.jwt_audience.as_deref(),
    )
}
