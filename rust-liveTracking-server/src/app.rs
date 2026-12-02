use axum::{extract::DefaultBodyLimit, routing::{get, post}, Router};
use tower_http::trace::TraceLayer;

use crate::{handlers, state::AppState};

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(handlers::health::health))
        .route("/metrics", get(handlers::metrics::metrics))
        .route("/connect", get(handlers::connect::connect))
        .route("/tripRoom", post(handlers::trip_room::join_trip_room))
        .route(
            "/update-vehicle-location",
            post(handlers::location::update_vehicle_location),
        )
        // Location JSON payloads are tiny; reject oversized bodies before parsing.
        .layer(DefaultBodyLimit::max(16 * 1024))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
