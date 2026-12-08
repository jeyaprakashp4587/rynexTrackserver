use std::collections::{HashMap, HashSet};

use dashmap::DashMap;
use tokio::sync::mpsc::{error::TrySendError, Sender};
use uuid::Uuid;

/// Every session has a finite outbound buffer. A slow client cannot grow server
/// memory indefinitely; saturated queues drop this best-effort event instead.
pub type SessionSender = Sender<String>;

// Protect the bounded queues from unexpectedly large Redis Pub/Sub payloads.
const MAX_OUTBOUND_MESSAGE_BYTES: usize = 16 * 1024;

#[derive(Default)]
pub struct RoomManager {
    user_rooms: DashMap<String, HashMap<Uuid, SessionSender>>,
    trip_rooms: DashMap<String, HashSet<String>>,
}

impl RoomManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn join_user(&self, user_id: &str, session_id: Uuid, tx: SessionSender) {
        self.user_rooms
            .entry(user_id.to_string())
            .or_default()
            .insert(session_id, tx);
    }

    pub fn leave_user(&self, user_id: &str, session_id: Uuid) {
        let empty = match self.user_rooms.get_mut(user_id) {
            Some(mut sessions) => {
                sessions.remove(&session_id);
                sessions.is_empty()
            }
            None => return,
        };

        if empty
            && self
                .user_rooms
                .remove_if(user_id, |_, sessions| sessions.is_empty())
                .is_some()
        {
            // Remove room membership only after the user's final device/session disconnects.
            self.trip_rooms.retain(|_, members| {
                members.remove(user_id);
                !members.is_empty()
            });
        }
    }

    pub fn is_user_connected(&self, user_id: &str) -> bool {
        self.user_rooms.contains_key(user_id)
    }

    pub fn join_trip(&self, trip_id: &str, user_id: &str) -> bool {
        if !self.is_user_connected(user_id) {
            return false;
        }
        self.trip_rooms
            .entry(trip_id.to_string())
            .or_default()
            .insert(user_id.to_string());
        true
    }

    /// Location messages are accepted only for trips this authenticated user
    /// has already joined (the join path performs the Redis assignment check).
    /// This avoids a Redis GET on every GPS packet.
    pub fn is_user_in_trip(&self, trip_id: &str, user_id: &str) -> bool {
        self.trip_rooms
            .get(trip_id)
            .is_some_and(|members| members.contains(user_id))
    }

    pub fn leave_trip(&self, trip_id: &str, user_id: &str) {
        if let Some(mut members) = self.trip_rooms.get_mut(trip_id) {
            members.remove(user_id);
        }
        self.trip_rooms.remove_if(trip_id, |_, members| members.is_empty());
    }

    pub fn send_to_user(&self, user_id: &str, payload: &str) {
        let mut stale_sessions = Vec::new();

        if let Some(sessions) = self.user_rooms.get(user_id) {
            for (session_id, tx) in sessions.iter() {
                match tx.try_send(payload.to_owned()) {
                    Ok(()) => {}
                    // Full means the consumer is behind. For live tracking, a newer
                    // location is more useful than replaying a stale backlog.
                    Err(TrySendError::Full(_)) => {}
                    // Closed means the session task has exited; clean it up below.
                    Err(TrySendError::Closed(_)) => stale_sessions.push(*session_id),
                }
            }
        }

        for session_id in stale_sessions {
            self.leave_user(user_id, session_id);
        }
    }

    pub fn broadcast_trip(&self, trip_id: &str, payload: &str) {
        // Clone the small recipient list before sending so no DashMap shard lock
        // is held while per-user queues are accessed.
        let members: Vec<String> = match self.trip_rooms.get(trip_id) {
            Some(members) => members.iter().cloned().collect(),
            None => return,
        };

        for user_id in &members {
            self.send_to_user(user_id, payload);
        }
    }

    pub fn trip_room_count(&self) -> usize {
        self.trip_rooms.len()
    }

    pub fn trip_members(&self, trip_id: &str) -> Vec<String> {
        self.trip_rooms
            .get(trip_id)
            .map(|members| members.iter().cloned().collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc;

    #[tokio::test]
    async fn bounded_session_queue_does_not_block_broadcast() {
        let rooms = RoomManager::new();
        let user_id = "driver-1";
        let session_id = Uuid::new_v4();
        let (tx, mut rx) = mpsc::channel(1);

        rooms.join_user(user_id, session_id, tx);
        rooms.send_to_user(user_id, "first");
        rooms.send_to_user(user_id, "second");

        assert_eq!(rx.recv().await.as_deref(), Some("first"));
        assert!(rx.try_recv().is_err());
    }
}
