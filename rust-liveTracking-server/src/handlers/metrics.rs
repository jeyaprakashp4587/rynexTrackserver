use actix_web::{web, HttpResponse};
use prometheus::{Encoder, TextEncoder};

use crate::state::AppState;

pub async fn metrics(state: web::Data<AppState>) -> HttpResponse {
    state.metrics.update_room_count(state.rooms.trip_room_count());

    let encoder = TextEncoder::new();
    let metric_families = state.metrics.gather();
    let mut body = Vec::new();

    match encoder.encode(&metric_families, &mut body) {
        Ok(_) => HttpResponse::Ok()
            .insert_header(("Content-Type", encoder.format_type()))
            .body(body),
        Err(error) => HttpResponse::InternalServerError().body(error.to_string()),
    }
}
