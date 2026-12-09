//! The server's clock, ported from `clock/clock.go`: reads the wall clock
//! once and advances it monotonically after that, so an NTP step on the host
//! cannot rewrite the anchor under a room full of phones at once.

use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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

/// The server time in milliseconds since the Unix epoch, advancing
/// monotonically from startup.
pub fn now_ms() -> i64 {
    let e = epoch();
    e.wall_ms + e.monotonic.elapsed().as_millis() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_steps_backwards() {
        let a = now_ms();
        let b = now_ms();
        assert!(b >= a);
        // And is in the right decade.
        assert!(a > 1_600_000_000_000);
    }

    #[test]
    fn advances_with_real_time() {
        let a = now_ms();
        std::thread::sleep(Duration::from_millis(25));
        let b = now_ms();
        assert!(b - a >= 20, "advanced {}ms", b - a);
    }
}
