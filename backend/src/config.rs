//! Port of backend/config/config.go (+ config_test.go).
//!
//! Go computes these once at package init; the Rust port reads them once at
//! first use via OnceLock, which is also when tests get to set env vars first.

use std::sync::{Mutex, OnceLock};

struct Settings {
    max_members: i64,
    state_heartbeat_ms: i64,
    play_lead_ms: i64,
    disconnect_grace_ms: i64,
    empty_party_ttl_ms: i64,
    party_max_age_ms: i64,
    control_rate_per_second: f64,
    max_upcoming_queue: usize,
    max_queue_length: usize,
    max_parties: usize,
    create_rate_per_minute: i32,
    rate_limit_max_entries: usize,
    request_max_bytes: usize,
    websocket_max_bytes: usize,
    connection_idle_ms: i64,
    frame_rate_per_second: f64,
    allowed_origins: Vec<String>,
    trust_proxy: bool,
    pub_origin: String,
    port: u16,

    presence_interval_sec: i64,
    presence_grace_sec: i64,
    presence_max_entries: usize,
    presence_pings_per_minute: i32,
    presence_rate_limit_max_ips: usize,
}

fn get_int(key: &str, fallback: i64) -> i64 {
    match std::env::var(key) {
        Ok(v) => v.trim().parse::<i64>().unwrap_or(fallback),
        Err(_) => fallback,
    }
}

fn get_csv(key: &str, fallback: &str) -> Vec<String> {
    let val = match std::env::var(key) {
        Ok(v) if !v.is_empty() => v,
        _ => fallback.to_string(),
    };
    if val.is_empty() {
        return Vec::new();
    }
    val.split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn get_bool(key: &str, fallback: bool) -> bool {
    match std::env::var(key) {
        Ok(v) => match v.trim() {
            "1" | "t" | "T" | "true" | "TRUE" | "True" => true,
            "0" | "f" | "F" | "false" | "FALSE" | "False" => false,
            _ => fallback,
        },
        Err(_) => fallback,
    }
}

/// Parses JAM_PUBLIC_ORIGIN. Deliberately supports no wildcard and no path:
/// browser clients must be explicitly named, and a public origin is an origin.
pub fn get_origin(key: &str) -> String {
    let raw = match std::env::var(key) {
        Ok(v) => v.trim().trim_end_matches('/').to_string(),
        Err(_) => return String::new(),
    };
    if raw.is_empty() {
        return String::new();
    }
    // Scheme must be http(s) and nothing but a host may remain.
    let valid = raw
        .strip_prefix("http://")
        .or_else(|| raw.strip_prefix("https://"))
        .map(|rest| !rest.is_empty() && !rest.contains('/') && !rest.contains('?') && !rest.contains('#') && !rest.contains('@'))
        .unwrap_or(false);
    if !valid {
        eprintln!("{key} {raw:?} is not an http(s) origin; ignoring");
        return String::new();
    }
    raw
}

impl Settings {
    fn load() -> Self {
        let max_upcoming = get_int("JAM_MAX_UPCOMING_QUEUE", 25).max(0) as usize;
        Settings {
            max_members: get_int("JAM_MAX_MEMBERS", 5),
            state_heartbeat_ms: get_int("JAM_STATE_HEARTBEAT_MS", 5000),
            play_lead_ms: get_int("JAM_PLAY_LEAD_MS", 350),
            disconnect_grace_ms: get_int("JAM_DISCONNECT_GRACE_MS", 45_000),
            empty_party_ttl_ms: get_int("JAM_EMPTY_PARTY_TTL_MS", 120_000),
            party_max_age_ms: get_int("JAM_PARTY_MAX_AGE_MS", 12 * 60 * 60 * 1000),
            control_rate_per_second: get_int("JAM_CONTROL_RATE_PER_SECOND", 25) as f64,
            max_upcoming_queue: max_upcoming,
            max_queue_length: 1 + max_upcoming,
            // Render Free has 0.1 CPU. Fifty rooms (at most 250 sockets) is a safe
            // starting ceiling; raise it only after measuring CPU and memory usage.
            max_parties: get_int("JAM_MAX_PARTIES", 50).max(0) as usize,
            create_rate_per_minute: get_int("JAM_CREATE_RATE_PER_MINUTE", 2) as i32,
            rate_limit_max_entries: get_int("JAM_RATE_LIMIT_MAX_ENTRIES", 10_000).max(0) as usize,
            request_max_bytes: get_int("JAM_REQUEST_MAX_BYTES", 16 * 1024).max(0) as usize,
            websocket_max_bytes: get_int("JAM_WEBSOCKET_MAX_BYTES", 16 * 1024).max(0) as usize,
            connection_idle_ms: get_int("JAM_CONNECTION_IDLE_MS", 15 * 60 * 1000),
            frame_rate_per_second: get_int("JAM_FRAME_RATE_PER_SECOND", 30) as f64,
            allowed_origins: get_csv("JAM_ALLOWED_ORIGINS", ""),
            trust_proxy: get_bool("JAM_TRUST_PROXY", false),
            pub_origin: get_origin("JAM_PUBLIC_ORIGIN"),
            port: get_int("PORT", 8000).clamp(1, 65535) as u16,
            presence_interval_sec: get_int("JAM_PRESENCE_INTERVAL_SEC", 300),
            presence_grace_sec: get_int("JAM_PRESENCE_GRACE_SEC", 90),
            presence_max_entries: get_int("JAM_PRESENCE_MAX_ENTRIES", 200_000).max(0) as usize,
            presence_pings_per_minute: get_int("JAM_PRESENCE_PINGS_PER_MINUTE", 20) as i32,
            presence_rate_limit_max_ips: get_int("JAM_PRESENCE_RATE_LIMIT_MAX_IPS", 100_000).max(0) as usize,
        }
    }
}

fn settings() -> &'static Settings {
    static S: OnceLock<Settings> = OnceLock::new();
    S.get_or_init(Settings::load)
}

pub fn max_members() -> i64 {
    settings().max_members
}
pub fn state_heartbeat_ms() -> i64 {
    settings().state_heartbeat_ms
}
pub fn play_lead_ms() -> i64 {
    settings().play_lead_ms
}
pub fn disconnect_grace_ms() -> i64 {
    settings().disconnect_grace_ms
}
pub fn empty_party_ttl_ms() -> i64 {
    settings().empty_party_ttl_ms
}
pub fn party_max_age_ms() -> i64 {
    settings().party_max_age_ms
}
pub fn control_rate_per_second() -> f64 {
    settings().control_rate_per_second
}
pub fn max_upcoming_queue() -> usize {
    settings().max_upcoming_queue
}
pub fn max_queue_length() -> usize {
    settings().max_queue_length
}
pub fn max_parties() -> usize {
    settings().max_parties
}
pub fn create_rate_per_minute() -> i32 {
    settings().create_rate_per_minute
}
pub fn rate_limit_max_entries() -> usize {
    settings().rate_limit_max_entries
}
pub fn request_max_bytes() -> usize {
    settings().request_max_bytes
}
pub fn websocket_max_bytes() -> usize {
    settings().websocket_max_bytes
}
pub fn connection_idle_ms() -> i64 {
    settings().connection_idle_ms
}
pub fn frame_rate_per_second() -> f64 {
    settings().frame_rate_per_second
}
pub fn trust_proxy() -> bool {
    settings().trust_proxy
}
pub fn public_origin() -> String {
    settings().pub_origin.clone()
}
pub fn port() -> u16 {
    settings().port
}
pub fn presence_interval_sec() -> i64 {
    settings().presence_interval_sec
}
pub fn presence_grace_sec() -> i64 {
    settings().presence_grace_sec
}
pub fn presence_max_entries() -> usize {
    settings().presence_max_entries
}
pub fn presence_pings_per_minute() -> i32 {
    settings().presence_pings_per_minute
}
pub fn presence_rate_limit_max_ips() -> usize {
    settings().presence_rate_limit_max_ips
}

/// Deliberately does not support a wildcard: browser clients must be explicitly
/// named; native clients send no Origin header.
pub fn allowed_origins() -> Vec<String> {
    settings().allowed_origins.clone()
}

/// Test seam: same reach as Go's package-level vars (which tests mutate).
/// Settings live in a RwLock so tests can substitute values.
static TEST_OVERRIDES: OnceLock<Mutex<Option<Overrides>>> = OnceLock::new();

#[derive(Default, Clone)]
struct Overrides {
    trust_proxy: Option<bool>,
    public_origin: Option<String>,
    allowed_origins: Option<Vec<String>>,
    presence_interval_sec: Option<i64>,
}

pub fn is_allowed_origin(origin: &str) -> bool {
    let override_list = TEST_OVERRIDES
        .get_or_init(|| Mutex::new(None))
        .lock().ok()
        .and_then(|g| g.clone())
        .and_then(|o| o.allowed_origins);
    let list = override_list.unwrap_or_else(allowed_origins);
    list.iter().any(|a| a == origin)
}

/// Tests substitute config the way the Go tests assign to package vars.
pub fn set_test_overrides(
    trust_proxy: Option<bool>,
    public_origin: Option<String>,
    allowed_origins: Option<Vec<String>>,
    presence_interval_sec: Option<i64>,
) {
    *TEST_OVERRIDES
        .get_or_init(|| Mutex::new(None))
        .lock().unwrap() = Some(Overrides {
        trust_proxy,
        public_origin,
        allowed_origins,
        presence_interval_sec,
    });
}

pub fn clear_test_overrides() {
    set_test_overrides(None, None, None, None);
}

/// Reads with override support (requestOrigin / presence handler).
pub fn effective_trust_proxy() -> bool {
    TEST_OVERRIDES
        .get_or_init(|| Mutex::new(None))
        .lock().ok()
        .and_then(|g| g.clone())
        .and_then(|o| o.trust_proxy)
        .unwrap_or_else(trust_proxy)
}

pub fn effective_public_origin() -> String {
    TEST_OVERRIDES
        .get_or_init(|| Mutex::new(None))
        .lock().ok()
        .and_then(|g| g.clone())
        .and_then(|o| o.public_origin)
        .unwrap_or_else(public_origin)
}

pub fn effective_presence_interval_sec() -> i64 {
    TEST_OVERRIDES
        .get_or_init(|| Mutex::new(None))
        .lock().ok()
        .and_then(|g| g.clone())
        .and_then(|o| o.presence_interval_sec)
        .unwrap_or_else(presence_interval_sec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_get_int() {
        std::env::set_var("BITCHORD_TEST_INT", "");
        assert_eq!(get_int("BITCHORD_TEST_INT", 7), 7);
        std::env::set_var("BITCHORD_TEST_INT", "25");
        assert_eq!(get_int("BITCHORD_TEST_INT", 7), 25);
        std::env::set_var("BITCHORD_TEST_INT", "  30 ");
        assert_eq!(get_int("BITCHORD_TEST_INT", 7), 30);
        std::env::set_var("BITCHORD_TEST_INT", "not-a-number");
        assert_eq!(get_int("BITCHORD_TEST_INT", 7), 7, "malformed falls back");
    }

    #[test]
    fn test_get_csv() {
        std::env::set_var("BITCHORD_TEST_CSV", "");
        assert!(get_csv("BITCHORD_TEST_CSV", "").is_empty());
        std::env::set_var("BITCHORD_TEST_CSV", "https://a.example, https://b.example");
        let got = get_csv("BITCHORD_TEST_CSV", "");
        assert_eq!(got, vec!["https://a.example", "https://b.example"]);
        std::env::set_var("BITCHORD_TEST_CSV", "a,, ,b");
        assert_eq!(get_csv("BITCHORD_TEST_CSV", "").len(), 2, "blank entries skipped");
        std::env::set_var("BITCHORD_TEST_CSV", "");
        assert_eq!(get_csv("BITCHORD_TEST_CSV", "x,y").len(), 2, "fallback used");
    }

    #[test]
    fn test_get_bool() {
        std::env::set_var("BITCHORD_TEST_BOOL", "");
        assert!(get_bool("BITCHORD_TEST_BOOL", true));
        std::env::set_var("BITCHORD_TEST_BOOL", "true");
        assert!(get_bool("BITCHORD_TEST_BOOL", false));
        std::env::set_var("BITCHORD_TEST_BOOL", "0");
        assert!(!get_bool("BITCHORD_TEST_BOOL", true));
        std::env::set_var("BITCHORD_TEST_BOOL", "yes-please");
        assert!(get_bool("BITCHORD_TEST_BOOL", true), "malformed falls back");
    }

    #[test]
    fn test_get_origin() {
        std::env::set_var("JAM_PUBLIC_ORIGIN", " https://party.example.com/ ");
        assert_eq!(get_origin("JAM_PUBLIC_ORIGIN"), "https://party.example.com");
        for bad in [
            "party.example.com",
            "https://party.example.com/invite",
            "https://party.example.com?a=b",
            "https://party.example.com#frag",
            "https://user@party.example.com",
            "",
        ] {
            std::env::set_var("JAM_PUBLIC_ORIGIN", bad);
            assert_eq!(get_origin("JAM_PUBLIC_ORIGIN"), "", "{bad:?} must be ignored");
        }
        std::env::remove_var("JAM_PUBLIC_ORIGIN");
    }

    #[test]
    fn test_is_allowed_origin() {
        set_test_overrides(None, None, Some(vec![
            "https://app.example".into(),
            "https://admin.example".into(),
        ]), None);
        assert!(is_allowed_origin("https://app.example"), "listed origin rejected");
        assert!(!is_allowed_origin("https://evil.example"), "unlisted origin allowed");
        assert!(!is_allowed_origin(""), "empty origin allowed");
        clear_test_overrides();
    }
}
