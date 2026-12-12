//! Port of backend/main.go's ipRateLimiter.

use std::collections::HashMap;
use std::time::{Duration, Instant};

pub struct IPRateLimiter {
    window: Duration,
    limit: i32,
    max_keys: usize,
    entries: std::sync::Mutex<Table>,
}

#[derive(Clone)]
struct Entry {
    started: Instant,
    count: i32,
}

struct Table {
    map: HashMap<String, Entry>,
    swept: Instant,
}

impl IPRateLimiter {
    pub fn new(window: Duration, limit: i32, max_keys: usize) -> IPRateLimiter {
        IPRateLimiter {
            window,
            limit,
            max_keys,
            entries: std::sync::Mutex::new(Table { map: HashMap::new(), swept: Instant::now() }),
        }
    }

    pub fn allow(&self, ip: &str) -> bool {
        if self.limit <= 0 {
            return true;
        }
        let now = Instant::now();
        let mut g = self.entries.lock().unwrap();
        // Expired entries are also reset on lookup below, so a full sweep only
        // needs to run about once a second, or when the table is full.
        let swept_age = now.checked_duration_since(g.swept).unwrap_or(Duration::ZERO);
        if swept_age >= Duration::from_secs(1) || (self.max_keys > 0 && g.map.len() >= self.max_keys) {
            let window = self.window;
            g.map.retain(|_, e| now.checked_duration_since(e.started).unwrap_or(Duration::ZERO) < window);
            g.swept = now;
        }
        match g.map.get(ip).cloned() {
            None => {
                if self.max_keys > 0 && g.map.len() >= self.max_keys {
                    return false;
                }
                g.map.insert(ip.to_string(), Entry { started: now, count: 1 });
                true
            }
            Some(e) => {
                if now.checked_duration_since(e.started).unwrap_or(Duration::ZERO) >= self.window {
                    g.map.insert(ip.to_string(), Entry { started: now, count: 1 });
                    return true;
                    ;
                }
                if e.count >= self.limit {
                    return false;
                }
                g.map.insert(ip.to_string(), Entry { started: e.started, count: e.count + 1 });
                true
            }
        }
    }

    /// Test seam mirroring the Go test's direct table mutation.
    pub fn age_entry(&self, ip: &str, back: Duration) {
        let mut g = self.entries.lock().unwrap();
        if let Some(e) = g.map.get_mut(ip) {
            e.started = e.started - back;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_create_rate_limiter() {
        let l = IPRateLimiter::new(Duration::from_secs(60), 2, 100);
        assert!(l.allow("203.0.113.10") && l.allow("203.0.113.10"));
        assert!(!l.allow("203.0.113.10"), "third creation from an IP must be limited");
        assert!(l.allow("203.0.113.11"), "a separate IP has its own allowance");
    }

    #[test]
    fn test_frees_expired_entries_when_full() {
        let l = IPRateLimiter::new(Duration::from_secs(60), 5, 1);
        assert!(l.allow("203.0.113.20"));
        assert!(!l.allow("203.0.113.21"), "table full");
        l.age_entry("203.0.113.20", Duration::from_secs(120));
        assert!(l.allow("203.0.113.21"), "expired entry swept for the new IP");
    }
}
