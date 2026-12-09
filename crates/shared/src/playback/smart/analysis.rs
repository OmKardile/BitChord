//! Stored offline analysis for one track, ported from `TrackAnalysis.kt`.
//! Nothing here is PCM: the policy and planner read these fields and their
//! confidences, and never touch audio. Every field is optional, because the
//! ladder in `assess_transition_tier` is built to degrade on missing evidence
//! rather than to require it.

use serde::{Deserialize, Serialize};

pub const STATUS_READY: &str = "ready";

/// One point on an energy curve. `energy` is in whatever scale the analyzer chose.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EnergySample {
    pub time: f64,
    pub energy: f64,
}

/// A candidate point for a transition to enter or leave on. `score` is the
/// analyzer's own confidence; `kind` is what it recognized.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MixCandidate {
    pub time: f64,
    pub score: f64,
    pub kind: String,
}

/// A ranked `MixCandidate`, carrying the score the policy actually ordered it by.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RankedMixCandidate {
    pub time: f64,
    pub score: f64,
    pub kind: String,
    pub rank_score: f64,
}

/// Beat This!'s beat grid over one side (opening or last minute) of a track.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BeatSide {
    /// Where the grid starts, in track seconds.
    pub start: f64,
    /// Seconds per beat on this side.
    pub beat_sec: f64,
    /// The beats themselves, as offsets from `start`, in track seconds.
    pub beats: Vec<f64>,
}

/// A window the vocal-separation model ran on, with its output unresampled.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CurveWindow {
    pub start: f64,
    pub end: f64,
    /// One value per analysis frame over the window.
    pub values: Vec<f64>,
}

/// Stored offline analysis for one track, in that track's own timeline seconds.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TrackAnalysis {
    /// Blank means "no status was reported", which counts as ready. Any other
    /// value must be `STATUS_READY` for the planner to trust the rest.
    #[serde(default)]
    pub status: String,
    /// Guards against a stale analysis being paired with the wrong track.
    #[serde(default)]
    pub track_id: String,
    #[serde(default)]
    pub duration: f64,

    #[serde(default)]
    pub bpm: f64,
    /// Seconds per beat. Redundant with `bpm`, but the analyzer measures it
    /// directly and it survives tempo drift better.
    #[serde(default)]
    pub beat_interval: f64,
    /// How far the beat grid can be trusted, 0..1. A catalog tempo lookup
    /// merges in at 0, so a metadata BPM alone can never authorize
    /// beat-matching.
    #[serde(default)]
    pub beat_confidence: f64,
    #[serde(default)]
    pub downbeats: Vec<f64>,
    #[serde(default)]
    pub phrase_boundaries: Vec<f64>,
    #[serde(default)]
    pub first_beat: f64,

    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub key_confidence: f64,

    /// Where the file starts making sound, and where the first musical event lands.
    #[serde(default)]
    pub audible_start_time: Option<f64>,
    #[serde(default)]
    pub pickup_time: Option<f64>,
    #[serde(default)]
    pub intro_end_time: f64,
    /// Where the content actually ends, excluding trailing silence.
    #[serde(default)]
    pub content_end_time: f64,
    #[serde(default)]
    pub outro_start_time: f64,

    #[serde(default)]
    pub mix_in_time: f64,
    #[serde(default)]
    pub mix_out_time: f64,
    #[serde(default)]
    pub mix_in_candidates: Vec<MixCandidate>,
    #[serde(default)]
    pub mix_out_candidates: Vec<MixCandidate>,

    #[serde(default)]
    pub energy_curve: Vec<EnergySample>,
    /// Low-band energy, present only when the analyzer ran a band split.
    #[serde(default)]
    pub low_energy_curve: Vec<EnergySample>,
    /// Per-sample vocal activity, indexed against `energy_curve` sample times.
    #[serde(default)]
    pub vocal_activity_mask: Vec<f64>,
    /// Whole-track vocal likelihood.
    #[serde(default)]
    pub vocal_probability: f64,

    /// Beat This!'s grid over the opening and over the last minute, kept apart.
    #[serde(default)]
    pub head_beats: Option<BeatSide>,
    #[serde(default)]
    pub tail_beats: Option<BeatSide>,
    /// The open-unmix model's own output over each window it ran on.
    #[serde(default)]
    pub vocal_windows: Vec<CurveWindow>,
    /// RMS level over the same windows.
    #[serde(default)]
    pub level_windows: Vec<CurveWindow>,
}

impl TrackAnalysis {
    /// Whether this analysis actually describes a track, as opposed to
    /// standing in for one that has not been analysed or could not be.
    pub fn is_usable(&self) -> bool {
        self.status == STATUS_READY && self.bpm > 0.0
    }

    /// The analyzer's seconds-per-beat when it measured one, `bpm` otherwise.
    pub fn beat_sec(&self) -> f64 {
        if self.beat_interval > 0.0 {
            self.beat_interval
        } else if self.bpm > 0.0 {
            60.0 / self.bpm
        } else {
            0.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_not_usable() {
        assert!(!TrackAnalysis::default().is_usable());
        let mut a = TrackAnalysis {
            status: STATUS_READY.into(),
            bpm: 120.0,
            ..Default::default()
        };
        assert!(a.is_usable());
        assert!((a.beat_sec() - 0.5).abs() < 1e-9);
        a.beat_interval = 0.51;
        assert!((a.beat_sec() - 0.51).abs() < 1e-9);
    }
}
