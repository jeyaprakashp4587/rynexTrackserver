use redis::AsyncCommands;

use crate::errors::AppError;
use crate::models::{LocationUpdate, ServerEvent, VehicleLocationUpdate};
use crate::state::AppState;

pub async fn publish_location(state: &AppState, update: &LocationUpdate) -> Result<i64, AppError> {
    let started = std::time::Instant::now();

    let trip_id = update
        .trip_id
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| AppError::BadRequest("tripId is required to broadcast location".into()))?;

    let channel = state.settings.redis.trip_channel(trip_id);
    let payload = ServerEvent::TripLocation(update).to_json();

    let mut conn = state.publisher.clone();
    let receivers: i64 = conn.publish(channel, payload).await?;
    state.metrics.broadcast_observe(started.elapsed());

    let elapsed = started.elapsed();
    let latency = elapsed.as_secs_f64() * 1000.0; // Convert to milliseconds
    let status = "success";

    // Record the latency and status to your monitoring system here
    // For example, using a metrics crate or sending a custom event to your monitoring service

    log::info!("Published location update: trip_id={}, receivers={}, latency={:.2}ms, status={}", trip_id, receivers, latency, status);

    Ok(receivers)
}

pub async fn store_vehicle_location(
    state: &AppState,
    vehicle_id: &str,
    driver_id: &str,
    lat: f64,
    lon: f64,
    time: &str,
) -> Result<i64, AppError> {
    log::info!(
        "storing vehicle location from driver {} for vehicle {}: lat={}, lon={}, time={}",
        driver_id,
        vehicle_id,
        lat,
        lon,
        time
    );

    let update = VehicleLocationUpdate {
        vehicle_id: vehicle_id.to_string(),
        driver_id: driver_id.to_string(),
        lat,
        lon,
        time: time.to_string(),
    };
    update.validate()?;

    let key = state.settings.redis.vehicle_key(vehicle_id);
    let mut conn = state.redis_client.get_multiplexed_async_connection().await?;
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
        .query_async(&mut conn)
        .await?;

    log::info!(
        "stored vehicle location in redis: key={}, vehicleId={}, driverId={}, lat={}, lon={}",
        key,
        update.vehicle_id,
        update.driver_id,
        update.lat,
        update.lon,
    );

    Ok(1)
}
