//! Entry point and the background workers, ported from `main.go`'s
//! heartbeat ticker and presence sweeper: the state heartbeat re-states the
//! truth every few seconds, unprompted, because lost frames, a phone coming
//! back from doze, or a drifted offset never announce themselves.

use bitchord_shared::party::frames;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

#[tokio::main]
async fn main() {
    let state = bitchord_backend::state::AppState::new();

    // Presence sweeper: refreshes the live counts every 15s.
    tokio::spawn({
        let state = state.clone();
        async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(15));
            loop {
                ticker.tick().await;
                state.presence_tracker.sweep(bitchord_backend::clock::now_ms());
            }
        }
    });

    // Heartbeat: re-state every party's playback to its members.
    tokio::spawn({
        let state = state.clone();
        async move {
            let cfg = bitchord_backend::config::config();
            let mut interval =
                Duration::from_millis(cfg.state_heartbeat_ms.max(1000) as u64);
            let mut ticker = tokio::time::interval(interval);
            loop {
                ticker.tick().await;
                heartbeat_pass(&state).await;
            }
        }
    });

    let cfg = bitchord_backend::config::config();
    let addr = format!("0.0.0.0:{}", cfg.port);
    eprintln!("BitChord Listen Together (Rust) starting on {addr}...");
    let app = bitchord_backend::routes::router(state);
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .unwrap_or_else(|e| panic!("cannot bind {addr}: {e}"));
    axum::serve(listener, app)
        .await
        .expect("server stopped");
}

/// One heartbeat pass, the Go `heartbeatPass`: state frames to every party
/// with someone online, then the sweep, then dropping dead hub rooms.
async fn heartbeat_pass(state: &Arc<bitchord_backend::state::AppState>) {
    let now = bitchord_backend::clock::now_ms();
    // Build every frame under its party's lock, then write per party on its
    // own task, because a single broadcast waits for every target write.
    let mut jobs: Vec<(String, serde_json::Value)> = Vec::new();
    for party in state.store.all() {
        if state.hub.members_online(&party.code) == 0 {
            continue;
        }
        let frame = party.with(|inner| {
            json!({
                "type": frames::STATE,
                "playback": serde_json::to_value(
                    inner.playback.to_wire(now)
                ).unwrap(),
                "serverMs": now,
            })
        });
        jobs.push((party.code.clone(), frame));
    }
    // Fan out: one task per party so a stalled socket cannot hold the rest.
    futures_util::future::join_all(jobs.iter().map(|(code, frame)| {
        state.hub.broadcast(code, frame, "")
    }))
    .await;

    // Sweep dead members; tell the parties that changed.
    let changed = state.store.sweep(now);
    for party in changed {
        let mf = party.with(|inner| {
            let mut members: Vec<&bitchord_backend::party::Member> =
                inner.members.values().collect();
            members.sort_by_key(|m| m.joined_at_ms);
            let wire: Vec<serde_json::Value> = members
                .iter()
                .map(|m| serde_json::to_value(m.to_wire()).unwrap())
                .collect();
            json!({
                "type": frames::MEMBERS,
                "members": wire,
                "maxMembers": inner.max_members_pub(),
                "hostOnlyControl": inner.host_only_control_pub(),
                "serverMs": now,
            })
        });
        state.hub.broadcast(&party.code, &mf, "").await;
    }

    // Drop hub rooms whose party is gone.
    let live: std::collections::HashSet<String> =
        state.store.all().iter().map(|p| p.code.clone()).collect();
    for code in state.hub.active_codes() {
        if !live.contains(&code) {
            state.hub.drop_party(&code);
        }
    }
}
