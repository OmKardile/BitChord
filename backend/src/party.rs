//! Port of backend/party/party.go — types, state transitions, store.
//!
//! Field-for-field port. Locking: Go's Party.Mutex becomes a std::sync::Mutex
//! on PartyInner; the store's RWMutex becomes a RwLock.

use crate::clock::now_ms;
use crate::codes;
use crate::config;
use subtle::ConstantTimeEq;

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

// ---------------------------------------------------------------------------
// PartyError

/// An error with an HTTP status code and wire error code.
#[derive(Debug, Clone)]
pub struct PartyError {
    pub status: u16,
    pub code: String,
    pub message: String,
}

impl std::fmt::Display for PartyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for PartyError {}

pub fn new_party_error(status: u16, code: &str, message: &str) -> PartyError {
    PartyError { status, code: code.to_string(), message: message.to_string() }
}

/// Result of every fallible party operation: Ok(value), or a PartyError.
pub type PResult<T> = Result<T, PartyError>;

// ---------------------------------------------------------------------------
// Track

/// A song with metadata needed for display and synchronization.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Track {
    #[serde(rename = "videoId")]
    pub video_id: String,
    pub title: String,
    pub artist: String,
    #[serde(rename = "thumbnailUrl", skip_serializing_if = "Option::is_none")]
    pub thumbnail_url: Option<String>,
    #[serde(rename = "durationMs", skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    #[serde(rename = "fromAutoplay", default)]
    pub from_autoplay: bool,
}

/// Port of TrackFromWire: reads a JSON object, clamps field lengths, drops
/// tracks without a videoId.
pub fn track_from_wire(raw: Option<&serde_json::Value>) -> Option<Track> {
    let raw = raw?;
    let obj = raw.as_object()?;
    let vid = obj.get("videoId")?.as_str()?;
    if vid.is_empty() {
        return None;
    }
    let vid = vid.chars().take(128).collect::<String>();

    let title = obj.get("title").and_then(|v| v.as_str()).unwrap_or("");
    let title = title.chars().take(300).collect::<String>();

    let artist = obj.get("artist").and_then(|v| v.as_str()).unwrap_or("");
    let artist = artist.chars().take(300).collect::<String>();

    let thumb = obj
        .get("thumbnailUrl")
        .and_then(|v| v.as_str())
        .filter(|t| !t.is_empty())
        .map(|t| t.chars().take(1000).collect::<String>());

    let duration = obj
        .get("durationMs")
        .and_then(|v| v.as_f64())
        .filter(|d| *d > 0.0)
        .map(|d| d as i64);

    let from_autoplay = obj.get("fromAutoplay").and_then(|v| v.as_bool()).unwrap_or(false);

    Some(Track { video_id: vid, title, artist, thumbnail_url: thumb, duration_ms: duration, from_autoplay })
}

// ---------------------------------------------------------------------------
// PlaybackState

/// Playhead, playback mode, anchor timestamps, and queue sequencing.
#[derive(Debug, Clone)]
pub struct PlaybackState {
    pub track: Option<Track>,
    pub queue: Vec<Track>,
    pub queue_index: isize,
    pub is_playing: bool,
    pub position_ms: i64,
    pub anchor_ms: i64,
    pub seq: i64,
    pub queue_seq: i64,
    pub updated_by: Option<String>,
    pub updated_at_ms: i64,
    pub started_by: Option<String>,
    pub started_by_name: Option<String>,
    pub autoplay_enabled: bool,
}

pub fn new_playback_state() -> PlaybackState {
    let now = now_ms();
    PlaybackState {
        track: None,
        queue: Vec::new(),
        queue_index: -1,
        is_playing: false,
        position_ms: 0,
        anchor_ms: now,
        seq: 0,
        queue_seq: 0,
        updated_by: None,
        updated_at_ms: now,
        started_by: None,
        started_by_name: None,
        autoplay_enabled: false,
    }
}

impl PlaybackState {
    pub fn position_at(&self, server_ms: i64) -> i64 {
        if !self.is_playing {
            return self.position_ms;
        }
        let mut elapsed = server_ms - self.anchor_ms;
        if elapsed < 0 {
            elapsed = 0;
        }
        let pos = self.position_ms + elapsed;
        if let (Some(t), Some(d)) = (self.track.as_ref(), self.track.as_ref().and_then(|t| t.duration_ms)) {
            let _ = t;
            if d > 0 && pos > d {
                return d;
            }
        }
        pos
    }

    fn touch(&mut self, member_id: Option<&str>) {
        self.seq += 1;
        self.updated_by = member_id.map(str::to_string);
        self.updated_at_ms = now_ms();
    }

    fn touch_queue(&mut self, member_id: Option<&str>) {
        self.queue_seq += 1;
        self.updated_by = member_id.map(str::to_string);
        self.updated_at_ms = now_ms();
    }

    pub fn play(&mut self, member_id: Option<&str>, position_ms: Option<i64>) {
        let now = now_ms();
        let mut start_at = self.position_at(now);
        if let Some(p) = position_ms {
            start_at = p;
        }
        if start_at < 0 {
            start_at = 0;
        }
        self.position_ms = start_at;
        self.is_playing = true;
        self.anchor_ms = now + config::play_lead_ms();
        self.touch(member_id);
    }

    pub fn pause(&mut self, member_id: Option<&str>, position_ms: Option<i64>) {
        let now = now_ms();
        let mut pause_at = self.position_at(now);
        if let Some(p) = position_ms {
            pause_at = p;
        }
        if pause_at < 0 {
            pause_at = 0;
        }
        self.position_ms = pause_at;
        self.is_playing = false;
        self.anchor_ms = now;
        self.touch(member_id);
    }

    pub fn seek(&mut self, member_id: Option<&str>, position_ms: i64) {
        let position_ms = position_ms.max(0);
        self.position_ms = position_ms;
        let lead = if self.is_playing { config::play_lead_ms() } else { 0 };
        self.anchor_ms = now_ms() + lead;
        self.touch(member_id);
    }

    pub fn set_track(
        &mut self,
        member_id: Option<&str>,
        track: Option<Track>,
        position_ms: i64,
        is_playing: bool,
        queue_index: Option<isize>,
        member_name: Option<&str>,
    ) {
        self.track = track.clone();
        let position_ms = position_ms.max(0);
        self.position_ms = position_ms;
        self.is_playing = is_playing && track.is_some();
        let lead = if self.is_playing { config::play_lead_ms() } else { 0 };
        self.anchor_ms = now_ms() + lead;

        match queue_index {
            Some(qi) if qi >= 0 && (qi as usize) < self.queue.len() && track.as_ref().map(|t| self.queue[qi as usize].video_id == t.video_id).unwrap_or(false) => {
                self.queue_index = qi;
            }
            _ if track.is_some() => {
                let vid = track.as_ref().unwrap().video_id.clone();
                self.queue_index = nearest_index_of(&self.queue, &vid, self.queue_index);
            }
            Some(qi) => self.queue_index = qi,
            None => {}
        }

        self.started_by = member_id.map(str::to_string);
        self.started_by_name = member_name.map(str::to_string);
        self.touch(member_id);
    }

    pub fn set_queue(&mut self, member_id: Option<&str>, queue: Vec<Track>, mut queue_index: isize) {
        // The sender's own index wins when it names the playing track. Searching
        // from the top instead found the copy of that track already in history
        // whenever it had played before, and every device then showed what came
        // after that old copy as still to come.
        if let Some(current) = self.track.as_ref() {
            let named = queue_index >= 0
                && (queue_index as usize) < queue.len()
                && queue[queue_index as usize].video_id == current.video_id;
            if !named {
                queue_index = nearest_index_of(&queue, &current.video_id, queue_index);
            }
        }

        if queue_index >= 0 && (queue_index as usize) < queue.len() {
            let qi = queue_index as usize;
            let end_upcoming = (qi + 1 + config::max_upcoming_queue()).min(queue.len());
            let mut new_q = Vec::with_capacity(qi + 1 + (end_upcoming - qi - 1));
            new_q.extend_from_slice(&queue[..qi + 1]);
            new_q.extend_from_slice(&queue[qi + 1..end_upcoming]);
            self.queue = new_q;
            self.queue_index = queue_index;
        } else {
            let max_len = config::max_queue_length().min(queue.len());
            self.queue = queue.into_iter().take(max_len).collect();
            if queue_index >= 0 && (queue_index as usize) < self.queue.len() {
                self.queue_index = queue_index;
            } else {
                self.queue_index = -1;
            }
        }
        self.touch_queue(member_id);
    }

    pub fn add_upcoming(&mut self, member_id: Option<&str>, tracks: &[Track], play_next: bool) -> (bool, String) {
        let current_upcoming = if self.queue_index >= 0 {
            (self.queue.len() as isize - 1 - self.queue_index).max(0) as usize
        } else {
            self.queue.len()
        };

        let slots_left = config::max_upcoming_queue() as isize - current_upcoming as isize;
        if slots_left <= 0 {
            return (false, "queue_full".into());
        }

        let to_add_all = without_queued_autoplay(&self.queue, self.queue_index, tracks);
        if to_add_all.is_empty() && !tracks.is_empty() {
            // Every suggestion is already waiting in the queue: a second supplier,
            // or the same one retrying before its first batch came back. Nothing to
            // do is not a refusal, so the sender's echo wait still completes.
            return (true, String::new());
        }
        let mut to_add = to_add_all;
        if to_add.len() as isize > slots_left {
            to_add.truncate(slots_left as usize);
        }
        if to_add.is_empty() {
            return (false, "no_tracks".into());
        }

        if play_next && self.queue_index >= 0 && (self.queue_index as usize) < self.queue.len() {
            let insert_at = (self.queue_index + 1) as usize;
            let mut new_q = Vec::with_capacity(self.queue.len() + to_add.len());
            new_q.extend_from_slice(&self.queue[..insert_at]);
            new_q.extend_from_slice(&to_add);
            new_q.extend_from_slice(&self.queue[insert_at..]);
            self.queue = new_q;
        } else {
            self.queue.extend(to_add);
        }

        self.touch_queue(member_id);
        (true, String::new())
    }

    pub fn remove_upcoming(&mut self, member_id: Option<&str>, video_id: &str) -> bool {
        let match_idx = self.queue.iter().position(|t| t.video_id == video_id);
        let Some(m) = match_idx else { return false };
        if m as isize == self.queue_index {
            return false;
        }
        self.queue.remove(m);
        if self.queue_index > m as isize {
            self.queue_index -= 1;
        }
        self.touch_queue(member_id);
        true
    }

    pub fn clear_upcoming(&mut self, member_id: Option<&str>) -> bool {
        if self.queue_index >= 0 {
            if self.queue.len() as isize <= self.queue_index + 1 {
                return false;
            }
            self.queue.truncate((self.queue_index + 1) as usize);
        } else {
            if self.queue.is_empty() {
                return false;
            }
            self.queue.clear();
        }
        self.touch_queue(member_id);
        true
    }

    pub fn move_upcoming(&mut self, member_id: Option<&str>, from_idx: isize, to_idx: isize, video_id: &str) -> bool {
        let mut from_idx = from_idx;
        if !video_id.is_empty() {
            let Some(m) = self.queue.iter().position(|t| t.video_id == video_id) else { return false };
            from_idx = m as isize;
        }

        if from_idx < 0 || from_idx as usize >= self.queue.len() || to_idx < 0 || to_idx as usize >= self.queue.len() {
            return false;
        }
        if from_idx <= self.queue_index || to_idx <= self.queue_index {
            return false;
        }
        if from_idx == to_idx {
            return true;
        }

        let item = self.queue.remove(from_idx as usize);
        let to = to_idx as usize;
        if to > self.queue.len() {
            self.queue.push(item);
        } else {
            self.queue.insert(to, item);
        }
        self.touch_queue(member_id);
        true
    }

    pub fn step(&mut self, member_id: Option<&str>, delta: isize, member_name: Option<&str>) -> bool {
        let target = self.queue_index + delta;
        if target < 0 || target as usize >= self.queue.len() {
            return false;
        }
        let t = self.queue[target as usize].clone();
        self.set_track(member_id, Some(t), 0, true, Some(target), member_name);
        true
    }

    /// Changes the party-wide AutoPlay choice. Belongs to playback state so a
    /// replacement AutoPlay supplier can continue after the host leaves.
    pub fn set_autoplay(&mut self, member_id: Option<&str>, enabled: bool) {
        if self.autoplay_enabled == enabled {
            return;
        }
        self.autoplay_enabled = enabled;
        self.updated_by = member_id.map(str::to_string);
        self.updated_at_ms = now_ms();
    }

    pub fn to_wire(&self, server_ms: i64) -> serde_json::Value {
        serde_json::json!({
            "seq": self.seq,
            "track": self.track,
            "queueSeq": self.queue_seq,
            "queueIndex": self.queue_index,
            "queueLength": self.queue.len(),
            "isPlaying": self.is_playing,
            "positionMs": self.position_ms,
            "anchorMs": self.anchor_ms,
            "effectivePositionMs": self.position_at(server_ms),
            "updatedBy": self.updated_by,
            "startedBy": self.started_by,
            "startedByName": self.started_by_name,
            "autoplayEnabled": self.autoplay_enabled,
            "updatedAtMs": self.updated_at_ms,
        })
    }

    pub fn queue_to_wire(&self) -> serde_json::Value {
        serde_json::json!({
            "seq": self.queue_seq,
            "index": self.queue_index,
            "items": self.queue,
        })
    }
}

/// Finds videoId in queue closest to around: the slot right after it first
/// (the queue moving on), then the one before it (going back), then the nearest
/// copy either way. A queue can hold one track twice, once played and once to
/// come, and the first copy from the top is the wrong one as often as not.
fn nearest_index_of(queue: &[Track], video_id: &str, around: isize) -> isize {
    let len = queue.len() as isize;
    let after = around + 1;
    if after >= 0 && after < len && queue[after as usize].video_id == video_id {
        return after;
    }
    let before = around - 1;
    if before >= 0 && before < len && queue[before as usize].video_id == video_id {
        return before;
    }
    let mut best: isize = -1;
    let mut best_distance: isize = 0;
    for (i, item) in queue.iter().enumerate() {
        if item.video_id != video_id {
            continue;
        }
        let mut distance = i as isize - around;
        if distance < 0 {
            // Behind the needle costs a little more than ahead of it.
            distance = -distance * 2 + 1;
        }
        if best == -1 || distance < best_distance {
            best = i as isize;
            best_distance = distance;
        }
    }
    best
}

/// Drops AutoPlay suggestions that are already waiting after the current
/// track, or repeated within the batch. Tracks somebody queued by hand are
/// never filtered: queueing a song twice is allowed.
fn without_queued_autoplay(queue: &[Track], queue_index: isize, tracks: &[Track]) -> Vec<Track> {
    let mut waiting: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (i, t) in queue.iter().enumerate() {
        if i as isize > queue_index {
            waiting.insert(t.video_id.clone());
        }
    }
    let mut out = Vec::with_capacity(tracks.len());
    for t in tracks {
        if t.from_autoplay {
            if waiting.contains(&t.video_id) {
                continue;
            }
            waiting.insert(t.video_id.clone());
        }
        out.push(t.clone());
    }
    out
}

// ---------------------------------------------------------------------------
// Member

/// A joined device.
#[derive(Debug, Clone)]
pub struct Member {
    pub member_id: String,
    pub user_id: String,
    pub device_id: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub token: String,
    pub is_host: bool,
    pub connected: bool,
    pub joined_at_ms: i64,
    pub last_seen_ms: i64,
    pub control_budget: f64,
    pub control_budget_at_ms: i64,
    pub frame_budget: f64,
    pub frame_budget_at_ms: i64,
}

impl Member {
    pub fn to_wire(&self) -> serde_json::Value {
        serde_json::json!({
            "memberId": self.member_id,
            "userId": self.user_id,
            "displayName": self.display_name,
            "avatarUrl": self.avatar_url,
            "isHost": self.is_host,
            "connected": self.connected,
            "joinedAtMs": self.joined_at_ms,
            "lastSeenMs": self.last_seen_ms,
        })
    }
}

// ---------------------------------------------------------------------------
// Party

pub struct PartyInner {
    pub members: HashMap<String, Member>,
    pub playback: PlaybackState,
    pub max_members: i64,
    /// HostOnlyControl restricts every playback and queue action to the host.
    /// Deliberately on Party rather than on PlaybackState: it changes rarely and
    /// PlaybackState.ToWire rides the heartbeat to every device every few
    /// seconds. It travels with MaxMembers on the members frame instead, which
    /// is only sent when something about the membership actually changes.
    pub host_only_control: bool,
    pub created_at_ms: i64,
    pub touched_at_ms: i64,
    pub empty_since_ms: Option<i64>,
}

pub struct Party {
    pub code: String,
    pub inner: Mutex<PartyInner>,
}

pub fn new_party(code: &str) -> Party {
    new_party_with_max_members(code, config::max_members())
}

pub fn new_party_with_max_members(code: &str, max_members: i64) -> Party {
    let mut max_members = max_members;
    if !(2..=10).contains(&max_members) {
        max_members = 5;
    }
    let now = now_ms();
    Party {
        code: code.to_string(),
        inner: Mutex::new(PartyInner {
            members: HashMap::new(),
            playback: new_playback_state(),
            max_members,
            host_only_control: false,
            created_at_ms: now,
            touched_at_ms: now,
            empty_since_ms: Some(now),
        }),
    }
}

impl Party {
    pub fn lock(&self) -> std::sync::MutexGuard<'_, PartyInner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn touch(g: &mut PartyInner) {
        g.touched_at_ms = now_ms();
    }

    pub fn host(g: &PartyInner) -> Option<&Member> {
        g.members.values().find(|m| m.is_host)
    }

    /// Join creates a member, or returns the existing one when the device is
    /// already in the party.
    ///
    /// Rejoining has to prove it is the same device session: the device id is
    /// derived from the install and is not a secret, so anyone who learns it
    /// would otherwise be handed that member's token — host included. The
    /// token is deliberately *not* rotated on a successful rejoin: rotating it
    /// would make a retry after a lost response fail with the token the client
    /// still holds, leaving that device locked out until its stale member
    /// expires.
    pub fn join(
        g: &mut PartyInner,
        user_id: &str,
        device_id: &str,
        display_name: &str,
        avatar_url: Option<String>,
        rejoin_token: &str,
    ) -> PResult<Member> {
        let now = now_ms();
        let existing = g.members.values().find(|m| m.device_id == device_id).cloned();
        if let Some(mut m) = existing {
            let same = m.token.as_bytes().ct_eq(rejoin_token.as_bytes()).unwrap_u8() == 1;
            if !same {
                // Nothing is mutated on this path: a wrong or missing credential
                // must leave the membership exactly as it was.
                return Err(new_party_error(401, "rejoin_denied",
                    "This device is already in that party. Rejoin from the app it was joined from."));
            }
            m.display_name = display_name.to_string();
            m.avatar_url = avatar_url;
            m.user_id = user_id.to_string();
            m.last_seen_ms = now;
            let out = m.clone();
            g.members.insert(m.member_id.clone(), m);
            Party::touch(g);
            return Ok(out);
        }

        if g.members.len() as i64 >= g.max_members {
            return Err(new_party_error(409, "party_full",
                &format!("This party is full ({} devices).", g.max_members)));
        }

        let m = Member {
            member_id: random_hex(8),
            user_id: user_id.to_string(),
            device_id: device_id.to_string(),
            display_name: display_name.to_string(),
            avatar_url,
            token: random_token(24),
            is_host: g.members.is_empty(),
            connected: false,
            joined_at_ms: now,
            last_seen_ms: now,
            control_budget: config::control_rate_per_second(),
            control_budget_at_ms: now,
            frame_budget: config::frame_rate_per_second(),
            frame_budget_at_ms: now,
        };
        let out = m.clone();
        g.members.insert(m.member_id.clone(), m);
        Party::touch(g);
        Ok(out)
    }

    pub fn set_max_members(g: &mut PartyInner, member_is_host: bool, max_members: i64) -> PResult<()> {
        if !member_is_host {
            return Err(new_party_error(403, "host_only", "Only the host can change the party size."));
        }
        if !(2..=10).contains(&max_members) {
            return Err(new_party_error(422, "invalid_capacity", "Party size must be between 2 and 10."));
        }
        if max_members < g.members.len() as i64 {
            return Err(new_party_error(409, "party_too_small", "Party size cannot be smaller than the current member count."));
        }
        g.max_members = max_members;
        Party::touch(g);
        Ok(())
    }

    pub fn set_host_only_control(g: &mut PartyInner, member_is_host: bool, enabled: bool) -> PResult<()> {
        if !member_is_host {
            return Err(new_party_error(403, "host_only", "Only the host can change who controls the music."));
        }
        if g.host_only_control == enabled {
            return Ok(());
        }
        g.host_only_control = enabled;
        Party::touch(g);
        Ok(())
    }

    pub fn may_control(g: &PartyInner, member_is_host: bool) -> bool {
        !g.host_only_control || member_is_host
    }

    pub fn authenticate(g: &PartyInner, token: &str) -> PResult<Member> {
        for m in g.members.values() {
            let same = m.token.as_bytes().ct_eq(token.as_bytes()).unwrap_u8() == 1;
            if same {
                return Ok(m.clone());
            }
        }
        Err(new_party_error(401, "bad_token", "This device is not a member of that party."))
    }

    pub fn remove(g: &mut PartyInner, member_id: &str) -> Option<Member> {
        let m = g.members.remove(member_id)?;
        if m.is_host && !g.members.is_empty() {
            // HashMap iteration order is unspecified; Go also relies on map
            // iteration here, and both are equally arbitrary survivors.
            if let Some(next) = g.members.values_mut().next() {
                next.is_host = true;
            }
        }
        Party::touch(g);
        refresh_emptiness(g);
        Some(m)
    }

    pub fn spend_control_budget(member: &mut Member) -> bool {
        let now = now_ms();
        let mut elapsed_s = (now - member.control_budget_at_ms) as f64 / 1000.0;
        if elapsed_s < 0.0 {
            elapsed_s = 0.0;
        }
        member.control_budget += elapsed_s * config::control_rate_per_second();
        if member.control_budget > config::control_rate_per_second() {
            member.control_budget = config::control_rate_per_second();
        }
        member.control_budget_at_ms = now;
        if member.control_budget < 1.0 {
            return false;
        }
        member.control_budget -= 1.0;
        true
    }

    /// Limits every received WebSocket frame, not just controls. This prevents
    /// ping/sync frames from bypassing the control rate limit.
    pub fn spend_frame_budget(member: &mut Member) -> bool {
        let now = now_ms();
        let mut elapsed_s = (now - member.frame_budget_at_ms) as f64 / 1000.0;
        if elapsed_s < 0.0 {
            elapsed_s = 0.0;
        }
        member.frame_budget += elapsed_s * config::frame_rate_per_second();
        if member.frame_budget > config::frame_rate_per_second() {
            member.frame_budget = config::frame_rate_per_second();
        }
        member.frame_budget_at_ms = now;
        if member.frame_budget < 1.0 {
            return false;
        }
        member.frame_budget -= 1.0;
        true
    }

    pub fn mark_connected(g: &mut PartyInner, member_id: &str, connected: bool) {
        if let Some(m) = g.members.get_mut(member_id) {
            m.connected = connected;
            m.last_seen_ms = now_ms();
        }
        Party::touch(g);
        refresh_emptiness(g);
    }

    pub fn expired_members(g: &PartyInner, now: i64) -> Vec<Member> {
        g.members
            .values()
            .filter(|m| !m.connected && now - m.last_seen_ms > config::disconnect_grace_ms())
            .cloned()
            .collect()
    }

    pub fn is_expired(g: &PartyInner, now: i64) -> bool {
        if now - g.created_at_ms > config::party_max_age_ms() {
            return true;
        }
        match g.empty_since_ms {
            Some(e) => now - e > config::empty_party_ttl_ms(),
            None => false,
        }
    }

    pub fn to_wire(g: &PartyInner, code: &str) -> serde_json::Value {
        let now = now_ms();
        let mut members_list: Vec<&Member> = g.members.values().collect();
        members_list.sort_by_key(|m| m.joined_at_ms);
        let members_wire: Vec<serde_json::Value> = members_list.iter().map(|m| m.to_wire()).collect();

        serde_json::json!({
            "code": code,
            "createdAtMs": g.created_at_ms,
            "maxMembers": g.max_members,
            "hostOnlyControl": g.host_only_control,
            "members": members_wire,
            "playback": g.playback.to_wire(now),
            "queue": g.playback.queue_to_wire(),
            "serverMs": now,
        })
    }
}

fn refresh_emptiness(g: &mut PartyInner) {
    let any_conn = g.members.values().any(|m| m.connected);
    if any_conn {
        g.empty_since_ms = None;
    } else if g.empty_since_ms.is_none() {
        g.empty_since_ms = Some(now_ms());
    }
}

pub fn refresh_emptiness_mut(g: &mut PartyInner) {
    refresh_emptiness(g)
}

// ---------------------------------------------------------------------------
// PartyStore

/// All live parties in process memory.
pub struct PartyStore {
    parties: RwLock<HashMap<String, Arc<Party>>>,
}

use std::sync::Arc;

impl PartyStore {
    pub fn new() -> PartyStore {
        PartyStore { parties: RwLock::new(HashMap::new()) }
    }

    pub fn len(&self) -> usize {
        self.parties.read().unwrap().len()
    }

    /// The number of members across every live party. Parties are copied out
    /// first so no party lock is ever taken under the store lock.
    pub fn member_count(&self) -> usize {
        let parties: Vec<Arc<Party>> = self.parties.read().unwrap().values().cloned().collect();
        parties.iter().map(|p| p.lock().members.len()).sum()
    }

    pub fn create(&self) -> PResult<Arc<Party>> {
        self.create_with_limit(0)
    }

    /// Atomically rejects creation once the service-wide room limit is reached.
    /// A non-positive limit means unlimited (used by unit tests).
    pub fn create_with_limit(&self, max_parties: usize) -> PResult<Arc<Party>> {
        self.create_with_limits(max_parties, config::max_members())
    }

    pub fn create_with_limits(&self, max_parties: usize, max_members: i64) -> PResult<Arc<Party>> {
        let mut g = self.parties.write().unwrap();
        if max_parties > 0 && g.len() >= max_parties {
            return Err(new_party_error(503, "server_full", "The party server is busy. Please try again in a few minutes."));
        }
        for _ in 0..12 {
            let code = codes::new_code();
            if !g.contains_key(&code) {
                let p = Arc::new(new_party_with_max_members(&code, max_members));
                g.insert(code, p.clone());
                return Ok(p);
            }
        }
        Err(new_party_error(503, "code_exhausted", "Could not allocate a party code."))
    }

    pub fn get(&self, code: &str) -> PResult<Arc<Party>> {
        let norm = codes::normalise(code);
        let g = self.parties.read().unwrap();
        g.get(&norm)
            .cloned()
            .ok_or_else(|| new_party_error(404, "no_such_party", "No party with that code."))
    }

    pub fn find(&self, code: &str) -> Option<Arc<Party>> {
        let norm = codes::normalise(code);
        self.parties.read().unwrap().get(&norm).cloned()
    }

    pub fn remove_party(&self, code: &str) {
        self.parties.write().unwrap().remove(code);
    }

    pub fn all(&self) -> Vec<Arc<Party>> {
        self.parties.read().unwrap().values().cloned().collect()
    }

    pub fn sweep(&self, now: i64) -> Vec<Arc<Party>> {
        let mut g = self.parties.write().unwrap();
        let mut changed = Vec::new();
        let mut expired_codes = Vec::new();
        for (code, party) in g.iter() {
            let mut inner = party.lock();
            let gone = Party::expired_members(&inner, now);
            for m in &gone {
                Party::remove(&mut inner, &m.member_id);
            }
            let expired = Party::is_expired(&inner, now);
            drop(inner);
            if expired {
                expired_codes.push(code.clone());
                continue;
            }
            if !gone.is_empty() {
                changed.push(party.clone());
            }
        }
        for code in expired_codes {
            g.remove(&code);
        }
        changed
    }
}

impl Default for PartyStore {
    fn default() -> Self {
        Self::new()
    }
}

fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    getrandom::fill(&mut b).expect("OS CSPRNG unavailable");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn random_token(n: usize) -> String {
    random_hex(n)
}
