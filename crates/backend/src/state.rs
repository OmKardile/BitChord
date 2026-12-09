//! Shared server state and the IP rate limiter, ported from `main.go`.

use crate::hub::Hub;
use crate::party::PartyStore;
use crate::presence::Tracker;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Per-IP fixed-window rate limiter, with a bounded number of tracked keys so
/// a flood of source addresses cannot grow memory without bound.
pub struct IpRateLimiter {
    window: Duration,
    limit: u32,
    max_keys: usize,
    hits: Mutex<HashMap<String, Vec<Instant>>>,
}

impl IpRateLimiter {
    pub fn new(window: Duration, limit: u32, max_keys: usize) -> Self {
        Self {
            window,
            limit,
            max_keys,
            hits: Mutex::new(HashMap::new()),
        }
    }

    pub fn allow(&self, ip: &str) -> bool {
        let mut hits = self.hits.lock().unwrap();
        let cutoff = Instant::now() - self.window;
        if hits.len() >= self.max_keys && !hits.contains_key(ip) {
            // At the key cap: forget the oldest entry entirely.
            if let Some(oldest) = hits
                .iter()
                .min_by_key(|(_, v)| v.first().copied().unwrap_or_else(Instant::now))
                .map(|(k, _)| k.clone())
            {
                hits.remove(&oldest);
            }
        }
        let entry = hits.entry(ip.to_string()).or_default();
        entry.retain(|t| *t > cutoff);
        if entry.len() >= self.limit as usize {
            return false;
        }
        entry.push(Instant::now());
        true
    }
}

/// Everything the handlers share.
pub struct AppState {
    pub store: PartyStore,
    pub hub: Hub,
    pub create_limiter: IpRateLimiter,
    pub presence_tracker: Tracker,
    pub presence_limiter: IpRateLimiter,
}

impl AppState {
    pub fn new() -> Arc<Self> {
        let cfg = crate::config::config();
        Arc::new(Self {
            store: PartyStore::new(),
            hub: Hub::new(),
            create_limiter: IpRateLimiter::new(
                Duration::from_secs(60),
                cfg.create_rate_per_minute,
                cfg.rate_limit_max_entries,
            ),
            presence_tracker: Tracker::new(
                Duration::from_secs((cfg.presence_interval_sec + cfg.presence_grace_sec) as u64),
                cfg.presence_max_entries,
            ),
            presence_limiter: IpRateLimiter::new(
                Duration::from_secs(60),
                cfg.presence_pings_per_minute,
                cfg.presence_rate_limit_max_ips,
            ),
        })
    }
}

impl Default for AppState {
    fn default() -> Self {
        let cfg = crate::config::config();
        Self {
            store: PartyStore::new(),
            hub: Hub::new(),
            create_limiter: IpRateLimiter::new(Duration::from_secs(60), 2, 10_000),
            presence_tracker: Tracker::new(Duration::from_secs(390), 200_000),
            presence_limiter: IpRateLimiter::new(Duration::from_secs(60), 20, 100_000),
        }
    }
}

/// The client's IP, honouring the proxy headers only when configured.
pub fn client_ip(headers: &http::HeaderMap, addr: Option<&str>, trust_proxy: bool) -> String {
    if trust_proxy {
        for header in ["X-Forwarded-For", "X-Real-IP"] {
            if let Some(value) = headers.get(header).and_then(|v| v.to_str().ok()) {
                let first = value.split(',').next().unwrap_or("").trim();
                if !first.is_empty() {
                    return first.to_string();
                }
            }
        }
    }
    addr.unwrap_or("unknown").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limiter() {
        let limiter = IpRateLimiter::new(Duration::from_secs(60), 2, 100);
        assert!(limiter.allow("1.1.1.1"));
        assert!(limiter.allow("1.1.1.1"));
        assert!(!limiter.allow("1.1.1.1"));
        assert!(limiter.allow("2.2.2.2"));
    }
}
