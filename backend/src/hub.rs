//! Port of backend/hub/hub.go (+ slowclient_test.go semantics).
//!
//! SafeConn's mutex becomes a tokio::sync::Mutex; the write deadline becomes a
//! timeout on the write future. Broadcast spawns one task per target so one
//! slow mobile network does not delay others.

use futures::stream::SplitStream;
use futures::SinkExt;
use futures::StreamExt;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, RwLock};

/// The axum WebSocketStream for one accepted socket, plus the writer half of a
/// channel the read loop uses to forward frames. SafeConn wraps the writer so
/// concurrent writes serialise and each is capped by a 5s deadline, exactly as
/// Go's SafeConn.WriteJSON did.
pub type WsSink = futures::stream::SplitSink<axum::extract::ws::WebSocket, axum::extract::ws::Message>;
pub type WsReader = SplitStream<axum::extract::ws::WebSocket>;

pub struct SafeConn {
    writer: Mutex<WsSink>,
}

impl SafeConn {
    /// Splits one accepted socket: the sink half stays here (serialised,
    /// deadline-capped writes), the stream half goes to the read loop.
    pub fn split(ws: axum::extract::ws::WebSocket) -> (Arc<Self>, WsReader) {
        let (sink, stream) = ws.split();
        (Arc::new(SafeConn { writer: Mutex::new(sink) }), stream)
    }

    /// Serialised, 5s-deadline write, exactly as Go's SafeConn.WriteJSON.
    /// Writes that miss the deadline fail and are dropped on the floor, like Go.
    pub async fn write_json(&self, v: &serde_json::Value) -> bool {
        let mut guard = self.writer.lock().await;
        let msg = match serde_json::to_vec(v) {
            Ok(m) => m,
            Err(_) => return false,
        };
        let send = guard.send(axum::extract::ws::Message::Binary(axum::body::Bytes::from(msg)));
        match tokio::time::timeout(Duration::from_secs(5), send).await {
            Ok(Ok(())) => true,
            _ => false,
        }
    }

    pub async fn close(&self) {
        let _ = self.writer.lock().await.send(axum::extract::ws::Message::Close(None));
    }
}

pub struct Hub {
    sockets: RwLock<HashMap<String, HashMap<String, Arc<SafeConn>>>>,
}

impl Hub {
    pub fn new() -> Hub {
        Hub { sockets: RwLock::new(HashMap::new()) }
    }

    pub async fn attach(&self, code: &str, member_id: &str, sc: Arc<SafeConn>) -> Arc<SafeConn> {
        let prev;
        {
            let mut g = self.sockets.write().await;
            let room = g.entry(code.to_string()).or_default();
            prev = room.insert(member_id.to_string(), sc.clone());
        }
        // Close previous connection outside lock so it doesn't stall other parties
        if let Some(p) = prev {
            p.close().await;
        }
        sc
    }

    pub async fn detach(&self, code: &str, member_id: &str, sc: &Arc<SafeConn>) {
        let mut g = self.sockets.write().await;
        let Some(room) = g.get_mut(code) else { return };
        if room.get(member_id).map(|c| Arc::ptr_eq(c, sc)).unwrap_or(false) {
            room.remove(member_id);
        }
        if room.is_empty() {
            g.remove(code);
        }
    }

    pub async fn drop_party(&self, code: &str) {
        let room = self.sockets.write().await.remove(code);
        if let Some(room) = room {
            for sc in room.values() {
                sc.close().await;
            }
        }
    }

    pub async fn members_online(&self, code: &str) -> Vec<String> {
        self.sockets.read().await.get(code).map(|room| room.keys().cloned().collect()).unwrap_or_default()
    }

    pub async fn active_codes(&self) -> Vec<String> {
        self.sockets.read().await.keys().cloned().collect()
    }

    pub async fn send(&self, code: &str, member_id: &str, payload: &serde_json::Value) {
        let target = self.lookup(code, member_id).await;
        if let Some(t) = target {
            t.write_json(payload).await;
        }
    }

    pub async fn close_member(&self, code: &str, member_id: &str) {
        let target = self.lookup(code, member_id).await;
        if let Some(t) = target {
            t.close().await;
        }
    }

    pub async fn lookup(&self, code: &str, member_id: &str) -> Option<Arc<SafeConn>> {
        self.sockets.read().await.get(code)?.get(member_id).cloned()
    }

    /// Concurrently writes to all targets so one slow mobile network does not
    /// delay others; each write capped by the deadline. One write per target.
    pub async fn broadcast(&self, code: &str, payload: &serde_json::Value, skip_member_id: &str) {
        let targets: Vec<Arc<SafeConn>> = {
            let g = self.sockets.read().await;
            let Some(room) = g.get(code) else { return };
            if room.is_empty() {
                return;
            }
            room.iter().filter(|(mid, _)| mid.as_str() != skip_member_id).map(|(_, sc)| sc.clone()).collect()
        };
        if targets.is_empty() {
            return;
        }
        futures::stream::iter(targets)
            .for_each_concurrent(16, |sc| {
                let payload = payload.clone();
                async move {
                    sc.write_json(&payload).await;
                }
            })
            .await;
    }
}

impl Default for Hub {
    fn default() -> Self {
        Self::new()
    }
}
