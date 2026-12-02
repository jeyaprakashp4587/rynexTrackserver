use std::time::Instant;

use axum::{extract::State, http::StatusCode, Json};
use serde_json::{json, Value};

use crate::{errors::AppError, models::LocationUpdate, services::publisher, state::AppState};

pub async fn update_vehicle_location(
    State(state): State<AppState>,
    Json(update): Json<LocationUpdate>,
) -> Result<(StatusCode, Json<Value>), AppError> {
    let started = Instant::now();

    if let Err(error) = update.validate() {
        state.metrics.http_observe(started.elapsed(), true);
        return Err(error);
    }

    let trip_id = update.trip_id.clone();
    let vehicle_id = update.vehicle_id.clone();
    let driver_id = update.driver_id.clone();
    let lat = update.resolved_lat().unwrap_or_default();
    let lon = update.resolved_lon().unwrap_or_default();
    let time = update.resolved_time().unwrap_or("0").to_string();

    let receivers = if update.has_trip() {
        publisher::publish_location(&state, &update).await?
    } else {
        0
    };

    if let (Some(vehicle_id), Some(driver_id)) = (vehicle_id, driver_id) {
        publisher::store_vehicle_location(&state, &vehicle_id, &driver_id, lat, lon, &time).await?;
    }

    let duration = started.elapsed();
    state.metrics.http_observe(duration, false);

    Ok((
        StatusCode::OK,
        Json(json!({
            "success": true,
            "tripId": trip_id,
            "receivers": receivers,
            "duration": duration.as_millis()
        })),
    ))
}
