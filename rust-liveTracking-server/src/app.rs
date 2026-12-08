use axum::{extract::DefaultBodyLimit, routing::{get, post}, Router};
use tower_http::trace::TraceLayer;

use crate::{handlers, state::AppState};

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(handlers::health::health))
        .route("/metrics", get(handlers::metrics::metrics))
        .route("/connect", get(handlers::connect::connect))
        .route("/join-trip", post(handlers::trip::join_trip))
        .route("/leave-trip", post(handlers::trip::leave_trip))
        .route(
            "/update-vehicle-location",
            post(handlers::location::update_vehicle_location),
        )
        // Location JSON payloads are tiny; reject oversized bodies before parsing.
        .layer(DefaultBodyLimit::max(16 * 1024))
        // Log only the URL path, never the query string: older mobile clients may
        // still send a JWT as a query parameter, and access logs must not leak it.
        .layer(TraceLayer::new_for_http().make_span_with(|request: &axum::http::Request<_>| {
            tracing::info_span!(
                "http_request",
                method = %request.method(),
                path = %request.uri().path()
            )
        }))
        .with_state(state)
}
