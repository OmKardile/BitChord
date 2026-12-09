//! The party (Listen Together) wire format, one-for-one with the server,
//! ported from `PartyModels.kt` / the Go backend's `ToWire` shapes.
//!
//! The server speaks camelCase — it has no other client — so these carry
//! `#[serde(rename_all = "camelCase")]` and nothing else.

use serde::{Deserialize, Serialize};

/// A song as the party knows it. Deliberately *not* `Song`: what a party
/// shares is which track is playing and where the playhead is; how each
/// device gets the audio stays that device's own business.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartyTrack {
    pub video_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    #[serde(default)]
    pub duration_ms: Option<i64>,
    /// Preserves the queue's shared manual/AutoPlay section boundary.
    #[serde(default)]
    pub from_autoplay: bool,
}

/// One signed-in device in the party, as every other device sees it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartyMember {
    pub member_id: String,
    #[serde(default)]
    pub user_id: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub is_host: bool,
    /// Whether they are currently holding a socket — not whether they are still in.
    #[serde(default)]
    pub connected: bool,
    #[serde(default)]
    pub joined_at_ms: i64,
    #[serde(default)]
    pub last_seen_ms: i64,
}

/// Where the party is, as of a server timestamp.
///
/// `position_ms` is not a current position. It is the position at `anchor_ms`,
/// and it only becomes a current position once the reader adds the time since.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartyPlayback {
    /// Bumped by the server on every change. A state whose `seq` is not
    /// greater than the one already applied is dropped unread.
    #[serde(default)]
    pub seq: i64,
    #[serde(default)]
    pub track: Option<PartyTrack>,
    /// Bumped only when the queue's *contents* change; the queue itself
    /// travels as `PartyQueue`, separately and rarely.
    #[serde(default)]
    pub queue_seq: i64,
    #[serde(default)]
    pub queue_length: usize,
    #[serde(default = "default_queue_index")]
    pub queue_index: i64,
    #[serde(default)]
    pub is_playing: bool,
    #[serde(default)]
    pub position_ms: i64,
    #[serde(default)]
    pub anchor_ms: i64,
    /// The server's own reading of `position_ms` at the instant it sent the frame.
    #[serde(default)]
    pub effective_position_ms: i64,
    #[serde(default)]
    pub updated_by: Option<String>,
    /// Member who selected this track; stable across pause, play, and seek.
    #[serde(default)]
    pub started_by: Option<String>,
    /// Snapshot of their name so attribution survives that member leaving.
    #[serde(default)]
    pub started_by_name: Option<String>,
    #[serde(default)]
    pub autoplay_enabled: bool,
    #[serde(default)]
    pub updated_at_ms: i64,
}

fn default_queue_index() -> i64 {
    -1
}

/// The party's running order, which travels on its own schedule.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartyQueue {
    #[serde(default)]
    pub seq: i64,
    #[serde(default = "default_queue_index")]
    pub index: i64,
    #[serde(default)]
    pub items: Vec<PartyTrack>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartySnapshot {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub created_at_ms: i64,
    #[serde(default = "default_max_members")]
    pub max_members: u32,
    /// Whether only the host may drive the music here.
    #[serde(default)]
    pub host_only_control: bool,
    #[serde(default)]
    pub members: Vec<PartyMember>,
    #[serde(default)]
    pub playback: PartyPlayback,
    #[serde(default)]
    pub queue: PartyQueue,
    #[serde(default)]
    pub server_ms: i64,
}

fn default_max_members() -> u32 {
    5
}

/// Who is in a party, to somebody who has not joined it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartyPreview {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub host_name: String,
    #[serde(default)]
    pub member_count: usize,
    #[serde(default = "default_max_members")]
    pub max_members: u32,
    #[serde(default)]
    pub is_full: bool,
    #[serde(default)]
    pub members: Vec<PartyPreviewMember>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartyPreviewMember {
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub is_host: bool,
}

/// The answer to a create or a join: the code, and this device's key to it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartyMembership {
    pub code: String,
    pub token: String,
    pub you: PartyMember,
    pub party: PartySnapshot,
    #[serde(default)]
    pub server_ms: i64,
}

/// A compact local-only record of a live party action.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartyActivity {
    pub action: String,
    pub by: String,
    pub at_ms: i64,
    #[serde(default)]
    pub detail: String,
}

/// The identity submitted when creating or joining a party.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinRequest {
    pub user_id: String,
    pub device_id: String,
    pub display_name: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub max_members: Option<u32>,
    #[serde(default)]
    pub autoplay_enabled: Option<bool>,
}

impl JoinRequest {
    /// Ensures all required identity fields are present and safe.
    pub fn validate(&mut self) -> Result<(), String> {
        self.user_id = self.user_id.trim().to_string();
        if self.user_id.is_empty() || self.user_id.len() > 128 {
            return Err("userId must be between 1 and 128 characters".into());
        }
        self.device_id = self.device_id.trim().to_string();
        if self.device_id.is_empty() || self.device_id.len() > 128 {
            return Err("deviceId must be between 1 and 128 characters".into());
        }
        self.display_name = self.display_name.trim().to_string();
        if self.display_name.is_empty() || self.display_name.len() > 80 {
            return Err("displayName must be between 1 and 80 characters".into());
        }
        if let Some(avatar) = &self.avatar_url {
            let trimmed = avatar.trim().to_string();
            if trimmed.is_empty() {
                self.avatar_url = None;
            } else if trimmed.len() > 1000 {
                return Err("avatarUrl must not exceed 1000 characters".into());
            } else if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
                return Err("avatarUrl must be an http(s) URL".into());
            } else {
                self.avatar_url = Some(trimmed);
            }
        }
        if let Some(max) = self.max_members {
            if !(2..=10).contains(&max) {
                return Err("maxMembers must be between 2 and 10".into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiError {
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub message: String,
}

// ---------------------------------------------------------------------------
// Frame types — the WebSocket protocol
// ---------------------------------------------------------------------------

/// Server → client frame types.
pub mod frames {
    pub const WELCOME: &str = "welcome";
    pub const STATE: &str = "state";
    pub const QUEUE: &str = "queue";
    pub const MEMBERS: &str = "members";
    pub const PONG: &str = "pong";
    pub const ERROR: &str = "error";
    pub const BYE: &str = "bye";
    pub const ACTIVITY: &str = "activity";
}

/// Client → server frame types.
pub mod client_frames {
    pub const PING: &str = "ping";
    pub const CONTROL: &str = "control";
    pub const SYNC: &str = "sync";
    pub const SYNC_QUEUE: &str = "syncQueue";
    pub const REPORT: &str = "report";
}

/// Control actions.
pub mod actions {
    pub const PLAY: &str = "play";
    pub const PAUSE: &str = "pause";
    pub const SEEK: &str = "seek";
    pub const SET_TRACK: &str = "setTrack";
    pub const SET_QUEUE: &str = "setQueue";
    pub const QUEUE_ADD: &str = "queueAdd";
    pub const QUEUE_REMOVE: &str = "queueRemove";
    pub const QUEUE_CLEAR: &str = "queueClear";
    pub const QUEUE_MOVE: &str = "queueMove";
    pub const NEXT: &str = "next";
    pub const PREVIOUS: &str = "previous";
    pub const KICK: &str = "kick";
    pub const SET_MAX_MEMBERS: &str = "setMaxMembers";
    pub const SET_AUTOPLAY: &str = "setAutoplay";
    pub const SET_HOST_ONLY_CONTROL: &str = "setHostOnlyControl";
}

/// The actions a party's `host_only_control` setting restricts to the host.
pub fn control_action(action: &str) -> bool {
    matches!(
        action,
        actions::PLAY
            | actions::PAUSE
            | actions::SEEK
            | actions::SET_TRACK
            | actions::SET_QUEUE
            | actions::QUEUE_ADD
            | actions::QUEUE_REMOVE
            | actions::QUEUE_CLEAR
            | actions::QUEUE_MOVE
            | actions::NEXT
            | actions::PREVIOUS
            | actions::SET_AUTOPLAY
    )
}

/// The public invite URL for a party, and the only shape that is accepted back.
pub struct JamInvite;

impl JamInvite {
    pub const ORIGIN: &'static str = "https://bitchord.kushagrasingh.in";
    /// How many characters a party code carries.
    pub const CODE_LENGTH: usize = 6;

    /// The normalized party code, for the public invite URL shape only.
    pub fn parse(value: Option<&str>) -> Option<String> {
        let text = value?.trim();
        let prefix = format!("{}/invite/", Self::ORIGIN);
        if !text
            .get(0..prefix.len())
            .map(|p| p.eq_ignore_ascii_case(&prefix))
            .unwrap_or(false)
        {
            return None;
        }
        let code = &text[prefix.len()..];
        let code = code.split('?').next().unwrap_or(code);
        let code = code.split('#').next().unwrap_or(code);
        if code.len() != Self::CODE_LENGTH || !code.chars().all(char::is_alphanumeric) {
            return None;
        }
        Some(code.to_uppercase())
    }

    pub fn url(code: &str) -> String {
        format!("{}/invite/{}", Self::ORIGIN, code.to_uppercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_uses_camel_case() {
        let track = PartyTrack {
            video_id: "abc".into(),
            title: "Song".into(),
            artist: "Artist".into(),
            duration_ms: Some(180_000),
            from_autoplay: true,
            ..Default::default()
        };
        let json = serde_json::to_value(&track).unwrap();
        assert_eq!(json["videoId"], "abc");
        assert_eq!(json["durationMs"], 180_000);
        assert_eq!(json["fromAutoplay"], true);
    }

    #[test]
    fn jam_invite_roundtrip() {
        let url = JamInvite::url("ab12cd");
        assert_eq!(url, "https://bitchord.kushagrasingh.in/invite/AB12CD");
        assert_eq!(JamInvite::parse(Some(&url)).as_deref(), Some("AB12CD"));
        assert_eq!(JamInvite::parse(Some("https://evil.example/invite/ab12cd")), None);
        assert_eq!(JamInvite::parse(Some("https://bitchord.kushagrasingh.in/invite/ab12c")), None);
    }

    #[test]
    fn join_request_validation() {
        let mut req = JoinRequest {
            user_id: "u".into(),
            device_id: "d".into(),
            display_name: "  Name  ".into(),
            avatar_url: Some("ftp://nope".into()),
            ..Default::default()
        };
        assert!(req.validate().is_err());
        req.avatar_url = Some("https://ok.example/a.png".into());
        req.validate().unwrap();
        assert_eq!(req.display_name, "Name");
    }
}
