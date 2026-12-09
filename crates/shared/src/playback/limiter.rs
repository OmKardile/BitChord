//! The catch under the equaliser's partial make-up, ported from
//! `PeakLimiter.kt`. Instant attack, a smooth release, linked across
//! channels, no lookahead: a catcher for overs, not a mastering limiter.

/// Just under full scale, so float and 16-bit round the same way.
pub const CEILING: f32 = 0.985;

/// How quickly it lets go after a peak. A little slower than a normalization
/// limiter's: an EQ boost is usually in the bass, and a release that moves
/// within a bass cycle is heard as grit.
const RELEASE_SECONDS: f32 = 0.1;

#[derive(Debug, Clone)]
pub struct PeakLimiter {
    release_coef: f32,
    reduction: f32,
}

impl Default for PeakLimiter {
    fn default() -> Self {
        Self::new()
    }
}

impl PeakLimiter {
    pub fn new() -> Self {
        Self {
            release_coef: 1.0,
            reduction: 1.0,
        }
    }

    pub fn configure(&mut self, sample_rate: u32) {
        self.release_coef = if sample_rate == 0 {
            1.0
        } else {
            (1.0 - (-1.0 / (RELEASE_SECONDS * sample_rate as f32)).exp()) as f32
        };
        self.reduction = 1.0;
    }

    /// Lets go at once, for a seek or a bypass.
    pub fn reset(&mut self) {
        self.reduction = 1.0;
    }

    /// What to multiply a frame by, given the magnitude of its loudest
    /// channel. Audio thread only.
    pub fn gain_for(&mut self, peak: f32) -> f32 {
        let wanted = if peak > CEILING { CEILING / peak } else { 1.0 };
        self.reduction = if wanted < self.reduction {
            wanted
        } else {
            self.reduction + (wanted - self.reduction) * self.release_coef
        };
        self.reduction
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catches_overs_and_releases() {
        let mut limiter = PeakLimiter::new();
        limiter.configure(48_000);
        // A peak over the ceiling is pulled to it.
        let g = limiter.gain_for(2.0);
        assert!((g - CEILING / 2.0).abs() < 1e-6);
        // Silence afterwards: release climbs back towards 1 but never past it.
        let mut last = g;
        for _ in 0..1000 {
            last = limiter.gain_for(0.1);
        }
        assert!(last > g && last <= 1.0);
        // Long enough silence returns to unity.
        for _ in 0..48_000 {
            last = limiter.gain_for(0.1);
        }
        assert!((last - 1.0).abs() < 1e-3, "last was {last}");
    }

    #[test]
    fn quiet_peaks_untouched() {
        let mut limiter = PeakLimiter::new();
        limiter.configure(44_100);
        assert!((limiter.gain_for(0.5) - 1.0).abs() < 1e-6);
    }
}
