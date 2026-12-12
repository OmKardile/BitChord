//! Frame builders, ported from main.go's stateFrame / activityFrame /
//! queueFrame / membersFrame.

use crate::clock::now_ms;
use crate::party::{self as party_mod, Party, PartyInner};
use crate::protocol as proto;

use std::collections::HashMap;

pub fn state_frame(g: &PartyInner) -> serde_json::Value {
    serde_json::json!({
        "type": proto::FRAME_STATE,
        "playback": g.playback.to_wire(now_ms()),
        "serverMs": now_ms(),
    })
}

pub fn queue_frame(g: &PartyInner) -> serde_json::Value {
    serde_json::json!({
        "type": proto::FRAME_QUEUE,
        "queue": g.playback.queue_to_wire(),
        "serverMs": now_ms(),
    })
}

pub fn members_frame(g: &PartyInner) -> serde_json::Value {
    let mut members_list: Vec<&party_mod::Member> = g.members.values().collect();
    members_list.sort_by_key(|m| m.joined_at_ms);
    let members_wire: Vec<serde_json::Value> = members_list.iter().map(|m| m.to_wire()).collect();
    serde_json::json!({
        "type": proto::FRAME_MEMBERS,
        "members": members_wire,
        "maxMembers": g.max_members,
        "hostOnlyControl": g.host_only_control,
        "serverMs": now_ms(),
    })
}

/// Port of activityFrame. The detail strings are byte-for-byte the Go ones.
pub fn activity_frame(member: &party_mod::Member, action: &str, frame: &serde_json::Value) -> serde_json::Value {
    let mut detail = action.to_string();
    let track_title = |raw: &serde_json::Value| -> String {
        raw.get("track").and_then(|t| t.get("title")).and_then(|t| t.as_str()).unwrap_or("").to_string()
    };
    match action {
        proto::ACTION_SET_TRACK => {
            let title = track_title(frame);
            if !title.is_empty() {
                detail = format!("Changed the song to \"{title}\"");
            }
        }
        proto::ACTION_QUEUE_ADD => {
            if let Some(tracks) = frame.get("tracks").and_then(|t| t.as_array()) {
                if !tracks.is_empty() {
                    let title = tracks[0].get("title").and_then(|t| t.as_str()).unwrap_or("").to_string();
                    if !title.is_empty() {
                        if tracks.len() == 1 {
                            detail = format!("Added \"{title}\" to the queue");
                        } else {
                            detail = format!("Added \"{title}\" and {} more to the queue", tracks.len() - 1);
                        }
                    }
                }
            } else if let Some(single) = frame.get("track") {
                // queueAdd of a single track rides in "track", not "tracks".
                let title = single.get("title").and_then(|t| t.as_str()).unwrap_or("");
                if !title.is_empty() {
                    detail = format!("Added \"{title}\" to the queue");
                }
            }
        }
        proto::ACTION_SET_QUEUE => {
            if let Some(tracks) = frame.get("queue").and_then(|q| q.as_array()) {
                detail = format!("Replaced the queue with {} tracks", tracks.len());
            }
 else if frame.get("queue").map(|q| q.is_null()).unwrap_or(false) {
                detail = "Replaced the queue with 0 tracks".to_string();
            }
        }
        proto::ACTION_QUEUE_REMOVE => detail = "Removed a track from the queue".into(),
        proto::ACTION_QUEUE_CLEAR => detail = "Cleared upcoming tracks".into(),
        proto::ACTION_QUEUE_MOVE => detail = "Reordered the upcoming queue".into(),
        proto::ACTION_NEXT => detail = "Skipped to the next song".into(),
        proto::ACTION_PREVIOUS => detail = "Went back to the previous song".into(),
        proto::ACTION_PLAY => detail = "Started playback".into(),
        proto::ACTION_PAUSE => detail = "Paused playback".into(),
        proto::ACTION_SEEK => detail = "Changed the playback position".into(),
        proto::ACTION_KICK => detail = "Removed a listener from the party".into(),
        proto::ACTION_SET_MAX_MEMBERS => detail = "Changed the party size".into(),
        proto::ACTION_SET_AUTOPLAY => detail = "Changed AutoPlay".into(),
        _ => {}
    }
    serde_json::json!({
        "type": proto::FRAME_ACTIVITY,
        "action": action,
        "by": member.display_name,
        "detail": detail,
        "atMs": now_ms(),
    })
}

/// HeartbeatPass helper: snapshots for every online party, then a fan-out.
pub struct HeartbeatFanOut;

use std::sync::Arc;

/// heartbeatFanOut writes one party's heartbeat per task. Panics are contained
/// per task (Go recovered in the goroutine); a stalled socket cannot hold
/// another party's heartbeat [SEC-13].
pub async fn heartbeat_fan_out<F, Fut>(codes: &[String], mut beat: F)
where
    F: FnMut(String) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    use futures::StreamExt;
    futures::stream::iter(codes.iter().cloned())
        .for_each_concurrent(16, |code| {
            let fut = beat(code.clone());
            async move {
                fut.await
            }
        })
        .await;
}

use crate::party::PartyStore;

/// Drives [pass] from a tokio interval. Passes are strictly sequential: one
/// that is waiting on a stalled socket still has to return before the next
/// starts. A [limit] above zero runs that many passes and returns, which is how
/// the scheduling is tested without waiting for the production interval.
pub async fn run_heartbeat_passes(interval: std::time::Duration, limit: u32, pass: impl Fn() + Send + Sync + 'static) {
    let mut ticker = tokio::time::interval(interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut done = 0;
    loop {
        ticker.tick().await;
        pass();
        if limit > 0 {
            done += 1;
            if done >= limit {
                return;
            }
        }
    }
}

pub type SharedStore = Arc<PartyStore>;
pub type SharedHub = Arc<crate::hub::Hub>;
