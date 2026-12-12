//! Port of resampler.cpp: windowed-sinc polyphase + general table path.

pub const K_RESAMPLER_ZERO_CROSSINGS: usize = 32;
const K_KERNEL_RESOLUTION: f64 = 512.0;

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 { return 1.0; }
    let scaled = std::f64::consts::PI * x;
    scaled.sin() / scaled
}

// Blackman rather than Hann: the extra term buys roughly 20 dB of stopband
// attenuation for one more cosine per tap.
fn blackman(position: f64) -> f64 {
    0.42 - 0.5 * (2.0 * std::f64::consts::PI * position).cos()
        + 0.08 * (4.0 * std::f64::consts::PI * position).cos()
}

fn kernel_at(offset: f64, cutoff: f64, half_width: f64) -> f64 {
    let offset = offset.abs();
    if offset >= half_width { return 0.0; }
    let window = blackman((offset + half_width) / (2.0 * half_width));
    2.0 * cutoff * sinc(2.0 * cutoff * offset) * window
}

// Both rates as whole numbers, or false when either isn't one.
fn whole_rate(rate: f64) -> Option<i64> {
    let rounded = rate.round();
    if rounded < 1.0 || (rate - rounded).abs() > 1e-9 { return None; }
    Some(rounded as i64)
}

fn gcd(mut a: i64, mut b: i64) -> i64 {
    while b != 0 {
        let next = a % b;
        a = b;
        b = next;
    }
    a
}

// The most distinct fractional positions precomputed. 44.1 and 48 kHz into
// 11.025 or 22.05 need at most 147; anything wider takes the general path.
const K_MAX_PHASES: i64 = 1024;

// Polyphase path for whole-number rate ratios (this app's every conversion).
fn resample_polyphase(input: &[f32], input_rate: i64, output_rate: i64) -> Option<Vec<f32>> {
    let divisor = gcd(input_rate, output_rate);
    let up = output_rate / divisor;
    let down = input_rate / divisor;
    if up > K_MAX_PHASES { return None; }

    let ratio = up as f64 / down as f64;
    let cutoff = 0.5 * 1.0f64.min(ratio);
    let half_width = K_RESAMPLER_ZERO_CROSSINGS as f64 / (2.0 * cutoff);

    let output_count = ((input.len() as f64) * ratio).floor() as usize;
    if output_count == 0 { return Some(Vec::new()); }

    // Per phase: first tap, relative to the output's whole input position, and
    // normalized weights. Every phase gets the same tap count.
    let reach = half_width.ceil() as i64 + 1;
    let taps = (2 * reach + 1) as usize;
    let mut weights = vec![0.0f32; (up as usize) * taps];
    for phase in 0..up {
        let fraction = phase as f64 / up as f64;
        let mut sum = 0.0f64;
        let mut row = vec![0.0f64; taps];
        for (k, row_k) in row.iter_mut().enumerate() {
            let k_i = k as i64;
            *row_k = kernel_at(fraction - (k_i - reach) as f64, cutoff, half_width);
            sum += *row_k;
        }
        let destination = &mut weights[phase as usize * taps..phase as usize * taps + taps];
        for (k, dst) in destination.iter_mut().enumerate() {
            *dst = if sum != 0.0 { (row[k] / sum) as f32 } else { 0.0 };
        }
    }

    let mut out = vec![0.0f32; output_count];
    let size = input.len() as i64;
    for index in 0..output_count {
        let position = index as i64 * down;
        let whole = position / up;
        let phase = position % up;
        let row = &weights[phase as usize * taps..phase as usize * taps + taps];
        let first = whole - reach;

        if first >= 0 && first + taps as i64 <= size {
            let run = &input[first as usize..first as usize + taps];
            let mut sum = 0.0f32;
            for k in 0..taps {
                sum += row[k] * run[k];
            }
            out[index] = sum;
        } else {
            // Edges: clamped and normalized by realized weight.
            let mut sum = 0.0f64;
            let mut weight_sum = 0.0f64;
            for k in 0..taps as i64 {
                let tap = (first + k).clamp(0, size - 1);
                sum += row[k as usize] as f64 * input[tap as usize] as f64;
                weight_sum += row[k as usize] as f64;
            }
            out[index] = if weight_sum != 0.0 { (sum / weight_sum) as f32 } else { 0.0 };
        }
    }
    Some(out)
}

pub fn resample(input: &[f32], input_rate: f64, output_rate: f64) -> Vec<f32> {
    if input.is_empty() || input_rate <= 0.0 || output_rate <= 0.0 { return Vec::new(); }
    if (input_rate - output_rate).abs() < 1e-6 { return input.to_vec(); }

    if let (Some(wi), Some(wo)) = (whole_rate(input_rate), whole_rate(output_rate)) {
        if let Some(out) = resample_polyphase(input, wi, wo) { return out; }
    }

    let ratio = output_rate / input_rate;
    // Cutoff in cycles per *input* sample: the output Nyquist when downsampling.
    let cutoff = 0.5 * 1.0f64.min(ratio);
    let half_width = K_RESAMPLER_ZERO_CROSSINGS as f64 / (2.0 * cutoff);

    let output_count = ((input.len() as f64) * ratio).floor() as usize;
    if output_count == 0 { return Vec::new(); }

    // Precomputed symmetric kernel table with linear interpolation.
    let table_size = (half_width * K_KERNEL_RESOLUTION).ceil() as usize + 2;
    let mut kernel = vec![0.0f64; table_size];
    for (index, k) in kernel.iter_mut().enumerate() {
        let offset = index as f64 / K_KERNEL_RESOLUTION;
        let window = blackman((offset + half_width) / (2.0 * half_width));
        *k = 2.0 * cutoff * sinc(2.0 * cutoff * offset) * window;
    }

    let mut output = vec![0.0f32; output_count];
    let last = input.len() as i64 - 1;

    for index in 0..output_count {
        let centre = index as f64 / ratio;
        let first_tap = (centre - half_width).ceil() as i64;
        let last_tap = (centre + half_width).floor() as i64;

        let mut sum = 0.0f64;
        let mut weight_sum = 0.0f64;
        let mut tap = first_tap;
        while tap <= last_tap {
            let offset = (centre - tap as f64).abs();
            let scaled = offset * K_KERNEL_RESOLUTION;
            let slot = scaled as usize;
            if slot + 1 >= table_size { tap += 1; continue; }
            let fraction = scaled - slot as f64;
            let weight = kernel[slot] + fraction * (kernel[slot + 1] - kernel[slot]);

            // Clamping rather than zero-padding at the edges: zeros would read
            // as a hard cut and ring, which at the start of a track is exactly
            // where the beat tracker is looking for the first onset.
            let clamped = tap.clamp(0, last);
            sum += weight * input[clamped as usize] as f64;
            weight_sum += weight;
            tap += 1;
        }

        // Normalizing by the realized window keeps unity gain at the edges.
        output[index] = if weight_sum != 0.0 { (sum / weight_sum) as f32 } else { 0.0 };
    }
    output
}
