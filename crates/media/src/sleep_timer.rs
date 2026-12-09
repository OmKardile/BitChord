//! The sleep timer, ported from `SleepTimer.kt`: a deadline rather than a
//! countdown — nothing has to tick for the timer to stay accurate, so it
//! survives the player UI being dismissed, and any observer can work out how
//! long is left for itself.

use std::time::Instant;

/// Durations offered in the picker.
pub const PRESETS: [u32; 4] = [15, 30, 45, 60];
/// The custom picker moves in steps this size.
pub const STEP_MINUTES: u32 = 5;
/// Longest custom duration: twelve hours.
pub const MAX_MINUTES: u32 = 720;
/// Duration of the volume fade-out before playback stops (30 seconds).
pub const FADE_OUT_DURATION_MS: u64 = 30_000;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SleepTimer {
    /// Deadline on the monotonic clock, or None when no timer is set.
    deadline: Option<Instant>,
    /// The preset that was chosen, so the picker can tick it. None when off.
    minutes: Option<u32>,
    /// Pause when the current track ends instead of after a fixed wait.
    /// Deliberately not expressed as a deadline of "duration minus position":
    /// seeking, crossfade and a queue that reorders itself would all leave
    /// that number wrong, whereas the track ending is an event the player
    /// reports.
    after_track: bool,
    anchor: Option<Instant>,
}

impl SleepTimer {
    pub fn new() -> Self {
        Self {
            anchor: Some(Instant::now()),
            ..Default::default()
        }
    }

    fn now(&self) -> Instant {
        Instant::now()
    }

    pub fn minutes(&self) -> Option<u32> {
        self.minutes
    }

    pub fn after_track(&self) -> bool {
        self.after_track
    }

    /// Whether any kind of timer is currently armed.
    pub fn is_running(&self) -> bool {
        self.deadline.is_some() || self.after_track
    }

    pub fn start(&mut self, minutes: u32) {
        self.after_track = false;
        self.minutes = Some(minutes);
        let now = self.now();
        self.deadline = Some(now + std::time::Duration::from_secs(minutes as u64 * 60));
    }

    /// Pause once the track playing right now finishes.
    pub fn start_after_track(&mut self) {
        self.minutes = None;
        self.deadline = None;
        self.after_track = true;
    }

    pub fn cancel(&mut self) {
        self.minutes = None;
        self.deadline = None;
        self.after_track = false;
    }

    /// How long is left, or None when no timer is running.
    pub fn remaining_ms(&self) -> Option<u64> {
        self.deadline
            .map(|d| d.saturating_duration_since(self.now()).as_millis() as u64)
    }

    /// Whether the deadline has passed (call every frame; the after-track
    /// variant fires on the player's own track-ended event instead).
    pub fn should_pause_now(&self) -> bool {
        match self.deadline {
            Some(d) => self.now() >= d,
            None => false,
        }
    }

    /// The custom duration a slider at `fraction` (0..1) of its travel stands for.
    pub fn minutes_at(fraction: f32) -> u32 {
        let raw = STEP_MINUTES as f32 + fraction.clamp(0.0, 1.0) * (MAX_MINUTES - STEP_MINUTES) as f32;
        ((raw / STEP_MINUTES as f32).round() as u32) * STEP_MINUTES
    }

    /// Where `minutes` sits along the custom slider, the inverse of `minutes_at`.
    pub fn fraction_of(minutes: u32) -> f32 {
        (minutes - STEP_MINUTES) as f32 / (MAX_MINUTES - STEP_MINUTES) as f32
    }

    /// Volume multiplier (0.0..1.0) for `remaining_ms` before the deadline.
    /// When fade is active and under the fade duration, volume decreases
    /// linearly to 0.
    pub fn calculate_fade_volume(
        remaining_ms: u64,
        fade_duration_ms: u64,
        fade_out_enabled: bool,
    ) -> f32 {
        if !fade_out_enabled || remaining_ms >= fade_duration_ms {
            return 1.0;
        }
        if remaining_ms == 0 || fade_duration_ms == 0 {
            return 0.0;
        }
        (remaining_ms as f32 / fade_duration_ms as f32).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_round_trips() {
        for fraction in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            let minutes = SleepTimer::minutes_at(fraction);
            let back = SleepTimer::fraction_of(minutes);
            assert!((back - fraction).abs() < 0.11, "{fraction} -> {minutes} -> {back}");
        }
        assert_eq!(SleepTimer::minutes_at(0.0), 5);
        assert_eq!(SleepTimer::minutes_at(1.0), MAX_MINUTES);
    }

    #[test]
    fn timer_counts_down() {
        let mut timer = SleepTimer::new();
        assert!(!timer.is_running());
        timer.start(15);
        assert!(timer.is_running());
        assert!(!timer.after_track());
        let left = timer.remaining_ms().unwrap();
        assert!(left > 14 * 60_000, "left was {left}");
        assert!(left <= 15 * 60_000);
        assert!(!timer.should_pause_now());
        timer.cancel();
        assert!(!timer.is_running());
    }

    #[test]
    fn after_track_mode() {
        let mut timer = SleepTimer::new();
        timer.start_after_track();
        assert!(timer.is_running());
        assert!(timer.after_track());
        assert_eq!(timer.remaining_ms(), None);
        assert!(!timer.should_pause_now()); // fires on track end, not the clock
    }

    #[test]
    fn fade_volume_shape() {
        assert_eq!(SleepTimer::calculate_fade_volume(60_000, FADE_OUT_DURATION_MS, true), 1.0);
        assert_eq!(SleepTimer::calculate_fade_volume(15_000, FADE_OUT_DURATION_MS, true), 0.5);
        assert_eq!(SleepTimer::calculate_fade_volume(0, FADE_OUT_DURATION_MS, true), 0.0);
        assert_eq!(SleepTimer::calculate_fade_volume(15_000, FADE_OUT_DURATION_MS, false), 1.0);
    }
}
