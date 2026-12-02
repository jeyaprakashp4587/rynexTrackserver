use std::sync::Arc;
use std::time::Duration;

use prometheus::{
    Histogram, HistogramOpts, IntCounter, IntGauge, Opts, Registry,
};

#[derive(Clone)]
pub struct Metrics {
    registry: Arc<Registry>,
    pub websocket_connections_active: IntGauge,
    pub websocket_connections_total: IntCounter,
    pub websocket_connections_failed: IntCounter,
    pub websocket_messages_total: IntCounter,
    pub websocket_ping_total: IntCounter,
    pub trip_join_total: IntCounter,
    pub trip_leave_total: IntCounter,
    pub trip_rooms: IntGauge,
    pub http_requests_total: IntCounter,
    pub http_failures_total: IntCounter,
    pub http_latency: Histogram,
    pub websocket_broadcast_latency: Histogram,
    pub system_loadavg: prometheus::GaugeVec,
}

impl Metrics {
    pub fn new() -> Self {
        let registry = Arc::new(Registry::new());

        let websocket_connections_active = IntGauge::with_opts(
            Opts::new("rynex_websocket_connections_active", "Current open WebSocket connections")
        ).expect("active connections metric");
        let websocket_connections_total = IntCounter::with_opts(
            Opts::new("rynex_websocket_connections_total", "Total successful WebSocket connections")
        ).expect("total connections metric");
        let websocket_connections_failed = IntCounter::with_opts(
            Opts::new("rynex_websocket_connections_failed_total", "Total failed or rejected WebSocket connections")
        ).expect("failed connections metric");
        let websocket_messages_total = IntCounter::with_opts(
            Opts::new("rynex_websocket_messages_total", "Total received WebSocket text messages")
        ).expect("messages metric");
        let websocket_ping_total = IntCounter::with_opts(
            Opts::new("rynex_websocket_pings_total", "Total received WebSocket ping messages")
        ).expect("ping metric");
        let trip_join_total = IntCounter::with_opts(
            Opts::new("rynex_trip_join_total", "Total successful trip joins")
        ).expect("trip join metric");
        let trip_leave_total = IntCounter::with_opts(
            Opts::new("rynex_trip_leave_total", "Total trip leaves")
        ).expect("trip leave metric");
        let trip_rooms = IntGauge::with_opts(
            Opts::new("rynex_trip_rooms", "Current number of non-empty trip rooms")
        ).expect("trip room metric");
        let http_requests_total = IntCounter::with_opts(
            Opts::new("rynex_http_requests_total", "Total handled HTTP requests")
        ).expect("HTTP requests metric");
        let http_failures_total = IntCounter::with_opts(
            Opts::new("rynex_http_failures_total", "Total failed HTTP requests")
        ).expect("HTTP failures metric");

        let http_latency = Histogram::with_opts(HistogramOpts::new(
            "rynex_http_request_duration_seconds",
            "HTTP request latency in seconds",
        ).buckets(vec![0.001, 0.0025, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0]))
            .expect("HTTP histogram");
        let websocket_broadcast_latency = Histogram::with_opts(HistogramOpts::new(
            "rynex_websocket_broadcast_duration_seconds",
            "WebSocket broadcast latency in seconds",
        ).buckets(vec![0.001, 0.0025, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0]))
            .expect("broadcast histogram");

        let system_loadavg = prometheus::GaugeVec::new(
            Opts::new("rynex_system_loadavg", "Linux load average"),
            &["period"],
        ).expect("load average metric");

        registry.register(Box::new(websocket_connections_active.clone())).expect("register active connections");
        registry.register(Box::new(websocket_connections_total.clone())).expect("register connections total");
        registry.register(Box::new(websocket_connections_failed.clone())).expect("register connections failed");
        registry.register(Box::new(websocket_messages_total.clone())).expect("register messages");
        registry.register(Box::new(websocket_ping_total.clone())).expect("register pings");
        registry.register(Box::new(trip_join_total.clone())).expect("register trip joins");
        registry.register(Box::new(trip_leave_total.clone())).expect("register trip leaves");
        registry.register(Box::new(trip_rooms.clone())).expect("register trip rooms");
        registry.register(Box::new(http_requests_total.clone())).expect("register HTTP requests");
        registry.register(Box::new(http_failures_total.clone())).expect("register HTTP failures");
        registry.register(Box::new(http_latency.clone())).expect("register HTTP histogram");
        registry.register(Box::new(websocket_broadcast_latency.clone())).expect("register broadcast histogram");
        registry.register(Box::new(system_loadavg.clone())).expect("register load average");

        Self {
            registry,
            websocket_connections_active,
            websocket_connections_total,
            websocket_connections_failed,
            websocket_messages_total,
            websocket_ping_total,
            trip_join_total,
            trip_leave_total,
            trip_rooms,
            http_requests_total,
            http_failures_total,
            http_latency,
            websocket_broadcast_latency,
            system_loadavg,
        }
    }

    pub fn websocket_connected(&self) {
        self.websocket_connections_active.inc();
        self.websocket_connections_total.inc();
    }

    pub fn websocket_failed(&self) { self.websocket_connections_failed.inc(); }

    pub fn websocket_disconnected(&self) {
        self.websocket_connections_active.dec();
    }

    pub fn websocket_message(&self) { self.websocket_messages_total.inc(); }
    pub fn websocket_ping(&self) { self.websocket_ping_total.inc(); }
    pub fn trip_join(&self) { self.trip_join_total.inc(); }
    pub fn trip_leave(&self) { self.trip_leave_total.inc(); }

    pub fn http_observe(&self, duration: Duration, failed: bool) {
        self.http_requests_total.inc();
        if failed { self.http_failures_total.inc(); }
        self.http_latency.observe(duration.as_secs_f64());
    }

    pub fn broadcast_observe(&self, duration: Duration) {
        self.websocket_broadcast_latency.observe(duration.as_secs_f64());
    }

    pub fn update_room_count(&self, count: usize) {
        self.trip_rooms.set(count as i64);
    }

    pub fn update_load_average(&self) {
        if let Ok(load) = std::fs::read_to_string("/proc/loadavg") {
            let values: Vec<&str> = load.split_whitespace().take(3).collect();
            for (value, period) in values.iter().zip(["1m", "5m", "15m"]) {
                if let Ok(value) = value.parse::<f64>() {
                    self.system_loadavg.with_label_values(&[period]).set(value);
                }
            }
        }
    }

    pub fn gather(&self) -> Vec<prometheus::proto::MetricFamily> {
        self.update_load_average();
        self.registry.gather()
    }
}

impl Default for Metrics {
    fn default() -> Self { Self::new() }
}
