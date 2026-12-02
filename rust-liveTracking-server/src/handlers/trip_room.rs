use axum::{
    extract::State,
    http::{header::AUTHORIZATION, HeaderMap, StatusCode},
    Json,
};
use serde_json::{json, Value};

use crate::{
    auth::{validate_driver_role, verify_jwt, AuthError},
    errors::AppError,
    models::{ServerEvent, TripRoomRequest},
    socket::session::validate_driver_trip_assignment,
    state::AppState,
};

pub async fn join_trip_room(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<TripRoomRequest>,
) -> Result<(StatusCode, Json<Value>), AppError> {
    let token = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .ok_or(AuthError::MissingToken)?;
    let claims = verify_jwt(
        token,
        &state.settings.auth.jwt_secret,
        state.settings.auth.jwt_issuer.as_deref(),
        state.settings.auth.jwt_audience.as_deref(),
    )?;
    validate_driver_role(&claims)?;

    let TripRoomRequest { user_id, trip_id } = payload;
    if user_id.trim().is_empty() || trip_id.trim().is_empty() {
        return Err(AppError::BadRequest("userId and tripId are required".into()));
    }

    // The body cannot choose another user's identity or subscribe to an
    // unrelated trip. Both identity and assignment are verified server-side.
    if user_id != claims.user_id {
        return Err(AuthError::Unauthorized("userId must match the authenticated user".into()).into());
    }
    if !validate_driver_trip_assignment(&state, &claims.user_id, &trip_id).await {
        return Err(AuthError::Unauthorized("driver is not assigned to this trip".into()).into());
    }

    if !state.rooms.join_trip(&trip_id, &claims.user_id) {
        return Err(AppError::NotFound("user is not connected".into()));
    }

    state.rooms.send_to_user(
        &claims.user_id,
        &ServerEvent::TripJoined { trip_id: &trip_id }.to_json(),
    );

    Ok((
        StatusCode::OK,
        Json(json!({ "success": true, "userId": claims.user_id, "tripId": trip_id })),
    ))
}
