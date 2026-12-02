use std::sync::Arc;

use redis::{aio::ConnectionManager, Client, RedisResult};
use tokio::sync::Semaphore;\nuse dashmap::DashMap;\nuse tokio::time::Instant;

use crate::config::Settings;
use crate::metrics::Metrics;
use crate::socket::rooms::RoomManager;

#[derive(Clone)]
pub struct AppState {
    pub settings: Arc<Settings>,
    pub rooms: Arc<RoomManager>,
    pub redis_client: Client,
    pub publisher: ConnectionManager,
    pub metrics: Arc<Metrics>,
    /// One permit is held for the full lifetime of each accepted WebSocket.
    /// This prevents a small instance from accepting more sockets than it can support.
    pub connection_slots: Arc<Semaphore>,
    /// Location tasks must acquire a permit before spawning. This is a strict upper
    /// bound on concurrent Redis work, rather than an unbounded backlog of Tokio tasks.
    pub location_slots: Arc<Semaphore>,\n    /// Short-lived authorization cache: one Redis assignment lookup per driver/trip\n    /// per lease, rather than one or two lookups for every GPS packet.\n    pub trip_authorization_cache: Arc<DashMap<(String, String), Instant>>,
}

impl AppState {
    pub async fn build(settings: Settings) -> RedisResult<Self> {
        let redis_client = settings.redis.client()?;
        let publisher = settings.redis.manager(&redis_client).await?;

        let max_connections = settings.socket.max_connections;
        let max_location_jobs = settings.socket.max_inflight_location_jobs;

        Ok(Self {
            settings: Arc::new(settings),
            rooms: Arc::new(RoomManager::new()),
            redis_client,
            publisher,
            metrics: Arc::new(Metrics::new()),
            connection_slots: Arc::new(Semaphore::new(max_connections)),
            location_slots: Arc::new(Semaphore::new(max_location_jobs)),\n            trip_authorization_cache: Arc::new(DashMap::new()),
        })
    }
}
