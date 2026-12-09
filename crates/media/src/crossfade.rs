//! Standard crossfade and the smart fade, ported from
//! `CrossfadeController.kt` and the web player's `equalPowerFade.ts`: an
//! equal-power curve — the two decks' gains squared sum to one, which is what
//! keeps the loudness constant through the blend on any speaker setup.

use bitchord_shared::playback::smart::planner::{CrossfadeMode, TransitionPlan};

/// The gain of one deck at `progress` (0..1) of an equal-power crossfade.
/// At the midpoint both decks sit at -3 dB, where perceived loudness is
/// continuous.
pub fn equal_power_at(progress: f64) -> (f64, f64) {
    let t = progress.clamp(0.0, 1.0);
    let cos = (std::f64::consts::FRAC_PI_2 * t).cos();
    let sin = (std::f64::consts::FRAC_PI_2 * t).sin();
    (cos, sin)
}

/// One precomputed crossfade curve, sampled at a fixed rate.
#[derive(Debug, Clone)]
pub struct CrossfadeCurve {
    /// Outgoing deck gain per frame.
    pub fade_out: Vec<f32>,
    /// Incoming deck gain per frame.
    pub fade_in: Vec<f32>,
}

impl CrossfadeCurve {
    pub fn equal_power(frames: usize) -> Self {
        let mut fade_out = Vec::with_capacity(frames);
        let mut fade_in = Vec::with_capacity(frames);
        for i in 0..frames {
            let t = if frames > 1 {
                i as f64 / (frames - 1) as f64
            } else {
                1.0
            };
            let (out, in_) = equal_power_at(t);
            fade_out.push(out as f32);
            fade_in.push(in_ as f32);
        }
        Self { fade_out, fade_in }
    }

    pub fn len(&self) -> usize {
        self.fade_out.len()
    }

    pub fn is_empty(&self) -> bool {
        self.fade_out.is_empty()
    }

    /// Gains at frame `i`, clamped.
    pub fn at(&self, i: usize) -> (f32, f32) {
        let i = i.min(self.fade_out.len().saturating_sub(1));
        (self.fade_out[i], self.fade_in[i])
    }
}

/// The state of one live crossfade.
#[derive(Debug, Clone, PartialEq)]
pub enum CrossfadePhase {
    /// Not blending.
    Idle,
    /// Outgoing deck fading out, incoming fading in.
    Blending {
        /// Frames remaining in the blend.
        frames_left: usize,
    },
}

/// Drives one crossfade between two decks.
#[derive(Debug)]
pub struct CrossfadeController {
    mode: CrossfadeMode,
    seconds: f64,
    sample_rate: u32,
    curve: CrossfadeCurve,
    phase: CrossfadePhase,
    /// The plan the smart fade is executing, when there is one.
    plan: Option<TransitionPlan>,
}

impl Default for CrossfadeController {
    fn default() -> Self {
        Self::new()
    }
}

impl CrossfadeController {
    pub fn new() -> Self {
        Self {
            mode: CrossfadeMode::Standard,
            seconds: 0.0,
            sample_rate: 48_000,
            curve: CrossfadeCurve::equal_power(0),
            phase: CrossfadePhase::Idle,
            plan: None,
        }
    }

    pub fn configure(&mut self, sample_rate: u32, seconds: f64, mode: CrossfadeMode) {
        self.sample_rate = sample_rate;
        self.seconds = seconds;
        self.mode = mode;
    }

    pub fn mode(&self) -> CrossfadeMode {
        self.mode
    }

    pub fn seconds(&self) -> f64 {
        self.seconds
    }

    pub fn phase(&self) -> &CrossfadePhase {
        &self.phase
    }

    pub fn is_blending(&self) -> bool {
        matches!(self.phase, CrossfadePhase::Blending { .. })
    }

    /// Arms a standard equal-power crossfade of `seconds` (0 disables).
    pub fn arm_standard(&mut self, seconds: f64) {
        if seconds <= 0.0 {
            self.cancel();
            return;
        }
        let frames = (seconds * self.sample_rate as f64).round() as usize;
        self.curve = CrossfadeCurve::equal_power(frames);
        self.plan = None;
        self.phase = CrossfadePhase::Blending {
            frames_left: frames,
        };
    }

    /// Arms a smart (Automix) transition from a plan.
    pub fn arm_smart(&mut self, plan: TransitionPlan) {
        let frames = (plan.fade_seconds * self.sample_rate as f64).round() as usize;
        self.curve = CrossfadeCurve::equal_power(frames);
        self.plan = Some(plan);
        self.phase = CrossfadePhase::Blending {
            frames_left: frames,
        };
    }

    pub fn cancel(&mut self) {
        self.phase = CrossfadePhase::Idle;
        self.plan = None;
    }

    /// The gains to apply this frame, and whether the blend just finished.
    pub fn tick(&mut self) -> (f32, f32, bool) {
        match &mut self.phase {
            CrossfadePhase::Idle => (1.0, 0.0, false),
            CrossfadePhase::Blending { frames_left } => {
                let total = self.curve.len();
                if total == 0 {
                    self.phase = CrossfadePhase::Idle;
                    return (0.0, 1.0, true);
                }
                let done = *frames_left == 0;
                if done {
                    self.phase = CrossfadePhase::Idle;
                    self.plan = None;
                    (0.0, 1.0, true)
                } else {
                    let index = total - *frames_left;
                    let (out, in_) = self.curve.at(index);
                    *frames_left -= 1;
                    (out, in_, false)
                }
            }
        }
    }

    /// Where in the blend we are, 0..1, for the UI's sweep.
    pub fn progress(&self) -> f32 {
        match self.phase {
            CrossfadePhase::Idle => 1.0,
            CrossfadePhase::Blending { frames_left } => {
                let total = self.curve.len();
                if total == 0 {
                    return 1.0;
                }
                1.0 - frames_left as f32 / total as f32
            }
        }
    }

    /// The plan under execution, for stats.
    pub fn plan(&self) -> Option<&TransitionPlan> {
        self.plan.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_power_midpoint_is_minus_3db() {
        let (out, in_) = equal_power_at(0.5);
        assert!((out - in_).abs() < 1e-12);
        assert!((20.0 * out.log10() + 3.0103).abs() < 0.01, "out={out}");
        // Powers sum to one.
        let (o, i) = equal_power_at(0.3);
        assert!((o * o + i * i - 1.0).abs() < 1e-12);
    }

    #[test]
    fn curve_endpoints() {
        let curve = CrossfadeCurve::equal_power(101);
        let (out_start, in_start) = curve.at(0);
        let (out_end, in_end) = curve.at(100);
        assert!((out_start - 1.0).abs() < 1e-9 && in_start.abs() < 1e-9);
        assert!((out_end - 0.0).abs() < 1e-9 && (in_end - 1.0).abs() < 1e-9);
    }

    #[test]
    fn controller_runs_to_completion() {
        let mut controller = CrossfadeController::new();
        controller.configure(1000, 0.1, CrossfadeMode::Standard);
        controller.arm_standard(0.1);
        assert!(controller.is_blending());
        let mut finished = false;
        let mut ticks = 0;
        for _ in 0..200 {
            let (_, _, done) = controller.tick();
            ticks += 1;
            if done {
                finished = true;
                break;
            }
        }
        assert!(finished);
        assert_eq!(ticks, 101); // 0.1s * 1000Hz + the completion tick
        assert!(!controller.is_blending());
        assert!((controller.progress() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn zero_seconds_disables() {
        let mut controller = CrossfadeController::new();
        controller.arm_standard(0.0);
        assert!(!controller.is_blending());
    }
}
