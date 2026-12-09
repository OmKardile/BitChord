//! The confidence-aware transition policy, ported from `TransitionPolicy.kt`.
//! Analysis happens ahead of playback, and the runtime only decides how
//! ambitious a transition the stored evidence can support. Ambition degrades
//! in explicit tiers as certainty falls rather than letting one engine quietly
//! do beat math on junk data.

use super::analysis::{EnergySample, MixCandidate, RankedMixCandidate, TrackAnalysis};

/// Below this the analyzer's beat grid is treated as a guess, and no renderer
/// may stretch or phase-align against it.
pub const MIN_BEATMATCH_CONFIDENCE: f64 = 0.55;

/// Below this on both tracks, even the DJ-assisted crossfade is off the table
/// and the mix degrades to a plain fade.
pub const MIN_DJ_CONFIDENCE: f64 = 0.2;

/// One octave either side of a typical dance tempo; outside this the analysis
/// is noise.
pub const MIN_BPM: f64 = 40.0;
pub const MAX_BPM: f64 = 220.0;

/// The blend's stretch window: the incoming song may be slowed down by at most
/// 10% and sped up by at most 25% to meet the outgoing tempo. Asymmetric
/// because the two directions fail differently.
pub const MIN_INCOMING_RATE: f64 = 0.9;
pub const MAX_INCOMING_RATE: f64 = 1.25;

/// A vocal-activity mask value at or above this counts as singing. Measured on
/// the open-unmix mask: a clear chorus reads 0.57–0.71, a soft verse over the
/// music 0.2–0.4, an instrumental break 0.02–0.15.
pub const VOCAL_ACTIVE_THRESHOLD: f64 = 0.25;

/// Where the DSP heuristic was tuned to call a frame sung.
const HEURISTIC_VOCAL_THRESHOLD: f64 = 0.6;

/// How much of the outgoing track's remaining *music* a transition may skip by
/// ending before its content does.
pub const MAX_DISCARDED_MUSIC_SECONDS: f64 = 12.0;

/// Fraction of a track's own loud-end reference below which a sample counts as
/// silence rather than music.
const AUDIBLE_ENERGY_FRACTION: f64 = 0.1;

/// How much simultaneous vocal a transition may carry before it counts as a
/// clash worth reshaping the overlap for. Not zero: a mask is a model's
/// estimate sampled on a coarse grid, and both edges of a vocal phrase are
/// soft.
pub const VOCAL_CLASH_TOLERANCE: f64 = 0.05;

/// How much each candidate type is trusted as an entry point before scoring.
fn mix_in_type_weight(kind: &str) -> f64 {
    match kind {
        "main_drop" => 0.5,
        "intro_drop" => 0.4,
        "pickup" => 0.15,
        "phrase" => 0.1,
        _ => 0.0,
    }
}

/// Mirrors the analyzer's own scoring of mix-out candidates.
fn mix_out_type_score(kind: &str) -> f64 {
    match kind {
        "energy_cliff" => 0.95,
        "interior_mix_out" => 0.95,
        "outro_start" => 0.9,
        "content_end" => 0.75,
        _ => 0.0,
    }
}

/// How ambitious a transition the stored evidence supports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionTier {
    /// Full beat-matched blend: tempo stretch, phase alignment, EQ handoff.
    Beatmatched,
    /// Beat-quantized anchors and an EQ handoff, but no stretch.
    DjAssisted,
    /// A plain equal-power crossfade.
    PlainCrossfade,
}

#[derive(Debug, Clone)]
pub struct TransitionPolicyVerdict {
    pub tier: TransitionTier,
    /// Ordered most-disqualifying first.
    pub reasons: Vec<String>,
    pub beat_confidence: f64,
}

/// Non-finite guards.
pub fn or_zero(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

pub fn clamp(value: f64, min: f64, max: f64) -> f64 {
    if value.is_finite() {
        value.max(min).min(max)
    } else {
        min
    }
}

/// Halves or doubles `incoming_bpm` until it is as close as possible to
/// `outgoing_bpm`, the way a DJ counts a 63 BPM track against a 126 BPM one.
pub fn align_tempo_octave(outgoing_bpm: f64, incoming_bpm: f64) -> f64 {
    if outgoing_bpm <= 0.0 || incoming_bpm <= 0.0 {
        return incoming_bpm;
    }
    let mut aligned = incoming_bpm;
    while aligned / outgoing_bpm > 1.5 {
        aligned /= 2.0;
    }
    while aligned / outgoing_bpm < 0.67 {
        aligned *= 2.0;
    }
    aligned
}

/// The rate the incoming song plays at to meet `outgoing_bpm` (its tempo
/// folded into the outgoing octave first): above 1 speeds it up.
pub fn incoming_rate_between(outgoing_bpm: f64, incoming_bpm: f64) -> f64 {
    if outgoing_bpm <= 0.0 || incoming_bpm <= 0.0 {
        return f64::NAN;
    }
    outgoing_bpm / align_tempo_octave(outgoing_bpm, incoming_bpm)
}

/// Whether a blend can beatmatch this pair inside the stretch window.
pub fn stretch_reachable(outgoing_bpm: f64, incoming_bpm: f64) -> bool {
    let rate = incoming_rate_between(outgoing_bpm, incoming_bpm);
    rate.is_finite() && rate >= MIN_INCOMING_RATE - 1e-9 && rate <= MAX_INCOMING_RATE + 1e-9
}

/// The DSP heuristic's vocal value, moved onto the model's scale: its own
/// decision boundary lands on `VOCAL_ACTIVE_THRESHOLD`, linearly on either
/// side, so it decides exactly what it used to.
pub fn heuristic_vocal_on_model_scale(value: f64) -> f64 {
    if !value.is_finite() {
        return value;
    }
    let v = value.clamp(0.0, 1.0);
    if v < HEURISTIC_VOCAL_THRESHOLD {
        v / HEURISTIC_VOCAL_THRESHOLD * VOCAL_ACTIVE_THRESHOLD
    } else {
        VOCAL_ACTIVE_THRESHOLD
            + (v - HEURISTIC_VOCAL_THRESHOLD) / (1.0 - HEURISTIC_VOCAL_THRESHOLD)
                * (1.0 - VOCAL_ACTIVE_THRESHOLD)
    }
}

/// Mean vocal activity over `start..end` on a track's own timeline, or None
/// when the analysis carries no usable mask there.
pub fn vocal_activity_between(analysis: &TrackAnalysis, start: f64, end: f64) -> Option<f64> {
    let mask = &analysis.vocal_activity_mask;
    let curve = &analysis.energy_curve;
    if mask.is_empty() || mask.len() != curve.len() || end <= start {
        return None;
    }
    let mut sum = 0.0;
    let mut count = 0;
    for (index, &value) in mask.iter().enumerate() {
        let time = curve[index].time;
        if !time.is_finite() || time < start || time > end {
            continue;
        }
        if !value.is_finite() {
            continue;
        }
        sum += value;
        count += 1;
    }
    if count > 0 { Some(sum / count as f64) } else { None }
}

/// Both windows measurably singing at once. None means "no evidence", which
/// never blocks.
pub fn is_vocal_clash(outgoing: Option<f64>, incoming: Option<f64>) -> bool {
    match (outgoing, incoming) {
        (Some(o), Some(i)) => o >= VOCAL_ACTIVE_THRESHOLD && i >= VOCAL_ACTIVE_THRESHOLD,
        _ => false,
    }
}

/// How strongly two windows sing over each other: 0 for nothing worth acting
/// on, 1 for two fully vocal passages landing on one another. Governed by the
/// quieter of the two, because a clash needs both sides.
pub fn vocal_overlap_amount(outgoing: Option<f64>, incoming: Option<f64>) -> f64 {
    let (Some(o), Some(i)) = (outgoing, incoming) else {
        return 0.0;
    };
    let both = o.min(i);
    if both <= VOCAL_ACTIVE_THRESHOLD {
        return 0.0;
    }
    ((both - VOCAL_ACTIVE_THRESHOLD) / (1.0 - VOCAL_ACTIVE_THRESHOLD)).clamp(0.0, 1.0)
}

/// The fraction of a planned overlap where **both** tracks are singing at the
/// same instant, or None when either side has no mask. Instant by instant: a
/// mean is the wrong statistic for a clash. Both curves are time-ascending,
/// so the incoming index only ever moves forward.
pub fn simultaneous_vocal_fraction(
    outgoing: &TrackAnalysis,
    incoming: &TrackAnalysis,
    out_start: f64,
    out_end: f64,
    in_start: f64,
    rate: f64,
) -> Option<f64> {
    let out_mask = &outgoing.vocal_activity_mask;
    let out_curve = &outgoing.energy_curve;
    let in_mask = &incoming.vocal_activity_mask;
    let in_curve = &incoming.energy_curve;
    if out_mask.is_empty() || out_mask.len() != out_curve.len() {
        return None;
    }
    if in_mask.is_empty() || in_mask.len() != in_curve.len() {
        return None;
    }
    if out_end <= out_start {
        return None;
    }
    let step = if rate.is_finite() && rate > 0.0 { rate } else { 1.0 };

    let mut in_index = 0usize;
    let mut both = 0usize;
    let mut total = 0usize;
    for (index, &mask_value) in out_mask.iter().enumerate() {
        let time = out_curve[index].time;
        if !time.is_finite() || time < out_start {
            continue;
        }
        if time > out_end {
            break;
        }
        total += 1;
        if mask_value < VOCAL_ACTIVE_THRESHOLD {
            continue;
        }
        let target = in_start + (time - out_start) * step;
        while in_index + 1 < in_curve.len() && in_curve[in_index + 1].time <= target {
            in_index += 1;
        }
        if in_mask[in_index] >= VOCAL_ACTIVE_THRESHOLD {
            both += 1;
        }
    }
    if total > 0 {
        Some(both as f64 / total as f64)
    } else {
        None
    }
}

/// Seconds of audible music in `start..end` on a track's own timeline, judged
/// against the track's own loud-end reference. None when there is no usable
/// curve.
pub fn audible_seconds_between(analysis: &TrackAnalysis, start: f64, end: f64) -> Option<f64> {
    let curve: &[EnergySample] = &analysis.energy_curve;
    if curve.len() < 2 || end <= start {
        return None;
    }
    let mut energies: Vec<f64> = curve
        .iter()
        .map(|p| p.energy)
        .filter(|e| e.is_finite() && *e >= 0.0)
        .collect();
    energies.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if energies.is_empty() {
        return None;
    }
    let reference = or_zero(energies[((energies.len() - 1) as f64 * 0.85).floor() as usize]);
    if reference <= 0.0 {
        return Some(0.0);
    }
    let threshold = reference * AUDIBLE_ENERGY_FRACTION;
    let first = curve.first()?.time;
    let last = curve.last()?.time;
    if !first.is_finite() || !last.is_finite() || last <= first {
        return None;
    }
    let sample_seconds = (last - first) / (curve.len() - 1) as f64;
    let mut audible = 0.0;
    for point in curve {
        if !point.time.is_finite() || point.time < start || point.time > end {
            continue;
        }
        if point.energy >= threshold {
            audible += sample_seconds;
        }
    }
    Some(audible)
}

/// The earliest point the analysis claims the track makes sound.
pub fn audible_start_of(analysis: &TrackAnalysis) -> f64 {
    let first_beat = if analysis.first_beat.is_finite() && analysis.first_beat > 0.0 {
        Some(analysis.first_beat)
    } else {
        None
    };
    let mut candidates: Vec<f64> = Vec::new();
    for c in [
        analysis.audible_start_time,
        analysis.pickup_time,
        first_beat,
    ] {
        if let Some(v) = c {
            if v.is_finite() && v >= 0.0 {
                candidates.push(v);
            }
        }
    }
    candidates.iter().cloned().fold(f64::INFINITY, f64::min)
        .min(f64::INFINITY)
        .min(f64::INFINITY)
}

/// The value in `values` closest to `target` within `tolerance`.
pub fn nearest_value(values: &[f64], target: f64, tolerance: f64) -> Option<f64> {
    values
        .iter()
        .filter(|v| v.is_finite() && (**v - target).abs() <= tolerance)
        .cloned()
        .min_by(|a, b| (a - target).abs().partial_cmp(&(b - target).abs()).unwrap())
}

/// Ranks a track's analyzed mix-in candidates as entry points for a
/// transition, best first.
pub fn rank_mix_in_candidates(analysis: &TrackAnalysis) -> Vec<RankedMixCandidate> {
    let candidates: Vec<&MixCandidate> = analysis
        .mix_in_candidates
        .iter()
        .filter(|c| c.time.is_finite() && c.time >= 0.0)
        .collect();
    if candidates.is_empty() {
        return Vec::new();
    }
    let beat_seconds = if or_zero(analysis.beat_interval) > 0.0 {
        or_zero(analysis.beat_interval)
    } else if or_zero(analysis.bpm) > 0.0 {
        60.0 / analysis.bpm
    } else {
        0.5
    };
    let audible_start = audible_start_of(analysis);
    let mut ranked: Vec<RankedMixCandidate> = candidates
        .iter()
        .map(|candidate| {
            let mut rank_score = or_zero(candidate.score) + mix_in_type_weight(&candidate.kind);
            if nearest_value(&analysis.downbeats, candidate.time, beat_seconds / 2.0).is_some() {
                rank_score += 0.1;
            }
            // A cold open: nothing before the point to play underneath the
            // outgoing track.
            if candidate.time - audible_start < beat_seconds * 4.0 {
                rank_score -= 0.2;
            }
            // Prefer entries whose run-up is instrumental.
            let vocal = vocal_activity_between(
                analysis,
                audible_start.max(candidate.time - beat_seconds * 16.0),
                candidate.time,
            );
            if let Some(vocal) = vocal {
                rank_score += (0.5 - vocal) * 0.4;
            }
            RankedMixCandidate {
                time: candidate.time,
                score: or_zero(candidate.score),
                kind: candidate.kind.clone(),
                rank_score,
            }
        })
        .collect();
    ranked.sort_by(|a, b| b.rank_score.partial_cmp(&a.rank_score).unwrap());
    ranked
}

/// Falls back to the scalar mix-out fields when the analysis carries no
/// candidate list.
fn mix_out_candidates_of(analysis: &TrackAnalysis, content_end: f64) -> Vec<MixCandidate> {
    let supplied: Vec<&MixCandidate> = analysis
        .mix_out_candidates
        .iter()
        .filter(|c| c.time.is_finite() && c.time > 0.0)
        .collect();
    let mut candidates: Vec<MixCandidate> = supplied
        .iter()
        .map(|c| MixCandidate {
            time: c.time,
            score: or_zero(c.score),
            kind: c.kind.clone(),
        })
        .collect();
    if supplied.is_empty() {
        let mix_out = or_zero(analysis.mix_out_time);
        let outro_start = or_zero(analysis.outro_start_time);
        if mix_out > 0.0 && mix_out < content_end - 1.0 {
            candidates.push(MixCandidate {
                time: mix_out,
                score: 0.95,
                kind: "energy_cliff".into(),
            });
        }
        if outro_start > 0.0 && outro_start < content_end - 1.0 {
            candidates.push(MixCandidate {
                time: outro_start,
                score: 0.9,
                kind: "outro_start".into(),
            });
        }
    }
    if !candidates
        .iter()
        .any(|c| (c.time - content_end).abs() < 0.05)
    {
        candidates.push(MixCandidate {
            time: content_end,
            score: 0.75,
            kind: "content_end".into(),
        });
    }
    candidates
}

/// Resolves the content end from the analysis and the caller's overrides.
fn resolve_content_end(analysis: &TrackAnalysis, content_end: f64, duration: f64) -> f64 {
    if content_end != 0.0 {
        return content_end;
    }
    if or_zero(analysis.content_end_time) != 0.0 {
        return or_zero(analysis.content_end_time);
    }
    if duration != 0.0 {
        return duration;
    }
    or_zero(analysis.duration)
}

/// A ranked mix-out candidate carrying how much music it would skip.
#[derive(Debug, Clone)]
pub struct RankedMixOut {
    pub time: f64,
    pub score: f64,
    pub kind: String,
    pub rank_score: f64,
    /// Seconds of music the candidate skips. With no energy curve the raw gap
    /// is charged in full.
    pub discarded_music_seconds: f64,
    pub measured: bool,
}

/// Ranks a track's analyzed mix-out candidates as places for a transition to
/// end, best first. Candidates that would skip more than
/// `MAX_DISCARDED_MUSIC_SECONDS` of remaining music are dropped outright.
pub fn rank_mix_out_candidates(
    analysis: &TrackAnalysis,
    content_end: f64,
    duration: f64,
) -> Vec<RankedMixOut> {
    let end = resolve_content_end(analysis, content_end, duration);
    if end <= 0.0 {
        return Vec::new();
    }
    let mut out: Vec<RankedMixOut> = mix_out_candidates_of(analysis, end)
        .iter()
        .map(|candidate| {
            let measured = audible_seconds_between(analysis, candidate.time, end);
            RankedMixOut {
                time: candidate.time,
                score: candidate.score,
                kind: candidate.kind.clone(),
                rank_score: candidate.score + mix_out_type_score(&candidate.kind),
                discarded_music_seconds: measured.unwrap_or((end - candidate.time).max(0.0)),
                measured: measured.is_some(),
            }
        })
        .filter(|c| c.discarded_music_seconds <= MAX_DISCARDED_MUSIC_SECONDS)
        .collect();
    out.sort_by(|a, b| {
        b.rank_score
            .partial_cmp(&a.rank_score)
            .unwrap()
            .then(b.time.partial_cmp(&a.time).unwrap())
    });
    out
}

/// Where the outgoing track's transition ends.
#[derive(Debug, Clone, Copy)]
pub struct MixOutAnchor {
    pub time: f64,
    pub kind: &'static str,
    pub discarded_music_seconds: f64,
}

pub fn resolve_mix_out_anchor(
    analysis: &TrackAnalysis,
    content_end: f64,
    duration: f64,
) -> MixOutAnchor {
    let end = resolve_content_end(analysis, content_end, duration);
    match rank_mix_out_candidates(analysis, end, duration).first() {
        Some(best) => MixOutAnchor {
            time: best.time,
            kind: "",
            discarded_music_seconds: best.discarded_music_seconds,
        },
        None => MixOutAnchor {
            time: end,
            kind: "content_end",
            discarded_music_seconds: 0.0,
        },
    }
}

/// Decides how ambitious a transition the stored analysis supports. Reasons
/// are ordered most-disqualifying first.
pub fn assess_transition_tier(
    analysis: &TrackAnalysis,
    next_analysis: &TrackAnalysis,
    _advanced: bool,
) -> TransitionPolicyVerdict {
    let outgoing_bpm = or_zero(analysis.bpm);
    let incoming_bpm = or_zero(next_analysis.bpm);
    let outgoing_confidence = or_zero(analysis.beat_confidence);
    let incoming_confidence = or_zero(next_analysis.beat_confidence);
    let floor_confidence = outgoing_confidence.min(incoming_confidence);
    let mut reasons: Vec<String> = Vec::new();

    if outgoing_bpm < MIN_BPM || outgoing_bpm > MAX_BPM {
        reasons.push("outgoing-tempo".into());
    }
    if incoming_bpm < MIN_BPM || incoming_bpm > MAX_BPM {
        reasons.push("incoming-tempo".into());
    }
    if !reasons.is_empty() {
        return TransitionPolicyVerdict {
            tier: TransitionTier::PlainCrossfade,
            reasons,
            beat_confidence: floor_confidence,
        };
    }

    if outgoing_confidence < MIN_DJ_CONFIDENCE && incoming_confidence < MIN_DJ_CONFIDENCE {
        return TransitionPolicyVerdict {
            tier: TransitionTier::PlainCrossfade,
            reasons: vec!["beat-confidence".into()],
            beat_confidence: floor_confidence,
        };
    }

    if !stretch_reachable(outgoing_bpm, incoming_bpm) {
        reasons.push("tempo-distance".into());
    }
    if outgoing_confidence < MIN_BEATMATCH_CONFIDENCE
        || incoming_confidence < MIN_BEATMATCH_CONFIDENCE
    {
        reasons.push("beat-confidence".into());
    }

    TransitionPolicyVerdict {
        tier: if reasons.is_empty() {
            TransitionTier::Beatmatched
        } else {
            TransitionTier::DjAssisted
        },
        reasons,
        beat_confidence: floor_confidence,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analysis(bpm: f64, confidence: f64) -> TrackAnalysis {
        TrackAnalysis {
            status: super::super::analysis::STATUS_READY.into(),
            bpm,
            beat_confidence: confidence,
            ..Default::default()
        }
    }

    #[test]
    fn octave_alignment() {
        assert!((align_tempo_octave(126.0, 63.0) - 126.0).abs() < 1e-9);
        assert!((align_tempo_octave(63.0, 126.0) - 63.0).abs() < 1e-9);
        assert!((align_tempo_octave(120.0, 120.0) - 120.0).abs() < 1e-9);
    }

    #[test]
    fn tiers_degrade() {
        // Confident, close tempi: full beatmatch.
        let verdict = assess_transition_tier(&analysis(124.0, 0.9), &analysis(126.0, 0.85), false);
        assert_eq!(verdict.tier, TransitionTier::Beatmatched);
        // Far tempi: DJ-assisted, not beatmatched.
        let verdict = assess_transition_tier(&analysis(124.0, 0.9), &analysis(80.0, 0.85), false);
        assert_eq!(verdict.tier, TransitionTier::DjAssisted);
        assert!(verdict.reasons.contains(&"tempo-distance".to_string()));
        // No confidence on either side: plain crossfade.
        let verdict = assess_transition_tier(&analysis(124.0, 0.1), &analysis(126.0, 0.05), false);
        assert_eq!(verdict.tier, TransitionTier::PlainCrossfade);
        // Wild tempo: plain crossfade.
        let verdict = assess_transition_tier(&analysis(20.0, 0.9), &analysis(126.0, 0.85), false);
        assert_eq!(verdict.tier, TransitionTier::PlainCrossfade);
    }

    #[test]
    fn stretch_window_is_asymmetric() {
        assert!((incoming_rate_between(100.0, 100.0) - 1.0).abs() < 1e-9);
        // 80 bpm against 100: rate = 1.25, exactly at the ceiling.
        assert!((incoming_rate_between(100.0, 80.0) - 1.25).abs() < 1e-9);
        assert!(stretch_reachable(100.0, 80.0));
        assert!(!stretch_reachable(100.0, 70.0));
        assert!(!stretch_reachable(100.0, 120.0)); // rate 0.833 < 0.9
    }

    #[test]
    fn vocal_clash_detection() {
        assert!(is_vocal_clash(Some(0.6), Some(0.3)));
        assert!(!is_vocal_clash(Some(0.6), Some(0.1)));
        assert!(!is_vocal_clash(Some(0.6), None));
        let amount = vocal_overlap_amount(Some(0.8), Some(0.625));
        assert!((amount - 0.5).abs() < 1e-9);
        assert!((vocal_overlap_amount(Some(0.1), Some(0.9))).abs() < 1e-9);
    }
}
