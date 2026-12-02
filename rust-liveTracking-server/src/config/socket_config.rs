use std::{env, time::Duration};

/// Resource limits for one tracking-server process.
///
/// Defaults are deliberately conservative for a small 1-vCPU / 1-GB instance.
/// They are safety limits, not promises of benchmarked capacity.
#[derive(Clone, Debug)]
pub struct SocketConfig {
    pub heartbeat_interval: Duration,
    pub client_timeout: Duration,
    pub outbound_queue_capacity: usize,
    pub max_connections: usize,
    pub max_inflight_location_jobs: usize,
}

impl SocketConfig {
    pub fn from_env() -> Self {
        let secs = |key: &str, default: u64| {
            env::var(key)
                .ok()
                .and_then(|value| value.parse::<u64>().ok())
                .filter(|value| *value > 0)
                .unwrap_or(default)
        };

        let bounded_usize = |key: &str, default: usize, maximum: usize| {
            env::var(key)
                .ok()
                .and_then(|value| value.parse::<usize>().ok())
                .filter(|value| *value > 0)
                .map(|value| value.min(maximum))
                .unwrap_or(default)
        };

        Self {
            heartbeat_interval: Duration::from_secs(secs("WS_HEARTBEAT_SECS", 5)),
            client_timeout: Duration::from_secs(secs("WS_CLIENT_TIMEOUT_SECS", 20)),
            // A bounded queue prevents a slow mobile network from consuming unbounded RAM.
            outbound_queue_capacity: bounded_usize("WS_OUTBOUND_QUEUE_CAPACITY", 8, 64),
            // Hard cap protects file descriptors, task state and per-socket buffers.
            max_connections: bounded_usize("WS_MAX_CONNECTIONS", 512, 2048),
            // Bounds the number of concurrent Redis write/publish operations spawned by GPS events.
            max_inflight_location_jobs: bounded_usize("WS_MAX_INFLIGHT_LOCATION_JOBS", 64, 256),
        }
    }
}
