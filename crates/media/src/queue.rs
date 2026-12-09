//! The queue coordinator with its tiers and its edit-as-shuffle model,
//! ported from `QueueCoordinator.kt` and `QueueShuffle.kt`.
//!
//! Shuffle is an edit to the queue, not a playback mode: toggling it here
//! rearranges the queue itself and leaves playback strictly sequential —
//! what the queue shows is what plays, in that order. The order the queue
//! was in beforehand is kept so the toggle can be undone. User-queued tracks
//! are never shuffled: they reflect deliberate user intent and stay pinned
//! at the front.

use bitchord_shared::model::{QueueTier, Song};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

/// One entry in the live queue: the song plus its immutable entry id.
#[derive(Debug, Clone)]
pub struct QueueEntry {
    pub song: Song,
    /// Unique, immutable identity assigned when this track enters the queue.
    pub entry_id: String,
    pub tier: QueueTier,
}

fn new_entry_id() -> String {
    use rand::RngCore;
    let mut bytes = [0u8; 8];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:08b}")).collect()
}

/// The queue coordinator: the ordered queue, the position in it, and the
/// shuffle/repeat state, with every edit expressed as a queue transformation.
pub struct QueueCoordinator {
    entries: Vec<QueueEntry>,
    index: i64,
    repeat: RepeatMode,
    /// Entry ids in their pre-shuffle order. Empty while shuffle is off.
    pre_shuffle_order: Vec<String>,
    shuffled: bool,
    history: Vec<String>,
}

impl Default for QueueCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl QueueCoordinator {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            index: -1,
            repeat: RepeatMode::Off,
            pre_shuffle_order: Vec::new(),
            shuffled: false,
            history: Vec::new(),
        }
    }

    // ---- Queries ----------------------------------------------------------

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn index(&self) -> i64 {
        self.index
    }

    pub fn current(&self) -> Option<&QueueEntry> {
        self.entries.get(self.index as usize)
    }

    pub fn current_song(&self) -> Option<&Song> {
        self.current().map(|e| &e.song)
    }

    pub fn entries(&self) -> &[QueueEntry] {
        &self.entries
    }

    pub fn repeat_mode(&self) -> RepeatMode {
        self.repeat
    }

    pub fn is_shuffled(&self) -> bool {
        self.shuffled
    }

    pub fn history(&self) -> &[String] {
        &self.history
    }

    /// The user-queue section: entries explicitly queued, in order.
    pub fn user_queue(&self) -> Vec<&QueueEntry> {
        self.entries
            .iter()
            .filter(|e| e.tier == QueueTier::UserQueue)
            .collect()
    }

    // ---- Setting the queue ------------------------------------------------

    /// Sets a context queue (an album or playlist) and starts at `start_at`.
    pub fn set_context(&mut self, songs: Vec<Song>, start_at: usize) {
        self.entries = songs
            .into_iter()
            .map(|song| QueueEntry {
                entry_id: new_entry_id(),
                tier: song.queue_tier,
                song,
            })
            .collect();
        self.index = if self.entries.is_empty() {
            -1
        } else {
            start_at.min(self.entries.len() - 1) as i64
        };
        self.pre_shuffle_order.clear();
        self.shuffled = false;
        self.record_history();
    }

    /// Adds to the explicit user queue ("Play Next" inserts after the current
    /// track's user-queue run; "Add to Queue" appends at its end).
    pub fn play_next(&mut self, song: Song) {
        let entry = QueueEntry {
            entry_id: new_entry_id(),
            tier: QueueTier::UserQueue,
            song,
        };
        // Insert after the current track (and after any contiguous user-queue
        // run that starts there), so user-queue order is preserved.
        let mut insert_at = (self.index + 1).max(0) as usize;
        while insert_at < self.entries.len()
            && self.entries[insert_at].tier == QueueTier::UserQueue
        {
            insert_at += 1;
        }
        if self.entries.is_empty() {
            self.index = 0;
        }
        self.entries.insert(insert_at, entry);
    }

    pub fn add_to_queue(&mut self, song: Song) {
        let entry = QueueEntry {
            entry_id: new_entry_id(),
            tier: QueueTier::UserQueue,
            song,
        };
        if self.entries.is_empty() {
            self.index = 0;
        }
        self.entries.push(entry);
    }

    /// Removes one entry by entry id.
    pub fn remove(&mut self, entry_id: &str) -> bool {
        let Some(pos) = self.entries.iter().position(|e| e.entry_id == entry_id) else {
            return false;
        };
        self.entries.remove(pos);
        if (pos as i64) < self.index {
            self.index -= 1;
        } else if pos as i64 == self.index {
            // Removing the playing track: the next one slides into its place.
            if self.index >= self.entries.len() as i64 {
                self.index = self.entries.len() as i64 - 1;
            }
        }
        true
    }

    /// Clears the upcoming part of the user queue.
    pub fn clear_user_queue(&mut self) {
        self.entries.retain(|e| e.tier != QueueTier::UserQueue || {
            // keep the current one
            false
        });
        // The simple form: remove all user-queue entries.
        let before = self.entries.len();
        self.entries.retain(|e| e.tier != QueueTier::UserQueue);
        let removed = before - self.entries.len();
        if removed > 0 && self.entries.is_empty() {
            self.index = -1;
        }
    }

    /// Moves an entry within the upcoming queue (drag and drop).
    pub fn move_entry(&mut self, entry_id: &str, to_index: usize) -> bool {
        let Some(from) = self.entries.iter().position(|e| e.entry_id == entry_id) else {
            return false;
        };
        if to_index >= self.entries.len() {
            return false;
        }
        if from == to_index {
            return true;
        }
        // Either end reaching into the played section (at or before the
        // current entry) rejects the move.
        if (from as i64) <= self.index || (to_index as i64) <= self.index {
            return false;
        }
        let entry = self.entries.remove(from);
        self.entries.insert(to_index, entry);
        // Adjust the index for the shift.
        if from < to_index {
            if from as i64 <= self.index && self.index < to_index as i64 {
                self.index -= 1;
            }
        } else if to_index < from {
            if to_index as i64 <= self.index && self.index < from as i64 {
                self.index += 1;
            }
        }
        true
    }

    // ---- Transport --------------------------------------------------------

    pub fn next(&mut self) -> Option<&QueueEntry> {
        if self.entries.is_empty() {
            return None;
        }
        match self.repeat {
            RepeatMode::One => {
                // Stay on the same track.
                return self.current();
            }
            RepeatMode::All => {
                self.index = (self.index + 1) % self.entries.len() as i64;
            }
            RepeatMode::Off => {
                if self.index + 1 >= self.entries.len() as i64 {
                    return None;
                }
                self.index += 1;
            }
        }
        self.record_history();
        self.current()
    }

    /// Back within the same track restarts it after this many seconds
    /// (the web player's BACK_RESTARTS_AFTER_SEC).
    pub const BACK_RESTARTS_AFTER_SEC: f64 = 3.0;

    pub fn previous(&mut self, position_seconds: f64) -> Option<&QueueEntry> {
        if self.entries.is_empty() {
            return None;
        }
        if position_seconds > Self::BACK_RESTARTS_AFTER_SEC || self.index == 0 {
            // Restart the current track (or it is the first anyway).
            return self.current();
        }
        self.index -= 1;
        self.record_history();
        self.current()
    }

    pub fn skip_to(&mut self, entry_id: &str) -> bool {
        let Some(pos) = self.entries.iter().position(|e| e.entry_id == entry_id) else {
            return false;
        };
        self.index = pos as i64;
        self.record_history();
        true
    }

    pub fn set_repeat(&mut self, repeat: RepeatMode) {
        self.repeat = repeat;
    }

    pub fn cycle_repeat(&mut self) -> RepeatMode {
        self.repeat = match self.repeat {
            RepeatMode::Off => RepeatMode::All,
            RepeatMode::All => RepeatMode::One,
            RepeatMode::One => RepeatMode::Off,
        };
        self.repeat
    }

    // ---- Shuffle ----------------------------------------------------------

    /// Toggles shuffle as a queue rearrangement. Context and autoplay tracks
    /// are shuffled among themselves from the current position onward;
    /// user-queued tracks stay pinned. The pre-shuffle order is kept so the
    /// toggle can be undone.
    pub fn toggle_shuffle(&mut self) -> bool {
        if self.shuffled {
            self.unshuffle();
            return false;
        }
        self.shuffle();
        true
    }

    fn shuffle(&mut self) {
        use rand::seq::SliceRandom;
        self.pre_shuffle_order = self.entries.iter().map(|e| e.entry_id.clone()).collect();
        let current_id = self.current().map(|e| e.entry_id.clone());
        // Split off the head (everything up to and including the current
        // entry) and the user-queue run that follows it; shuffle the rest.
        let head_len = (self.index + 1).max(0) as usize;
        let mut head: Vec<QueueEntry> = self.entries.drain(..head_len.min(self.entries.len())).collect();
        let rest_is_user_queue = |e: &QueueEntry| e.tier == QueueTier::UserQueue;
        let pinned: Vec<QueueEntry> = {
            let mut taken: Vec<QueueEntry> = Vec::new();
            while self
                .first()
                .map(rest_is_user_queue)
                .unwrap_or(false)
            {
                taken.push(self.entries.remove(0));
            }
            taken
        };
        self.entries.shuffle(&mut rand::rngs::OsRng);
        // Reassemble: head, pinned user queue, shuffled remainder.
        let mut reassembled = head;
        reassembled.extend(pinned);
        reassembled.extend(self.entries.drain(..));
        self.entries = reassembled;
        // Restore the current index.
        if let Some(id) = current_id {
            self.index = self
                .entries
                .iter()
                .position(|e| e.entry_id == id)
                .map(|p| p as i64)
                .unwrap_or(-1);
        }
        self.shuffled = true;
    }

    fn first(&self) -> Option<&QueueEntry> {
        self.entries.first()
    }

    fn unshuffle(&mut self) {
        if self.pre_shuffle_order.is_empty() {
            self.shuffled = false;
            return;
        }
        let current_id = self.current().map(|e| e.entry_id.clone());
        let mut by_id: HashMap<String, QueueEntry> = HashMap::with_capacity(self.entries.len());
        for e in self.entries.drain(..) {
            by_id.insert(e.entry_id.clone(), e);
        }
        let mut restored: Vec<QueueEntry> = Vec::with_capacity(self.pre_shuffle_order.len());
        for id in &self.pre_shuffle_order {
            if let Some(e) = by_id.remove(id) {
                restored.push(e);
            }
        }
        // Any entries added while shuffled go at the end, in order.
        restored.extend(by_id.into_values());
        self.entries = restored;
        self.pre_shuffle_order.clear();
        if let Some(id) = current_id {
            self.index = self
                .entries
                .iter()
                .position(|e| e.entry_id == id)
                .map(|p| p as i64)
                .unwrap_or(-1);
        }
        self.shuffled = false;
    }

    fn record_history(&mut self) {
        if let Some(entry) = self.current() {
            let id = entry.entry_id.clone();
            if self.history.last() != Some(&id) {
                self.history.push(id);
                if self.history.len() > 500 {
                    self.history.remove(0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bitchord_shared::model::Song;

    fn song(id: &str) -> Song {
        Song {
            video_id: id.into(),
            title: format!("Song {id}"),
            artist: "Artist".into(),
            ..Default::default()
        }
    }

    fn ids(q: &QueueCoordinator) -> Vec<String> {
        q.entries()
            .iter()
            .map(|e| e.song.video_id.clone())
            .collect()
    }

    #[test]
    fn context_queue_and_next() {
        let mut q = QueueCoordinator::new();
        let songs: Vec<Song> = (0..5).map(|i| song(&format!("s{i}"))).collect();
        q.set_context(songs, 0);
        assert_eq!(q.index(), 0);
        assert_eq!(q.current_song().unwrap().video_id, "s0");
        q.next();
        assert_eq!(q.current_song().unwrap().video_id, "s1");
        q.previous(0.0);
        assert_eq!(q.current_song().unwrap().video_id, "s0");
        q.previous(0.0); // at the head: stays
        assert_eq!(q.current_song().unwrap().video_id, "s0");
        q.previous(1.0); // before 3s: restarts
        assert_eq!(q.current_song().unwrap().video_id, "s0");
    }

    #[test]
    fn repeat_all_wraps_and_one_holds() {
        let mut q = QueueCoordinator::new();
        q.set_context((0..3).map(|i| song(&format!("s{i}"))).collect(), 2);
        q.set_repeat(RepeatMode::All);
        q.next();
        assert_eq!(q.current_song().unwrap().video_id, "s0"); // wrapped
        q.set_repeat(RepeatMode::One);
        q.next();
        assert_eq!(q.current_song().unwrap().video_id, "s0"); // held
        q.set_repeat(RepeatMode::Off);
        let none = q.next().is_none();
        assert!(!none); // index 0 of 3 with off still has room
        for _ in 0..2 {
            q.next();
        }
        assert!(q.next().is_none()); // ran off the end
    }

    #[test]
    fn play_next_pins_in_front_of_context() {
        let mut q = QueueCoordinator::new();
        q.set_context((0..3).map(|i| song(&format!("c{i}"))).collect(), 0);
        q.play_next(song("u1"));
        q.play_next(song("u2"));
        assert_eq!(
            ids(&q),
            vec!["c0", "u1", "u2", "c1", "c2"]
        );
        q.next();
        assert_eq!(q.current_song().unwrap().video_id, "u1");
        // Add to queue goes after the existing user queue.
        q.add_to_queue(song("u3"));
        assert_eq!(ids(&q).last().unwrap(), "u3");
    }

    #[test]
    fn shuffle_is_an_edit_and_undoable() {
        let mut q = QueueCoordinator::new();
        q.set_context((0..8).map(|i| song(&format!("c{i}"))).collect(), 0);
        let before = ids(&q);
        q.toggle_shuffle();
        assert!(q.is_shuffled());
        assert_eq!(q.current_song().unwrap().video_id, "c0"); // current unchanged
        q.toggle_shuffle();
        assert!(!q.is_shuffled());
        assert_eq!(ids(&q), before); // order restored exactly
    }

    #[test]
    fn shuffle_never_moves_user_queue() {
        let mut q = QueueCoordinator::new();
        q.set_context((0..6).map(|i| song(&format!("c{i}"))).collect(), 0);
        q.play_next(song("u1"));
        q.play_next(song("u2"));
        let before_user: Vec<String> = q
            .user_queue()
            .iter()
            .map(|e| e.song.video_id.clone())
            .collect();
        for _ in 0..5 {
            q.toggle_shuffle(); // on
            let during: Vec<String> = q
                .user_queue()
                .iter()
                .map(|e| e.song.video_id.clone())
                .collect();
            assert_eq!(during, before_user, "user queue reordered");
            // and it still sits directly after the current track
            let idx = q.index() as usize;
            assert_eq!(q.entries()[idx + 1].song.video_id, "u1");
            q.toggle_shuffle(); // off
        }
    }

    #[test]
    fn move_entry_respects_played_section() {
        let mut q = QueueCoordinator::new();
        q.set_context((0..5).map(|i| song(&format!("c{i}"))).collect(), 2);
        let entry_id = q.entries()[4].entry_id.clone();
        assert!(!q.move_entry(&entry_id, 0)); // into the played section
        assert!(q.move_entry(&entry_id, 3));
        assert_eq!(q.entries()[3].song.video_id, "c4");
        assert_eq!(q.index(), 2); // unaffected
    }

    #[test]
    fn remove_adjusts_index() {
        let mut q = QueueCoordinator::new();
        q.set_context((0..4).map(|i| song(&format!("c{i}"))).collect(), 1);
        let before = q.index();
        let id = q.entries()[0].entry_id.clone();
        assert!(q.remove(&id));
        assert_eq!(q.index(), before - 1); // slid under the current
        let current_id = q.current().unwrap().entry_id.clone();
        assert!(q.remove(&current_id));
        assert!(q.index() >= 0);
    }
}
