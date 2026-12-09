//! This device's offset from the party server's clock, ported from
//! `ServerClock.kt`. NTP's method, cut down to the part that matters over one
//! WebSocket: each sample is a ping stamped on the way out and a pong carrying
//! the server's own reading:
//!
//! ```text
//! offset     = serverMs - (t0 + t1) / 2
//! roundTrip  = t1 - t0
//! ```
//!
//! and the error on that offset is at most half the round trip, which is why
//! the sample with the *smallest* round trip wins rather than the newest or
//! the average: on mobile data a single request delayed behind a radio wake-up
//! is wrong by hundreds of milliseconds, and averaging folds that error in
//! instead of discarding it.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Instant;

const WINDOW: usize = 12;
const SAMPLE_TTL_MS: i64 = 120_000;

#[derive(Clone, Copy)]
struct Sample {
    offset_ms: i64,
    round_trip_ms: i64,
    taken_at_ms: i64,
}

pub struct ServerClock {
    /// This device's monotonic milliseconds.
    local_now_ms: Box<dyn Fn() -> i64 + Send + Sync>,
    samples: Mutex<VecDeque<Sample>>,
    inner: Mutex<Offset>,
}

#[derive(Clone, Copy, Default)]
struct Offset {
    offset_ms: Option<i64>,
    round_trip_ms: i64,
}

impl Default for ServerClock {
    fn default() -> Self {
        Self::new()
    }
}

impl ServerClock {
    /// A clock over `System.nanoTime`'s equivalent: a monotonic source.
    pub fn new() -> Self {
        let start = Instant::now();
        Self::with_local_now(Box::new(move || {
            start.elapsed().as_millis() as i64
        }))
    }

    /// With an injected monotonic source (the Android app passes
    /// `SystemClock.elapsedRealtime`, which counts through deep sleep).
    pub fn with_local_now(local_now_ms: Box<dyn Fn() -> i64 + Send + Sync>) -> Self {
        Self {
            local_now_ms,
            samples: Mutex::new(VecDeque::with_capacity(WINDOW)),
            inner: Mutex::new(Offset::default()),
        }
    }

    pub fn record(&self, sent_at_local_ms: i64, server_ms: i64, received_at_local_ms: i64) {
        let round_trip = (received_at_local_ms - sent_at_local_ms).max(0);
        let midpoint = sent_at_local_ms + round_trip / 2;
        let sample = Sample {
            offset_ms: server_ms - midpoint,
            round_trip_ms: round_trip,
            taken_at_ms: received_at_local_ms,
        };
        let mut samples = self.samples.lock().unwrap();
        samples.push_back(sample);
        while samples.len() > WINDOW {
            samples.pop_front();
        }

        // Stale samples are dropped before choosing, or one lucky round trip
        // early in a session would pin the offset for the whole of it.
        let cutoff = received_at_local_ms - SAMPLE_TTL_MS;
        let usable: Vec<Sample> = samples
            .iter()
            .copied()
            .filter(|s| s.taken_at_ms >= cutoff)
            .collect();
        let usable = if usable.is_empty() {
            samples.iter().copied().collect::<Vec<_>>()
        } else {
            usable
        };
        let best = usable
            .iter()
            .min_by_key(|s| s.round_trip_ms)
            .copied()
            .unwrap_or(sample);
        let mut inner = self.inner.lock().unwrap();
        inner.offset_ms = Some(best.offset_ms);
        inner.round_trip_ms = best.round_trip_ms;
    }

    /// The server's clock, read from here. None until the first pong lands.
    pub fn server_now_ms(&self) -> Option<i64> {
        self.inner
            .lock()
            .unwrap()
            .offset_ms
            .map(|offset| (self.local_now_ms)() + offset)
    }

    /// True once at least one round trip has completed.
    pub fn synced(&self) -> bool {
        self.inner.lock().unwrap().offset_ms.is_some()
    }

    pub fn offset_ms(&self) -> Option<i64> {
        self.inner.lock().unwrap().offset_ms
    }

    pub fn round_trip_ms(&self) -> i64 {
        self.inner.lock().unwrap().round_trip_ms
    }

    pub fn reset(&self) {
        self.samples.lock().unwrap().clear();
        *self.inner.lock().unwrap() = Offset::default();
    }

    /// This device's monotonic reading, for stamping a ping on its way out.
    pub fn now_ms(&self) -> i64 {
        (self.local_now_ms)()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converges_on_offset() {
        let clock = ServerClock::new();
        assert!(!clock.synced());
        // server runs 500ms ahead, one-way latency 10ms
        let t0 = clock.now_ms();
        let server = t0 + 500 + 10;
        let t1 = t0 + 20;
        clock.record(t0, server, t1);
        assert!(clock.synced());
        let offset = clock.offset_ms().unwrap();
        // offset = server - midpoint = (t0+510) - (t0+10) = 500
        assert!((offset - 500).abs() <= 2, "offset was {offset}");
        let now = clock.server_now_ms().unwrap();
        // serverNow = localNow + 500
        assert!(now >= t0 + 500 - 5);
    }

    #[test]
    fn smallest_round_trip_wins() {
        let clock = ServerClock::new();
        let t0 = clock.now_ms();
        // a slow, wrong sample first
        clock.record(t0, t0 + 900 + 300, t0 + 600);
        // then a fast, right one
        clock.record(t0, t0 + 500 + 5, t0 + 10);
        let offset = clock.offset_ms().unwrap();
        assert!((offset - 500).abs() <= 2, "offset was {offset}");
    }
}
