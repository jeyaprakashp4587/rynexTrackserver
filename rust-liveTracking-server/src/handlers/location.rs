use std::time::Instant;

use axum::{
    extract::State,
    http::{header::AUTHORIZATION, HeaderMap, StatusCode},
    Json,
};
use serde_json::{json, Value};

use crate::{
    auth::{verify_jwt, AuthError},
    errors::AppError,
    models::LocationUpdate,
    services::publisher,
    socket::session::ensure_driver_trip_assignment,
    state::AppState,
};

pub async fn update_vehicle_location(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(update): Json<LocationUpdate>,
) -> Result<(StatusCode, Json<Value>), AppError> {
    let started = Instant::now();

    // Apply the same bounded work budget to the legacy HTTP ingestion path.
    // This permit is released automatically after the Redis operations complete.
    let _job_permit = state.location_slots.clone()
        .try_acquire_owned()
        .map_err(|_| AuthError::RateLimitExceeded)?;

    // This legacy HTTP endpoint is now authenticated. Never trust driverId from
    // the request body as identity; the signed JWT is the source of truth.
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

    if let Some(body_driver_id) = update.resolved_driver_id() {
        if body_driver_id != claims.user_id {
            return Err(AuthError::Unauthorized("driverId must match the authenticated user".into()).into());
        }
    }

    if let Some(trip_id) = update.trip_id.as_deref() {
        if !ensure_driver_trip_assignment(&state, &claims.user_id, trip_id).await {
            return Err(AuthError::Unauthorized("driver is not assigned to this trip".into()).into());
        }
    }

    if let Err(error) = update.validate() {
        state.metrics.http_observe(started.elapsed(), true);
        return Err(error);
    }

    let trip_id = update.trip_id.clone();
    let vehicle_id = update.vehicle_id.clone();
    let driver_id = claims.user_id;
    let lat = update.resolved_lat().ok_or_else(|| AppError::BadRequest("lat is required".into()))?;
    let lon = update.resolved_lon().ok_or_else(|| AppError::BadRequest("lon is required".into()))?;
    let time = update.resolved_time().unwrap_or("0").to_string();

    tracing::info!(
        transport = "http",
        client = "mobile",
        event = "updateVehicleLocation",
        driver_id = %driver_id,
        vehicle_id = ?vehicle_id,
        trip_id = ?trip_id,
        lat,
        lon,
        time = %time,
        "incoming vehicle location"
    );

    let receivers = if update.has_trip() {
        publisher::publish_location(&state, &update).await?
    } else {
        0
    };

    if let Some(vehicle_id) = vehicle_id {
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
