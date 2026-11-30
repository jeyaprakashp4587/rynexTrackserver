"use strict";

const crypto = require("crypto");
const WebSocket = require("ws");

function arg(name, fallback) {
  const index = process.argv.indexOf(name);
  return index >= 0 && process.argv[index + 1]
    ? process.argv[index + 1]
    : fallback;
}

const baseUrl = arg("--url", process.env.LOADTEST_URL || "ws://127.0.0.1:8080");
const wsUrl = baseUrl.replace(/\/$/, "") + "/connect";
const httpUrl = baseUrl
  .replace(/^ws:/, "http:")
  .replace(/^wss:/, "https:")
  .replace(/\/$/, "")
  .replace(/\/connect$/, "");
const targetConnections = Number(arg("--connections", 1000));
const rampMs = Number(arg("--ramp-ms", 10000));
const holdMs = Number(arg("--hold-ms", 30000));
const messagesPerSec = Number(arg("--messages-per-sec", 100));
const secret = arg(
  "--jwt-secret",
  process.env.JWT_ACCESS_TOKEN_SECRET ||
    process.env.JWT_SECRET ||
    "your_jwt_access_token_secret"
);
const tripId = arg("--trip", "load-trip");

let openSockets = 0;
let opened = 0;
let failed = 0;
let closed = 0;
let messagesSent = 0;
let pongReceived = 0;
let tripJoined = 0;
const latencies = [];
const sockets = new Set();

function jwtFor(userId) {
  const encode = (value) =>
    Buffer.from(JSON.stringify(value)).toString("base64url");
  const header = encode({ alg: "HS256", typ: "JWT" });
  const now = Math.floor(Date.now() / 1000);
  const payload = encode({ userId, role: "DRIVER", iat: now, exp: now + 3600 });
  const unsigned = `${header}.${payload}`;
  const signature = crypto
    .createHmac("sha256", secret)
    .update(unsigned)
    .digest("base64url");
  return `${unsigned}.${signature}`;
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function checkHealth() {
  const started = process.hrtime.bigint();
  try {
    const response = await fetch(`${httpUrl}/health`);
    const elapsed = Number(process.hrtime.bigint() - started) / 1e6;
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    console.log(`[health] status=ok responseMs=${elapsed.toFixed(2)}`);
  } catch (error) {
    console.error(`[health] failed: ${error.message}`);
    process.exitCode = 1;
  }
}

function connectOne(index) {
  return new Promise((resolve) => {
    const url = `${wsUrl}?token=${encodeURIComponent(
      jwtFor(`load-user-${index}`)
    )}`;
    const ws = new WebSocket(url, {
      perMessageDeflate: false,
      handshakeTimeout: 10000,
    });
    const timer = setTimeout(() => {
      failed++;
      ws.terminate();
      resolve();
    }, 10000);

    ws.on("open", () => {
      clearTimeout(timer);
      openSockets++;
      opened++;
      sockets.add(ws);
      ws.send(
        JSON.stringify({ type: "joinTrip", tripId: `${tripId}-${index % 100}` })
      );
      resolve();
    });
    ws.on("message", (data) => {
      try {
        const event = JSON.parse(data.toString());
        if (event.event === "tripJoined") tripJoined++;
        if (event.event === "pong") pongReceived++;
      } catch (_) {}
    });
    ws.on("close", () => {
      if (sockets.delete(ws)) openSockets--;
      closed++;
    });
    ws.on("error", () => {
      clearTimeout(timer);
      failed++;
      resolve();
    });
  });
}

async function rampConnections() {
  const interval = targetConnections > 1 ? rampMs / targetConnections : 0;
  for (let i = 0; i < targetConnections; i++) {
    connectOne(i);
    if (interval > 0) await sleep(interval);
  }
}

function percentile(values, percentileValue) {
  if (!values.length) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[
    Math.min(sorted.length - 1, Math.floor(sorted.length * percentileValue))
  ];
}

async function runPingThroughput() {
  const started = Date.now();
  const intervalMs = Math.max(1, Math.floor(1000 / messagesPerSec));
  while (Date.now() - started < holdMs) {
    const cycleStart = process.hrtime.bigint();
    let sent = 0;
    for (const ws of sockets) {
      if (ws.readyState === WebSocket.OPEN) {
        ws.send(JSON.stringify({ type: "ping" }), (error) => {
          if (error) failed++;
        });
        messagesSent++;
        sent++;
      }
    }
    latencies.push(Number(process.hrtime.bigint() - cycleStart) / 1e6);
    await sleep(intervalMs);
  }
}

async function httpLocationThroughput() {
  const started = process.hrtime.bigint();
  let sent = 0;
  let success = 0;
  const durationSeconds = Math.max(1, holdMs / 1000);
  const rps = Math.max(1, messagesPerSec);
  const intervalMs = 1000 / rps;
  while (Number(process.hrtime.bigint() - started) / 1e9 < durationSeconds) {
    const lat = 12.9716 + (Math.random() - 0.5) * 0.001;
    const lon = 77.5946 + (Math.random() - 0.5) * 0.001;
    const cycle = fetch(`${httpUrl}/update-vehicle-location`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        tripId,
        vehicleId: "load-vehicle",
        driverId: "load-user",
        lat,
        lon,
        time: new Date().toISOString(),
      }),
    })
      .then((r) => {
        if (r.ok) success++;
      })
      .catch(() => {});
    sent++;
    await Promise.all([cycle, sleep(intervalMs)]);
  }
  console.log(`[http] sent=${sent} success=${success} rpsTarget=${rps}`);
}

async function main() {
  console.log(
    JSON.stringify({
      mode: "loadtest",
      url: wsUrl,
      targetConnections,
      rampMs,
      holdMs,
      messagesPerSec,
    })
  );
  await checkHealth();
  await rampConnections();
  await sleep(1000);
  console.log(
    `[connections] open=${openSockets} opened=${opened} failed=${failed}`
  );

  await runPingThroughput();
  console.log(
    `[websocket] sent=${messagesSent} pong=${pongReceived} joined=${tripJoined} open=${openSockets} p50CycleMs=${percentile(
      latencies,
      0.5
    ).toFixed(2)} p95CycleMs=${percentile(latencies, 0.95).toFixed(
      2
    )} p99CycleMs=${percentile(latencies, 0.99).toFixed(2)}`
  );

  await httpLocationThroughput();
  const summary = {
    open: openSockets,
    opened,
    failed,
    closed,
    messagesSent,
    pongReceived,
    tripJoined,
  };
  console.log(`[summary] ${JSON.stringify(summary)}`);
  for (const ws of sockets) ws.close(1000, "load test complete");
  await sleep(500);
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
