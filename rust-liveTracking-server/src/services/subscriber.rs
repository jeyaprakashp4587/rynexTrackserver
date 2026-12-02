use std::{sync::Arc, time::Duration};

use futures::StreamExt;
use redis::{Client, RedisResult};

use crate::config::RedisConfig;
use crate::socket::rooms::RoomManager;

/// Run the Pub/Sub subscriber with capped exponential backoff. A Redis outage
/// should not create a tight reconnect loop that burns CPU and floods logs.
pub fn spawn(client: Client, rooms: Arc<RoomManager>, config: RedisConfig) {
    tokio::spawn(async move {
        let mut retry_delay = Duration::from_secs(1);
        let max_retry_delay = Duration::from_secs(30);

        loop {
            match listen(&client, &rooms, &config).await {
                Ok(()) => {
                    // A clean end is unusual for Pub/Sub; restart promptly.
                    retry_delay = Duration::from_secs(1);
                }
                Err(error) => {
                    tracing::error!(%error, ?retry_delay, "Redis Pub/Sub subscriber disconnected");
                }
            }

            tokio::time::sleep(retry_delay).await;
            retry_delay = (retry_delay * 2).min(max_retry_delay);
        }
    });
}

async fn listen(client: &Client, rooms: &RoomManager, config: &RedisConfig) -> RedisResult<()> {
    let mut pubsub = client.get_async_pubsub().await?;
    pubsub.psubscribe(config.trip_pattern()).await?;
    tracing::info!(pattern = %config.trip_pattern(), "Redis Pub/Sub subscribed");

    let mut stream = pubsub.on_message();

    while let Some(message) = stream.next().await {
        let channel = message.get_channel_name().to_string();
        let payload: String = match message.get_payload() {
            Ok(payload) => payload,
            Err(error) => {
                tracing::warn!(%error, "ignoring malformed Redis Pub/Sub payload");
                continue;
            }
        };

        if let Some(trip_id) = channel.strip_prefix(config.trip_channel_prefix.as_str()) {
            rooms.broadcast_trip(trip_id, &payload);
        }
    }

    Ok(())
}
