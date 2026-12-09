//! The Automix artwork reveal window and its easing, ported from
//! `AutoMixVisualState.kt`. Pure arithmetic over observed transition timings;
//! no audio and no rendering.

use serde::{Deserialize, Serialize};

/// Timing and visual tuning for the artwork swap during an Automix blend.
pub struct AutoMixArtworkTuning;

impl AutoMixArtworkTuning {
    pub const START_LAG_AFTER_SWAP: f64 = 0.6;
    pub const WINDOW_SECONDS: f64 = 2.6;
    pub const MIN_WINDOW_SECONDS: f64 = 0.8;
    /// Arming starts the incoming cover decode, ambient prep and the standby
    /// Canvas decoder.
    pub const MIN_PREPARE_LEAD_SECONDS: f64 = 1.5;
    const LINEAR_REVEAL_WEIGHT: f32 = 0.25;
    pub const OUTGOING_END_SCALE: f32 = 1.0;
    pub const INCOMING_START_SCALE: f32 = 1.0;
    pub const BLUR_START_DP: f32 = 20.0;
    pub const BLUR_END_PROGRESS: f32 = 0.85;
    pub const BLUR_RADIUS_STEPS: u32 = 64;
    pub const NOISE_SCALE: f32 = 2.6;
    pub const NOISE_SOFTNESS: f32 = 0.20;
    pub const NOISE_LOW: f32 = 0.18;
    pub const NOISE_HIGH: f32 = 0.82;
    pub const NOISE_SEED_SPAN: f32 = 32.0;
    pub const NOISE_OCTAVES: u32 = 3;
    pub const CANVAS_PREPARE_TIMEOUT_MS: u64 = 4_000;
    /// The audio clock is sampled every 20-30ms; the UI extrapolates between
    /// samples, at most this far.
    pub const MAX_PROGRESS_EXTRAPOLATION_SECONDS: f64 = 0.12;
    /// Leave one audio-clock sample of margin.
    pub const CANVAS_READY_MARGIN_SECONDS: f64 = 0.05;

    /// The artwork window for a swap observed at `swap`, with the overlap
    /// ending at `end`. `prepared_for_seconds` is how long ago the mix was
    /// armed. A late arm gives way to a minimum window, then the cosmetic
    /// lag gives way, then duration; never scheduled before the observed swap.
    pub fn window_after(
        swap: f64,
        end: f64,
        prepared_for_seconds: f64,
    ) -> Option<AutoMixArtworkWindow> {
        let remaining = end - swap;
        if remaining < Self::MIN_WINDOW_SECONDS {
            return None;
        }
        let prepare_lag = (Self::MIN_PREPARE_LEAD_SECONDS - prepared_for_seconds)
            .clamp(0.0, remaining - Self::MIN_WINDOW_SECONDS);
        let duration = Self::WINDOW_SECONDS.min(remaining - prepare_lag);
        let lag = prepare_lag.max(Self::START_LAG_AFTER_SWAP.min(remaining - duration));
        let start = swap + lag;
        Some(AutoMixArtworkWindow {
            start,
            end: end.min(start + duration),
        })
    }

    pub fn ease(progress: f32) -> f32 {
        progress * progress * (3.0 - 2.0 * progress)
    }

    pub fn reveal_progress(progress: f32) -> f32 {
        // Keep a gentle start and finish without hiding most of a short
        // window in the tails.
        let smooth = Self::ease(progress);
        smooth + (progress - smooth) * Self::LINEAR_REVEAL_WEIGHT
    }
}

/// The stretch of time the artwork cross-dissolve runs over.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AutoMixArtworkWindow {
    pub start: f64,
    pub end: f64,
}

/// One side of an Automix blend as the mix popup draws it: the track's card
/// and a three-band waveform of the stretch of it around the blend.
#[derive(Debug, Clone, Default)]
pub struct MixDeck {
    pub title: String,
    pub artist: String,
    pub artwork_url: Option<String>,
    /// The analysed tempo, or 0 when there is none.
    pub bpm: f64,
    /// As the analyzer names it — "A♭ minor" — or blank.
    pub key: String,
    pub duration_ms: i64,
    /// The span of this track's own timeline, in seconds, the waveform covers.
    pub wave_start: f64,
    pub wave_end: f64,
    /// Peak level per band, 0..1: below ~200 Hz, the middle, and above ~2.5 kHz.
    pub low: Vec<f32>,
    pub mid: Vec<f32>,
    pub high: Vec<f32>,
    /// Still being measured: `bpm` and `key` are not in yet.
    pub analysing: bool,
    /// Its waveform is being decoded.
    pub decoding: bool,
}

/// An Automix blend laid out for the mix popup. Times are in each track's own
/// seconds.
#[derive(Debug, Clone, Default)]
pub struct MixTransitionView {
    pub outgoing: MixDeck,
    pub incoming: MixDeck,
    pub out_start: f64,
    pub out_end: f64,
    pub in_start: f64,
    pub in_end: f64,
    /// The overlap's length in beats of the outgoing grid; 0 when the grid is
    /// not trusted.
    pub beats: i32,
    /// Beats inside the blend, as fractions 0..1 of it, for the grid lines.
    pub beat_marks: Vec<f32>,
    /// The faders the blend actually rides, sampled evenly over its progress.
    pub fade_out: Vec<f32>,
    pub fade_in: Vec<f32>,
    /// Where in the blend, 0..1, the low end changes hands; negative when it
    /// does not.
    pub bass_swap_at: f32,
}

/// Where one track stands in Automix's analysis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TrackAnalysisState {
    /// Nothing in flight and no result — usually waiting on bytes to arrive.
    #[default]
    Waiting,
    /// Decode and inference running now.
    Analysing,
    /// Measured, with a tempo the planner can actually use.
    Analysed,
    /// Measured off the track's opening, whole-track pass running now.
    Refining,
    /// Tried and came back with nothing usable.
    Failed,
}

/// Both sides of the next transition, for stats for nerds.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct SmartAnalysis {
    pub current: TrackAnalysisState,
    pub next: TrackAnalysisState,
}

/// A span of the playing track, in fractions of its duration, that the next
/// transition is planned to occupy.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TransitionWindow {
    pub start: f32,
    pub end: f32,
}

/// An Automix blend in flight, as the scrubber draws it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MixBlend {
    /// Wall-clock length of one beat at the tempo the blend is actually
    /// playing, or 0 when neither track's tempo is known.
    pub beat_ms: f32,
    /// A nanosecond stamp at which a beat landed.
    pub beat_anchor_nanos: u64,
    /// Whether the blend is playing rather than paused.
    pub playing: bool,
}

/// CPU budget for Automix's background analysis, not its audible mix algorithm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutomixPerformanceMode {
    Efficient,
    Balanced,
    Performance,
}

impl AutomixPerformanceMode {
    pub fn inference_threads(&self) -> usize {
        match self {
            AutomixPerformanceMode::Efficient => 1,
            AutomixPerformanceMode::Balanced => 2,
            AutomixPerformanceMode::Performance => 4,
        }
    }

    /// Whether analysis should yield to playback rather than compete with it.
    pub fn yields_to_playback(&self) -> bool {
        matches!(self, AutomixPerformanceMode::Efficient)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_never_starts_before_swap() {
        // A late arm (zero preparation) still gets a window after the swap.
        let w = AutoMixArtworkTuning::window_after(100.0, 110.0, 0.0).unwrap();
        assert!(w.start >= 100.0);
        assert!(w.end <= 110.0);
        assert!(w.end - w.start >= AutoMixArtworkTuning::MIN_WINDOW_SECONDS - 1e-9);
    }

    #[test]
    fn no_window_when_nothing_left() {
        assert!(AutoMixArtworkTuning::window_after(100.0, 100.5, 5.0).is_none());
    }

    #[test]
    fn reveal_is_monotonic_and_bounded() {
        let mut last = -1.0;
        for i in 0..=20 {
            let p = i as f32 / 20.0;
            let v = AutoMixArtworkTuning::reveal_progress(p);
            assert!(v >= last - 1e-6);
            assert!((0.0..=1.0).contains(&v));
            last = v;
        }
        assert!((AutoMixArtworkTuning::reveal_progress(0.0)).abs() < 1e-6);
        assert!((AutoMixArtworkTuning::reveal_progress(1.0) - 1.0).abs() < 1e-6);
    }
}
