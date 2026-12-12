//! Port of backend/protocol/protocol.go (+ protocol_test.go).

use crate::config;

pub const FRAME_WELCOME: &str = "welcome";
pub const FRAME_STATE: &str = "state";
pub const FRAME_QUEUE: &str = "queue";
pub const FRAME_MEMBERS: &str = "members";
pub const FRAME_PONG: &str = "pong";
pub const FRAME_ERROR: &str = "error";
pub const FRAME_BYE: &str = "bye";
pub const FRAME_ACTIVITY: &str = "activity";

pub const FRAME_PING: &str = "ping";
pub const FRAME_CONTROL: &str = "control";
pub const FRAME_SYNC: &str = "sync";
pub const FRAME_SYNC_QUEUE: &str = "syncQueue";
pub const FRAME_REPORT: &str = "report";

pub const ACTION_PLAY: &str = "play";
pub const ACTION_PAUSE: &str = "pause";
pub const ACTION_SEEK: &str = "seek";
pub const ACTION_SET_TRACK: &str = "setTrack";
pub const ACTION_SET_QUEUE: &str = "setQueue";
pub const ACTION_QUEUE_ADD: &str = "queueAdd";
pub const ACTION_QUEUE_REMOVE: &str = "queueRemove";
pub const ACTION_QUEUE_CLEAR: &str = "queueClear";
pub const ACTION_QUEUE_MOVE: &str = "queueMove";
pub const ACTION_NEXT: &str = "next";
pub const ACTION_PREVIOUS: &str = "previous";
pub const ACTION_KICK: &str = "kick";
pub const ACTION_SET_MAX_MEMBERS: &str = "setMaxMembers";
pub const ACTION_SET_AUTOPLAY: &str = "setAutoplay";
pub const ACTION_SET_HOST_ONLY_CONTROL: &str = "setHostOnlyControl";

/// The actions a party's HostOnlyControl setting restricts to the host.
/// Membership actions are not here: kick and setMaxMembers are already
/// host-only unconditionally, and setHostOnlyControl has to stay reachable by
/// the host to be turned back off.
pub fn is_control_action(action: &str) -> bool {
    matches!(
        action,
        ACTION_PLAY
            | ACTION_PAUSE
            | ACTION_SEEK
            | ACTION_SET_TRACK
            | ACTION_SET_QUEUE
            | ACTION_QUEUE_ADD
            | ACTION_QUEUE_REMOVE
            | ACTION_QUEUE_CLEAR
            | ACTION_QUEUE_MOVE
            | ACTION_NEXT
            | ACTION_PREVIOUS
            | ACTION_SET_AUTOPLAY
    )
}

/// Port of protocol.JoinRequest. Go mutates the struct in Validate (trims
/// fields), so the Rust port returns the trimmed copy instead: same behaviour
/// at every call site, without interior mutability.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct JoinRequest {
    #[serde(rename = "userId", default)]
    pub user_id: String,
    #[serde(rename = "deviceId", default)]
    pub device_id: String,
    #[serde(rename = "displayName", default)]
    pub display_name: String,
    #[serde(rename = "avatarUrl")]
    pub avatar_url: Option<String>,
    #[serde(rename = "maxMembers")]
    pub max_members: Option<i64>,
    #[serde(rename = "autoplayEnabled")]
    pub autoplay_enabled: Option<bool>,
}

pub struct ValidatedJoin {
    pub req: JoinRequest,
    pub avatar_url: Option<String>,
    pub max_members: Option<i64>,
}

impl ValidatedJoin {
    /// maxMembers after validation, or the caller's default (Go handlers fall
    /// back to 5 when the field is absent).
    pub fn max_members_or(&self, fallback: i64) -> i64 {
        self.max_members.unwrap_or(fallback)
    }
}

impl JoinRequest {
    /// Ensures all required identity fields are present and safe. Returns the
    /// trimmed request on success, mirroring the Go method's in-place trims.
    pub fn validate(mut self) -> Result<ValidatedJoin, String> {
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

        let mut avatar_url = None;
        if let Some(a) = self.avatar_url.as_deref() {
            let trimmed = a.trim();
            if trimmed.is_empty() {
                self.avatar_url = None;
            } else if trimmed.len() > 1000 {
                return Err("avatarUrl must not exceed 1000 characters".into());
            } else if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
                return Err("avatarUrl must be an http(s) URL".into());
            } else {
                let t = trimmed.to_string();
                self.avatar_url = Some(t.clone());
                avatar_url = Some(t);
            }
        }
        if let Some(m) = self.max_members {
            if !(2..=10).contains(&m) {
                return Err("maxMembers must be between 2 and 10".into());
            }
        }
        let max_members = self.max_members;
        Ok(ValidatedJoin { req: self, avatar_url, max_members })
    }
}

