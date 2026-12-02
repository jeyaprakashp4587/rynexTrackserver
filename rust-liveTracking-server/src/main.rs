mod app;
mod auth;
mod config;
mod errors;
mod handlers;
mod metrics;
mod models;
mod services;
mod socket;
mod state;

use std::{io, net::SocketAddr};

use crate::config::Settings;
use crate::state::AppState;

#[tokio::main]
async fn main() -> io::Result<()> {
    dotenvy::dotenv().ok();

    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .init();

    let settings = Settings::from_env();
    let bind_addr = SocketAddr::new(
        settings.host.parse().map_err(|error| {
            io::Error::new(io::ErrorKind::InvalidInput, format!("invalid HOST: {error}"))
        })?,
        settings.port,
    );

    let state = AppState::build(settings)
        .await
        .map_err(|error| io::Error::new(io::ErrorKind::Other, error.to_string()))?;

    services::subscriber::spawn(
        state.redis_client.clone(),
        state.rooms.clone(),
        state.settings.redis.clone(),
    );

    let app = app::router(state);
    let listener = tokio::net::TcpListener::bind(bind_addr).await?;
    tracing::info!(address = %bind_addr, "Rynex live tracking server listening");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("failed to install Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to install SIGTERM handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => tracing::info!("received Ctrl+C"),
        _ = terminate => tracing::info!("received SIGTERM"),
    }
}
