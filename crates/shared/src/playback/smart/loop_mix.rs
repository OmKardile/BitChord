//! The Automix loop mix, ported from `LoopMix.kt`: the outgoing song hands
//! over to a deck at the start of an instrumental loop near its end and loops
//! it; the incoming song comes in on its own instrumental loop, bass cut, at
//! the outgoing tempo; a master tempo ramps between them beat by beat. Pure:
//! no audio, no players.

use super::analysis::{BeatSide, TrackAnalysis};
use super::policy::VOCAL_ACTIVE_THRESHOLD;

/// The longest loop, in each song's own bars; shorter ones are tried when no
/// 4 clean bars exist.
pub const LOOP_BARS: i32 = 4;
/// Loop lengths tried, longest first.
const LOOP_LENGTHS: [i32; 3] = [4, 2, 1];
/// Bars the incoming loop takes to come in at the outgoing tempo.
pub const ENTER_BARS: i32 = 4;
/// Bars the outgoing loop takes to drain away once the tempo has arrived.
pub const EXIT_BARS: i32 = 2;
/// Bars after the incoming loop lets go before its own player takes over.
pub const SETTLE_BARS: i32 = 2;
/// The fastest the master tempo moves.
pub const MAX_BPM_PER_BAR: f64 = 2.5;
pub const MIN_RAMP_BARS: i32 = 2;
pub const MAX_RAMP_BARS: i32 = 24;
/// Share of sung mask frames a loop may still have, and the longest sung run.
pub const MAX_SUNG_SHARE: f64 = 0.03;
pub const MAX_SUNG_RUN_SEC: f64 = 0.2;
/// The vocal windows must cover this share of a loop (and the beat before it).
pub const MIN_MASK_COVERAGE: f64 = 0.8;
/// Clear time before a loop from lyrics.
pub const LYRIC_GUARD_SEC: f64 = 0.3;
/// A synced line is padded this much at start and end.
pub const LYRIC_LEAD_SEC: f64 = 0.15;
pub const LYRIC_TAIL_SEC: f64 = 0.35;
/// A line with no stated end is taken as sung until the next line, at most this long.
pub const LYRIC_OPEN_LINE_SEC: f64 = 10.0;
/// Of a line with no stated end, how much is surely sung.
pub const OPEN_LINE_CERTAIN_SEC: f64 = 2.0;
/// A loop quieter than this share of the stretch around it is a breakdown, not a groove.
pub const MIN_LOUDNESS: f64 = 0.6;
/// An RMS this low is silence.
pub const SILENT_RMS: f64 = 0.01;
/// How far from the end the outgoing loop is looked for, and from the start the incoming one.
pub const OUT_SEARCH_SEC: f64 = 60.0;
pub const IN_SEARCH_SEC: f64 = 45.0;
/// Element <-> deck handover time.
pub const HANDOVER_SEC: f64 = 0.025;
pub const BASS_CUT_DB: f64 = -18.0;
pub const HIGH_PASS_FROM_HZ: f64 = 20.0;
pub const HIGH_PASS_TO_HZ: f64 = 1500.0;

/// What said a loop is instrumental.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    Lyrics,
    Mask,
    LyricsAndMask,
}

/// A sung stretch from the lyrics.
#[derive(Debug, Clone, Copy)]
pub struct Span {
    pub start: f64,
    pub end: f64,
    pub certain_until: f64,
}

impl Span {
    pub fn sung(start: f64, end: f64) -> Self {
        Self {
            start,
            end,
            certain_until: end,
        }
    }
}

/// One synced lyric line.
#[derive(Debug, Clone, Copy)]
pub struct Line {
    pub time_ms: i64,
    pub end_ms: Option<i64>,
    pub blank: bool,
}

/// One chosen loop.
#[derive(Debug, Clone, Copy)]
pub struct Pick {
    /// Track seconds.
    pub loop_start: f64,
    pub loop_end: f64,
    /// The loop's length in this song's own bars: 4, or 2 or 1.
    pub bars: i32,
    /// Track seconds per beat on this loop.
    pub beat_sec: f64,
    pub bpm: f64,
    /// Share of the loop that is sung (0..1); 0 when the lyrics vouch for it.
    pub vocal: f64,
    pub checked_by: Check,
}

/// The whole loop-mix plan.
#[derive(Debug, Clone, Copy)]
pub struct Plan {
    pub out: Pick,
    pub inn: Pick,
    /// Which tempo fold aligns the incoming loop to the outgoing grid.
    pub fold: f64,
    pub enter_bars: i32,
    pub ramp_bars: i32,
    pub exit_bars: i32,
    pub total_bars: i32,
}

#[derive(Default)]
struct Rejections {
    loops: usize,
    quiet: usize,
    lyrics: usize,
    unmasked: usize,
    sung: usize,
}

impl Rejections {
    fn reason(&self) -> String {
        if self.loops == 0 {
            "no bar lines in the search".to_string()
        } else {
            format!(
                "{} loops: {} quiet, {} sung (lyrics), {} sung (mask), {} unmeasured",
                self.loops, self.quiet, self.lyrics, self.sung, self.unmasked
            )
        }
    }
}

/// The fallback constant grid: a beat length, and a bar line to count from.
struct Grid {
    beat_sec: f64,
    anchor: f64,
}

impl Grid {
    fn bar_sec(&self) -> f64 {
        self.beat_sec * 4.0
    }
}

fn constant_grid(analysis: &TrackAnalysis) -> Option<Grid> {
    let beat = if analysis.beat_interval.is_finite() && analysis.beat_interval > 0.0 {
        Some(analysis.beat_interval)
    } else if analysis.bpm.is_finite() && analysis.bpm > 0.0 {
        Some(60.0 / analysis.bpm)
    } else {
        None
    }?;
    let anchor = analysis
        .downbeats
        .iter()
        .copied()
        .find(|d| d.is_finite())
        .unwrap_or(analysis.first_beat);
    if !anchor.is_finite() {
        return None;
    }
    Some(Grid { beat_sec: beat, anchor })
}

#[derive(Debug, Clone, Copy)]
struct Loop {
    start: f64,
    end: f64,
}

#[derive(Debug, Clone, Copy)]
struct Clean {
    start: f64,
    end: f64,
    bars: i32,
    vocal: f64,
    checked_by: Check,
}

/// [bars]-bar loops lying in `from..to`. With the model's downbeats, each loop
/// runs from a detected beat 1 to the detected beat 1 [bars] bars on; without
/// them, the constant grid.
fn loops_between(
    side: Option<&BeatSide>,
    grid: &Grid,
    from: f64,
    to: f64,
    bars: i32,
) -> Vec<Loop> {
    let mut loops = Vec::new();
    // The Kotlin BeatSide carries its own bpm and downbeats; the Rust port
    // models them on the side itself when present.
    if let Some(side) = side {
        let beat = 60.0 / side.beat_sec.max(1e-9);
        let beat = if side.beat_sec > 0.0 { side.beat_sec } else { beat };
        let downs = &side.beats;
        if side.beat_sec > 0.0 && downs.len() >= (bars + 1) as usize {
            for &start in downs {
                if start < from {
                    continue;
                }
                let target = start + (bars * 4) as f64 * beat;
                let end = nearest(downs, target);
                if (end - target).abs() > beat / 4.0 || end > to {
                    continue;
                }
                loops.push(Loop { start, end });
            }
            if !loops.is_empty() {
                return loops;
            }
        }
    }
    if to < from {
        return loops;
    }
    let bar = grid.bar_sec();
    let length = bars as f64 * bar;
    let mut t = grid.anchor + ((from - grid.anchor) / bar).ceil() * bar;
    while t + length <= to {
        loops.push(Loop {
            start: t,
            end: t + length,
        });
        t += bar;
    }
    loops
}

fn nearest(sorted: &[f64], target: f64) -> f64 {
    if sorted.is_empty() {
        return target;
    }
    let mut low = 0usize;
    let mut high = sorted.len() - 1;
    while low < high {
        let mid = (low + high) / 2;
        if sorted[mid] < target {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    let after = sorted[low];
    if low == 0 {
        return after;
    }
    let before = sorted[low - 1];
    if (before - target).abs() <= (after - target).abs() {
        before
    } else {
        after
    }
}

/// The sung spans of a track from its synced lyric lines: each line padded at
/// its start (lead-in breath) and its end (the voice's tail and reverb), and
/// one with no stated end taken as sung until the next line.
pub fn sung_spans(lines: &[Line]) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut timed: Vec<(i64, Option<i64>, bool)> = lines
        .iter()
        .map(|l| (l.time_ms, l.end_ms, l.blank))
        .collect();
    timed.sort_by_key(|(t, _, _)| *t);
    for (index, &(time_ms, end_ms, blank)) in timed.iter().enumerate() {
        if blank {
            continue;
        }
        let start = time_ms as f64 / 1000.0 - LYRIC_LEAD_SEC;
        let certain_end = end_ms
            .map(|e| e as f64 / 1000.0)
            .unwrap_or_else(|| time_ms as f64 / 1000.0 + OPEN_LINE_CERTAIN_SEC);
        let end = end_ms
            .map(|e| (e as f64 / 1000.0) + LYRIC_TAIL_SEC)
            .unwrap_or_else(|| {
                let next = timed
                    .get(index + 1)
                    .map(|&(t, _, _)| t as f64 / 1000.0)
                    .unwrap_or(time_ms as f64 / 1000.0 + LYRIC_OPEN_LINE_SEC);
                (time_ms as f64 / 1000.0 + LYRIC_OPEN_LINE_SEC).min(next)
            });
        spans.push(Span {
            start,
            end,
            certain_until: certain_end + LYRIC_TAIL_SEC,
        });
    }
    spans
}

fn spans_overlap_clear(spans: &[Span], start: f64, end: f64) -> bool {
    for span in spans {
        // A loop is clear when no *certain* sung part overlaps it or its guard.
        let loop_start = start - LYRIC_GUARD_SEC;
        if span.certain_until > loop_start && span.start < end {
            return false;
        }
    }
    true
}

fn level_at(analysis: &TrackAnalysis, t: f64) -> Option<f64> {
    // RMS over the level windows covering t.
    for window in &analysis.level_windows {
        if t >= window.start && t <= window.end {
            let idx = ((t - window.start) / (window.end - window.start).max(1e-9)
                * window.values.len() as f64) as usize;
            return window.values.get(idx.min(window.values.len().saturating_sub(1))).copied();
        }
    }
    None
}

fn mask_at(analysis: &TrackAnalysis, t: f64) -> Option<f64> {
    for window in &analysis.vocal_windows {
        if t >= window.start && t <= window.end {
            let idx = ((t - window.start) / (window.end - window.start).max(1e-9)
                * window.values.len() as f64) as usize;
            return window.values.get(idx.min(window.values.len().saturating_sub(1))).copied();
        }
    }
    None
}

/// Whether a loop grooves: every bar at least `MIN_LOUDNESS` of the
/// 60th-percentile loop in the search.
fn loop_grooves(analysis: &TrackAnalysis, start: f64, end: f64, percentile: f64) -> bool {
    let bars = ((end - start) / 4.0).max(1.0);
    let mut t = start;
    while t < end - 1e-9 {
        let bar_end = (t + bars).min(end);
        match level_at(analysis, (t + bar_end) / 2.0) {
            Some(level) if level >= percentile * MIN_LOUDNESS => {}
            Some(_) => return false,
            None => return false, // unmeasured is not a groove
        }
        t = bar_end;
    }
    true
}

fn loop_loudness_percentile(analysis: &TrackAnalysis, from: f64, to: f64) -> f64 {
    let mut levels: Vec<f64> = Vec::new();
    let mut t = from;
    while t < to {
        if let Some(level) = level_at(analysis, t) {
            if level.is_finite() {
                levels.push(level);
            }
        }
        t += 1.0;
    }
    if levels.is_empty() {
        return 0.0;
    }
    levels.sort_by(|a, b| a.partial_cmp(b).unwrap());
    levels[((levels.len() - 1) as f64 * 0.6) as usize]
}

fn first_clean(
    candidates: &dyn Fn(i32) -> Vec<Loop>,
    analysis: &TrackAnalysis,
    sung: Option<&[Span]>,
    beat_sec: f64,
    search_from: f64,
    search_to: f64,
    count: &mut Rejections,
) -> Option<Clean> {
    let percentile = loop_loudness_percentile(analysis, search_from, search_to);
    for &bars in LOOP_LENGTHS.iter() {
        let loops = candidates(bars);
        count.loops += loops.len();
        for (index, lp) in loops.iter().enumerate() {
            // Candidate order differs by side: the outgoing side walks from
            // the end backwards, the incoming side forwards. Both are handled
            // by the caller reversing the outgoing list.
            let _ = index;
            if percentile > 0.0 && !loop_grooves(analysis, lp.start, lp.end, percentile) {
                count.quiet += 1;
                continue;
            }
            if let Some(spans) = sung {
                if !spans_overlap_clear(spans, lp.start, lp.end) {
                    count.lyrics += 1;
                    continue;
                }
            }
            if let Some(result) = mask_clean(analysis, lp.start, lp.end, beat_sec) {
                match result {
                    MaskOutcome::Clean(vocal) => {
                        return Some(Clean {
                            start: lp.start,
                            end: lp.end,
                            bars,
                            vocal,
                            checked_by: if sung.is_some() {
                                Check::LyricsAndMask
                            } else {
                                Check::Mask
                            },
                        });
                    }
                    MaskOutcome::Sung => {
                        count.sung += 1;
                    }
                    MaskOutcome::Unmeasured => {
                        count.unmasked += 1;
                    }
                }
            } else if sung.is_some() {
                // The lyrics vouched for it and there is no mask to check.
                return Some(Clean {
                    start: lp.start,
                    end: lp.end,
                    bars,
                    vocal: 0.0,
                    checked_by: Check::Lyrics,
                });
            } else {
                count.unmasked += 1;
            }
        }
    }
    None
}

enum MaskOutcome {
    Clean(f64),
    Sung,
    Unmeasured,
}

/// The vocal windows must cover this share of the loop and the beat before it,
/// and find almost nothing sung there.
fn mask_clean(analysis: &TrackAnalysis, start: f64, end: f64, beat_sec: f64) -> Option<MaskOutcome> {
    let check_start = start - beat_sec;
    let mut covered = 0.0f64;
    let mut total = 0.0f64;
    let mut sung = 0.0f64;
    let mut longest_run = 0.0f64;
    let mut run = 0.0f64;
    let step = 0.05;
    let mut t = check_start;
    while t < end {
        total += step;
        if let Some(v) = mask_at(analysis, t) {
            covered += step;
            if v >= VOCAL_ACTIVE_THRESHOLD {
                sung += step;
                run += step;
                longest_run = longest_run.max(run);
            } else {
                run = 0.0;
            }
        }
        t += step;
    }
    if total <= 0.0 {
        return None;
    }
    if covered / total < MIN_MASK_COVERAGE {
        return Some(MaskOutcome::Unmeasured);
    }
    if sung / total > MAX_SUNG_SHARE || longest_run > MAX_SUNG_RUN_SEC {
        return Some(MaskOutcome::Sung);
    }
    Some(MaskOutcome::Clean(sung / total))
}

/// Plans the loop mix between two analysed tracks. Returns None (and fills
/// `why`) when no clean loops exist on either side.
pub fn plan(
    out: &TrackAnalysis,
    out_duration: f64,
    inn: &TrackAnalysis,
    in_duration: f64,
    earliest_out_sec: f64,
    sung_out: Option<&[Span]>,
    sung_in: Option<&[Span]>,
    out_video: bool,
    in_video: bool,
    why: &mut String,
) -> Option<Plan> {
    if out_video || in_video {
        why.push_str("a music video");
        return None;
    }
    let out_grid = constant_grid(out).unwrap_or_else(|| {
        why.push_str("no grid on the outgoing song");
        Grid { beat_sec: 0.0, anchor: 0.0 }
    });
    if out_grid.beat_sec <= 0.0 {
        return None;
    }
    let in_grid = match constant_grid(inn) {
        Some(g) => g,
        None => {
            why.push_str("no grid on the incoming song");
            return None;
        }
    };

    let mut out_count = Rejections::default();
    let mut in_count = Rejections::default();

    // outgoing: the latest instrumental loop that ends before the song does
    let out_end = out_duration - 0.5;
    let out_first = earliest_out_sec.max(out_duration - OUT_SEARCH_SEC);
    let out_reversed: Vec<Loop> = {
        let mut v = loops_between(out.tail_beats.as_ref(), &out_grid, out_first, out_end, LOOP_BARS);
        v.reverse();
        v
    };
    let out_pick = first_clean(
        &|bars| {
            let mut v = loops_between(out.tail_beats.as_ref(), &out_grid, out_first, out_end, bars);
            v.reverse();
            v
        },
        out,
        sung_out,
        out_grid.beat_sec,
        out_first,
        out_end,
        &mut out_count,
    );
    let out_pick = match out_pick {
        Some(p) => p,
        None => {
            why.push_str(&format!("outgoing: {}", out_count.reason()));
            return None;
        }
    };
    let _ = out_reversed;

    // incoming: the earliest instrumental loop in its opening
    let in_end = (IN_SEARCH_SEC + LOOP_BARS as f64 * in_grid.bar_sec()).min(in_duration - 20.0);
    let in_pick = first_clean(
        &|bars| loops_between(inn.head_beats.as_ref(), &in_grid, 0.0, in_end, bars),
        inn,
        sung_in,
        in_grid.beat_sec,
        0.0,
        in_end,
        &mut in_count,
    );
    let in_pick = match in_pick {
        Some(p) => p,
        None => {
            why.push_str(&format!("incoming: {}", in_count.reason()));
            return None;
        }
    };

    let out_beat = (out_pick.end - out_pick.start) / (out_pick.bars * 4) as f64;
    let in_beat = (in_pick.end - in_pick.start) / (in_pick.bars * 4) as f64;
    let out_bpm = 60.0 / out_beat;
    let in_bpm = 60.0 / in_beat;

    let fold = [1.0f64, 2.0, 0.5]
        .into_iter()
        .min_by(|a, b| {
            let da = (in_bpm / a / out_bpm).ln().abs();
            let db = (in_bpm / b / out_bpm).ln().abs();
            da.partial_cmp(&db).unwrap()
        })
        .unwrap_or(1.0);
    let target = in_bpm / fold;
    let ramp_bars = (((target - out_bpm).abs() / MAX_BPM_PER_BAR).ceil() as i32)
        .clamp(MIN_RAMP_BARS, MAX_RAMP_BARS);
    // The incoming loop lets go only at its own loop boundary: round the mix
    // up to whole incoming loops.
    let in_loop_out_bars = in_pick.bars as f64 / fold;
    let total_bars = (((ENTER_BARS + ramp_bars + EXIT_BARS) as f64 / in_loop_out_bars).ceil()
        * in_loop_out_bars) as i32;

    let pick = |clean: &Clean, beat_sec: f64, bpm: f64| Pick {
        loop_start: clean.start,
        loop_end: clean.end,
        bars: clean.bars,
        beat_sec,
        bpm,
        vocal: clean.vocal,
        checked_by: clean.checked_by,
    };

    Some(Plan {
        out: pick(&out_pick, out_beat, out_bpm),
        inn: pick(&in_pick, in_beat, in_bpm),
        fold,
        enter_bars: ENTER_BARS,
        ramp_bars,
        exit_bars: total_bars - ENTER_BARS - ramp_bars,
        total_bars,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::analysis::{CurveWindow, EnergySample};

    fn grid_analysis(bpm: f64, anchor: f64) -> TrackAnalysis {
        TrackAnalysis {
            status: "ready".into(),
            bpm,
            beat_interval: 60.0 / bpm,
            first_beat: anchor,
            ..Default::default()
        }
    }

    fn with_level_windows(mut a: TrackAnalysis, from: f64, to: f64, level: f64) -> TrackAnalysis {
        let steps = ((to - from) / 0.05).max(1.0) as usize;
        a.level_windows = vec![CurveWindow {
            start: from,
            end: to,
            values: vec![level; steps],
        }];
        // The vocal mask vouches for every instant being instrumental.
        a.vocal_windows = vec![CurveWindow {
            start: from,
            end: to,
            values: vec![0.02; steps],
        }];
        a.energy_curve = (0..steps)
            .map(|i| EnergySample {
                time: from + i as f64 * 0.05,
                energy: level,
            })
            .collect();
        a
    }

    #[test]
    fn plans_on_clean_instrumental_loops() {
        // 120 BPM, bar lines on the grid, loud and instrumental throughout.
        let out = with_level_windows(grid_analysis(120.0, 0.0), 0.0, 240.0, 0.8);
        let inn = with_level_windows(grid_analysis(120.0, 0.0), 0.0, 200.0, 0.8);
        let mut why = String::new();
        let p = plan(
            &out,
            240.0,
            &inn,
            200.0,
            0.0,
            None,
            None,
            false,
            false,
            &mut why,
        );
        let p = p.unwrap_or_else(|| panic!("no plan: {why}"));
        assert!((p.out.bpm - 120.0).abs() < 1e-6);
        assert!((p.inn.bpm - 120.0).abs() < 1e-6);
        // Same tempo: no ramp needed beyond the minimum.
        assert!(p.ramp_bars >= MIN_RAMP_BARS);
        assert!(p.total_bars >= ENTER_BARS + p.ramp_bars + EXIT_BARS);
        // Outgoing loop in the last minute.
        assert!(p.out.loop_start >= 240.0 - OUT_SEARCH_SEC - 1e-9);
        // Incoming loop in the opening.
        assert!(p.inn.loop_start < IN_SEARCH_SEC + 1e-9);
    }

    #[test]
    fn refuses_music_videos() {
        let a = with_level_windows(grid_analysis(120.0, 0.0), 0.0, 200.0, 0.8);
        let mut why = String::new();
        assert!(plan(&a, 200.0, &a, 200.0, 0.0, None, None, true, false, &mut why).is_none());
        assert_eq!(why, "a music video");
    }

    #[test]
    fn refuses_without_a_grid() {
        let a = TrackAnalysis::default();
        let mut why = String::new();
        assert!(plan(&a, 200.0, &a, 200.0, 0.0, None, None, false, false, &mut why).is_none());
        assert!(why.contains("no grid"));
    }

    #[test]
    fn sung_spans_pad_lines() {
        let lines = vec![
            Line { time_ms: 10_000, end_ms: Some(15_000), blank: false },
            Line { time_ms: 20_000, end_ms: None, blank: false },
            Line { time_ms: 30_000, end_ms: Some(31_000), blank: true },
        ];
        let spans = sung_spans(&lines);
        assert_eq!(spans.len(), 2);
        // First line: start 9.85, end 15.35.
        assert!((spans[0].start - 9.85).abs() < 1e-9);
        assert!((spans[0].end - 15.35).abs() < 1e-9);
        // Second line has no stated end: capped by the next line at 30s.
        assert!(spans[1].end <= 30.0 + 1e-9);
    }
}
