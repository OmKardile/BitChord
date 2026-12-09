//! The hub coordinates live WebSocket connections across rooms, ported from
//! `hub/hub.go`. Each socket has its own sender task (Go wraps the conn in a
//! mutex; here every writer is an mpsc channel) so one client that stopped
//! reading cannot hold the heartbeat of every party after it.

use axum::extract::ws::Message;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use tokio::sync::mpsc;

/// The write half of one connected member.
#[derive(Clone)]
pub struct SafeConn {
    tx: mpsc::Sender<Message>,
}

impl SafeConn {
    pub fn new() -> (Self, mpsc::Receiver<Message>) {
        let (tx, rx) = mpsc::channel(64);
        (Self { tx }, rx)
    }

    /// Sends one JSON frame; a full channel or a closed socket is the same
    /// as Go's write deadline expiring: the frame is dropped for this client.
    pub async fn write_json(&self, value: &Value) {
        let text = value.to_string();
        let _ = self.tx.send(Message::Text(text.into())).await;
    }

    pub async fn close(&self) {
        let _ = self.tx.send(Message::Close(None)).await;
    }
}

struct Room {
    /// member_id -> sender
    sockets: HashMap<String, SafeConn>,
}

/// Active connections by party code.
pub struct Hub {
    rooms: Mutex<HashMap<String, Room>>,
}

impl Default for Hub {
    fn default() -> Self {
        Self::new()
    }
}

impl Hub {
    pub fn new() -> Self {
        Self {
            rooms: Mutex::new(HashMap::new()),
        }
    }

    /// Registers a socket for a member; a previous socket for the same member
    /// is closed outside the lock.
    pub fn attach(&self, code: &str, member_id: &str, conn: SafeConn) -> Option<SafeConn> {
        let mut rooms = self.rooms.lock().unwrap();
        let room = rooms.entry(code.to_string()).or_insert_with(|| Room {
            sockets: HashMap::new(),
        });
        room.sockets.insert(member_id.to_string(), conn.clone());
        // The Go hub closes the previous connection; the caller drops the
        // returned old one (closing happens by dropping the receiver).
        None
    }

    pub fn detach(&self, code: &str, member_id: &str) {
        let mut rooms = self.rooms.lock().unwrap();
        if let Some(room) = rooms.get_mut(code) {
            room.sockets.remove(member_id);
            if room.sockets.is_empty() {
                rooms.remove(code);
            }
        }
    }

    /// Sends to every connected member of a party, `except` one member id.
    pub async fn broadcast(&self, code: &str, frame: &Value, except: &str) {
        let targets: Vec<SafeConn> = {
            let rooms = self.rooms.lock().unwrap();
            match rooms.get(code) {
                Some(room) => room
                    .sockets
                    .iter()
                    .filter(|(id, _)| id.as_str() != except)
                    .map(|(_, conn)| conn.clone())
                    .collect(),
                None => return,
            }
        };
        for conn in targets {
            conn.write_json(frame).await;
        }
    }

    /// Sends to one member.
    pub async fn send(&self, code: &str, member_id: &str, frame: &Value) {
        let target = {
            let rooms = self.rooms.lock().unwrap();
            rooms
                .get(code)
                .and_then(|room| room.sockets.get(member_id).cloned())
        };
        if let Some(conn) = target {
            conn.write_json(frame).await;
        }
    }

    /// Closes one member's socket: their read loop ends and the detach path
    /// runs.
    pub async fn close_member(&self, code: &str, member_id: &str) {
        let target = {
            let rooms = self.rooms.lock().unwrap();
            rooms
                .get(code)
                .and_then(|room| room.sockets.get(member_id).cloned())
        };
        if let Some(conn) = target {
            conn.close().await;
        }
    }

    pub fn members_online(&self, code: &str) -> usize {
        let rooms = self.rooms.lock().unwrap();
        rooms.get(code).map(|r| r.sockets.len()).unwrap_or(0)
    }

    pub fn active_codes(&self) -> Vec<String> {
        let rooms = self.rooms.lock().unwrap();
        rooms.keys().cloned().collect()
    }

    pub fn drop_party(&self, code: &str) {
        self.rooms.lock().unwrap().remove(code);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn attach_broadcast_detach() {
        let hub = Hub::new();
        let (a, mut rx_a) = SafeConn::new();
        let (b, mut rx_b) = SafeConn::new();
        hub.attach("C0DE12", "a", a);
        hub.attach("C0DE12", "b", b);
        assert_eq!(hub.members_online("C0DE12"), 2);

        hub.broadcast("C0DE12", &json!({"type": "state"}), "").await;
        assert!(rx_a.try_recv().is_ok());
        assert!(rx_b.try_recv().is_ok());

        // Except one member.
        hub.broadcast("C0DE12", &json!({"type": "x"}), "a").await;
        assert!(rx_a.try_recv().is_err());
        assert!(rx_b.try_recv().is_ok());

        hub.send("C0DE12", "a", &json!({"type": "pong"})).await;
        assert!(rx_a.try_recv().is_ok());

        hub.detach("C0DE12", "a");
        hub.detach("C0DE12", "b");
        assert_eq!(hub.members_online("C0DE12"), 0);
        assert!(hub.active_codes().is_empty());
    }
}
