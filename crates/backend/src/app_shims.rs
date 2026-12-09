//! Small accessors the routes need from `PartyInner` without exposing the
//! private struct, plus the store used by the invite landing handler.

use crate::party::PartyInner;
use axum::extract::ws::Message;
use std::sync::OnceLock;

impl PartyInner {
    pub fn max_members_pub(&self) -> usize {
        self.max_members
    }

    pub fn host_only_control_pub(&self) -> bool {
        self.host_only_control
    }

    pub fn touch_pub(&mut self) {
        self.touch();
    }
}

/// Forwards a JSON frame from a `SafeConn` channel to the raw socket writer.
pub mod forwarding {
    use axum::extract::ws::Message;
    use serde_json::Value;

    pub async fn forward_json(
        tx: &tokio::sync::mpsc::Sender<Message>,
        frame: &Value,
    ) {
        let text = frame.to_string();
        let _ = tx.send(Message::Text(text.into())).await;
    }
}

/// The global store handle the invite landing page reads (Go's handlers read
/// the same package-level `store` variable).
static GLOBAL_STORE: OnceLock<crate::party::PartyStore> = OnceLock::new();

pub fn global_store() -> &'static crate::party::PartyStore {
    GLOBAL_STORE.get_or_init(crate::party::PartyStore::new)
}
