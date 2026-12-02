use std::{sync::atomic::Ordering, time::Duration};

use axum::extract::ws::{CloseFrame, Message, WebSocket};
use futures::{SinkExt, StreamExt};
use tokio::{
    sync::mpsc::{Receiver, Sender},
    sync::OwnedSemaphorePermit,
    time::{Instant, MissedTickBehavior},
};
use uuid::Uuid;

use crate::{
    auth::{validate_driver_role, verify_jwt, AuthError, AuthErrorCode, RateLimiter},
    models::{ClientMessage, ServerEvent, TypedClientMessage},
    state::AppState,
};

pub enum SessionAuth {
    Unauthenticated { deadline: Instant },
    Authenticated {
        user_id: String,
        role: String,
        exp_instant: Instant,
    },
}

pub async fn run(
    state: AppState,
    mut auth: SessionAuth,
    session_id: Uuid,
    socket: WebSocket,
    mut rx: Receiver<String>,
    tx: Sender<String>,
    // Keeping this permit in scope caps total live sockets. It is released on every exit path.
    _connection_permit: OwnedSemaphorePermit,
) {
    let (mut sink, mut stream) = socket.split();
    let config = state.settings.socket.clone();
    let auth_config = state.settings.auth.clone();
    let mut limiter = RateLimiter::new(
        auth_config.rate_limit_per_sec,
        auth_config.rate_limit_burst,
    );
    let mut last_heartbeat = Instant::now();
    let mut ticker = tokio::time::interval(config.heartbeat_interval);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);

    loop {
        let auth_deadline = match &auth {
            SessionAuth::Unauthenticated { deadline } => *deadline,
            SessionAuth::Authenticated { exp_instant, .. } => *exp_instant,
        };

        tokio::select! {
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(Message::Ping(bytes))) => {
                        last_heartbeat = Instant::now();
                        state.metrics.websocket_ping();
                        if sink.send(Message::Pong(bytes)).await.is_err() { break; }
                    }
                    Some(Ok(Message::Pong(_))) => last_heartbeat = Instant::now(),
                    Some(Ok(Message::Text(text))) => {
                        state.metrics.websocket_message();
                        last_heartbeat = Instant::now();

                        if !limiter.check_and_consume() {
                            let payload = ServerEvent::ErrorWithCode {
                                code: AuthErrorCode::RateLimitExceeded.as_str(),
                                message: "Message rate limit exceeded. Please slow down.",
                            }.to_json();
                            if sink.send(Message::Text(payload.into())).await.is_err() { break; }
                            continue;
                        }

                        match handle_client_message(&state, &mut auth, session_id, &tx, text.as_str()).await {
                            Ok(Some(payload)) => {
                                if sink.send(Message::Text(payload.into())).await.is_err() { break; }
                            }
                            Ok(None) => {}
                            Err(error) => {
                                let code = error.code();
                                let payload = ServerEvent::ErrorWithCode {
                                    code: code.as_str(),
                                    message: &error.to_string(),
                                }.to_json();
                                let _ = sink.send(Message::Text(payload.into())).await;
                                let close_code = if code == AuthErrorCode::Unauthorized { 4403 } else { 4401 };
                                let _ = sink.send(Message::Close(Some(CloseFrame {
                                    code: close_code,
                                    reason: code.as_str().into(),
                                }))).await;
                                break;
                            }
                        }
                    }
                    Some(Ok(Message::Close(frame))) => {
                        let _ = sink.send(Message::Close(frame)).await;
                        break;
                    }
                    Some(Ok(_)) => {}
                    Some(Err(error)) => {
                        tracing::debug!(%session_id, %error, "websocket receive error");
                        break;
                    }
                    None => break,
                }
            }
            outgoing = rx.recv() => {
                match outgoing {
                    Some(payload) => {
                        if sink.send(Message::Text(payload.into())).await.is_err() { break; }
                    }
                    None => break,
                }
            }
            _ = tokio::time::sleep_until(auth_deadline) => {
                let (code, message, close_reason) = match &auth {
                    SessionAuth::Unauthenticated { .. } => (
                        AuthErrorCode::AuthenticationRequired,
                        "Authentication timeout: no token provided.",
                        "AUTHENTICATION_REQUIRED",
                    ),
                    SessionAuth::Authenticated { .. } => (
                        AuthErrorCode::TokenExpired,
                        "JWT access token has expired. Authentication required.",
                        "AUTH_TOKEN_EXPIRED",
                    ),
                };
                let payload = ServerEvent::ErrorWithCode { code: code.as_str(), message }.to_json();
                let _ = sink.send(Message::Text(payload.into())).await;
                let _ = sink.send(Message::Close(Some(CloseFrame {
                    code: 4401,
                    reason: close_reason.into(),
                }))).await;
                break;
            }
            _ = ticker.tick() => {
                if last_heartbeat.elapsed() > config.client_timeout {
                    tracing::warn!(%session_id, "websocket heartbeat timeout");
                    break;
                }
                if sink.send(Message::Ping(Vec::new().into())).await.is_err() { break; }
            }
        }
    }

    state.metrics.websocket_disconnected();
    if let SessionAuth::Authenticated { user_id, .. } = &auth {
        state.rooms.leave_user(user_id, session_id);
        tracing::info!(%user_id, %session_id, "websocket session removed from rooms");
    }
}

async fn handle_client_message(
    state: &AppState,
    auth: &mut SessionAuth,
    session_id: Uuid,
    tx: &Sender<String>,
    text: &str,
) -> Result<Option<String>, AuthError> {
    let msg = match serde_json::from_str::<ClientMessage>(text) {
        Ok(message) => message,
        Err(error) => {
            tracing::warn!(%session_id, %error, "invalid websocket message");
            return Ok(Some(ServerEvent::Error {
                message: "Invalid JSON or message format",
            }.to_json()));
        }
    };

    match auth {
        SessionAuth::Unauthenticated { .. } => {
            let token = match &msg {
                ClientMessage::AuthEnvelope { auth } => Some(&auth.token),
                ClientMessage::Typed(TypedClientMessage::Auth { token }) => Some(token),
                _ => None,
            }.ok_or(AuthError::AuthenticationRequired)?;

            let claims = verify_jwt(
                token,
                &state.settings.auth.jwt_secret,
                state.settings.auth.jwt_issuer.as_deref(),
                state.settings.auth.jwt_audience.as_deref(),
            )?;
            validate_driver_role(&claims)?;

            let user_id = claims.user_id.clone();
            let role = claims.role.clone();
            let exp_instant = Instant::now()
                + Duration::from_secs(claims.seconds_until_expiration());

            state.rooms.join_user(&user_id, session_id, tx.clone());
            *auth = SessionAuth::Authenticated { user_id: user_id.clone(), role, exp_instant };
            Ok(Some(ServerEvent::Connected { user_id: &user_id }.to_json()))
        }
        SessionAuth::Authenticated { user_id, role, exp_instant } => {
            match msg {
                ClientMessage::AuthEnvelope { auth } => {
                    let claims = verify_jwt(
                        &auth.token,
                        &state.settings.auth.jwt_secret,
                        state.settings.auth.jwt_issuer.as_deref(),
                        state.settings.auth.jwt_audience.as_deref(),
                    )?;
                    validate_driver_role(&claims)?;
                    if claims.user_id != *user_id {
                        return Err(AuthError::Unauthorized("Token subject cannot change during a socket session".into()));
                    }
                    *exp_instant = Instant::now() + Duration::from_secs(claims.seconds_until_expiration());
                    Ok(Some(ServerEvent::Connected { user_id }.to_json()))
                }
                ClientMessage::Typed(TypedClientMessage::Auth { token }) => {
                    let claims = verify_jwt(
                        &token,
                        &state.settings.auth.jwt_secret,
                        state.settings.auth.jwt_issuer.as_deref(),
                        state.settings.auth.jwt_audience.as_deref(),
                    )?;
                    validate_driver_role(&claims)?;
                    if claims.user_id != *user_id {
                        return Err(AuthError::Unauthorized("Token subject cannot change during a socket session".into()));
                    }
                    *exp_instant = Instant::now() + Duration::from_secs(claims.seconds_until_expiration());
                    Ok(Some(ServerEvent::Connected { user_id }.to_json()))
                }
                ClientMessage::Typed(TypedClientMessage::JoinTrip { trip_id }) => {
                    // Authorize once when joining. Subsequent GPS packets use the local
                    // membership check below, avoiding two Redis reads per location update.
                    if !ensure_driver_trip_assignment(state, user_id, &trip_id).await {
                        return Err(AuthError::Unauthorized(
                            "Driver is not assigned to the specified trip, or assignment could not be verified".into(),
                        ));
                    }

                    if state.rooms.join_trip(&trip_id, user_id) {
                        state.metrics.trip_join();
                        Ok(Some(ServerEvent::TripJoined { trip_id: &trip_id }.to_json()))
                    } else {
                        Ok(None)
                    }
                }
                ClientMessage::Typed(TypedClientMessage::LeaveTrip { trip_id }) => {
                    state.rooms.leave_trip(&trip_id, user_id);
                    state.metrics.trip_leave();
                    Ok(Some(ServerEvent::TripLeft { trip_id: &trip_id }.to_json()))
                }
                ClientMessage::Typed(TypedClientMessage::Ping) => Ok(Some(r#"{"event":"pong"}"#.into())),
                ClientMessage::Typed(TypedClientMessage::VehicleLocation {
                    vehicle_id, trip_id, location, lat, lon, time, ..
                }) => {
                    if !matches!(role.trim().to_ascii_uppercase().as_str(), "DRIVER" | "ADMIN") {
                        return Err(AuthError::Unauthorized("Only drivers are allowed to publish vehicle locations".into()));
                    }

                    let driver_id = user_id.clone();
                    let latitude = location.as_ref().map(|point| point.lat).or(lat)
                        .ok_or_else(|| AuthError::InvalidToken("Missing latitude".into()))?;
                    let longitude = location.as_ref().map(|point| point.lon).or(lon)
                        .ok_or_else(|| AuthError::InvalidToken("Missing longitude".into()))?;
                    if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
                        return Err(AuthError::InvalidToken("Invalid location coordinates".into()));
                    }

                    if let Some(ref trip_id) = trip_id {
                        if !state.rooms.is_user_in_trip(trip_id, user_id)
                            || !ensure_driver_trip_assignment(state, user_id, trip_id).await
                        {
                            return Err(AuthError::Unauthorized(
                                "Trip membership is missing or the driver assignment is no longer valid".into(),
                            ));
                        }
                    }

                    // Do not spawn unlimited tasks under GPS bursts. If all worker
                    // permits are occupied, reject this update so the client can retry
                    // on its next GPS tick; older coordinates are not queued in RAM.
                    let job_permit = state.location_slots.clone()
                        .try_acquire_owned()
                        .map_err(|_| AuthError::RateLimitExceeded)?;

                    let timestamp = time.unwrap_or_else(|| chrono::Utc::now().to_rfc3339());
                    let state = state.clone();
                    tokio::spawn(async move {
                        // The permit is intentionally held until Redis publish + HSET finish.
                        let _job_permit = job_permit;

                        if let Some(trip_id) = trip_id {
                            let update = crate::models::LocationUpdate {
                                trip_id: Some(trip_id.clone()),
                                vehicle_id: Some(vehicle_id.clone()),
                                driver_id: Some(driver_id.clone()),
                                location: Some(crate::models::location::LocationPoint { lat: latitude, lon: longitude }),
                                lat: Some(latitude),
                                lon: Some(longitude),
                                time: Some(timestamp.clone()),
                            };
                            if let Err(error) = crate::services::publisher::publish_location(&state, &update).await {
                                tracing::error!(%trip_id, %error, "failed to publish vehicle location");
                            }
                        }

                        if let Err(error) = crate::services::publisher::store_vehicle_location(
                            &state, &vehicle_id, &driver_id, latitude, longitude, &timestamp
                        ).await {
                            tracing::error!(%vehicle_id, %error, "failed to store vehicle location");
                        }
                    });
                    Ok(None)
                }
            }
        }
    }
}

/// Check a short-lived per-process authorization lease before querying Redis.
/// The 15-second lease sharply reduces Redis traffic while bounding how long a
/// removed assignment can remain usable on this instance. Redis failures fail closed.
pub(crate) async fn ensure_driver_trip_assignment(
    state: &AppState,
    driver_user_id: &str,
    trip_id: &str,
) -> bool {
    // Sweep expired entries periodically, not on every location packet. This keeps
    // the cache bounded by active/recent trips without putting an O(n) scan on the hot path.
    let sweep_tick = state.trip_auth_sweep_counter.fetch_add(1, Ordering::Relaxed);
    if sweep_tick % 1024 == 0 {
        let now = Instant::now();
        state.trip_authorization_cache.retain(|_, expires_at| *expires_at > now);
    }

    let key = (driver_user_id.to_owned(), trip_id.to_owned());
    if state.trip_authorization_cache
        .get(&key)
        .is_some_and(|expires_at| *expires_at > Instant::now())
    {
        return true;
    }

    if validate_driver_trip_assignment(state, driver_user_id, trip_id).await {
        state.trip_authorization_cache.insert(
            key,
            Instant::now() + Duration::from_secs(15),
        );
        true
    } else {
        state.trip_authorization_cache.remove(&key);
        false
    }
}

/// Redis errors fail closed. NOTE: the trip_data fallback currently recursively
/// looks for the exact driver ID string because the canonical JSON schema is not
/// documented in this repository. Replace this with explicit fields once the
/// Node backend's stored trip schema is confirmed.
async fn validate_driver_trip_assignment(
    state: &AppState,
    driver_user_id: &str,
    trip_id: &str,
) -> bool {
    let mut connection = match state.redis_client.get_multiplexed_async_connection().await {
        Ok(connection) => connection,
        Err(error) => {
            tracing::error!(%error, "cannot verify driver-trip assignment: Redis unavailable");
            return false;
        }
    };

    let driver_key = format!("driver:user:{driver_user_id}");
    let driver_json: Option<String> = match redis::cmd("GET")
        .arg(&driver_key)
        .query_async(&mut connection)
        .await
    {
        Ok(value) => value,
        Err(error) => {
            tracing::error!(%error, "cannot read driver assignment from Redis");
            return false;
        }
    };

    if let Some(raw) = driver_json {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) {
            let active_trip = value
                .get("activeTrip")
                .and_then(|active| active.get("activeTripId"))
                .and_then(serde_json::Value::as_str);
            if active_trip == Some(trip_id) {
                return true;
            }
        }
    }

    let trip_key = format!("trip_data:{trip_id}");
    let trip_json: Option<String> = match redis::cmd("GET")
        .arg(&trip_key)
        .query_async(&mut connection)
        .await
    {
        Ok(value) => value,
        Err(error) => {
            tracing::error!(%error, "cannot read trip assignment from Redis");
            return false;
        }
    };

    trip_json
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .is_some_and(|value| json_contains_exact_string(&value, driver_user_id))
}

fn json_contains_exact_string(value: &serde_json::Value, expected: &str) -> bool {
    match value {
        serde_json::Value::String(candidate) => candidate == expected,
        serde_json::Value::Array(items) => items
            .iter()
            .any(|item| json_contains_exact_string(item, expected)),
        serde_json::Value::Object(fields) => fields
            .values()
            .any(|item| json_contains_exact_string(item, expected)),
        _ => false,
    }
}
