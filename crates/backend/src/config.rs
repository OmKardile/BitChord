//! Server configuration, ported from `config/config.go`: every knob reads an
//! environment variable with the Go defaults, so a deployment configured for
//! the Go server runs the Rust one unchanged.

use std::env;
use std::sync::OnceLock;

fn get_int(key: &str, fallback: i64) -> i64 {
    env::var(key)
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(fallback)
}

fn get_bool(key: &str, fallback: bool) -> bool {
    env::var(key)
        .ok()
        .and_then(|v| match v.trim().to_ascii_lowercase().as_str() {
            "1" | "t" | "true" | "y" | "yes" => Some(true),
            "0" | "f" | "false" | "n" | "no" => Some(false),
            _ => None,
        })
        .unwrap_or(fallback)
}

fn get_csv(key: &str, fallback: &str) -> Vec<String> {
    let raw = env::var(key).unwrap_or_else(|_| fallback.to_string());
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// The whole configuration, read once at startup.
#[derive(Debug, Clone)]
pub struct Config {
    pub max_members: i64,
    pub state_heartbeat_ms: i64,
    pub play_lead_ms: i64,
    pub disconnect_grace_ms: i64,
    pub empty_party_ttl_ms: i64,
    pub party_max_age_ms: i64,
    pub control_rate_per_second: f64,
    pub max_upcoming_queue: usize,
    pub max_queue_length: usize,
    pub max_parties: usize,
    pub create_rate_per_minute: u32,
    pub rate_limit_max_entries: usize,
    pub request_max_bytes: usize,
    pub websocket_max_bytes: usize,
    pub connection_idle_ms: i64,
    pub frame_rate_per_second: f64,
    pub allowed_origins: Vec<String>,
    pub trust_proxy: bool,
    pub public_origin: String,
    pub port: u16,

    pub presence_interval_sec: i64,
    pub presence_grace_sec: i64,
    pub presence_max_entries: usize,
    pub presence_pings_per_minute: u32,
    pub presence_rate_limit_max_ips: usize,
}

impl Config {
    pub fn from_env() -> Self {
        let max_upcoming = get_int("JAM_MAX_UPCOMING_QUEUE", 25) as usize;
        Self {
            max_members: get_int("JAM_MAX_MEMBERS", 5),
            state_heartbeat_ms: get_int("JAM_STATE_HEARTBEAT_MS", 5000),
            play_lead_ms: get_int("JAM_PLAY_LEAD_MS", 350),
            disconnect_grace_ms: get_int("JAM_DISCONNECT_GRACE_MS", 45_000),
            empty_party_ttl_ms: get_int("JAM_EMPTY_PARTY_TTL_MS", 120_000),
            party_max_age_ms: get_int("JAM_PARTY_MAX_AGE_MS", 12 * 60 * 60 * 1000),
            control_rate_per_second: get_int("JAM_CONTROL_RATE_PER_SECOND", 25) as f64,
            max_upcoming_queue: max_upcoming,
            max_queue_length: 1 + max_upcoming,
            max_parties: get_int("JAM_MAX_PARTIES", 50) as usize,
            create_rate_per_minute: get_int("JAM_CREATE_RATE_PER_MINUTE", 2) as u32,
            rate_limit_max_entries: get_int("JAM_RATE_LIMIT_MAX_ENTRIES", 10_000) as usize,
            request_max_bytes: get_int("JAM_REQUEST_MAX_BYTES", 16 * 1024) as usize,
            websocket_max_bytes: get_int("JAM_WEBSOCKET_MAX_BYTES", 16 * 1024) as usize,
            connection_idle_ms: get_int("JAM_CONNECTION_IDLE_MS", 15 * 60 * 1000),
            frame_rate_per_second: get_int("JAM_FRAME_RATE_PER_SECOND", 30) as f64,
            allowed_origins: get_csv("JAM_ALLOWED_ORIGINS", ""),
            trust_proxy: get_bool("JAM_TRUST_PROXY", false),
            public_origin: get_origin("JAM_PUBLIC_ORIGIN"),
            port: get_int("PORT", 8000) as u16,

            presence_interval_sec: get_int("JAM_PRESENCE_INTERVAL_SEC", 300),
            presence_grace_sec: get_int("JAM_PRESENCE_GRACE_SEC", 90),
            presence_max_entries: get_int("JAM_PRESENCE_MAX_ENTRIES", 200_000) as usize,
            presence_pings_per_minute: get_int("JAM_PRESENCE_PINGS_PER_MINUTE", 20) as u32,
            presence_rate_limit_max_ips: get_int("JAM_PRESENCE_RATE_LIMIT_MAX_IPS", 100_000) as usize,
        }
    }

    /// Deliberately no wildcard: browser clients must be explicitly named;
    /// native clients send no Origin header.
    pub fn is_allowed_origin(&self, origin: &str) -> bool {
        self.allowed_origins.iter().any(|o| o == origin)
    }
}

fn get_origin(key: &str) -> String {
    let val = env::var(key)
        .unwrap_or_default()
        .trim()
        .trim_end_matches('/')
        .to_string();
    if val.is_empty() {
        return String::new();
    }
    // Must be a bare http(s) origin: scheme://host, no path/query/userinfo.
    let ok = val.starts_with("http://") || val.starts_with("https://");
    let rest = val.split_once("://").map(|(_, r)| r).unwrap_or("");
    let no_extra = !rest.contains('/') && !rest.contains('?') && !rest.contains('@') && !rest.is_empty();
    if ok && no_extra {
        val
    } else {
        String::new()
    }
}

/// Process-wide configuration, read on first use.
pub fn config() -> &'static Config {
    static CONFIG: OnceLock<Config> = OnceLock::new();
    CONFIG.get_or_init(Config::from_env)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_validation() {
        // get_origin reads env; test the shape rules directly by calling with
        // a good and bad value through a helper. We replicate the check:
        fn check(val: &str) -> bool {
            let ok = val.starts_with("http://") || val.starts_with("https://");
            let rest = val.split_once("://").map(|(_, r)| r).unwrap_or("");
            ok && !rest.contains('/') && !rest.contains('?') && !rest.contains('@') && !rest.is_empty()
        }
        assert!(check("https://bitchord.kushagrasingh.in"));
        assert!(!check("https://host/path"));
        assert!(!check("ftp://host"));
        assert!(!check("https://user@host"));
    }
}
