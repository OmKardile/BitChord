//! DSD -> PCM decimation for DsdBlockDecoder, ported from
//! app/src/main/cpp/dsd/dsd_decimator.cpp.
//!
//! A 1-bit DSD stream is turned into 176.4 kHz float PCM by one long FIR
//! low-pass (the taps come from Kotlin, DsdFilter) evaluated once per
//! `decimation` input bits. The input arrives as whole bytes, so each tap
//! group covers eight bits, and the sum over those eight is precomputed per
//! nibble: two 16-entry lookups per group instead of eight multiply-adds.
//!
//! History is a ring of `groups` bytes per channel. Each slot carries how many
//! of its eight bits are real (the high byte) so the very first and very last
//! bytes of a track, which are partly padding, contribute only their valid
//! bits; the fast nibble path runs only once every slot is full.

#![allow(clippy::too_many_arguments)]

use jni::objects::{JByteArray, JDoubleArray, JFloatArray};
use jni::sys::{jbyte, jint, jlong};
use jni::JNIEnv;

struct Decoder {
    channels: usize,
    decimation: i64,
    groups: usize,
    position: usize,
    full: usize,
    samples: i64,
    source: i64,
    frame: i64,
    coefficients: Vec<f64>,
    lookup: Vec<f32>,
    history: Vec<u16>,
}

impl Decoder {
    fn new(channels: usize, decimation: i64, samples: i64, taps: Vec<f64>) -> Decoder {
        let groups = taps.len() / 8;
        let mut lookup = vec![0f32; groups * 32];
        for g in 0..groups {
            for n in 0..2 {
                for v in 0..16u32 {
                    let mut sum = 0.0;
                    for b in 0..4u32 {
                        sum += taps[g * 8 + n * 4 + b as usize]
                            * if v & (1 << b) != 0 { 1.0 } else { -1.0 };
                    }
                    lookup[g * 32 + n * 16 + v as usize] = sum as f32;
                }
            }
        }
        Decoder {
            channels,
            decimation,
            groups,
            position: 0,
            full: 0,
            samples,
            source: 0,
            frame: 0,
            coefficients: taps,
            lookup,
            history: vec![0u16; groups * channels],
        }
    }

    fn value(&self, group: usize, byte: u16) -> f64 {
        self.lookup[group * 32 + (byte & 15) as usize] as f64
            + self.lookup[group * 32 + 16 + ((byte >> 4) & 15) as usize] as f64
    }

    /// One input byte-group per channel; returns true when it produced a frame.
    fn push(&mut self, input: Option<&[u8]>, valid: i32, output: &mut [f32]) -> bool {
        if (self.history[self.position] >> 8) == 8 {
            self.full -= 1;
        }
        if valid == 8 {
            self.full += 1;
        }
        for c in 0..self.channels {
            let packed: u16 = if valid != 0 {
                ((valid as u16) << 8) | input.map(|i| i[c]).unwrap_or(0) as u16
            } else {
                0
            };
            self.history[c * self.groups + self.position] = packed;
        }
        self.source += 1;
        let ready = self.source * 8 >= self.frame * self.decimation + (self.groups * 4) as i64;
        if ready {
            let mut left = 0.0f64;
            let mut right = 0.0f64;
            let mut ring = self.position;
            if self.full == self.groups {
                for g in 0..self.groups {
                    left += self.value(g, self.history[ring]);
                    if self.channels == 2 {
                        right += self.value(g, self.history[self.groups + ring]);
                    }
                    ring = (ring.wrapping_sub(1)) & (self.groups - 1);
                }
                output[0] = left as f32;
                if self.channels == 2 {
                    output[1] = right as f32;
                }
            } else {
                for c in 0..self.channels {
                    let mut sum = 0.0f64;
                    let mut ring = self.position;
                    for g in 0..self.groups {
                        let packed = self.history[c * self.groups + ring];
                        let count = (packed >> 8) as i32;
                        if count == 8 {
                            sum += self.value(g, packed);
                        } else {
                            for b in (8 - count)..8 {
                                sum += self.coefficients[g * 8 + b as usize]
                                    * if packed & (1 << b) != 0 { 1.0 } else { -1.0 };
                            }
                        }
                        ring = (ring.wrapping_sub(1)) & (self.groups - 1);
                    }
                    output[c] = sum as f32;
                }
            }
            self.frame += 1;
        }
        self.position = (self.position + 1) & (self.groups - 1);
        ready
    }
}

// ---------------------------------------------------------------------------
// JNI surface: identical symbols to the C++ build.

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_music_bitchord_playback_dsd_DsdBlockDecoder_create<'local>(
    mut env: JNIEnv<'local>,
    _thiz: jni::objects::JObject<'local>,
    channels: jint,
    decimation: jint,
    samples: jlong,
    coefficients: JDoubleArray<'local>,
) -> jlong {
    let ok_channels = (1..=2).contains(&channels);
    let ok_decim = matches!(decimation, 16 | 32 | 64 | 128 | 256);
    if !ok_channels || !ok_decim || samples <= 0 {
        return 0;
    }
    let taps = match env.get_array_length(&coefficients) {
        Ok(n) => n as usize,
        Err(_) => return 0,
    };
    if taps != 32 * decimation as usize {
        return 0;
    }
    let mut values = vec![0f64; taps];
    if env.get_double_array_region(&coefficients, 0, &mut values).is_err() {
        return 0;
    }
    let d = Box::new(Decoder::new(channels as usize, decimation as i64, samples, values));
    Box::into_raw(d) as jlong
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_music_bitchord_playback_dsd_DsdBlockDecoder_reset<'local>(
    _env: JNIEnv<'local>,
    _thiz: jni::objects::JObject<'local>,
    handle: jlong,
    byte: jlong,
    frame: jlong,
) {
    let d = unsafe { &mut *(handle as *mut Decoder) };
    d.source = byte;
    d.frame = frame;
    d.position = 0;
    d.full = 0;
    d.history.fill(0);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_music_bitchord_playback_dsd_DsdBlockDecoder_decode<'local>(
    mut env: JNIEnv<'local>,
    _thiz: jni::objects::JObject<'local>,
    handle: jlong,
    bytes: JByteArray<'local>,
    size: jint,
    output: JFloatArray<'local>,
) -> jint {
    let d = unsafe { &mut *(handle as *mut Decoder) };
    let bytes_len = env.get_array_length(&bytes).unwrap_or(0) as i32;
    let output_len = env.get_array_length(&output).unwrap_or(0) as i32;
    if handle == 0 || output_len == 0 || size < 0 || size > 8192 || size % d.channels as i32 != 0 {
        return -1;
    }
    if (bytes_len > 0 && size > bytes_len) || (bytes_len == 0 && size != 0) {
        return -1;
    }
    let total = (d.samples + d.decimation - 1) / d.decimation;
    let count = size as usize / d.channels;
    if d.frame >= total {
        return 0;
    }
    let has_bytes = bytes_len > 0;
    if has_bytes && (d.source + count as i64) > (d.samples + 7) / 8 {
        return -1;
    }
    if !has_bytes && d.source * 8 < d.samples {
        return -1;
    }
    // No more input: flush the filter's tail with padding until the last
    // output frame the track's length calls for has been produced.
    let end_source: i64 = if has_bytes {
        d.source + count as i64
    } else {
        (total * d.decimation + (d.groups * 4) as i64 + 7) / 8
    };
    let last_frame = (end_source * 8 - (d.groups * 4) as i64) / d.decimation;
    let needed = 0.max(total.min(last_frame + 1) - d.frame) as usize;
    if needed * d.channels > output_len as usize {
        return -1;
    }
    let mut input = [0u8; 8192];
    if has_bytes {
        let mut tmp = vec![0i8; size as usize];
        if env.get_byte_array_region(&bytes, 0, &mut tmp).is_err() {
            return -1;
        }
        for (dst, src) in input[..size as usize].iter_mut().zip(tmp.iter()) {
            *dst = *src as u8;
        }
    }
    // C++ writes straight into the caller's float array (GetFloatArrayElements)
    // after checking it can hold needed*channels. Mirror that exactly.
    let mut result: Vec<f32> = vec![0.0; output_len as usize];
    let mut produced: usize = 0;
    let mut i: usize = 0;
    while d.source < end_source && d.frame < total {
        let valid: i32 = if has_bytes {
            8.min((d.samples - d.source * 8) as i32)
        } else {
            0
        };
        let slice: Option<&[u8]> = if has_bytes {
            Some(&input[i * d.channels..i * d.channels + d.channels])
        } else {
            None
        };
        let base = produced * d.channels;
        if base + d.channels > result.len() {
            // C++ would have written OOB here; its precheck (needed*channels <=
            // output_len) makes this unreachable if the math matches.
            break;
        }
        if d.push(slice, valid, &mut result[base..base + d.channels]) {
            produced += 1;
        }
        i += 1;
    }
    if env.set_float_array_region(&output, 0, &result[..produced * d.channels]).is_err() {
        return -1;
    }
    produced as jint
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_music_bitchord_playback_dsd_DsdBlockDecoder_destroy<'local>(
    _env: JNIEnv<'local>,
    _thiz: jni::objects::JObject<'local>,
    handle: jlong,
) {
    if handle != 0 {
        drop(unsafe { Box::from_raw(handle as *mut Decoder) });
    }
}


// ---------------------------------------------------------------------------
// Host parity-test ABI: bypasses JNIEnv so a C++ harness can drive the exact
// same core. The JNI layer above is 30 lines of marshalling on both sides and
// is verified by symbol inspection; this exposes the core for byte-parity
// fuzzing against the original C++ build.

/// (channels, decimation, samples) -> handle
#[no_mangle]
pub extern "C" fn bitchord_dsd_test_create(
    channels: i32,
    decimation: i32,
    samples: i64,
    taps: *const f64,
    taps_len: i32,
) -> *mut Decoder {
    if taps.is_null() || taps_len != 32 * decimation {
        return std::ptr::null_mut();
    }
    let taps = unsafe { std::slice::from_raw_parts(taps, taps_len as usize) }.to_vec();
    Box::into_raw(Box::new(Decoder::new(channels as usize, decimation as i64, samples, taps)))
}

#[no_mangle]
pub extern "C" fn bitchord_dsd_test_destroy(h: *mut Decoder) {
    if !h.is_null() {
        drop(unsafe { Box::from_raw(h) });
    }
}

#[no_mangle]
pub extern "C" fn bitchord_dsd_test_reset(h: *mut Decoder, byte: i64, frame: i64) {
    let d = unsafe { &mut *h };
    d.source = byte;
    d.frame = frame;
    d.position = 0;
    d.full = 0;
    d.history.fill(0);
}

/// Returns frames produced; output must have room for size/channels frames.
#[no_mangle]
pub extern "C" fn bitchord_dsd_test_decode(
    h: *mut Decoder,
    input: *const u8,     // null = flush case
    size: i32,            // bytes of input (0 when input null)
    output: *mut f32,     // caller-allocated, large enough
    output_len: i32,
) -> i32 {
    let d = unsafe { &mut *h };
    let has = !input.is_null(); // C++: null bytes OBJECT is the flush trigger
    let total = (d.samples + d.decimation - 1) / d.decimation;
    let count = if has { size as usize / d.channels } else { 0 };
    if d.frame >= total {
        return 0;
    }
    if has && (d.source + count as i64) > (d.samples + 7) / 8 {
        return -1;
    }
    if !has && d.source * 8 < d.samples {
        return -1;
    }
    let end_source: i64 = if has {
        d.source + count as i64
    } else {
        (total * d.decimation + (d.groups * 4) as i64 + 7) / 8
    };
    let last_frame = (end_source * 8 - (d.groups * 4) as i64) / d.decimation;
    let needed = 0.max(total.min(last_frame + 1) - d.frame) as usize;
    if needed * d.channels > output_len as usize {
        return -1;
    }
    let input_bytes: Option<&[u8]> = if has {
        Some(unsafe { std::slice::from_raw_parts(input, size as usize) })
    } else {
        None
    };
    let out = unsafe { std::slice::from_raw_parts_mut(output, output_len as usize) };
    let mut produced = 0usize;
    let mut i = 0usize;
    while d.source < end_source && d.frame < total {
        let valid: i32 = if has {
            8.min((d.samples - d.source * 8) as i32)
        } else {
            0
        };
        let slice = input_bytes.map(|b| &b[i * d.channels..i * d.channels + d.channels]);
        let base = produced * d.channels;
        if d.push(slice, valid, &mut out[base..base + d.channels]) {
            produced += 1;
        }
        i += 1;
    }
    produced as i32
}
