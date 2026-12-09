//! Counts how many app installs are open right now, ported from
//! `presence/presence.go`: one fixed-size entry per install, forgotten once it
//! has missed its window, so memory grows with open installs, not requests.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Platform {
    Android = 1,
    Pc = 2,
    Browser = 3,
}

/// Accepts only the platforms BitChord ships on.
pub fn parse_platform(s: &str) -> Option<Platform> {
    match s {
        "android" => Some(Platform::Android),
        "pc" => Some(Platform::Pc),
        "browser" => Some(Platform::Browser),
        _ => None,
    }
}

/// A canonical install id: 8-4-4-4-12 hex digits, either case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InstallId(pub [u8; 16]);

pub fn parse_id(s: &str) -> Option<InstallId> {
    let bytes = s.as_bytes();
    if bytes.len() != 36
        || bytes[8] != b'-'
        || bytes[13] != b'-'
        || bytes[18] != b'-'
        || bytes[23] != b'-'
    {
        return None;
    }
    let compact: String = format!(
        "{}{}{}{}{}",
        &s[0..8], &s[9..13], &s[14..18], &s[19..23], &s[24..36]
    );
    let mut id = [0u8; 16];
    for (i, chunk) in compact.as_bytes().chunks(2).enumerate() {
        let hi = hex_val(chunk[0])?;
        let lo = hex_val(chunk[1])?;
        id[i] = hi << 4 | lo;
    }
    Some(InstallId(id))
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct Counts {
    pub online: usize,
    pub android: usize,
    pub pc: usize,
    pub browser: usize,
    pub updated_at: i64,
}

#[derive(Clone, Copy)]
struct Entry {
    last_ms: i64,
    platform: Platform,
}

pub struct Tracker {
    seen: Mutex<HashMap<InstallId, Entry>>,
    window_ms: i64,
    max_entries: usize,
    counts: AtomicU64, // packed: (updated_at << 48) | counts — simpler: store separately
    latest: Mutex<Counts>,
}

impl Tracker {
    /// Counts an install as open for `window` after its last ping. Once
    /// `max_entries` installs are tracked, new ones are ignored until old
    /// ones expire, so a flood of made-up IDs is capped in memory.
    pub fn new(window: Duration, max_entries: usize) -> Self {
        Self {
            seen: Mutex::new(HashMap::new()),
            window_ms: window.as_millis() as i64,
            max_entries,
            counts: AtomicU64::new(0),
            latest: Mutex::new(Counts {
                online: 0,
                android: 0,
                pc: 0,
                browser: 0,
                updated_at: 0,
            }),
        }
    }

    pub fn ping(&self, id: InstallId, platform: Platform, now_ms: i64) {
        let mut seen = self.seen.lock().unwrap();
        if !seen.contains_key(&id) && self.max_entries > 0 && seen.len() >= self.max_entries {
            return;
        }
        seen.insert(id, Entry {
            last_ms: now_ms,
            platform,
        });
    }

    /// Forgets an install that told us it closed, instead of waiting out its
    /// window.
    pub fn close(&self, id: InstallId) {
        self.seen.lock().unwrap().remove(&id);
    }

    /// Drops installs that missed their window and publishes the new counts.
    pub fn sweep(&self, now_ms: i64) {
        let cutoff = now_ms - self.window_ms;
        let mut counts = Counts {
            online: 0,
            android: 0,
            pc: 0,
            browser: 0,
            updated_at: now_ms,
        };
        let mut seen = self.seen.lock().unwrap();
        seen.retain(|_, entry| {
            if entry.last_ms < cutoff {
                return false;
            }
            match entry.platform {
                Platform::Android => counts.android += 1,
                Platform::Pc => counts.pc += 1,
                Platform::Browser => counts.browser += 1,
            }
            true
        });
        counts.online = counts.android + counts.pc + counts.browser;
        *self.latest.lock().unwrap() = counts;
        self.counts.store(counts.online as u64, Ordering::Release);
    }

    /// The figures from the last sweep.
    pub fn counts(&self) -> Counts {
        *self.latest.lock().unwrap()
    }

    /// Just the online count, for the badge.
    pub fn online(&self) -> usize {
        self.counts.load(Ordering::Acquire) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_platform_and_ids() {
        assert_eq!(parse_platform("android"), Some(Platform::Android));
        assert_eq!(parse_platform("web"), None);
        assert!(parse_id("550e8400-e29b-41d4-a716-446655440000").is_some());
        assert!(parse_id("550e8400e29b41d4a716446655440000").is_none());
        assert!(parse_id("550e8400-e29b-41d4-a716-44665544000g").is_none());
    }

    #[test]
    fn sweep_counts_and_expires() {
        let tracker = Tracker::new(Duration::from_secs(90 + 300), 100);
        let a = parse_id("550e8400-e29b-41d4-a716-446655440000").unwrap();
        let b = parse_id("550e8400-e29b-41d4-a716-446655440001").unwrap();
        let c = parse_id("550e8400-e29b-41d4-a716-446655440002").unwrap();
        tracker.ping(a, Platform::Android, 1_000);
        tracker.ping(b, Platform::Browser, 1_000);
        tracker.ping(c, Platform::Pc, 1_000);
        tracker.close(c);
        tracker.sweep(2_000);
        let counts = tracker.counts();
        assert_eq!(counts.online, 2);
        assert_eq!(counts.android, 1);
        assert_eq!(counts.browser, 1);
        assert_eq!(counts.pc, 0);
        // Long after the window: everything expires.
        tracker.sweep(1_000_000);
        assert_eq!(tracker.counts().online, 0);
    }

    #[test]
    fn max_entries_caps_memory() {
        let tracker = Tracker::new(Duration::from_secs(60), 2);
        let a = parse_id("550e8400-e29b-41d4-a716-446655440000").unwrap();
        let b = parse_id("550e8400-e29b-41d4-a716-446655440001").unwrap();
        let c = parse_id("550e8400-e29b-41d4-a716-446655440002").unwrap();
        tracker.ping(a, Platform::Android, 1);
        tracker.ping(b, Platform::Android, 1);
        tracker.ping(c, Platform::Android, 1); // ignored, at cap
        tracker.sweep(2);
        assert_eq!(tracker.counts().online, 2);
    }
}
