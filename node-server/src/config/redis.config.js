import Redis from "ioredis";
import dotenv from "dotenv";

dotenv.config();

const redisUrl = process.env.REDIS_URL;

if (!redisUrl) {
  throw new Error("REDIS_URL is not configured");
}

export const redis = new Redis(redisUrl, {
  maxRetriesPerRequest: null,
  enableReadyCheck: true,
  enableOfflineQueue: true,
  connectTimeout: 10000,
  keepAlive: 30000,
  tls: redisUrl.startsWith("rediss://") ? {} : undefined,
  retryStrategy(times) {
    if (times > 20) {
      console.error("Redis retry limit reached; reconnects will be paused");
      return null;
    }

    const delay = Math.min(times * 500, 30000);
    console.warn(`Redis reconnect attempt ${times}; retrying in ${delay}ms`);
    return delay;
  },
});

redis.on("connect", () => {
  console.log("Redis connecting with TLS/upstash");
});

redis.on("ready", () => {
  console.log("Redis connected and ready");
});

redis.on("error", (err) => {
  console.error("Redis Error:", err.message);
});
