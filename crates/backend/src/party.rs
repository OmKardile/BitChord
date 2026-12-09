//! One party room, ported from `party/party.go`: members, playback state,
//! the queue with its limits and dedup rules, and the wire serialization.

use bitchord_shared::party::{PartyMember, PartyPlayback, PartyQueue, PartySnapshot, PartyTrack};
use rand::RngCore;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::clock;
use crate::codes;
use crate::config::config;

/// An error with an HTTP status code and wire error code.
#[derive(Debug, Clone)]
pub struct PartyError {
    pub status: u16,
    pub code: String,
    pub message: String,
}

impl PartyError {
    pub fn new(status: u16, code: &str, message: &str) -> Self {
        Self {
            status,
            code: code.to_string(),
            message: message.to_string(),
        }
    }
}

/// A song with the metadata needed for display and synchronization. Clamped
/// at the boundary exactly as the Go `TrackFromWire` clamps.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Track {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub thumbnail_url: Option<String>,
    pub duration_ms: Option<i64>,
    pub from_autoplay: bool,
}

impl Track {
    pub fn to_wire(&self) -> PartyTrack {
        PartyTrack {
            video_id: self.video_id.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            thumbnail_url: self.thumbnail_url.clone(),
            duration_ms: self.duration_ms,
            from_autoplay: self.from_autoplay,
        }
    }
}

/// Parses and clamps a track off a raw JSON object.
pub fn track_from_wire(raw: &serde_json::Value) -> Option<Track> {
    if !raw.is_object() {
        return None;
    }
    let video_id = raw.get("videoId").and_then(|v| v.as_str()).unwrap_or("");
    if video_id.is_empty() {
        return None;
    }
    let video_id = video_id.chars().take(128).collect::<String>();
    let title = raw
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .chars()
        .take(300)
        .collect();
    let artist = raw
        .get("artist")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .chars()
        .take(300)
        .collect();
    let thumb = raw
        .get("thumbnailUrl")
        .and_then(|v| v.as_str())
        .filter(|t| !t.is_empty())
        .map(|t| t.chars().take(1000).collect::<String>());
    let duration = raw
        .get("durationMs")
        .and_then(|v| v.as_f64())
        .filter(|d| *d > 0.0)
        .map(|d| d as i64);
    let from_autoplay = raw
        .get("fromAutoplay")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    Some(Track {
        video_id,
        title,
        artist,
        thumbnail_url: thumb,
        duration_ms: duration,
        from_autoplay,
    })
}

/// Playhead, playback mode, anchor timestamps, and queue sequencing.
#[derive(Debug, Default)]
pub struct PlaybackState {
    pub track: Option<Track>,
    pub queue: Vec<Track>,
    pub queue_index: i64,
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

impl PlaybackState {
    pub fn new() -> Self {
        let now = clock::now_ms();
        Self {
            queue: Vec::new(),
            queue_index: -1,
            anchor_ms: now,
            updated_at_ms: now,
            ..Default::default()
        }
    }

    pub fn position_at(&self, server_ms: i64) -> i64 {
        if !self.is_playing {
            return self.position_ms;
        }
        let mut elapsed = server_ms - self.anchor_ms;
        if elapsed < 0 {
            elapsed = 0;
        }
        let mut pos = self.position_ms + elapsed;
        if let Some(track) = &self.track {
            if let Some(duration) = track.duration_ms {
                if duration > 0 && pos > duration {
                    pos = duration;
                }
            }
        }
        pos
    }

    fn touch(&mut self, member_id: Option<&str>) {
        self.seq += 1;
        self.updated_by = member_id.map(str::to_string);
        self.updated_at_ms = clock::now_ms();
    }

    fn touch_queue(&mut self, member_id: Option<&str>) {
        self.queue_seq += 1;
        self.updated_by = member_id.map(str::to_string);
        self.updated_at_ms = clock::now_ms();
    }

    pub fn play(&mut self, member_id: Option<&str>, position_ms: Option<i64>) {
        let now = clock::now_ms();
        let mut start_at = self.position_at(now);
        if let Some(pos) = position_ms {
            start_at = pos;
        }
        if start_at < 0 {
            start_at = 0;
        }
        self.position_ms = start_at;
        self.is_playing = true;
        self.anchor_ms = now + config().play_lead_ms;
        self.touch(member_id);
    }

    pub fn pause(&mut self, member_id: Option<&str>, position_ms: Option<i64>) {
        let now = clock::now_ms();
        let mut pause_at = self.position_at(now);
        if let Some(pos) = position_ms {
            pause_at = pos;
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
        let lead = if self.is_playing { config().play_lead_ms } else { 0 };
        self.anchor_ms = clock::now_ms() + lead;
        self.touch(member_id);
    }

    pub fn set_track(
        &mut self,
        member_id: Option<&str>,
        track: Track,
        position_ms: i64,
        is_playing: bool,
        queue_index: Option<i64>,
        member_name: Option<&str>,
    ) {
        let is_playing = is_playing;
        self.track = Some(track);
        let position_ms = position_ms.max(0);
        self.position_ms = position_ms;
        self.is_playing = is_playing;
        let lead = if self.is_playing { config().play_lead_ms } else { 0 };
        self.anchor_ms = clock::now_ms() + lead;

        let track_video_id = self.track.as_ref().unwrap().video_id.clone();
        if let Some(qi) = queue_index {
            if qi >= 0
                && (qi as usize) < self.queue.len()
                && self.queue[qi as usize].video_id == track_video_id
            {
                self.queue_index = qi;
            } else {
                self.queue_index = nearest_index_of(&self.queue, &track_video_id, self.queue_index);
            }
        } else {
            self.queue_index = nearest_index_of(&self.queue, &track_video_id, self.queue_index);
        }

        self.started_by = member_id.map(str::to_string);
        self.started_by_name = member_name.map(str::to_string);
        self.touch(member_id);
    }

    pub fn set_queue(&mut self, member_id: Option<&str>, queue: Vec<Track>, mut queue_index: i64) {
        // The sender's own index wins when it names the playing track.
        if let Some(track) = &self.track {
            let names_playing = queue_index >= 0
                && (queue_index as usize) < queue.len()
                && queue[queue_index as usize].video_id == track.video_id;
            if !names_playing {
                queue_index = nearest_index_of(&queue, &track.video_id, queue_index);
            }
        }

        if queue_index >= 0 && (queue_index as usize) < queue.len() {
            let qi = queue_index as usize;
            let past_and_current = &queue[..qi + 1];
            let end_upcoming = (qi + 1 + config().max_upcoming_queue).min(queue.len());
            let upcoming = &queue[qi + 1..end_upcoming];
            let mut new_q = Vec::with_capacity(past_and_current.len() + upcoming.len());
            new_q.extend_from_slice(past_and_current);
            new_q.extend_from_slice(upcoming);
            self.queue = new_q;
            self.queue_index = queue_index;
        } else {
            let max_len = config().max_queue_length.min(queue.len());
            self.queue = queue[..max_len].to_vec();
            if queue_index >= 0 && (queue_index as usize) < self.queue.len() {
                self.queue_index = queue_index;
            } else {
                self.queue_index = -1;
            }
        }
        self.touch_queue(member_id);
    }

    pub fn add_upcoming(
        &mut self,
        member_id: Option<&str>,
        tracks: Vec<Track>,
        play_next: bool,
    ) -> Result<(), PartyError> {
        let current_upcoming = if self.queue_index >= 0 {
            (self.queue.len() as i64 - 1 - self.queue_index).max(0)
        } else {
            self.queue.len() as i64
        };
        let slots_left = config().max_upcoming_queue as i64 - current_upcoming;
        if slots_left <= 0 {
            return Err(PartyError::new(
                409,
                "queue_full",
                &format!("Queue is full (maximum {} upcoming songs).", config().max_upcoming_queue),
            ));
        }

        let to_add = without_queued_autoplay(&self.queue, self.queue_index, tracks);
        if to_add.is_empty() {
            // Every suggestion already waiting: nothing to do is not a refusal.
            return Ok(());
        }
        let to_add: Vec<Track> = if to_add.len() as i64 > slots_left {
            to_add[..slots_left as usize].to_vec()
        } else {
            to_add
        };
        if to_add.is_empty() {
            return Err(PartyError::new(422, "no_tracks", "Could not add track to queue."));
        }

        if play_next && self.queue_index >= 0 && (self.queue_index as usize) < self.queue.len() {
            let insert_at = self.queue_index as usize + 1;
            let mut new_q = Vec::with_capacity(self.queue.len() + to_add.len());
            new_q.extend_from_slice(&self.queue[..insert_at]);
            new_q.extend_from_slice(&to_add);
            new_q.extend_from_slice(&self.queue[insert_at..]);
            self.queue = new_q;
        } else {
            self.queue.extend(to_add);
        }
        self.touch_queue(member_id);
        Ok(())
    }

    pub fn remove_upcoming(&mut self, member_id: Option<&str>, video_id: &str) -> bool {
        let match_idx = self
            .queue
            .iter()
            .position(|t| t.video_id == video_id);
        let Some(match_idx) = match_idx else {
            return false;
        };
        if match_idx as i64 == self.queue_index {
            return false;
        }
        self.queue.remove(match_idx);
        if self.queue_index > match_idx as i64 {
            self.queue_index -= 1;
        }
        self.touch_queue(member_id);
        true
    }

    pub fn clear_upcoming(&mut self, member_id: Option<&str>) -> bool {
        if self.queue_index >= 0 {
            if self.queue.len() as i64 <= self.queue_index + 1 {
                return false;
            }
            let keep = (self.queue_index + 1) as usize;
            self.queue.truncate(keep);
        } else {
            if self.queue.is_empty() {
                return false;
            }
            self.queue.clear();
        }
        self.touch_queue(member_id);
        true
    }

    pub fn move_upcoming(
        &mut self,
        member_id: Option<&str>,
        from_idx: i64,
        to_idx: i64,
        video_id: &str,
    ) -> bool {
        let mut from_idx = from_idx;
        if !video_id.is_empty() {
            match self.queue.iter().position(|t| t.video_id == video_id) {
                Some(idx) => from_idx = idx as i64,
                None => return false,
            }
        }
        if from_idx < 0
            || from_idx >= self.queue.len() as i64
            || to_idx < 0
            || to_idx >= self.queue.len() as i64
        {
            return false;
        }
        if from_idx <= self.queue_index || to_idx <= self.queue_index {
            return false;
        }
        if from_idx == to_idx {
            return true;
        }
        let item = self.queue.remove(from_idx as usize);
        self.queue.insert(to_idx as usize, item);
        self.touch_queue(member_id);
        true
    }

    pub fn step(&mut self, member_id: Option<&str>, delta: i64, member_name: Option<&str>) -> bool {
        let target = self.queue_index + delta;
        if target < 0 || target >= self.queue.len() as i64 {
            return false;
        }
        let track = self.queue[target as usize].clone();
        self.set_track(member_id, track, 0, true, Some(target), member_name);
        true
    }

    /// Changes the party-wide AutoPlay choice. It belongs to playback state so
    /// a replacement AutoPlay supplier can continue after the host leaves.
    pub fn set_autoplay(&mut self, member_id: Option<&str>, enabled: bool) {
        if self.autoplay_enabled == enabled {
            return;
        }
        self.autoplay_enabled = enabled;
        self.updated_by = member_id.map(str::to_string);
        self.updated_at_ms = clock::now_ms();
    }

    pub fn to_wire(&self, server_ms: i64) -> PartyPlayback {
        PartyPlayback {
            seq: self.seq,
            track: self.track.as_ref().map(|t| t.to_wire()),
            queue_seq: self.queue_seq,
            queue_length: self.queue.len(),
            queue_index: self.queue_index,
            is_playing: self.is_playing,
            position_ms: self.position_ms,
            anchor_ms: self.anchor_ms,
            effective_position_ms: self.position_at(server_ms),
            updated_by: self.updated_by.clone(),
            started_by: self.started_by.clone(),
            started_by_name: self.started_by_name.clone(),
            autoplay_enabled: self.autoplay_enabled,
            updated_at_ms: self.updated_at_ms,
        }
    }

    pub fn queue_to_wire(&self) -> PartyQueue {
        PartyQueue {
            seq: self.queue_seq,
            index: self.queue_index,
            items: self.queue.iter().map(|t| t.to_wire()).collect(),
        }
    }
}

/// Finds `video_id` in `queue` closest to `around`: the slot right after it
/// first (the queue moving on), then the one before it, then the nearest copy
/// either way. A queue can hold one track twice.
pub fn nearest_index_of(queue: &[Track], video_id: &str, around: i64) -> i64 {
    if around + 1 >= 0
        && ((around + 1) as usize) < queue.len()
        && queue[(around + 1) as usize].video_id == video_id
    {
        return around + 1;
    }
    if around - 1 >= 0
        && ((around - 1) as usize) < queue.len()
        && queue[(around - 1) as usize].video_id == video_id
    {
        return around - 1;
    }
    let mut best: i64 = -1;
    let mut best_distance: i64 = 0;
    for (i, item) in queue.iter().enumerate() {
        if item.video_id != video_id {
            continue;
        }
        let mut distance = i as i64 - around;
        if distance < 0 {
            // Behind the needle costs a little more than ahead of it.
            distance = -distance * 2 + 1;
        }
        if best == -1 || distance < best_distance {
            best = i as i64;
            best_distance = distance;
        }
    }
    best
}

/// Drops AutoPlay suggestions already waiting after the current track, or
/// repeated within the batch. Tracks somebody queued by hand are never
/// filtered: queueing a song twice is allowed.
fn without_queued_autoplay(queue: &[Track], queue_index: i64, tracks: Vec<Track>) -> Vec<Track> {
    let mut waiting: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut i = queue_index + 1;
    while i >= 0 && (i as usize) < queue.len() {
        waiting.insert(queue[i as usize].video_id.clone());
        i += 1;
    }
    let mut out = Vec::with_capacity(tracks.len());
    for t in tracks {
        let from_autoplay = t.from_autoplay;
        let id = t.video_id.clone();
        if from_autoplay {
            if waiting.contains(id.as_str()) {
                continue;
            }
            waiting.insert(id.as_str().to_string());
        }
        out.push(t);
    }
    out
}

/// One joined device.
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
    pub fn to_wire(&self) -> PartyMember {
        PartyMember {
            member_id: self.member_id.clone(),
            user_id: self.user_id.clone(),
            display_name: self.display_name.clone(),
            avatar_url: self.avatar_url.clone(),
            is_host: self.is_host,
            connected: self.connected,
            joined_at_ms: self.joined_at_ms,
            last_seen_ms: self.last_seen_ms,
        }
    }
}

/// One party: members and playback state for a single room code. Interior
/// mutability over a `Mutex`, like the Go struct's `sync.Mutex`.
pub struct Party {
    pub code: String,
    inner: Mutex<PartyInner>,
}

#[derive(Debug)]
pub struct PartyInner {
    pub members: HashMap<String, Member>,
    pub playback: PlaybackState,
    pub max_members: usize,
    /// Restricts every playback and queue action to the host. Deliberately on
    /// Party rather than PlaybackState: it changes rarely and the playback
    /// wire frame rides the heartbeat to every device every few seconds.
    pub host_only_control: bool,
    pub created_at_ms: i64,
    pub touched_at_ms: i64,
    pub empty_since_ms: Option<i64>,
}

impl Party {
    pub fn new(code: String) -> Self {
        Self::with_max_members(code, config().max_members as usize)
    }

    pub fn with_max_members(code: String, mut max_members: usize) -> Self {
        if !(2..=10).contains(&max_members) {
            max_members = 5;
        }
        let now = clock::now_ms();
        Self {
            code,
            inner: Mutex::new(PartyInner {
                members: HashMap::new(),
                playback: PlaybackState::new(),
                max_members,
                host_only_control: false,
                created_at_ms: now,
                touched_at_ms: now,
                empty_since_ms: Some(now),
            }),
        }
    }

    pub fn with_arc(code: String, max_members: usize) -> Arc<Self> {
        Arc::new(Self::with_max_members(code, max_members))
    }

    /// Runs `f` with the party locked, like Go's `p.Lock(); ...; p.Unlock()`.
    pub fn with<R>(&self, f: impl FnOnce(&mut PartyInner) -> R) -> R {
        let mut guard = self.inner.lock().unwrap();
        f(&mut guard)
    }
}

impl PartyInner {
    pub fn touch(&mut self) {
        self.touched_at_ms = clock::now_ms();
    }

    pub fn host(&self) -> Option<&Member> {
        self.members.values().find(|m| m.is_host)
    }

    /// Creates a member, or returns the existing one when the device is
    /// already in the party. Rejoining has to prove it is the same device
    /// session with the token issued when the membership was created; the
    /// token is deliberately *not* rotated on a successful rejoin, so retry
    /// after a lost response still works.
    pub fn join(
        &mut self,
        user_id: String,
        device_id: String,
        display_name: String,
        avatar_url: Option<String>,
        rejoin_token: &str,
    ) -> Result<Member, PartyError> {
        let now = clock::now_ms();
        // Rejoining device check.
        let mut rejoined: Option<Member> = None;
        let mut denied = false;
        for m in self.members.values_mut() {
            if m.device_id == device_id {
                if !constant_time_eq(&m.token, rejoin_token) {
                    denied = true;
                    break;
                }
                m.display_name = display_name.clone();
                m.avatar_url = avatar_url.clone();
                m.user_id = user_id.clone();
                m.last_seen_ms = now;
                rejoined = Some(m.clone());
                break;
            }
        }
        if denied {
            return Err(PartyError::new(
                401,
                "rejoin_denied",
                "This device is already in that party. Rejoin from the app it was joined from.",
            ));
        }
        if let Some(m) = rejoined {
            self.touch();
            return Ok(m);
        }

        if self.members.len() >= self.max_members {
            return Err(PartyError::new(
                409,
                "party_full",
                &format!("This party is full ({} devices).", self.max_members),
            ));
        }

        let member = Member {
            member_id: random_hex(8),
            user_id,
            device_id,
            display_name,
            avatar_url,
            token: random_hex(24),
            is_host: self.members.is_empty(),
            connected: false,
            joined_at_ms: now,
            last_seen_ms: now,
            control_budget: config().control_rate_per_second,
            control_budget_at_ms: now,
            frame_budget: config().frame_rate_per_second,
            frame_budget_at_ms: now,
        };
        let member_id = member.member_id.clone();
        self.members.insert(member_id.clone(), member.clone());
        self.touch();
        Ok(member)
    }

    pub fn set_max_members(&mut self, member: &Member, max_members: usize) -> Result<(), PartyError> {
        if !member.is_host {
            return Err(PartyError::new(403, "host_only", "Only the host can change the party size."));
        }
        if !(2..=10).contains(&max_members) {
            return Err(PartyError::new(422, "invalid_capacity", "Party size must be between 2 and 10."));
        }
        if max_members < self.members.len() {
            return Err(PartyError::new(409, "party_too_small", "Party size cannot be smaller than the current member count."));
        }
        self.max_members = max_members;
        self.touch();
        Ok(())
    }

    /// Restricts the music to the host, or hands it back to everyone.
    pub fn set_host_only_control(&mut self, member: &Member, enabled: bool) -> Result<(), PartyError> {
        if !member.is_host {
            return Err(PartyError::new(403, "host_only", "Only the host can change who controls the music."));
        }
        if self.host_only_control == enabled {
            return Ok(());
        }
        self.host_only_control = enabled;
        self.touch();
        Ok(())
    }

    /// Whether this member is allowed to drive playback and the queue right
    /// now. The host always may; everyone else may until the host says
    /// otherwise.
    pub fn may_control(&self, member: &Member) -> bool {
        !self.host_only_control || member.is_host
    }

    pub fn authenticate(&self, token: &str) -> Result<&Member, PartyError> {
        for m in self.members.values() {
            if constant_time_eq(&m.token, token) {
                return Ok(m);
            }
        }
        Err(PartyError::new(401, "bad_token", "This device is not a member of that party."))
    }

    /// Removes a member; the host role passes on when the host leaves rather
    /// than ending the party.
    pub fn remove(&mut self, member_id: &str) -> Option<Member> {
        let m = self.members.remove(member_id)?;
        if m.is_host && !self.members.is_empty() {
            // Pass host to the earliest-joined remaining member (Go iterates
            // the map and takes whichever comes first; picking the earliest
            // joiner is deterministic and fair).
            let next_id = self
                .members
                .iter()
                .min_by_key(|(_, m)| m.joined_at_ms)
                .map(|(id, _)| id.clone())
                .unwrap();
            if let Some(next) = self.members.get_mut(&next_id) {
                next.is_host = true;
            }
        }
        self.touch();
        self.refresh_emptiness();
        Some(m)
    }

    /// Token-bucket rate limit for control actions.
    pub fn spend_control_budget(&mut self, member: &mut Member) -> bool {
        let now = clock::now_ms();
        let allowed = spend_budget(
            &mut member.control_budget,
            &mut member.control_budget_at_ms,
            now,
            config().control_rate_per_second,
        );
        allowed
    }

    /// Limits every received WebSocket frame, not just controls: ping/sync
    /// frames cannot bypass the control rate limit.
    pub fn spend_frame_budget(&mut self, member: &mut Member) -> bool {
        let now = clock::now_ms();
        spend_budget(
            &mut member.frame_budget,
            &mut member.frame_budget_at_ms,
            now,
            config().frame_rate_per_second,
        )
    }

    pub fn mark_connected(&mut self, member_id: &str, connected: bool) {
        if let Some(m) = self.members.get_mut(member_id) {
            m.connected = connected;
            m.last_seen_ms = clock::now_ms();
        }
        self.touch();
        self.refresh_emptiness();
    }

    fn refresh_emptiness(&mut self) {
        let any_conn = self.members.values().any(|m| m.connected);
        if any_conn {
            self.empty_since_ms = None;
        } else if self.empty_since_ms.is_none() {
            self.empty_since_ms = Some(clock::now_ms());
        }
    }

    pub fn expired_members(&self, now: i64) -> Vec<String> {
        self.members
            .values()
            .filter(|m| !m.connected && now - m.last_seen_ms > config().disconnect_grace_ms)
            .map(|m| m.member_id.clone())
            .collect()
    }

    pub fn is_expired(&self, now: i64) -> bool {
        if now - self.created_at_ms > config().party_max_age_ms {
            return true;
        }
        if let Some(empty_since) = self.empty_since_ms {
            return now - empty_since > config().empty_party_ttl_ms;
        }
        false
    }

    pub fn to_wire(&self) -> PartySnapshot {
        let now = clock::now_ms();
        let mut members: Vec<&Member> = self.members.values().collect();
        members.sort_by_key(|m| m.joined_at_ms);
        PartySnapshot {
            code: String::new(), // filled by the caller, which knows it
            created_at_ms: self.created_at_ms,
            max_members: self.max_members as u32,
            host_only_control: self.host_only_control,
            members: members.iter().map(|m| m.to_wire()).collect(),
            playback: self.playback.to_wire(now),
            queue: self.playback.queue_to_wire(),
            server_ms: now,
        }
    }
}

/// Constant-time comparison, like Go's `crypto/subtle.ConstantTimeCompare`.
fn constant_time_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn random_hex(n: usize) -> String {
    let mut bytes = vec![0u8; n];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// One token bucket: refills with `rate` per second, capped at `rate`,
/// spends one unit when at least a full unit is available.
pub fn spend_budget(budget: &mut f64, at_ms: &mut i64, now: i64, rate: f64) -> bool {
    let mut elapsed_s = (now - *at_ms) as f64 / 1000.0;
    if elapsed_s < 0.0 {
        elapsed_s = 0.0;
    }
    *budget += elapsed_s * rate;
    if *budget > rate {
        *budget = rate;
    }
    *at_ms = now;
    if *budget < 1.0 {
        return false;
    }
    *budget -= 1.0;
    true
}

/// All live parties in process memory.
pub struct PartyStore {
    parties: Mutex<HashMap<String, Arc<Party>>>,
}

impl Default for PartyStore {
    fn default() -> Self {
        Self::new()
    }
}

impl PartyStore {
    pub fn new() -> Self {
        Self {
            parties: Mutex::new(HashMap::new()),
        }
    }

    pub fn len(&self) -> usize {
        self.parties.lock().unwrap().len()
    }

    /// The number of members across every live party. Parties are copied out
    /// first so no party lock is ever taken under the store lock.
    pub fn member_count(&self) -> usize {
        let parties: Vec<Arc<Party>> = self.parties.lock().unwrap().values().cloned().collect();
        parties
            .iter()
            .map(|p| p.with(|inner| inner.members.len()))
            .sum()
    }

    /// Atomically rejects creation once the service-wide room limit is
    /// reached. A limit of 0 means unlimited (used by unit tests).
    pub fn create(&self, max_parties: usize, max_members: usize) -> Result<Arc<Party>, PartyError> {
        let mut parties = self.parties.lock().unwrap();
        if max_parties > 0 && parties.len() >= max_parties {
            return Err(PartyError::new(503, "server_full", "The party server is busy. Please try again in a few minutes."));
        }
        for _ in 0..12 {
            let code = codes::new_code();
            if !parties.contains_key(&code) {
                let party = Party::with_arc(code.clone(), max_members);
                parties.insert(code, party.clone());
                return Ok(party);
            }
        }
        Err(PartyError::new(503, "code_exhausted", "Could not allocate a party code."))
    }

    pub fn get(&self, code: &str) -> Result<Arc<Party>, PartyError> {
        let norm = codes::normalise(code);
        let parties = self.parties.lock().unwrap();
        parties
            .get(&norm)
            .cloned()
            .ok_or_else(|| PartyError::new(404, "no_such_party", "No party with that code."))
    }

    pub fn find(&self, code: &str) -> Option<Arc<Party>> {
        let norm = codes::normalise(code);
        self.parties.lock().unwrap().get(&norm).cloned()
    }

    pub fn drop(&self, code: &str) {
        self.parties.lock().unwrap().remove(code);
    }

    pub fn all(&self) -> Vec<Arc<Party>> {
        self.parties.lock().unwrap().values().cloned().collect()
    }

    /// Drops members whose grace period outlived their socket, then parties
    /// that expired. Returns the parties whose membership changed.
    pub fn sweep(&self, now: i64) -> Vec<Arc<Party>> {
        let mut parties = self.parties.lock().unwrap();
        let mut changed = Vec::new();
        let mut expired = Vec::new();
        for (code, party) in parties.iter() {
            let (gone, is_expired) = party.with(|inner| {
                let gone = inner.expired_members(now);
                for id in &gone {
                    inner.remove(id);
                }
                (gone, inner.is_expired(now))
            });
            if is_expired {
                expired.push(code.clone());
            } else if !gone.is_empty() {
                changed.push(party.clone());
            }
        }
        for code in expired {
            parties.remove(&code);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(name: &str) -> Member {
        Member {
            member_id: format!("m-{name}"),
            user_id: "u".into(),
            device_id: format!("d-{name}"),
            display_name: name.into(),
            avatar_url: None,
            token: "tok".into(),
            is_host: false,
            connected: false,
            joined_at_ms: 0,
            last_seen_ms: 0,
            control_budget: 100.0,
            control_budget_at_ms: 0,
            frame_budget: 100.0,
            frame_budget_at_ms: 0,
        }
    }

    #[test]
    fn track_clamping() {
        let raw = serde_json::json!({
            "videoId": "x".repeat(200),
            "title": "t".repeat(400),
            "artist": "a",
            "thumbnailUrl": "https://img",
            "durationMs": 123.0,
            "fromAutoplay": true
        });
        let t = track_from_wire(&raw).unwrap();
        assert_eq!(t.video_id.len(), 128);
        assert_eq!(t.title.len(), 300);
        assert_eq!(t.duration_ms, Some(123));
        assert!(t.from_autoplay);
        assert!(track_from_wire(&serde_json::json!({})).is_none());
    }

    #[test]
    fn position_at_respects_anchor_and_duration() {
        let mut p = PlaybackState::new();
        p.position_ms = 10_000;
        p.anchor_ms = 100_000;
        p.is_playing = true;
        assert_eq!(p.position_at(100_500), 10_500);
        // Before the anchor (the play lead): holds at the position.
        assert_eq!(p.position_at(99_000), 10_000);
        p.track = Some(Track {
            duration_ms: Some(12_000),
            ..Default::default()
        });
        assert_eq!(p.position_at(120_000), 12_000);
        p.is_playing = false;
        assert_eq!(p.position_at(120_000), 10_000);
    }

    #[test]
    fn nearest_index_prefers_the_next_slot() {
        let t = |id: &str| Track {
            video_id: id.into(),
            ..Default::default()
        };
        let queue = vec![t("a"), t("b"), t("x"), t("b")];
        // Playing at index 1 ("b"), track "x" is at 2: nearest ahead.
        assert_eq!(nearest_index_of(&queue, "x", 1), 2);
        // Track "b" appears at 1 and 3; from index 2 the next slot wins.
        assert_eq!(nearest_index_of(&queue, "b", 2), 3);
        // From the top, the first copy.
        assert_eq!(nearest_index_of(&queue, "b", -1), 1);
        assert_eq!(nearest_index_of(&queue, "zzz", 0), -1);
    }

    #[test]
    fn autoplay_dedup_in_add() {
        let t = |id: &str, auto: bool| Track {
            video_id: id.into(),
            from_autoplay: auto,
            ..Default::default()
        };
        let mut p = PlaybackState::new();
        p.queue = vec![t("now", false), t("w1", true)];
        p.queue_index = 0;
        // w1 is already waiting: dropped. w2 is new: kept.
        p.add_upcoming(None, vec![t("w1", true), t("w2", true)], false).unwrap();
        let ids: Vec<&str> = p.queue.iter().map(|t| t.video_id.as_str()).collect();
        assert_eq!(ids, vec!["now", "w1", "w2"]);
        // A hand-queued duplicate is allowed.
        p.add_upcoming(None, vec![t("w1", false)], false).unwrap();
        assert_eq!(p.queue.len(), 4);
    }

    #[test]
    fn join_rejoin_and_full() {
        let party = Party::with_max_members("ABC234".into(), 2);
        party.with(|inner| {
            let m = inner
                .join("u1".into(), "dev1".into(), "Alice".into(), None, "")
                .unwrap();
            assert!(m.is_host);
            let token = m.token.clone();
            // Wrong rejoin token is refused, nothing mutated.
            assert!(inner
                .join("u1".into(), "dev1".into(), "Alice".into(), None, "wrong")
                .is_err());
            // Right token returns the same member.
            let again = inner
                .join("u1".into(), "dev1".into(), "Alice".into(), None, &token)
                .unwrap();
            assert_eq!(again.member_id, m.member_id);
            inner
                .join("u2".into(), "dev2".into(), "Bob".into(), None, "")
                .unwrap();
            // Full at 2.
            assert!(inner
                .join("u3".into(), "dev3".into(), "Carol".into(), None, "")
                .is_err());
        });
    }

    #[test]
    fn host_passes_on_when_removed() {
        let party = Party::with_max_members("ABC234".into(), 5);
        party.with(|inner| {
            let host = inner.join("u".into(), "d1".into(), "H".into(), None, "").unwrap().clone();
            inner.join("u".into(), "d2".into(), "M".into(), None, "").unwrap();
            inner.remove(&host.member_id);
            let new_host = inner.host().unwrap();
            assert_eq!(new_host.device_id, "d2");
        });
    }

    #[test]
    fn constant_time_compare() {
        assert!(constant_time_eq("abc", "abc"));
        assert!(!constant_time_eq("abc", "abd"));
        assert!(!constant_time_eq("abc", "abcd"));
    }
}
