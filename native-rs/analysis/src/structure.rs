//! Port of BuildStructure (audio_analysis.cpp).

use crate::envelope::*;
use crate::*;

// Models 4/4 music in eight-bar (32-beat) phrases and snaps transition cues to
// the inferred downbeat grid; energy is used only for boundary/type refinement.
pub(crate) fn build_structure(envelope: &EnvelopeResult, result: &mut AnalysisResult) {
    let phrase_seconds = if result.beat_interval > 0.0 { result.beat_interval * 32.0 } else { 16.0 };
    let phrase_start = if !result.downbeats.is_empty() {
        result.downbeats[0]
    } else {
        envelope.audible_start
    };
    let first_window = (envelope.audible_start / envelope.window_seconds) as usize;
    let four_seconds = (4.0 / envelope.window_seconds).max(1.0) as usize;
    let quiet_windows = ((3.0 / envelope.window_seconds) as f64).round().max(1.0) as usize;
    let recovery_windows = quiet_windows;
    let mut strong_window = first_window;
    for index in first_window..envelope.levels.len() {
        if index + four_seconds > envelope.levels.len() { break; }
        if average(&envelope.levels, index, index + four_seconds) >= envelope.reference * 0.62 {
            strong_window = index;
            break;
        }
    }
    let raw_intro = (phrase_start + phrase_seconds).max(strong_window as f64 * envelope.window_seconds);
    result.intro_end_time = clamp(
        nearest_downbeat(&result.downbeats, raw_intro, raw_intro),
        envelope.audible_start,
        envelope.content_end.min(48.0),
    );

    let mut raw_outro = result.intro_end_time.max(envelope.content_end - phrase_seconds);
    let search_start = (result.intro_end_time.max(envelope.content_end * 0.6) / envelope.window_seconds) as usize;
    for index in search_start..envelope.levels.len() {
        if index + four_seconds >= envelope.levels.len() { break; }
        let section_average = average(&envelope.levels, index, index + four_seconds);
        let tail_average = average(&envelope.levels, index, envelope.levels.len());
        if section_average >= envelope.reference * 0.68 || tail_average >= envelope.reference * 0.72 {
            continue;
        }
        // A candidate may begin just before a breakdown because its four-second
        // average straddles the energy drop. Look for the complete quiet/recovery
        // sequence instead of judging only the candidate's first window.
        if !has_quiet_then_recovery(&envelope.levels, index, quiet_windows.max(recovery_windows), envelope.reference) {
            raw_outro = index as f64 * envelope.window_seconds;
            break;
        }
    }
    result.outro_start_time = clamp(
        nearest_downbeat(&result.downbeats, raw_outro, raw_outro),
        result.intro_end_time,
        envelope.content_end,
    );

    result.phrase_boundaries.push(phrase_start);
    let mut time = phrase_start + phrase_seconds;
    while time < envelope.content_end {
        result.phrase_boundaries.push(time);
        time += phrase_seconds;
    }
    result.phrase_boundaries.push(result.intro_end_time);
    result.phrase_boundaries.push(result.outro_start_time);
    if result.phrase_boundaries.is_empty() || *result.phrase_boundaries.last().unwrap() < envelope.content_end - 0.05 {
        result.phrase_boundaries.push(envelope.content_end);
    }
    result.phrase_boundaries.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    // std::unique with |a-b| < 0.05: keep first of each equal-run.
    let mut deduped: Vec<f64> = Vec::new();
    for &value in &result.phrase_boundaries {
        if let Some(&last) = deduped.last() {
            if (last - value).abs() < 0.05 { continue; }
        }
        deduped.push(value);
    }
    result.phrase_boundaries = deduped;

    for index in 0..result.phrase_boundaries.len().saturating_sub(1) {
        let start = result.phrase_boundaries[index];
        let end = result.phrase_boundaries[index + 1];
        let energy_start = (start / envelope.window_seconds) as usize;
        let energy_end = (end / envelope.window_seconds).ceil() as usize;
        let energy = average(&envelope.levels, energy_start, energy_end);
        let mut kind = "body";
        if end <= result.intro_end_time + 0.1 { kind = "intro"; }
        else if start >= result.outro_start_time - 0.1 { kind = "outro"; }
        else if energy < envelope.reference * 0.58 { kind = "breakdown"; }
        result.phrases.push(Phrase {
            start, end,
            r#type: kind.to_string(),
            confidence: clamp(energy / envelope.reference.max(1e-6), 0.0, 1.0),
        });
    }

    let eight_bar_target = if result.beat_interval > 0.0 {
        phrase_start + result.beat_interval * 32.0
    } else {
        result.intro_end_time
    };
    let latest_cue = envelope.audible_start.max(36.0f64.min(envelope.content_end * 0.28));
    // The first eight-bar boundary is the useful dominance target. A later
    // energy-based intro boundary can describe the song structure, but seeking
    // to it discards a musical intro that can be pre-rolled under the outgoing
    // track.
    let bounded_target = latest_cue.min(eight_bar_target);
    result.mix_in_time = clamp(
        downbeat_at_or_before(&result.downbeats, bounded_target, bounded_target),
        envelope.audible_start,
        latest_cue,
    );
    let cue_window = (result.mix_in_time / envelope.window_seconds) as usize;
    let cue_energy = average(&envelope.levels, cue_window, cue_window + four_seconds);
    result.mix_in_confidence = clamp(
        result.beat_confidence * 0.65 + clamp(cue_energy / envelope.reference.max(1e-6), 0.0, 1.0) * 0.35,
        0.0, 1.0,
    );

    let mut mix_ins: Vec<MixCuePoint> = Vec::new();
    mix_ins.push(MixCuePoint { time: result.audible_start_time, score: 0.8, r#type: "pickup".into() });
    if result.mix_in_time > result.audible_start_time + 0.1 {
        mix_ins.push(MixCuePoint { time: result.mix_in_time, score: 0.9, r#type: "intro_drop".into() });
    }
    let drop_cue = if result.beat_interval > 0.0 { phrase_start + result.beat_interval * 32.0 } else { result.intro_end_time };
    if drop_cue > result.mix_in_time + 0.5 && drop_cue < envelope.content_end * 0.4 {
        let aligned_drop = downbeat_at_or_before(&result.downbeats, drop_cue, drop_cue);
        mix_ins.push(MixCuePoint { time: aligned_drop, score: 0.95, r#type: "main_drop".into() });
    }
    result.mix_in_candidates = mix_ins;

    let mut mix_outs: Vec<MixCuePoint> = Vec::new();
    if result.mix_out_time > 0.0 && result.mix_out_time < envelope.content_end - 1.0 {
        // FindMixOutTime only returns an interior anchor after observing an abrupt
        // energy collapse into silence. Preserve that meaning for the planner.
        mix_outs.push(MixCuePoint { time: result.mix_out_time, score: 0.95, r#type: "energy_cliff".into() });
    }
    mix_outs.push(MixCuePoint { time: result.outro_start_time, score: 0.9, r#type: "outro_start".into() });
    mix_outs.push(MixCuePoint { time: envelope.content_end, score: 0.75, r#type: "content_end".into() });
    result.mix_out_candidates = mix_outs;
}
