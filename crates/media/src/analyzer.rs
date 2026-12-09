//! The beat and key analyzer, the pure-Rust replacement for the native
//! `analyzer/` C++ (mel spectrogram + beat tracking + chroma), producing the
//! same `TrackAnalysis` contract the planner and policy read.
//!
//! Onset detection via a spectral-flux energy curve, tempo by autocorrelation
//! over the 40–220 window, downbeats by phase alignment, and key by chroma
//! profile correlation against Krumhansl templates.

use bitchord_shared::playback::smart::analysis::{
    BeatSide, CurveWindow, EnergySample, MixCandidate, TrackAnalysis, STATUS_READY,
};

/// Analysis curve resolution: one energy sample per bin.
const CURVE_POINTS: usize = 240;
/// Frames (at the analysis rate) per energy bin.
const FFT_SIZE: usize = 1024;

/// Analyzes decoded mono f32 PCM at `sample_rate`.
pub fn analyze(pcm: &[f32], sample_rate: u32, duration_seconds: f64, track_id: &str) -> TrackAnalysis {
    let duration = if duration_seconds > 0.0 {
        duration_seconds
    } else if sample_rate > 0 && !pcm.is_empty() {
        pcm.len() as f64 / sample_rate as f64
    } else {
        0.0
    };

    let mut analysis = TrackAnalysis {
        status: STATUS_READY.into(),
        track_id: track_id.to_string(),
        duration,
        ..Default::default()
    };
    if pcm.is_empty() || sample_rate == 0 {
        analysis.status = "failed".into();
        return analysis;
    }

    // --- Energy curve (and the level windows the loop mix reads) ---
    analysis.energy_curve = energy_curve(pcm, sample_rate, CURVE_POINTS);
    analysis.level_windows = vec![level_windows(pcm, sample_rate)];

    // --- Onsets and tempo ---
    let flux = spectral_flux(pcm, sample_rate);
    let (bpm, beat_interval, confidence, downbeats, first_beat) = tempo_from_flux(&flux, sample_rate);
    analysis.bpm = bpm;
    analysis.beat_interval = beat_interval;
    analysis.beat_confidence = confidence;
    analysis.downbeats = downbeats.clone();
    analysis.first_beat = first_beat;
    analysis.phrase_boundaries = phrase_boundaries(&downbeats);

    // --- Structural points ---
    analysis.audible_start_time = Some(audible_start(pcm, sample_rate));
    analysis.content_end_time = content_end(pcm, sample_rate, duration);
    analysis.outro_start_time = outro_start(&analysis.energy_curve, duration);
    analysis.intro_end_time = intro_end(&analysis.energy_curve);

    // --- Key ---
    let (key, key_confidence) = detect_key(pcm, sample_rate);
    analysis.key = key;
    analysis.key_confidence = key_confidence;

    // --- Mix candidates ---
    analysis.mix_out_candidates = mix_out_candidates(&analysis);
    analysis.mix_in_candidates = vec![
        MixCandidate {
            time: analysis.audible_start_time.unwrap_or(0.0),
            score: 0.5,
            kind: "pickup".into(),
        },
        MixCandidate {
            time: analysis.intro_end_time,
            score: 0.6,
            kind: "intro_drop".into(),
        },
    ];

    // --- Beat grids over the two sides ---
    if beat_interval > 0.0 {
        analysis.head_beats = Some(BeatSide {
            start: first_beat,
            beat_sec: beat_interval,
            beats: grid(first_beat, beat_interval, duration * 0.4),
        });
        analysis.tail_beats = Some(BeatSide {
            start: (duration - 60.0).max(first_beat),
            beat_sec: beat_interval,
            beats: grid((duration - 60.0).max(first_beat), beat_interval, duration),
        });
    }

    // --- Vocal heuristic: high-mid energy variance against the full band ---
    let (mask, probability) = vocal_mask(pcm, sample_rate, CURVE_POINTS);
    analysis.vocal_activity_mask = mask;
    analysis.vocal_probability = probability;
    analysis.vocal_windows = vec![CurveWindow {
        start: 0.0,
        end: duration,
        values: analysis.vocal_activity_mask.clone(),
    }];

    analysis.mix_in_time = analysis.audible_start_time.unwrap_or(0.0);
    analysis.mix_out_time = analysis.mix_out_candidates
        .first()
        .map(|c| c.time)
        .unwrap_or(analysis.outro_start_time);

    analysis
}

/// RMS energy curve with `points` bins.
fn energy_curve(pcm: &[f32], sample_rate: u32, points: usize) -> Vec<EnergySample> {
    let total = pcm.len();
    if total == 0 {
        return Vec::new();
    }
    let bin = (total / points).max(1);
    let mut curve = Vec::with_capacity(points);
    let mut i = 0usize;
    let mut emitted = 0usize;
    while i < total && emitted < points {
        let end = (i + bin).min(total);
        let sum: f64 = pcm[i..end].iter().map(|s| (*s as f64) * (*s as f64)).sum();
        let rms = (sum / (end - i) as f64).sqrt();
        let time = i as f64 / sample_rate as f64;
        curve.push(EnergySample {
            time,
            energy: rms,
        });
        i = end;
        emitted += 1;
    }
    curve
}

/// RMS level window at fine resolution (the loop mix judges one bar's
/// loudness with this, not the 240-point curve).
fn level_windows(pcm: &[f32], sample_rate: u32) -> CurveWindow {
    let frame_rate = 20.0; // 20 Hz analysis frames
    let frame_len = (sample_rate as f64 / frame_rate).round() as usize;
    let mut values = Vec::new();
    let mut i = 0usize;
    while i < pcm.len() {
        let end = (i + frame_len).min(pcm.len());
        let sum: f64 = pcm[i..end].iter().map(|s| (*s as f64) * (*s as f64)).sum();
        values.push((sum / (end - i) as f64).sqrt());
        i = end;
    }
    CurveWindow {
        start: 0.0,
        end: pcm.len() as f64 / sample_rate as f64,
        values,
    }
}

/// Spectral flux onset strength envelope at ~86 Hz frame rate.
fn spectral_flux(pcm: &[f32], sample_rate: u32) -> Vec<f32> {
    let hop = FFT_SIZE / 2;
    let mut prev: Vec<f32> = Vec::new();
    let mut flux = Vec::new();
    let mut pos = 0usize;
    while pos + FFT_SIZE <= pcm.len() {
        let window: Vec<f32> = pcm[pos..pos + FFT_SIZE]
            .iter()
            .enumerate()
            .map(|(i, s)| {
                // Hann window.
                let w = 0.5
                    - 0.5
                        * (2.0 * std::f32::consts::PI * i as f32 / (FFT_SIZE - 1) as f32).cos();
                s * w
            })
            .collect();
        let spectrum = power_spectrum(&window);
        if !prev.is_empty() {
            let mut sum = 0.0f32;
            for (p, q) in prev.iter().zip(spectrum.iter()) {
                let diff = q.sqrt() - p.sqrt();
                if diff > 0.0 {
                    sum += diff;
                }
            }
            flux.push(sum);
        }
        prev = spectrum.iter().map(|p| p.sqrt()).collect();
        pos += hop;
    }
    let _ = sample_rate;
    flux
}

/// Goertzel-bin "power spectrum": 32 log-spaced bands, cheaper than a full FFT
/// and enough for onset and chroma work.
fn power_spectrum(window: &[f32]) -> Vec<f32> {
    let n = window.len();
    let bands = 32;
    let mut out = vec![0.0f32; bands];
    let nyquist = 0.5;
    for (b, band) in out.iter_mut().enumerate() {
        // Log-spaced from 40 Hz-equivalent to Nyquist (normalized 0.5).
        let f = 0.002 + (b as f32 / bands as f32) * nyquist;
        // Goertzel at frequency f (cycles/sample).
        let k = (-2.0 * std::f32::consts::PI * f).cos();
        let coeff = 2.0 * k;
        let mut s1 = 0.0f32;
        let mut s2 = 0.0f32;
        for &x in window.iter() {
            let s0 = x + coeff * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        let power = s1 * s1 + s2 * s2 - coeff * s1 * s2;
        *band = power / n as f32;
    }
    out
}

/// Tempo by autocorrelation of the flux envelope, downbeats by phase.
#[allow(clippy::type_complexity)]
fn tempo_from_flux(
    flux: &[f32],
    sample_rate: u32,
) -> (f64, f64, f64, Vec<f64>, f64) {
    if flux.is_empty() {
        return (0.0, 0.0, 0.0, Vec::new(), 0.0);
    }
    let frame_rate = sample_rate as f64 / (FFT_SIZE / 2) as f64;
    let seconds = flux.len() as f64 / frame_rate;

    // Normalize flux.
    let max = flux.iter().cloned().fold(0.0f32, f32::max).max(1e-9);
    let norm: Vec<f32> = flux.iter().map(|f| f / max).collect();

    // Autocorrelation over lags of 40–220 BPM.
    let mut best_bpm = 0.0f64;
    let mut best_score = 0.0f64;
    let mut second = 0.0f64;
    for bpm in (40..=220).step_by(1) {
        let bpm = bpm as f64;
        let lag = (frame_rate * 60.0 / bpm).round() as usize;
        if lag == 0 || lag >= norm.len() {
            continue;
        }
        let mut sum = 0.0f64;
        let count = norm.len() - lag;
        for i in 0..count {
            sum += norm[i] as f64 * norm[i + lag] as f64;
        }
        let score = sum / count as f64;
        if score > best_score {
            second = best_score;
            best_score = score;
            best_bpm = bpm;
        } else if score > second {
            second = score;
        }
    }
    if best_bpm == 0.0 {
        return (0.0, 0.0, 0.0, Vec::new(), 0.0);
    }
    // Confidence: how much the peak stands over the *median* correlation.
    let mut all: Vec<f64> = Vec::new();
    for bpm in (40..=220).step_by(1) {
        let bpm = bpm as f64;
        let lag = (frame_rate * 60.0 / bpm).round() as usize;
        if lag == 0 || lag >= norm.len() {
            continue;
        }
        let mut sum = 0.0f64;
        let count = norm.len() - lag;
        for i in 0..count {
            sum += norm[i] as f64 * norm[i + lag] as f64;
        }
        all.push(sum / count as f64);
    }
    let confidence = {
        all.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let median = all.get(all.len() / 2).copied().unwrap_or(0.0);
        if median > 1e-12 {
            ((best_score / median) - 1.0).clamp(0.0, 1.0)
        } else {
            0.5
        }
    };

    // Downbeats: fold the flux onto the beat grid and find the phase that
    // maximizes energy; assume 4/4.
    let beat_frames = frame_rate * 60.0 / best_bpm;
    let bar_frames = beat_frames * 4.0;
    let mut best_phase = 0.0f64;
    let mut best_bar_score = f64::NEG_INFINITY;
    let steps = 32;
    for p in 0..steps {
        let phase = p as f64 / steps as f64 * bar_frames;
        let mut score = 0.0f64;
        let mut t = phase;
        while t < flux.len() as f64 {
            let idx = t.round() as usize;
            if idx < norm.len() {
                score += norm[idx] as f64;
            }
            t += bar_frames;
        }
        if score > best_bar_score {
            best_bar_score = score;
            best_phase = phase;
        }
    }
    let mut downbeats = Vec::new();
    let mut t = best_phase; // frames
    while t < flux.len() as f64 {
        downbeats.push(t / frame_rate); // seconds
        t += bar_frames;
    }
    // first_beat: the strongest flux peak near the start of the grid.
    let first_beat = downbeats.first().copied().unwrap_or(0.0);
    let beat_interval = 60.0 / best_bpm;
    (best_bpm, beat_interval, confidence, downbeats, first_beat)
}

fn phrase_boundaries(downbeats: &[f64]) -> Vec<f64> {
    // Every 8 bars (32 beats) is where a phrase turns over.
    downbeats
        .iter()
        .step_by(8)
        .copied()
        .collect()
}

fn grid(start: f64, beat_sec: f64, until: f64) -> Vec<f64> {
    let mut beats = Vec::new();
    let mut t = start;
    while t <= until {
        beats.push(t);
        t += beat_sec;
    }
    beats
}

/// Where the file starts making sound: first frame above 1% of peak RMS.
fn audible_start(pcm: &[f32], sample_rate: u32) -> f64 {
    let window = (sample_rate as usize / 50).max(1); // 20 ms
    let peak: f64 = pcm
        .chunks(window)
        .map(|c| c.iter().map(|s| (*s as f64).abs()).fold(0.0, f64::max))
        .fold(0.0, f64::max);
    let threshold = peak * 0.02;
    for (i, chunk) in pcm.chunks(window).enumerate() {
        let level = chunk.iter().map(|s| (*s as f64).abs()).fold(0.0, f64::max);
        if level >= threshold.max(1e-4) {
            return i as f64 * window as f64 / sample_rate as f64;
        }
    }
    0.0
}

/// Where the content ends: last frame above threshold.
fn content_end(pcm: &[f32], sample_rate: u32, duration: f64) -> f64 {
    let window = (sample_rate as usize / 50).max(1);
    let peak: f64 = pcm
        .chunks(window)
        .map(|c| c.iter().map(|s| (*s as f64).abs()).fold(0.0, f64::max))
        .fold(0.0, f64::max);
    let threshold = peak.max(1e-4) * 0.02;
    let chunks = pcm.chunks(window).count();
    for (i, chunk) in pcm.chunks(window).enumerate().rev() {
        let level = chunk.iter().map(|s| (*s as f64).abs()).fold(0.0, f64::max);
        if level >= threshold {
            let at = (i + 1) as f64 * window as f64 / sample_rate as f64;
            return at.min(duration);
        }
    }
    let _ = chunks;
    duration
}

/// The outro: where energy falls under half the track's median for the rest.
fn outro_start(curve: &[EnergySample], duration: f64) -> f64 {
    if curve.is_empty() {
        return 0.0;
    }
    let mut energies: Vec<f64> = curve.iter().map(|p| p.energy).collect();
    energies.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = energies[energies.len() / 2];
    let threshold = median * 0.5;
    let last_time = curve.last().map(|p| p.time).unwrap_or(duration);
    // Walk back from the end while quiet.
    let mut quiet_since = last_time;
    for point in curve.iter().rev() {
        if point.energy >= threshold {
            break;
        }
        quiet_since = point.time;
    }
    quiet_since.min(duration)
}

fn intro_end(curve: &[EnergySample]) -> f64 {
    // Where the energy first reaches 80% of the median.
    if curve.is_empty() {
        return 0.0;
    }
    let mut energies: Vec<f64> = curve.iter().map(|p| p.energy).collect();
    energies.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = energies[energies.len() / 2];
    let threshold = median * 0.8;
    for point in curve {
        if point.energy >= threshold {
            return point.time;
        }
    }
    0.0
}

const KEYS: [&str; 12] = [
    "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
];

/// Krumhansl-Kessler major and minor profiles.
const MAJOR_PROFILE: [f64; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const MINOR_PROFILE: [f64; 12] = [
    6.33, 2.68, 3.52, 5.19, 2.39, 3.66, 2.29, 6.35, 2.23, 3.48, 4.38, 4.09,
];

/// Chroma via Goertzel bins folded to 12 pitch classes.
fn chroma(pcm: &[f32], sample_rate: u32) -> [f64; 12] {
    let hop = FFT_SIZE * 4;
    let mut chroma = [0.0f64; 12];
    let mut frames = 0usize;
    let mut pos = 0usize;
    while pos + FFT_SIZE <= pcm.len() {
        let window: Vec<f32> = pcm[pos..pos + FFT_SIZE]
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let w =
                    0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / (FFT_SIZE - 1) as f32).cos();
                s * w
            })
            .collect();
        // One Goertzel per semitone across 5 octaves from A2 (110 Hz).
        for octave in 0..5 {
            for semitone in 0..12 {
                let freq = 110.0 * 2f64.powi(octave) * 2f64.powi(semitone as i32 - 9) / 2f64.powi(9 - 9);
                let freq = 110.0 * 2f64.powi(octave) * (2f64.powf(semitone as f64 / 12.0));
                let f = freq / sample_rate as f64; // cycles per sample
                let coeff = 2.0 * (2.0 * std::f64::consts::PI * f).cos();
                let mut s1 = 0.0f64;
                let mut s2 = 0.0f64;
                for &x in window.iter() {
                    let s0 = x as f64 + coeff * s1 - s2;
                    s2 = s1;
                    s1 = s0;
                }
                let power = s1 * s1 + s2 * s2 - coeff * s1 * s2;
                let bin = (semitone + 3) % 12; // A-based fold to C-based (A is semitone 9)
                chroma[bin] += power;
            }
        }
        frames += 1;
        pos += hop;
    }
    if frames > 0 {
        for c in chroma.iter_mut() {
            *c /= frames as f64;
        }
    }
    chroma
}

fn detect_key(pcm: &[f32], sample_rate: u32) -> (String, f64) {
    let profile = chroma(pcm, sample_rate);
    let total: f64 = profile.iter().sum();
    if total <= 0.0 {
        return (String::new(), 0.0);
    }
    let norm: Vec<f64> = profile.iter().map(|p| p / total).collect();

    let mut best = (String::new(), f64::NEG_INFINITY);
    let mut second = f64::NEG_INFINITY;
    for rotation in 0..12 {
        for (mode, template) in [("major", &MAJOR_PROFILE), ("minor", &MINOR_PROFILE)] {
            // Rotate the template to this tonic and correlate.
            let mut dot = 0.0f64;
            for i in 0..12 {
                dot += norm[i] * template[(i + 12 - rotation) % 12];
            }
            if dot > best.1 {
                second = best.1;
                best = (format!("{} {}", KEYS[rotation], mode), dot);
            } else if dot > second {
                second = dot;
            }
        }
    }
    let confidence = if second > 0.0 {
        ((best.1 / second) - 1.0).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (best.0, confidence)
}

fn mix_out_candidates(a: &TrackAnalysis) -> Vec<MixCandidate> {
    let mut out = Vec::new();
    if a.outro_start_time > 0.0 && a.outro_start_time < a.content_end_time - 1.0 {
        out.push(MixCandidate {
            time: a.outro_start_time,
            score: 0.9,
            kind: "outro_start".into(),
        });
    }
    if a.content_end_time > 0.0 {
        out.push(MixCandidate {
            time: a.content_end_time,
            score: 0.75,
            kind: "content_end".into(),
        });
    }
    out
}

/// Vocal heuristic mask: high-mid/total energy ratio, rescaled onto the
/// model's 0..1 scale with the 0.25 singing threshold.
fn vocal_mask(pcm: &[f32], sample_rate: u32, points: usize) -> (Vec<f64>, f64) {
    let bin = (pcm.len() / points.max(1)).max(1);
    let mut mask = Vec::with_capacity(points);
    let mut total_sum = 0.0f64;
    for p in 0..points {
        let start = p * bin;
        let end = (start + bin).min(pcm.len());
        if start >= end {
            mask.push(0.0);
            continue;
        }
        let chunk = &pcm[start..end];
        // Full-band RMS.
        let rms = (chunk.iter().map(|s| (*s as f64) * (*s as f64)).sum::<f64>()
            / chunk.len() as f64)
            .sqrt();
        // Simple one-pole high-pass at ~1.5 kHz.
        let a = (-2.0 * std::f64::consts::PI * 1500.0 / sample_rate as f64).exp();
        let mut hp_prev = 0.0f64;
        let mut hp_energy = 0.0f64;
        for &s in chunk {
            let hp = s as f64 - a * hp_prev;
            hp_prev = hp;
            hp_energy += hp * hp;
        }
        let hp_rms = (hp_energy / chunk.len() as f64).sqrt();
        let ratio = if rms > 1e-6 { (hp_rms / rms).clamp(0.0, 1.0) } else { 0.0 };
        let value = bitchord_shared::playback::smart::policy::heuristic_vocal_on_model_scale(ratio * 0.8);
        mask.push(value);
        total_sum += value;
    }
    let probability = if mask.is_empty() {
        0.0
    } else {
        (total_sum / mask.len() as f64).clamp(0.0, 1.0)
    };
    (mask, probability)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A click track: 120 BPM, 4/4, strong beats.
    fn click_track(seconds: f64, bpm: f64, sample_rate: u32) -> Vec<f32> {
        let mut pcm = vec![0.0f32; (seconds * sample_rate as f64) as usize];
        let beat = 60.0 / bpm;
        let mut t = 0.0;
        let mut n = 0;
        while t < seconds {
            let start = (t * sample_rate as f64) as usize;
            for i in 0..(sample_rate as usize / 200) {
                if start + i < pcm.len() {
                    let env = (1.0 - i as f32 / (sample_rate as f32 / 200.0)).powi(2);
                    // Beat 1 of the bar is louder.
                    let amp = if n % 4 == 0 { 0.9 } else { 0.5 };
                    pcm[start + i] = amp * env
                        * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / sample_rate as f32)
                            .sin();
                }
            }
            t += beat;
            n += 1;
        }
        pcm
    }

    #[test]
    fn finds_the_tempo_of_a_click_track() {
        let sr = 44_100u32;
        let pcm = click_track(20.0, 120.0, sr);
        let analysis = analyze(&pcm, sr, 20.0, "test");
        assert!(analysis.is_usable());
        assert!(
            (analysis.bpm - 120.0).abs() <= 2.0,
            "bpm was {}",
            analysis.bpm
        );
        assert!((analysis.beat_interval - 0.5).abs() < 0.01);
        assert!(analysis.beat_confidence > 0.1);
        assert!(!analysis.downbeats.is_empty());
    }

    #[test]
    fn silence_is_not_usable() {
        let sr = 44_100u32;
        let pcm = vec![0.0f32; sr as usize * 5];
        let analysis = analyze(&pcm, sr, 5.0, "silent");
        assert!(!analysis.is_usable());
    }

    #[test]
    fn key_detection_on_a_major_chord() {
        let sr = 44_100u32;
        // C major: C-E-G, with C at a moderate octave.
        let mut pcm = Vec::with_capacity(sr as usize * 3);
        for i in 0..(sr as usize * 3) {
            let t = i as f32 / sr as f32;
            let v = (2.0 * std::f32::consts::PI * 130.81 * t).sin() * 0.3
                + (2.0 * std::f32::consts::PI * 164.81 * t).sin() * 0.3
                + (2.0 * std::f32::consts::PI * 196.0 * t).sin() * 0.3;
            pcm.push(v);
        }
        let (key, confidence) = detect_key(&pcm, sr);
        assert!(
            key.starts_with("C"),
            "key was {key:?}"
        );
        assert!(confidence > 0.0, "confidence {confidence}");
    }

    #[test]
    fn audible_and_content_bounds() {
        let sr = 44_100u32;
        // 1s silence, 3s tone, 1s silence.
        let mut pcm = vec![0.0f32; sr as usize];
        for i in 0..(sr as usize * 3) {
            let t = i as f32 / sr as f32;
            pcm.push((2.0 * std::f32::consts::PI * 440.0 * t).sin() * 0.5);
        }
        pcm.extend(vec![0.0f32; sr as usize]);
        let a = analyze(&pcm, sr, 5.0, "bounds");
        assert!(a.audible_start_time.unwrap() > 0.5, "start {:?}", a.audible_start_time);
        assert!(a.audible_start_time.unwrap() < 1.5);
        assert!(a.content_end_time > 3.5, "end {}", a.content_end_time);
        assert!(a.content_end_time <= 5.0);
    }
}
