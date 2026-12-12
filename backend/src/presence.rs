//! Port of backend/presence/presence.go (+ presence_test.go).

use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Platform {
    Android,
    PC,
    Browser,
}

/// Accepts only the platforms BitChord ships on.
pub fn parse_platform(s: &str) -> Option<Platform> {
    match s {
        "android" => Some(Platform::Android),
        "pc" => Some(Platform::PC),
        "browser" => Some(Platform::Browser),
        _ => None,
    }
}

pub type InstallId = [u8; 16];

/// Accepts a canonical UUID (8-4-4-4-12 hex digits, either case).
pub fn parse_id(s: &str) -> Option<InstallId> {
    let b = s.as_bytes();
    if s.len() != 36
        || b[8] != b'-'
        || b[13] != b'-'
        || b[18] != b'-'
        || b[23] != b'-'
    {
        return None;
    }
    let compact: String = format!("{}{}{}{}{}", &s[0..8], &s[9..13], &s[14..18], &s[19..23], &s[24..36]);
    let mut id = [0u8; 16];
    for (i, chunk) in compact.as_bytes().chunks(2).enumerate() {
        if chunk.len() != 2 {
            return None;
        }
        let hi = (chunk[0] as char).to_digit(16)?;
        let lo = (chunk[1] as char).to_digit(16)?;
        id[i] = (hi * 16 + lo) as u8;
    }
    Some(id)
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Counts {
    pub online: usize,
    pub android: usize,
    pub pc: usize,
    pub browser: usize,
    #[serde(rename = "updatedAt")]
    pub updated_at: i64,
}

#[derive(Clone, Copy)]
struct Entry {
    last_ms: i64,
    platform: Platform,
}

struct Inner {
    seen: HashMap<InstallId, Entry>,
    max_entries: usize,
}

pub struct Tracker {
    inner: Mutex<Inner>,
    window_ms: i64,
    counts: Mutex<Counts>,
}

impl Tracker {
    /// Counts an install as open for window after its last ping. Once
    /// max_entries installs are tracked, new ones are ignored until old ones
    /// expire, so a flood of made-up IDs is capped in memory.
    pub fn new(window_ms: i64, max_entries: usize) -> Tracker {
        Tracker {
            inner: Mutex::new(Inner { seen: HashMap::new(), max_entries }),
            window_ms,
            counts: Mutex::new(Counts {
                online: 0,
                android: 0,
                pc: 0,
                browser: 0,
                updated_at: 0,
            }),
        }
    }

    pub fn ping(&self, id: InstallId, platform: Platform, now_ms: i64) {
        let mut g = self.inner.lock().unwrap();
        let known = g.seen.contains_key(&id);
        if !known && g.max_entries > 0 && g.seen.len() >= g.max_entries {
            return;
        }
        g.seen.insert(id, Entry { last_ms: now_ms, platform });
    }

    /// Forgets an install that told us it closed, instead of waiting out its window.
    pub fn close(&self, id: InstallId) {
        self.inner.lock().unwrap().seen.remove(&id);
    }

    /// Drops installs that missed their window and publishes the new counts.
    pub fn sweep(&self, now_ms: i64) {
        let cutoff = now_ms - self.window_ms;
        let mut c = Counts { online: 0, android: 0, pc: 0, browser: 0, updated_at: now_ms };
        {
            let mut g = self.inner.lock().unwrap();
            g.seen.retain(|_, e| {
                if e.last_ms < cutoff {
                    return false;
                }
                match e.platform {
                    Platform::Android => c.android += 1,
                    Platform::PC => c.pc += 1,
                    Platform::Browser => c.browser += 1,
                }
                true
            });
        }
        c.online = c.android + c.pc + c.browser;
        self.publish(c);
    }

    /// Returns the figures from the last sweep.
    pub fn counts_current(&self) -> Counts {
        self.counts.lock().unwrap().clone()
    }

    fn publish(&self, c: Counts) {
        *self.counts.lock().unwrap() = c;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn must_id(s: &str) -> InstallId {
        parse_id(s).unwrap_or_else(|| panic!("parse_id({s:?}) rejected a valid UUID"))
    }

    #[test]
    fn test_parse_id() {
        let valid = [
            "3f2b8c1e-9a4d-4e6f-8b7a-1c2d3e4f5a6b",
            "3F2B8C1E-9A4D-4E6F-8B7A-1C2D3E4F5A6B",
        ];
        for s in valid {
            assert!(parse_id(s).is_some(), "parse_id({s:?}) = false, want true");
        }
        let invalid = [
            "",
            "not-a-uuid",
            "3f2b8c1e9a4d4e6f8b7a1c2d3e4f5a6b",
            "3f2b8c1e-9a4d-4e6f-8b7a-1c2d3e4f5a6",
            "3f2b8c1e-9a4d-4e6f-8b7a-1c2d3e4f5a6bb",
            "3f2b8c1e-9a4d-4e6f-8b7a_1c2d3e4f5a6b",
            "zf2b8c1e-9a4d-4e6f-8b7a-1c2d3e4f5a6b",
        ];
        for s in invalid {
            assert!(parse_id(s).is_none(), "parse_id({s:?}) = true, want false");
        }
        assert_eq!(must_id(valid[1]), must_id(valid[0]), "case should not change the ID");
    }

    #[test]
    fn test_parse_platform() {
        assert_eq!(parse_platform("android"), Some(Platform::Android));
        assert_eq!(parse_platform("pc"), Some(Platform::PC));
        assert_eq!(parse_platform("browser"), Some(Platform::Browser));
        for s in ["", "ios", "web", "Browser", "Android", "PC", "desktop"] {
            assert!(parse_platform(s).is_none(), "parse_platform({s:?}) = true, want false");
        }
    }

    #[test]
    fn test_tracker_counts_and_expiry() {
        let tr = Tracker::new(6 * 60_000, 0);
        let a = must_id("00000000-0000-0000-0000-000000000001");
        let b = must_id("00000000-0000-0000-0000-000000000002");
        let c = must_id("00000000-0000-0000-0000-000000000003");

        assert_eq!(tr.counts_current().online, 0, "fresh tracker reports online");

        let minute = 60_000i64;
        tr.ping(a, Platform::Android, 0);
        tr.ping(b, Platform::Android, 2 * minute);
        tr.ping(c, Platform::PC, 3 * minute);
        // Pinging again must not count the same install twice.
        tr.ping(a, Platform::Android, 4 * minute);
        tr.sweep(5 * minute);
        let got = tr.counts_current();
        assert!(got.online == 3 && got.android == 2 && got.pc == 1, "got {got:?}, want 3 online (2 android, 1 pc)");

        // b last pinged at minute 2; at minute 8.5 it is past its 6-minute window.
        tr.sweep(8 * minute + minute / 2);
        let got = tr.counts_current();
        assert!(got.online == 2 && got.android == 1 && got.pc == 1, "got {got:?}, want b expired");

        tr.close(c);
        tr.sweep(9 * minute);
        let got = tr.counts_current();
        assert!(got.online == 1 && got.pc == 0, "got {got:?}, want c removed by close");
    }

    #[test]
    fn test_tracker_cap() {
        let tr = Tracker::new(60_000, 2);
        let a = must_id("00000000-0000-0000-0000-00000000000a");
        let b = must_id("00000000-0000-0000-0000-00000000000b");
        let c = must_id("00000000-0000-0000-0000-00000000000c");
        tr.ping(a, Platform::Android, 0);
        tr.ping(b, Platform::PC, 0);
        tr.ping(c, Platform::PC, 0);
        // A known install can still refresh while the tracker is full.
        tr.ping(a, Platform::Android, 30_000);
        tr.sweep(30_000);
        assert_eq!(tr.counts_current().online, 2, "want the cap of 2");

        // Once b expires there is room again.
        tr.sweep(70_000);
        tr.ping(c, Platform::PC, 70_000);
        tr.sweep(70_000);
        let got = tr.counts_current();
        assert!(got.online == 2 && got.android == 1 && got.pc == 1, "got {got:?}, want a and c");
    }
}
