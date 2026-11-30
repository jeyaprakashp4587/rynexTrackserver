use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

const BUCKETS_MS: [f64; 15] = [
    1.0, 2.5, 5.0, 10.0, 25.0, 50.0, 100.0, 250.0, 500.0,
    1000.0, 2500.0, 5000.0, 10000.0, 30000.0, 60000.0,
];

#[derive(Default)]
struct Histogram {
    buckets: Mutex<[u64; 15]>,
    count: AtomicU64,
    sum_ms: AtomicU64,
}

#[derive(Default)]
pub struct Metrics {
    websocket_connections_active: AtomicU64,
    websocket_connections_total: AtomicU64,
    websocket_connections_failed: AtomicU64,
    websocket_messages_total: AtomicU64,
    websocket_ping_total: AtomicU64,
    trip_join_total: AtomicU64,
    trip_leave_total: AtomicU64,
    http_requests_total: AtomicU64,
    http_failures_total: AtomicU64,
    http_latency: Histogram,
    websocket_broadcast_latency: Histogram,
}

impl Histogram {
    fn observe(&self, duration: Duration) {
        let ms = duration.as_secs_f64() * 1000.0;
        if let Ok(mut buckets) = self.buckets.lock() {
            for (bucket, upper_bound) in buckets.iter_mut().zip(BUCKETS_MS) {
                if ms <= upper_bound {
                    *bucket += 1;
                }
            }
        }
        self.count.fetch_add(1, Ordering::Relaxed);
        self.sum_ms.fetch_add(ms.ceil() as u64, Ordering::Relaxed);
    }

    fn render(&self, name: &str, help: &str, output: &mut String) {
        output.push_str(&format!("# HELP {name} {help}\n# TYPE {name} histogram\n"));
        let buckets = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        for (bucket, upper_bound) in buckets.iter().zip(BUCKETS_MS) {
            // Each bucket is already cumulative because observe() increments
            // every upper bound reached by the sample.
            output.push_str(&format!("{name}_bucket{{le=\"{}\"}} {}\n", upper_bound, bucket));
        }
        output.push_str(&format!("{name}_bucket{{le=\"+Inf\"}} {}\n", self.count.load(Ordering::Relaxed)));
        output.push_str(&format!("{name}_sum {}\n", self.sum_ms.load(Ordering::Relaxed) as f64 / 1000.0));
        output.push_str(&format!("{name}_count {}\n", self.count.load(Ordering::Relaxed)));
    }
}

impl Metrics {
    pub fn websocket_connected(&self) {
        self.websocket_connections_active.fetch_add(1, Ordering::Relaxed);
        self.websocket_connections_total.fetch_add(1, Ordering::Relaxed);
    }

    pub fn websocket_failed(&self) { self.websocket_connections_failed.fetch_add(1, Ordering::Relaxed); }

    pub fn websocket_disconnected(&self) {
        self.websocket_connections_active.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_sub(1)).ok();
    }

    pub fn websocket_message(&self) { self.websocket_messages_total.fetch_add(1, Ordering::Relaxed); }
    pub fn websocket_ping(&self) { self.websocket_ping_total.fetch_add(1, Ordering::Relaxed); }
    pub fn trip_join(&self) { self.trip_join_total.fetch_add(1, Ordering::Relaxed); }
    pub fn trip_leave(&self) { self.trip_leave_total.fetch_add(1, Ordering::Relaxed); }

    pub fn http_observe(&self, duration: Duration, failed: bool) {
        self.http_requests_total.fetch_add(1, Ordering::Relaxed);
        if failed { self.http_failures_total.fetch_add(1, Ordering::Relaxed); }
        self.http_latency.observe(duration);
    }

    pub fn broadcast_observe(&self, duration: Duration) {
        self.websocket_broadcast_latency.observe(duration);
    }

    pub fn render(&self, room_count: u64) -> String {
        let mut output = String::new();
        output.push_str("# HELP rynex_websocket_connections_active Current open WebSocket connections\n");
        output.push_str("# TYPE rynex_websocket_connections_active gauge\n");
        output.push_str(&format!("rynex_websocket_connections_active {}\n", self.websocket_connections_active.load(Ordering::Relaxed)));
        output.push_str("# HELP rynex_websocket_connections_total Total successful WebSocket connections\n# TYPE rynex_websocket_connections_total counter\n");
        output.push_str(&format!("rynex_websocket_connections_total {}\n", self.websocket_connections_total.load(Ordering::Relaxed)));
        output.push_str("# HELP rynex_websocket_connections_failed_total Total rejected or failed WebSocket connections\n# TYPE rynex_websocket_connections_failed_total counter\n");
        output.push_str(&format!("rynex_websocket_connections_failed_total {}\n", self.websocket_connections_failed.load(Ordering::Relaxed)));
        output.push_str("# HELP rynex_websocket_messages_total Total received WebSocket text messages\n# TYPE rynex_websocket_messages_total counter\n");
        output.push_str(&format!("rynex_websocket_messages_total {}\n", self.websocket_messages_total.load(Ordering::Relaxed)));
        output.push_str("# HELP rynex_websocket_pings_total Total received WebSocket ping messages\n# TYPE rynex_websocket_pings_total counter\n");
        output.push_str(&format!("rynex_websocket_pings_total {}\n", self.websocket_ping_total.load(Ordering::Relaxed)));
        output.push_str("# HELP rynex_trip_join_total Total successful trip joins\n# TYPE rynex_trip_join_total counter\n");
        output.push_str(&format!("rynex_trip_join_total {}\n", self.trip_join_total.load(Ordering::Relaxed)));
        output.push_str("# HELP rynex_trip_leave_total Total trip leaves\n# TYPE rynex_trip_leave_total counter\n");
        output.push_str(&format!("rynex_trip_leave_total {}\n", self.trip_leave_total.load(Ordering::Relaxed)));
        output.push_str("# HELP rynex_trip_rooms Current number of non-empty trip rooms\n# TYPE rynex_trip_rooms gauge\n");
        output.push_str(&format!("rynex_trip_rooms {}\n", room_count));
        output.push_str("# HELP rynex_http_requests_total Total handled HTTP requests\n# TYPE rynex_http_requests_total counter\n");
        output.push_str(&format!("rynex_http_requests_total {}\n", self.http_requests_total.load(Ordering::Relaxed)));
        output.push_str("# HELP rynex_http_failures_total Total failed HTTP requests\n# TYPE rynex_http_failures_total counter\n");
        output.push_str(&format!("rynex_http_failures_total {}\n", self.http_failures_total.load(Ordering::Relaxed)));

        self.http_latency.render("rynex_http_request_duration_seconds", "HTTP request latency in seconds", &mut output);
        self.websocket_broadcast_latency.render("rynex_websocket_broadcast_duration_seconds", "WebSocket broadcast latency in seconds", &mut output);

        if let Ok(load) = std::fs::read_to_string("/proc/loadavg") {
            let parts: Vec<&str> = load.split_whitespace().collect();
            if parts.len() >= 3 {
                output.push_str("# HELP rynex_system_loadavg Linux load average\n# TYPE rynex_system_loadavg gauge\n");
                for (idx, period) in ["1m", "5m", "15m"].iter().enumerate() {
                    if let Ok(value) = parts[idx].parse::<f64>() {
                        output.push_str(&format!("rynex_system_loadavg{{period=\"{}\"}} {}\n", period, value));
                    }
                }
            }
        }

        output
    }
}
