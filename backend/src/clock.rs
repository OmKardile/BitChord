//! Port of backend/clock/clock.go.
//!
//! NowMs returns the server time in milliseconds since the Unix epoch, advancing
//! monotonically from startup so NTP steps cannot step the clock backwards under
//! live listening parties.

use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

struct Epoch {
    wall_ms: i64,
    monotonic: Instant,
}

static EPOCH: OnceLock<Epoch> = OnceLock::new();

fn epoch() -> &'static Epoch {
    EPOCH.get_or_init(|| Epoch {
        wall_ms: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0),
        monotonic: Instant::now(),
    })
}

pub fn now_ms() -> i64 {
    let e = epoch();
    e.wall_ms + e.monotonic.elapsed().as_millis() as i64
}
