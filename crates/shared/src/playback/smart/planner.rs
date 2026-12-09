//! Turns stored analysis into a concrete transition plan for one pair of
//! tracks, ported from `TransitionPlanner.kt` (itself a merge of Orchard's
//! TransitionPlanner and WsolaPlanner). Nothing here touches PCM; the planner
//! decides *where* a transition happens and *how* ambitious it is. The
//! crossfade controller is what executes a plan.

use super::analysis::TrackAnalysis;
use super::policy::{
    align_tempo_octave, assess_transition_tier, audible_start_of, or_zero,
    rank_mix_in_candidates, resolve_mix_out_anchor, simultaneous_vocal_fraction, TransitionTier,
    MAX_DISCARDED_MUSIC_SECONDS, MIN_INCOMING_RATE, MAX_INCOMING_RATE,
};

/// Which crossfade behaviour the listener asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CrossfadeMode {
    #[default]
    Standard,
    Smart,
}

/// The minimal facts about a queue item the planner needs.
#[derive(Debug, Clone, Default)]
pub struct TransitionTrackInfo {
    pub id: String,
    pub duration_ms: i64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_id: String,
}

/// Four bars. Overlaps are counted in beats because that is what the ear
/// hears; the seconds values are rails for tempi where four bars would be
/// absurd. Eight to sixteen beats is the range the automatic-DJ literature
/// reports for stable dance material, and less for dense pop.
const AUTO_TRANSITION_MAX_BEATS: f64 = 16.0;
const AUTO_MIN_SECONDS: f64 = 4.0;
const AUTO_FAST_TRACK_MIN_SECONDS: f64 = 6.0;
const AUTO_TRANSITION_MAX_SECONDS: f64 = 12.0;
const AUTO_FALLBACK_SECONDS: f64 = 8.0;

/// The Automix window: a mix lives entirely within the last 30 s of the
/// outgoing track and the first 30 s of the incoming one.
const MIX_WINDOW_SECONDS: f64 = 30.0;

/// Below this a track would spend too much of itself transitioning to be worth planning.
const MIN_SMART_DURATION_SECONDS: f64 = 45.0;

/// Leave enough incoming material after a calibrated handoff to avoid landing in its outro.
const MIN_INCOMING_CLEARANCE_SECONDS: f64 = 5.0;

/// Which blend the plan runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransitionStyle {
    /// A plain equal-power crossfade.
    #[default]
    Crossfade,
    /// A closing low-pass over the outgoing track.
    DjFilter,
    /// A low-end handover at `bass_swap_fraction`.
    DjBlend,
    /// Loop mix: both decks on loops under a shared tempo ramp.
    LoopMix,
}

/// The filter transition variant the renderer rides, when the style asks for one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FilterTransitionVariant {
    #[default]
    None,
    /// A low-pass sweep, closing over the outgoing deck.
    LowPassSweep,
    /// A high-pass rise, draining the outgoing loop.
    HighPassRise,
    /// Both at once, moving in opposite directions.
    BandPassPeel,
}

/// A concrete transition plan for one pair of tracks.
#[derive(Debug, Clone, Default)]
pub struct TransitionPlan {
    /// The outgoing track's own seconds at which the blend begins.
    pub transition_start: f64,
    /// The outgoing track's own seconds at which the blend ends.
    pub transition_end: f64,
    /// The fade length in seconds of wall-clock audio.
    pub fade_seconds: f64,
    /// Where the incoming track is cued, in its own seconds.
    pub incoming_cue_time: f64,
    /// The rate the incoming track plays at to align tempo.
    pub incoming_playback_rate: f64,
    pub style: TransitionStyle,
    pub filter_variant: FilterTransitionVariant,
    /// Where in the blend, 0..1, the low end changes hands; negative when it does not.
    pub bass_swap_fraction: f64,
    /// How many beats the overlap covers, when the grid is trusted.
    pub beats: i32,
    pub blocked_reason: Option<String>,
    /// Whether the incoming deck is stretched to match tempo.
    pub beatmatched: bool,
}

impl TransitionPlan {
    fn blocked(reason: &str, transition_start: f64, transition_end: f64) -> Self {
        Self {
            transition_start,
            transition_end,
            blocked_reason: Some(reason.to_string()),
            ..Default::default()
        }
    }

    /// Whether the plan says "do not mix this pair".
    pub fn is_blocked(&self) -> bool {
        self.blocked_reason.is_some()
    }
}

/// Spoken word, in any of a track's title, artist or album: mixing it is never wanted.
fn is_spoken_text(text: &str) -> bool {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).collect();
    words.iter().any(|w| matches!(*w, "podcast" | "episode" | "audiobook" | "concert"))
}

/// A live recording, read off a title or album. Only the way a release
/// *labels* one counts — "(Live)", "[Live at Wembley]", "Song - Live", an
/// album called "Live at …" — because the bare word was matching ordinary
/// song titles ("Live It Up", "Live While We're Young").
fn is_live_text(text: &str) -> bool {
    let t = text.trim();
    let lower = t.to_lowercase();
    // A bracketed tag: "(Live)", "(Acoustic Live)", "[Live at Wembley]".
    let bracketed = |s: &str| {
        for (open, close) in [('{', '}'), ('[', ']'), ('(', ')')] {
            if let Some(start) = s.find(open) {
                if let Some(end_rel) = s[start..].find(close) {
                    let inner = s[start + 1..start + end_rel].trim().to_lowercase();
                    // "(Live)", "(Acoustic Live)", "[Live at Wembley]"
                    if inner.starts_with("live") {
                        return true;
                    }
                    // "(Live Version)", "(Live at ...)" - any continuation word
                    if let Some(rest) = inner.strip_prefix("live") {
                        if rest.starts_with(' ') || rest.starts_with('-') {
                            return true;
                        }
                    }
                    // "(Acoustic Live)" - ends with live or has " live " inside
                    if inner.contains(" live") {
                        return true;
                    }
                }
            }
        }
        false
    };
    if bracketed(t) {
        return true;
    }
    // A dash suffix: "Song - Live", "Song – Live from the Garden".
    for dash in ['-', '–', '—'] {
        if let Some(pos) = t.rfind(dash) {
            let after = t[pos + dash.len_utf8()..].trim().to_lowercase();
            let mut parts = after.splitn(2, char::is_whitespace);
            if parts.next() == Some("live") {
                return true;
            }
        }
    }
    // A live album: "Live at Wembley", "Live: At The Hall".
    if lower.starts_with("live") {
        let rest = lower[4..].trim_start();
        if rest.starts_with(':') {
            return true;
        }
        if rest.starts_with("at ")
            || rest.starts_with("from ")
            || rest.starts_with("in ")
            || rest.starts_with("on ")
        {
            return true;
        }
    }
    false
}

fn is_spoken_or_live(track: Option<&TransitionTrackInfo>) -> bool {
    let Some(track) = track else { return false };
    is_spoken_text(&track.title) || is_spoken_text(&track.artist) || is_spoken_text(&track.album)
        || is_live_text(&track.title) || is_live_text(&track.album)
}

fn track_duration_seconds(track: Option<&TransitionTrackInfo>) -> f64 {
    track.map(|t| t.duration_ms as f64 / 1000.0).unwrap_or(0.0)
}

/// Two tracks from the same release: no DJ transition, just a short fade.
fn same_album(left: Option<&TransitionTrackInfo>, right: Option<&TransitionTrackInfo>) -> bool {
    match (left, right) {
        (Some(l), Some(r)) => !l.album_id.is_empty() && l.album_id == r.album_id,
        _ => false,
    }
}

/// Position on the circle of fifths, which is the circle harmonic mixing
/// actually uses: adjacent positions are compatible (C-G, C-F, C-a).
fn key_index(key: &str) -> Option<i32> {
    match key.trim() {
        "C" => Some(0),
        "G" => Some(1),
        "D" => Some(2),
        "A" => Some(3),
        "E" => Some(4),
        "B" => Some(5),
        "F♯" | "G♭" => Some(6),
        "C♯" | "D♭" => Some(7),
        "G♯" | "A♭" => Some(8),
        "D♯" | "E♭" => Some(9),
        "A♯" | "B♭" => Some(10),
        "F" => Some(11),
        _ => None,
    }
}

/// "A♭ minor" -> (pitch class, "minor"); "F♯" -> (pitch class, "major" assumed).
fn split_key(key: &str) -> (Option<i32>, Option<bool>) {
    // returns (index, is_minor)
    let key = key.trim();
    if key.is_empty() {
        return (None, None);
    }
    let (tonic, mode) = match key.find(|c: char| c.is_whitespace()) {
        Some(pos) => (key[..pos].trim(), key[pos..].trim()),
        None => (key, ""),
    };
    let index = key_index(tonic);
    let minor = match mode.to_lowercase().as_str() {
        "minor" | "min" | "m" => Some(true),
        "major" | "maj" | "" => Some(false),
        _ => None,
    };
    (index, minor)
}

/// Distance around the circle of fifths, or None when either key is unusable.
fn key_distance(left: &str, right: &str) -> Option<i32> {
    let (li, lmin) = split_key(left);
    let (ri, rmin) = split_key(right);
    let (li, ri) = (li?, ri?);
    let raw = (li - ri).abs().min(12 - (li - ri).abs());
    match (lmin, rmin) {
        // Same mode: pure circle distance. Relative keys (a minor inside C
        // major) are one step further; anything else adds a penalty.
        (Some(false), Some(false)) | (Some(true), Some(true)) => Some(raw),
        _ => Some(raw + 1),
    }
}

/// Whether two keys are harmonically compatible for a blend.
fn harmonically_compatible(left: &str, right: &str) -> bool {
    match key_distance(left, right) {
        Some(d) => d <= 1,
        None => true, // no evidence never blocks
    }
}

fn trusted_key(analysis: &TrackAnalysis) -> String {
    analysis.key.clone()
}

/// The latest cue point that still leaves room after it.
pub fn latest_incoming_cue(length: f64) -> f64 {
    (length - MIN_INCOMING_CLEARANCE_SECONDS).max(0.0)
}

/// Where the incoming track should be cued, from its analysis: the best-ranked
/// mix-in candidate inside the mix window, or its audible start.
pub fn incoming_cue_point(analysis: &TrackAnalysis, latest: f64) -> f64 {
    let ranked = rank_mix_in_candidates(analysis);
    let mut best: Option<(f64, f64)> = None; // (rank_score, time)
    for candidate in ranked {
        if candidate.time < 0.0 || candidate.time > latest {
            continue;
        }
        match best {
            Some((score, _)) if score >= candidate.rank_score => {}
            _ => best = Some((candidate.rank_score, candidate.time)),
        }
    }
    best.map(|(_, t)| t)
        .unwrap_or_else(|| audible_start_of(analysis))
}

/// Clamps a plan's incoming skip so the handoff doesn't land in the outro.
fn cap_incoming_skip(mut plan: TransitionPlan, next_analysis: &TrackAnalysis, next_length: f64) -> TransitionPlan {
    let limit = latest_incoming_cue(next_length);
    if plan.incoming_cue_time > limit {
        plan.incoming_cue_time = limit;
    }
    if plan.incoming_cue_time < 0.0 {
        plan.incoming_cue_time = 0.0;
    }
    // Never cue past the point the analysis says the content runs out.
    let content_end = or_zero(next_analysis.content_end_time);
    if content_end > 0.0 {
        plan.incoming_cue_time = plan.incoming_cue_time.min(content_end - 1.0);
    }
    plan
}

/// Where the incoming track starts being worth hearing, absent candidates.
fn incoming_start_point(analysis: &TrackAnalysis) -> f64 {
    let ranked = rank_mix_in_candidates(analysis);
    if let Some(first) = ranked.first() {
        if first.time >= 0.0 {
            return first.time;
        }
    }
    audible_start_of(analysis)
}

fn clamp_to_mix_window(from_end: f64, from_start: f64, value: f64) -> f64 {
    let upper = from_end - f64::MIN;
    let _ = upper;
    value.clamp(from_start, from_end)
}

/// The overlap length in seconds for a beat count at a given tempo.
fn beats_to_seconds(beats: f64, bpm: f64) -> f64 {
    if bpm <= 0.0 {
        return 0.0;
    }
    beats * 60.0 / bpm
}

/// Chooses the overlap's length in beats from the two tempi.
fn overlap_beats(outgoing_bpm: f64, incoming_bpm: f64, outgoing_remaining: f64, incoming_remaining: f64) -> f64 {
    let beats = AUTO_TRANSITION_MAX_BEATS.min(AUTO_TRANSITION_MAX_SECONDS / (60.0 / outgoing_bpm.max(1.0)));
    let seconds = beats_to_seconds(beats, outgoing_bpm);
    let mut seconds = seconds.max(AUTO_MIN_SECONDS).min(AUTO_TRANSITION_MAX_SECONDS);
    // Fast tracks get a shorter minimum: dense pop needs less.
    if outgoing_bpm > 140.0 {
        seconds = seconds.max(AUTO_FAST_TRACK_MIN_SECONDS);
    }
    seconds = seconds.min(outgoing_remaining).min(incoming_remaining);
    // Back to beats, rounded to whole beats when the grid is trusted.
    let bpm = outgoing_bpm.max(1.0);
    let raw_beats = seconds * bpm / 60.0;
    raw_beats.floor().max(1.0)
}

/// Normalized tempo ratio between two BPM values.
fn normalized_tempo_ratio(current_bpm: f64, next_bpm: f64) -> f64 {
    if current_bpm <= 0.0 {
        return 1.0;
    }
    let aligned = align_tempo_octave(current_bpm, next_bpm);
    if aligned <= 0.0 {
        return 1.0;
    }
    aligned / current_bpm
}

/// Plans the transition between one track and the next.
///
/// Returns a blocked plan when the pair must not be mixed (too short, spoken
/// word, live, same album with the standard fade off, or no room left).
pub fn plan_transition(
    current: Option<&TransitionTrackInfo>,
    next: Option<&TransitionTrackInfo>,
    current_analysis: &TrackAnalysis,
    next_analysis: &TrackAnalysis,
    mode: CrossfadeMode,
) -> TransitionPlan {
    if mode != CrossfadeMode::Smart {
        return TransitionPlan::default();
    }

    let current_length = track_duration_seconds(current);
    let next_length = track_duration_seconds(next);

    if current_length < MIN_SMART_DURATION_SECONDS || next_length < MIN_SMART_DURATION_SECONDS {
        return TransitionPlan::blocked("too-short", 0.0, 0.0);
    }
    if is_spoken_or_live(current) || is_spoken_or_live(next) {
        return TransitionPlan::blocked("spoken-or-live", 0.0, 0.0);
    }
    if same_album(current, next) {
        // Same release: still fade, but never a DJ transition.
        return TransitionPlan::blocked("same-album", 0.0, 0.0);
    }

    let verdict = assess_transition_tier(current_analysis, next_analysis, false);
    if verdict.tier == TransitionTier::PlainCrossfade {
        // A plain fade at the outgoing track's mix-out anchor.
        let anchor = resolve_mix_out_anchor(current_analysis, 0.0, current_length);
        let end = anchor.time.max(0.0).min(current_length);
        let start = (end - AUTO_FALLBACK_SECONDS).max(current_length - MIX_WINDOW_SECONDS).max(0.0);
        return TransitionPlan {
            transition_start: start,
            transition_end: end,
            fade_seconds: (end - start).max(0.0),
            incoming_cue_time: incoming_start_point(next_analysis),
            incoming_playback_rate: 1.0,
            style: TransitionStyle::Crossfade,
            filter_variant: FilterTransitionVariant::None,
            bass_swap_fraction: -1.0,
            beats: 0,
            blocked_reason: None,
            beatmatched: false,
        };
    }

    // DJ or beatmatched: anchor the end at the best mix-out point.
    let anchor = resolve_mix_out_anchor(current_analysis, 0.0, current_length);
    let end = anchor.time.max(0.0).min(current_length);
    let outgoing_bpm = or_zero(current_analysis.bpm);
    let incoming_bpm = or_zero(next_analysis.bpm);

    let beats = overlap_beats(
        outgoing_bpm,
        incoming_bpm,
        end,
        next_length - MIN_INCOMING_CLEARANCE_SECONDS,
    );
    let fade = beats_to_seconds(beats, outgoing_bpm)
        .max(AUTO_MIN_SECONDS)
        .min(AUTO_TRANSITION_MAX_SECONDS)
        .min(end);
    let start = (end - fade).max(current_length - MIX_WINDOW_SECONDS).max(0.0);

    let beatmatched = verdict.tier == TransitionTier::Beatmatched;
    let rate = if beatmatched {
        super::policy::incoming_rate_between(outgoing_bpm, incoming_bpm).clamp(
            MIN_INCOMING_RATE,
            MAX_INCOMING_RATE,
        )
    } else {
        1.0
    };

    // Style: a bass handover when the keys agree and both grids are trusted,
    // a filter ride otherwise.
    let keys_agree = harmonically_compatible(&trusted_key(current_analysis), &trusted_key(next_analysis));
    let style = if keys_agree && beatmatched {
        TransitionStyle::DjBlend
    } else {
        TransitionStyle::DjFilter
    };
    let filter_variant = match style {
        TransitionStyle::DjBlend => FilterTransitionVariant::None,
        _ => FilterTransitionVariant::LowPassSweep,
    };
    let bass_swap = if style == TransitionStyle::DjBlend { 0.5 } else { -1.0 };

    let cue = incoming_cue_point(next_analysis, latest_incoming_cue(next_length));
    let mut plan = TransitionPlan {
        transition_start: start,
        transition_end: end,
        fade_seconds: (end - start).max(0.0),
        incoming_cue_time: cue,
        incoming_playback_rate: rate,
        style,
        filter_variant,
        bass_swap_fraction: bass_swap,
        beats: beats as i32,
        blocked_reason: None,
        beatmatched,
    };
    // If the overlap carries a vocal clash, keep it short.
    if let Some(clash) = simultaneous_vocal_fraction(
        current_analysis,
        next_analysis,
        start,
        end,
        cue,
        1.0 / rate.max(1e-6),
    ) {
        if clash > super::policy::VOCAL_CLASH_TOLERANCE {
            // Halve the overlap, anchored at its end.
            plan.fade_seconds = (plan.fade_seconds / 2.0).max(AUTO_MIN_SECONDS);
            plan.transition_start = (end - plan.fade_seconds).max(0.0);
        }
    }
    cap_incoming_skip(plan, next_analysis, next_length)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::analysis::{EnergySample, MixCandidate};

    fn track(id: &str, secs: f64) -> TransitionTrackInfo {
        TransitionTrackInfo {
            id: id.into(),
            duration_ms: (secs * 1000.0) as i64,
            title: format!("Track {id}"),
            artist: "Artist".into(),
            album: format!("Album {id}"),
            album_id: id.into(),
        }
    }

    fn ready_analysis(bpm: f64, confidence: f64, key: &str) -> TrackAnalysis {
        TrackAnalysis {
            status: "ready".into(),
            bpm,
            beat_confidence: confidence,
            key: key.into(),
            key_confidence: 0.9,
            beat_interval: 60.0 / bpm,
            ..Default::default()
        }
    }

    #[test]
    fn spoken_and_live_detection() {
        assert!(is_spoken_text("My Podcast Episode 12"));
        assert!(is_spoken_text("Audiobook: Chapter 3"));
        assert!(!is_spoken_text("Dance The Night"));
        assert!(is_live_text("Song (Live)"));
        assert!(is_live_text("Song - Live from the Garden"));
        assert!(is_live_text("Live at Wembley"));
        assert!(!is_live_text("Live It Up"));
        assert!(!is_live_text("Live Your Life"));
        assert!(!is_live_text("Live While We're Young"));
    }

    #[test]
    fn same_album_blocks_smart_mix() {
        let a = ready_analysis(120.0, 0.9, "C major");
        let plan = plan_transition(
            Some(&track("a", 200.0)),
            Some(&track("a", 200.0)),
            &a,
            &a,
            CrossfadeMode::Smart,
        );
        assert!(plan.is_blocked());
        assert_eq!(plan.blocked_reason.as_deref(), Some("same-album"));
    }

    #[test]
    fn short_tracks_block() {
        let a = ready_analysis(120.0, 0.9, "C major");
        let plan = plan_transition(
            Some(&track("a", 30.0)),
            Some(&track("b", 200.0)),
            &a,
            &a,
            CrossfadeMode::Smart,
        );
        assert!(plan.is_blocked());
        assert_eq!(plan.blocked_reason.as_deref(), Some("too-short"));
    }

    #[test]
    fn beatmatched_pair_gets_a_real_plan() {
        let out = ready_analysis(124.0, 0.9, "C major");
        let mut inc = ready_analysis(126.0, 0.9, "G major");
        inc.mix_in_candidates = vec![MixCandidate {
            time: 8.0,
            score: 0.9,
            kind: "main_drop".into(),
        }];
        let plan = plan_transition(
            Some(&track("a", 240.0)),
            Some(&track("b", 240.0)),
            &out,
            &inc,
            CrossfadeMode::Smart,
        );
        assert!(!plan.is_blocked());
        assert!(plan.beatmatched);
        assert!(plan.fade_seconds >= AUTO_MIN_SECONDS - 1e-9);
        assert!(plan.fade_seconds <= AUTO_TRANSITION_MAX_SECONDS + 1e-9);
        assert!(plan.transition_end > plan.transition_start);
        // Rate 124/126 = 0.984, inside the window.
        assert!((plan.incoming_playback_rate - 124.0 / 126.0).abs() < 1e-9);
        // Cue at the drop.
        assert!((plan.incoming_cue_time - 8.0).abs() < 1e-9);
        // Keys a fifth apart: DJ blend with a bass swap.
        assert_eq!(plan.style, TransitionStyle::DjBlend);
        assert!((plan.bass_swap_fraction - 0.5).abs() < 1e-9);
    }

    #[test]
    fn distant_tempo_gets_filter_style() {
        let out = ready_analysis(124.0, 0.9, "C major");
        let inc = ready_analysis(80.0, 0.9, "C major");
        let plan = plan_transition(
            Some(&track("a", 240.0)),
            Some(&track("b", 240.0)),
            &out,
            &inc,
            CrossfadeMode::Smart,
        );
        assert!(!plan.is_blocked());
        assert!(!plan.beatmatched);
        assert_eq!(plan.style, TransitionStyle::DjFilter);
        assert_eq!(plan.filter_variant, FilterTransitionVariant::LowPassSweep);
    }

    #[test]
    fn plain_crossfade_when_untrusted() {
        let out = ready_analysis(124.0, 0.05, "C major");
        let inc = ready_analysis(126.0, 0.05, "C major");
        let plan = plan_transition(
            Some(&track("a", 240.0)),
            Some(&track("b", 240.0)),
            &out,
            &inc,
            CrossfadeMode::Smart,
        );
        assert!(!plan.is_blocked());
        assert!(!plan.beatmatched);
        assert_eq!(plan.style, TransitionStyle::Crossfade);
    }

    #[test]
    fn cue_never_lands_in_the_outro() {
        let out = ready_analysis(124.0, 0.9, "C major");
        let mut inc = ready_analysis(124.0, 0.9, "C major");
        inc.mix_in_candidates = vec![MixCandidate {
            time: 235.0, // almost the end of a 240s track
            score: 0.99,
            kind: "main_drop".into(),
        }];
        let plan = plan_transition(
            Some(&track("a", 240.0)),
            Some(&track("b", 240.0)),
            &out,
            &inc,
            CrossfadeMode::Smart,
        );
        assert!(plan.incoming_cue_time <= 240.0 - MIN_INCOMING_CLEARANCE_SECONDS + 1e-9);
    }

    #[test]
    fn mix_out_respects_discarded_music_budget() {
        let mut out = ready_analysis(124.0, 0.9, "C major");
        // An energy curve that is loud throughout.
        out.energy_curve = (0..240)
            .map(|i| EnergySample {
                time: i as f64,
                energy: 0.8,
            })
            .collect();
        // A mix-out candidate at 60s of a 240s track: skips 180s of music.
        out.mix_out_candidates = vec![MixCandidate {
            time: 60.0,
            score: 0.99,
            kind: "energy_cliff".into(),
        }];
        out.content_end_time = 240.0;
        let ranked = super::super::policy::rank_mix_out_candidates(&out, 0.0, 240.0);
        assert!(ranked
            .iter()
            .all(|c| c.discarded_music_seconds <= MAX_DISCARDED_MUSIC_SECONDS));
    }
}
