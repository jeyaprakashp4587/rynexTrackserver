use axum::{
    body::Body,
    extract::State,
    http::{header, Response, StatusCode},
};
use prometheus::{Encoder, TextEncoder};

use crate::state::AppState;

pub async fn metrics(State(state): State<AppState>) -> Response<Body> {
    state.metrics.update_room_count(state.rooms.trip_room_count());

    let encoder = TextEncoder::new();
    let metric_families = state.metrics.gather();
    let mut body = Vec::new();

    match encoder.encode(&metric_families, &mut body) {
        Ok(()) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, encoder.format_type())
            .body(Body::from(body))
            .expect("valid metrics response"),
        Err(error) => Response::builder()
            .status(StatusCode::INTERNAL_SERVER_ERROR)
            .body(Body::from(error.to_string()))
            .expect("valid metrics error response"),
    }
}
