use crate::errors::AppError;
use crate::models::{LocationUpdate, ServerEvent, VehicleLocationUpdate};
use crate::state::AppState;

/// Publish one validated trip update to Redis Pub/Sub. The shared
/// ConnectionManager is cloned cheaply; we do not create a new TCP connection
/// for every GPS packet.
pub async fn publish_location(state: &AppState, update: &LocationUpdate) -> Result<i64, AppError> {
    let started = std::time::Instant::now();

    let trip_id = update
        .trip_id
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| AppError::BadRequest("tripId is required to broadcast location".into()))?;

    let channel = state.settings.redis.trip_channel(trip_id);
    let payload = ServerEvent::TripLocation(update).to_json();

    let mut connection = state.publisher.clone();
    let receivers: i64 = redis::cmd("PUBLISH")
        .arg(channel)
        .arg(payload)
        .query_async(&mut connection)
        .await?;

    state.metrics.broadcast_observe(started.elapsed());
    Ok(receivers)
}

/// Store only the latest known location for a vehicle. This is an HSET (not a
/// historical write); durable route history belongs in a separate persistence
/// pipeline so GPS traffic does not turn Redis into an unbounded event log.
pub async fn store_vehicle_location(
    state: &AppState,
    vehicle_id: &str,
    driver_id: &str,
    lat: f64,
    lon: f64,
    time: &str,
) -> Result<i64, AppError> {
    let update = VehicleLocationUpdate {
        vehicle_id: vehicle_id.to_string(),
        driver_id: driver_id.to_string(),
        lat,
        lon,
        time: time.to_string(),
    };
    update.validate()?;

    let key = state.settings.redis.vehicle_key(vehicle_id);
    let mut connection = state.publisher.clone();

    let _: () = redis::cmd("HSET")
        .arg(&key)
        .arg("vehicleId")
        .arg(&update.vehicle_id)
        .arg("driverId")
        .arg(&update.driver_id)
        .arg("lat")
        .arg(update.lat)
        .arg("lon")
        .arg(update.lon)
        .arg("updatedAt")
        .arg(&update.time)
        .query_async(&mut connection)
        .await?;

    Ok(1)
}
