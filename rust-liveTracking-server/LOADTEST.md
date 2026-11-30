# Rust Live Tracking Load Test

## Prerequisites

1. Start Redis and the Rust server:

```bash
cd /home/jp/rynex/rynexTrackserver/rust-liveTracking-server
export JWT_ACCESS_TOKEN_SECRET=change-me-in-production
cargo run --release
```

2. In another terminal, install the load-test client dependency:

```bash
cd /home/jp/rynex/rynexTrackserver/rust-liveTracking-server
npm install
```

If npm registry access is unavailable, install `ws` from an approved package mirror or vendor cache.

## Run

Smoke test:

```bash
npm run loadtest:smoke
```

Maximum/extended test:

```bash
npm run loadtest:max
```

Custom test:

```bash
node scripts/loadtest.js \
  --url ws://127.0.0.1:8080 \
  --jwt-secret change-me-in-production \
  --connections 5000 \
  --ramp-ms 30000 \
  --hold-ms 60000 \
  --messages-per-sec 100 \
  --trip load-trip
```

## Prometheus metrics

Scrape the server at:

```text
http://127.0.0.1:8080/metrics
```

Useful Prometheus queries:

```promql
rynex_websocket_connections_active
rate(rynex_websocket_connections_total[1m])
rate(rynex_websocket_messages_total[1m])
histogram_quantile(0.50, sum by (le) (rate(rynex_http_request_duration_seconds_bucket[1m])))
histogram_quantile(0.95, sum by (le) (rate(rynex_http_request_duration_seconds_bucket[1m])))
histogram_quantile(0.99, sum by (le) (rate(rynex_http_request_duration_seconds_bucket[1m])))
rynex_http_failures_total / rynex_http_requests_total
rynex_system_loadavg
```

The test reports:

- `/health` latency.
- Open, opened, failed, and closed WebSocket counts.
- Ping and trip-room counts.
- WebSocket fan-out cycle latency percentiles.
- HTTP location update throughput.

Run capacity in stages (100, 1,000, 5,000, 10,000 connections) and stop at the first sustained increase in failed connections or latency. Monitor server CPU, memory, Redis, file descriptors, TCP sockets, and `/proc` limits during the test:

```bash
watch -n 1 'ps -o pid,pcpu,pmem,rss,vsz,stat,cmd -C rust-live-tracking-server'
ulimit -n
ss -s
```
