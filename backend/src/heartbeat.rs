//! Port of main.go's startHeartbeatTicker / heartbeatPass / startPresenceSweeper.
//!
//! The heartbeat rides every party's state frame to every device; the sweep
//! drops expired members and dead parties, and reconciles the hub against the
//! store so a dropped party's sockets close.

use crate::clock::now_ms;
use crate::config;
use crate::frames;
use crate::hub::Hub;
use crate::party::PartyStore;

use std::sync::Arc;

pub struct App {
    pub store: Arc<PartyStore>,
    pub hub: Arc<Hub>,
}

impl App {
    pub fn new() -> Arc<App> {
        Arc::new(App { store: Arc::new(PartyStore::new()), hub: Arc::new(Hub::new()) })
    }

    /// One heartbeat pass: snapshot frames under each party's lock, fan the
    /// writes out concurrently, sweep expired members, broadcast membership
    /// changes, then drop hub rooms for parties the store no longer has.
    pub async fn heartbeat_pass(self: &Arc<Self>) {
        let now = now_ms();
        let mut codes: Vec<String> = Vec::new();
        let mut frames_by_code: std::collections::HashMap<String, serde_json::Value> = std::collections::HashMap::new();
        for p in self.store.all() {
            if self.hub.members_online(&p.code).await.is_empty() {
                continue;
            }
            let frame = {
                let g = p.lock();
                frames::state_frame(&g)
            };
            frames_by_code.insert(p.code.clone(), frame);
            codes.push(p.code.clone());
        }
        for code in &codes {
            let frame = frames_by_code.get(code).cloned().unwrap();
            self.hub.broadcast(code, &frame, "").await;
        }

        let changed = self.store.sweep(now);
        for p in changed {
            let mf = {
                let g = p.lock();
                let f = frames::members_frame(&g);
                f
            };
            self.hub.broadcast(&p.code, &mf, "").await;
        }

        let active = self.hub.active_codes().await;
        let live: std::collections::HashSet<String> = self.store.all().iter().map(|p| p.code.clone()).collect();
        for code in active {
            if !live.contains(&code) {
                self.hub.drop_party(&code).await;
            }
        }
    }

    /// Drives the heartbeat at the production interval.
    pub async fn run_heartbeat(self: &Arc<Self>) {
        let mut interval = std::time::Duration::from_millis(config::state_heartbeat_ms() as u64);
        if interval < std::time::Duration::from_secs(1) {
            interval = std::time::Duration::from_secs(1);
        }
        let mut ticker = tokio::time::interval(interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // tokio intervals tick immediately; skip the instant first tick like Go.
        ticker.tick().await;
        loop {
            ticker.tick().await;
            self.heartbeat_pass().await;
        }
    }
}

impl Default for App {
    fn default() -> Self {
        App { store: Arc::new(PartyStore::new()), hub: Arc::new(Hub::new()) }
    }
}
