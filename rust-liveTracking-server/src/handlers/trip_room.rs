use axum::{extract::State, http::StatusCode, Json};
use serde_json::{json, Value};

use crate::{
    errors::AppError,
    models::{ServerEvent, TripRoomRequest},
    state::AppState,
};

pub async fn join_trip_room(
    State(state): State<AppState>,
    Json(payload): Json<TripRoomRequest>,
) -> Result<(StatusCode, Json<Value>), AppError> {
    let TripRoomRequest { user_id, trip_id } = payload;

    if user_id.trim().is_empty() || trip_id.trim().is_empty() {
        return Err(AppError::BadRequest("userId and tripId are required".into()));
    }

    if !state.rooms.join_trip(&trip_id, &user_id) {
        return Err(AppError::NotFound("user is not connected".into()));
    }

    state.rooms.send_to_user(
        &user_id,
        &ServerEvent::TripJoined { trip_id: &trip_id }.to_json(),
    );

    Ok((
        StatusCode::OK,
        Json(json!({ "success": true, "userId": user_id, "tripId": trip_id })),
    ))
}
