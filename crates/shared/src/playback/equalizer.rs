//! The equalizer's fixed ten-slot layout and its rendered curve, ported from
//! `EqualizerCurve.kt`. Both equalizer tabs drive the *same* ten slots; a slot
//! the current tab doesn't use is held at 0 dB rather than removed, so
//! switching tab or preset is a gain change like any other and glides
//! silently.

/// The shape of one filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterKind {
    Bell,
    LowShelf,
    HighShelf,
}

/// A slot's fixed identity: its shape and where on the spectrum it sits.
#[derive(Debug, Clone, Copy)]
pub struct FilterSlot {
    pub kind: FilterKind,
    pub frequency_hz: f32,
}

/// Every filter either tab can ask for, in one fixed list.
pub struct EqLayout;

impl EqLayout {
    /// The seven centres the manual tab puts a slider under.
    pub const MANUAL_BANDS_HZ: [f32; 7] = [60.0, 150.0, 400.0, 1000.0, 2500.0, 6000.0, 14000.0];

    /// Wide enough to overlap its neighbours — the centres are about 1.3
    /// octaves apart, so a Q near 1 means pushing every slider up lifts the
    /// whole band evenly.
    pub const MANUAL_Q: f32 = 1.0;

    /// Slots 0..6: the manual tab.
    pub const MANUAL_FIRST: usize = 0;
    pub const MANUAL_COUNT: usize = 7;

    /// Slots 7..9: the tone pad's tilt pair and its mid contour.
    pub const TONE_LOW: usize = 7;
    pub const TONE_MID: usize = 8;
    pub const TONE_HIGH: usize = 9;

    pub const SLOTS: usize = 10;

    pub fn slots() -> Vec<FilterSlot> {
        let mut slots = Vec::with_capacity(Self::SLOTS);
        for (index, hz) in Self::MANUAL_BANDS_HZ.iter().enumerate() {
            let kind = if index == 0 {
                FilterKind::LowShelf
            } else if index == Self::MANUAL_BANDS_HZ.len() - 1 {
                FilterKind::HighShelf
            } else {
                FilterKind::Bell
            };
            slots.push(FilterSlot {
                kind,
                frequency_hz: *hz,
            });
        }
        slots.push(FilterSlot {
            kind: FilterKind::LowShelf,
            frequency_hz: 250.0,
        });
        slots.push(FilterSlot {
            kind: FilterKind::Bell,
            frequency_hz: 1000.0,
        });
        slots.push(FilterSlot {
            kind: FilterKind::HighShelf,
            frequency_hz: 4000.0,
        });
        slots
    }

    /// How far a manual slider travels either way.
    pub const MANUAL_RANGE_DB: f32 = 12.0;

    /// How far the tone pad travels on each axis, in whole steps.
    pub const TONE_STEPS: i32 = 5;

    /// Decibels per step of the pad, so a corner is ±6 dB.
    pub const TONE_DB_PER_STEP: f32 = 1.2;

    /// Frequency of the tone pad's tilt pair, for the UI to describe.
    pub const TONE_TILT_HZ: [f32; 2] = [250.0, 4000.0];
}

/// A tuning, rendered: what every slot is set to right now.
#[derive(Debug, Clone)]
pub struct EqCurve {
    pub gains_db: Vec<f32>,
    pub qs: Vec<f32>,
    /// Make-up attenuation, always at or below zero: half of however far the
    /// curve's loudest point was pushed up. Half rather than all of it — the
    /// overs the remaining half lets through are rare and brief, and
    /// `PeakLimiter` takes them instead.
    pub preamp_db: f32,
}

impl EqCurve {
    /// Builds a curve and works out the attenuation it needs.
    pub fn of(gains_db: Vec<f32>, qs: Vec<f32>) -> Self {
        let preamp = preamp_for(&gains_db, &qs);
        Self {
            gains_db,
            qs,
            preamp_db: preamp,
        }
    }

    pub fn flat() -> Self {
        Self::of(vec![0.0; EqLayout::SLOTS], vec![0.707; EqLayout::SLOTS])
    }
}

/// The seven sliders, as a curve. Slots the tone pad owns stay flat.
pub fn manual_curve(bands_db: &[f32]) -> EqCurve {
    let mut gains = vec![0.0f32; EqLayout::SLOTS];
    let mut qs = vec![0.707f32; EqLayout::SLOTS];
    for band in 0..EqLayout::MANUAL_COUNT {
        let g = bands_db.get(band).copied().unwrap_or(0.0);
        gains[EqLayout::MANUAL_FIRST + band] =
            g.clamp(-EqLayout::MANUAL_RANGE_DB, EqLayout::MANUAL_RANGE_DB);
        qs[EqLayout::MANUAL_FIRST + band] = EqLayout::MANUAL_Q;
    }
    EqCurve::of(gains, qs)
}

/// The tone pad, as a curve. `x` tilts (left warm, right bright); `y` is the
/// contour (down scoops the mids into a V, up pushes them forward). `focused`
/// narrows all three.
pub fn tone_curve(x: i32, y: i32, focused: bool) -> EqCurve {
    let mut gains = vec![0.0f32; EqLayout::SLOTS];
    let mut qs = vec![0.707f32; EqLayout::SLOTS];
    let steps = EqLayout::TONE_STEPS;
    let clamp = |v: i32| v.clamp(-steps, steps);
    let tilt = clamp(x) as f32 * EqLayout::TONE_DB_PER_STEP;
    let contour = clamp(y) as f32 * EqLayout::TONE_DB_PER_STEP;

    gains[EqLayout::TONE_LOW] = -tilt;
    gains[EqLayout::TONE_HIGH] = tilt;
    gains[EqLayout::TONE_MID] = contour;

    let shelf_q = if focused { 0.9 } else { 0.5 };
    let bell_q = if focused { 2.2 } else { 0.7 };
    qs[EqLayout::TONE_LOW] = shelf_q;
    qs[EqLayout::TONE_HIGH] = shelf_q;
    qs[EqLayout::TONE_MID] = bell_q;
    EqCurve::of(gains, qs)
}

/// How much of a curve's peak boost `preamp_for` takes back; the `PeakLimiter`
/// covers the rest.
const MAKEUP_FRACTION: f32 = 0.5;
const RESPONSE_POINTS: usize = 240;

/// How far down the curve is pulled: half of its peak boost. Walks the summed
/// response — magnitudes multiply through a cascade, so decibels add — and
/// takes its actual peak. Runs on whoever changed the setting, never on the
/// audio thread.
fn preamp_for(gains_db: &[f32], qs: &[f32]) -> f32 {
    let slots = EqLayout::slots();
    let mut peak = 0.0f32;
    for point in 0..RESPONSE_POINTS {
        let hz = response_frequency(point);
        let mut sum = 0.0f32;
        for slot in 0..EqLayout::SLOTS {
            sum += section_gain_db(slots[slot], gains_db[slot], qs[slot], hz);
        }
        if sum > peak {
            peak = sum;
        }
    }
    -peak * MAKEUP_FRACTION
}

/// Log-spaced across the audible band: 20 Hz to 20 kHz.
fn response_frequency(point: usize) -> f32 {
    let fraction = point as f64 / (RESPONSE_POINTS - 1) as f64;
    (20.0 * 1000.0f64.powf(fraction)) as f32
}

/// One section's contribution at `hz`, in decibels. The analog prototypes
/// these are the magnitudes of are exactly what the processor's
/// state-variable mixes realise.
pub fn section_gain_db(slot: FilterSlot, gain_db: f32, q: f32, hz: f32) -> f32 {
    if gain_db.abs() < 0.01 {
        return 0.0;
    }
    let a = 10.0f64.powf(gain_db as f64 / 40.0);
    let a2 = a * a;
    let x = hz as f64 / slot.frequency_hz as f64;
    let x2 = x * x;
    let qq = (q as f64) * (q as f64);
    let magnitude = match slot.kind {
        FilterKind::Bell => {
            let flat = (1.0 - x2) * (1.0 - x2);
            ((flat + x2 * a2 / qq) / (flat + x2 / (a2 * qq))).sqrt()
        }
        FilterKind::LowShelf => {
            let common = x2 * a / qq;
            a * (((a - x2) * (a - x2) + common) / ((1.0 - a * x2) * (1.0 - a * x2) + common)).sqrt()
        }
        FilterKind::HighShelf => {
            let common = x2 * a / qq;
            a * (((1.0 - a * x2) * (1.0 - a * x2) + common) / ((a - x2) * (a - x2) + common)).sqrt()
        }
    };
    (20.0 * magnitude.log10()) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_curve_needs_no_attenuation() {
        let curve = EqCurve::flat();
        assert!((curve.preamp_db - 0.0).abs() < 1e-6);
    }

    #[test]
    fn boosted_bass_pulls_half_back() {
        let curve = manual_curve(&[12.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        // The summed peak at low frequencies approaches ~12 dB; preamp is
        // half of it, i.e. around -6 dB.
        assert!(curve.preamp_db < -5.0 && curve.preamp_db > -7.0, "preamp was {}", curve.preamp_db);
    }

    #[test]
    fn tone_tilt_moves_both_ends_opposite() {
        let curve = tone_curve(5, 0, false);
        assert!((curve.gains_db[EqLayout::TONE_LOW] + 6.0).abs() < 1e-4);
        assert!((curve.gains_db[EqLayout::TONE_HIGH] - 6.0).abs() < 1e-4);
        assert!((curve.gains_db[EqLayout::TONE_MID] - 0.0).abs() < 1e-4);
    }

    #[test]
    fn shelf_lifts_below_its_corner() {
        let slot = FilterSlot { kind: FilterKind::LowShelf, frequency_hz: 60.0 };
        // A +12 dB low shelf: 20 Hz is well below the corner, nearly +12 dB.
        let low = section_gain_db(slot, 12.0, 0.707, 20.0);
        assert!(low > 11.0 && low < 12.5, "low was {low}");
        // 14 kHz is far above it, nearly 0 dB.
        let high = section_gain_db(slot, 12.0, 0.707, 14000.0);
        assert!(high.abs() < 0.5, "high was {high}");
    }
}
