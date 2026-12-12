//! Direct Stream Transfer (DST) decoder, ported from
//! app/src/main/cpp/dsd/dst/decoder.c (FFmpeg-derived, Peter Ross 2014,
//! LGPL-2.1-or-later; ISO/IEC 14496-3 Part 3 Subpart 10).
//!
//! Port notes: the compat.h bitreader (GetBitContext) and the FFmpeg error
//! constants become native Rust below; the arithmetic coder, Golomb-Rice
//! prediction and per-sample status shift port 1:1. Public API kept: init /
//! close / decode over raw pointers, called from the JNI shim.

#![allow(clippy::needless_range_loop)]

const DST_MAX_CHANNELS: usize = 6;
const DST_MAX_ELEMENTS: usize = 2 * DST_MAX_CHANNELS;

const AVERROR_INVALIDDATA: i32 = -1;
const AVERROR_PATCHWELCOME: i32 = -2;

#[inline]
fn sa_min(a: usize, b: usize) -> usize {
    if a < b { a } else { b }
}
#[inline]
fn ff_abs(a: i32) -> i32 {
    if a < 0 { -a } else { a }
}
#[inline]
fn sa_clip(v: i32, low: i32, high: i32) -> i32 {
    if v < low { low } else if v > high { high } else { v }
}
#[inline]
fn sa_log2(v: u32) -> i32 {
    if v == 0 { 0 } else { 31 - v.leading_zeros() as i32 }
}

fn reverse_byte(value: u32) -> u8 {
    let mut value = value;
    value = ((value & 0x55) << 1) | ((value >> 1) & 0x55);
    value = ((value & 0x33) << 2) | ((value >> 2) & 0x33);
    ((value << 4) | (value >> 4)) as u8
}

// ---------------------------------------------------------------------------
// GetBitContext

struct GetBitContext {
    data: Vec<u8>,
    bits: i32,
    at: i32,
    error: bool,
    padding: i32,
}

impl GetBitContext {
    fn init(data: Vec<u8>) -> GetBitContext {
        let bits = data.len() as i32 * 8;
        GetBitContext { data, bits, at: 0, error: false, padding: 0 }
    }

    fn left(&self) -> i32 {
        self.bits - self.at
    }

    fn get(&mut self, count: i32) -> u32 {
        if count < 0 || count > 24 || count > self.left() {
            self.error = true;
            return 0;
        }
        let mut value = 0u32;
        let mut at = self.at;
        for _ in 0..count {
            value = (value << 1) | ((self.data[(at / 8) as usize] >> (7 - at % 8)) & 1) as u32;
            at += 1;
        }
        self.at = at;
        value
    }

    fn get1(&mut self) -> u32 {
        self.get(1)
    }

    fn skip1(&mut self) {
        let _ = self.get1();
    }

    fn get_sbits(&mut self, count: i32) -> i32 {
        let value = self.get(count);
        let sign = 1u32 << (count - 1);
        ((value ^ sign) as i32) - sign as i32
    }
}

// ---------------------------------------------------------------------------
// Arithmetic coder

#[derive(Clone, Copy)]
struct ArithCoder {
    a: u32,
    c: u32,
}

impl ArithCoder {
    fn init(&mut self, gb: &mut GetBitContext) {
        self.a = 4095;
        self.c = gb.get(12);
    }

    fn get(&mut self, gb: &mut GetBitContext, p: i32, e: &mut i32) {
        let k = (self.a >> 8) | ((self.a >> 7) & 1);
        let q = k * p as u32;
        let a_q = self.a - q;

        *e = (self.c < a_q) as i32;
        if *e != 0 {
            self.a = a_q;
        } else {
            self.a = q;
            self.c -= a_q;
        }

        if self.a < 2048 {
            let n = 11 - sa_log2(self.a) as i32;
            let left = gb.left();
            self.a <<= n;
            if left >= n {
                self.c = (self.c << n) | gb.get(n);
            } else {
                gb.padding += n - left;
                if gb.padding > 32 {
                    gb.error = true;
                }
                self.c <<= n;
                if left > 0 {
                    self.c |= gb.get(left) << (n - left);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Tables

#[derive(Clone)]
struct DstTable {
    elements: usize,
    length: [usize; DST_MAX_ELEMENTS],
    coeff: Vec<[i32; 128]>,
}

impl DstTable {
    fn new() -> DstTable {
        DstTable { elements: 0, length: [0; DST_MAX_ELEMENTS], coeff: vec![[0; 128]; DST_MAX_ELEMENTS] }
    }
}

// ---------------------------------------------------------------------------
// Decoder

pub struct DstDecoder {
    status: Vec<[u8; 16]>,            // [DST_MAX_CHANNELS][16]
    filter: Vec<Vec<[i16; 256]>>,     // [DST_MAX_ELEMENTS][16][256]
    channels: usize,
    sample_rate: i32,
    ac: ArithCoder,
    fsets: DstTable,
    probs: DstTable,
}

const FSETS_CODE_PRED_COEFF: [[i8; 3]; 3] = [[-8, 0, 0], [-16, 8, 0], [-9, -5, 6]];
const PROBS_CODE_PRED_COEFF: [[i8; 3]; 3] = [[-8, 0, 0], [-16, 8, 0], [-24, 24, -8]];

fn dsd_fs44(sample_rate: i32) -> i32 {
    sample_rate / 44100
}

fn dst_samples_per_frame(sample_rate: i32) -> usize {
    (588 * dsd_fs44(sample_rate)) as usize
}

fn read_map(gb: &mut GetBitContext, t: &mut DstTable, map: &mut [usize; DST_MAX_CHANNELS], channels: usize) -> i32 {
    t.elements = 1;
    map[0] = 0;
    if gb.get1() == 0 {
        for ch in 1..channels {
            let bits = sa_log2(t.elements as u32) + 1;
            map[ch] = gb.get(bits) as usize;
            if map[ch] == t.elements {
                t.elements += 1;
                if t.elements >= DST_MAX_ELEMENTS {
                    return AVERROR_INVALIDDATA;
                }
            } else if map[ch] > t.elements {
                return AVERROR_INVALIDDATA;
            }
        }
    } else {
        map.iter_mut().for_each(|m| *m = 0);
    }
    0
}

/// Read unsigned Golomb-Rice code (FFV1).
fn get_ur_golomb(gb: &mut GetBitContext, k: i32) -> i32 {
    let mut zeros: u32 = 0;
    let mut terminated = false;
    while gb.left() > 0 {
        if gb.get1() != 0 {
            terminated = true;
            break;
        }
        zeros += 1;
        if zeros > 65535 {
            gb.error = true;
            return 0;
        }
    }
    if !terminated || gb.left() < k || gb.error {
        gb.error = true;
        return 0;
    }
    ((zeros << k) | gb.get(k)) as i32
}

fn get_sr_golomb_dst(gb: &mut GetBitContext, k: u32) -> i32 {
    let mut v = get_ur_golomb(gb, k as i32);
    if v != 0 && gb.get1() != 0 {
        v = -v;
    }
    v
}

fn read_uncoded_coeff(gb: &mut GetBitContext, dst: &mut [i32], elements: usize, coeff_bits: i32, is_signed: bool, offset: i32) {
    for i in 0..elements {
        dst[i] = (if is_signed { gb.get_sbits(coeff_bits) } else { gb.get(coeff_bits) as i32 }) + offset;
    }
}

fn read_table(
    gb: &mut GetBitContext,
    t: &mut DstTable,
    code_pred_coeff: &[[i8; 3]; 3],
    length_bits: i32,
    coeff_bits: i32,
    is_signed: bool,
    offset: i32,
) -> i32 {
    for i in 0..t.elements {
        t.length[i] = gb.get(length_bits) as usize + 1;
        if gb.get1() == 0 {
            read_uncoded_coeff(gb, &mut t.coeff[i][..], t.length[i], coeff_bits, is_signed, offset);
        } else {
            let method = gb.get(2) as usize;
            if method == 3 {
                return AVERROR_INVALIDDATA;
            }
            if method + 1 > t.length[i] {
                return AVERROR_INVALIDDATA;
            }
            read_uncoded_coeff(gb, &mut t.coeff[i][..], method + 1, coeff_bits, is_signed, offset);

            let lsb_size = gb.get(3);
            for j in method + 1..t.length[i] {
                let mut x = 0i32;
                for k in 0..method + 1 {
                    x += code_pred_coeff[method][k] as i32 * t.coeff[i][j - k - 1] as u32 as i32;
                }
                let mut c = get_sr_golomb_dst(gb, lsb_size);
                if x >= 0 {
                    c -= (x + 4) / 8;
                } else {
                    c += (-x + 3) / 8;
                }
                if !is_signed && (c < offset || c >= offset + (1 << coeff_bits)) {
                    return AVERROR_INVALIDDATA;
                }
                if gb.error || !(-32768..=32767).contains(&c) {
                    return AVERROR_INVALIDDATA;
                }
                t.coeff[i][j] = c;
            }
        }
    }
    0
}

fn prob_dst_x_bit(c: i32) -> u8 {
    (reverse_byte((c & 127) as u32) >> 1) + 1
}

fn build_filter(filter: &mut Vec<Vec<[i16; 256]>>, fsets: &DstTable) -> i32 {
    for i in 0..fsets.elements {
        let length = fsets.length[i];
        for j in 0..16 {
            let total = sa_clip(length as i32 - j as i32 * 8, 0, 8);
            for k in 0..256usize {
                let mut v: i64 = 0;
                for l in 0..total as usize {
                    v += (((((k >> l) & 1) * 2 - 1) as i64) * fsets.coeff[i][j * 8 + l] as i64);
                }
                if (v as i16 as i64) != v {
                    return AVERROR_INVALIDDATA;
                }
                filter[i][j][k] = v as i16;
            }
        }
    }
    0
}

impl DstDecoder {
    pub fn init(channels: usize, sample_rate: i32) -> Result<DstDecoder, i32> {
        if !(1..=2).contains(&channels) || sample_rate != 2822400 {
            return Err(-1);
        }
        Ok(DstDecoder {
            status: vec![[0u8; 16]; DST_MAX_CHANNELS],
            filter: vec![vec![[0i16; 256]; 16]; DST_MAX_ELEMENTS],
            channels,
            sample_rate,
            ac: ArithCoder { a: 0, c: 0 },
            fsets: DstTable::new(),
            probs: DstTable::new(),
        })
    }

    pub fn decode(&mut self, dst_data: &[u8], dsd_output: &mut [u8]) -> Result<usize, i32> {
        let frame_size = dst_data.len();
        let mut map_ch_to_felem = [0usize; DST_MAX_CHANNELS];
        let mut map_ch_to_pelem = [0usize; DST_MAX_CHANNELS];
        let mut half_prob = [0u32; DST_MAX_CHANNELS];

        let samples_per_frame = dst_samples_per_frame(self.sample_rate);
        let channels = self.channels;
        if frame_size <= 1 || frame_size > 1048576 || dsd_output.len() < samples_per_frame / 8 * channels {
            return Err(AVERROR_INVALIDDATA);
        }

        let nb_samples = samples_per_frame / 8;
        let mut gb = GetBitContext::init(dst_data.to_vec());

        if gb.get1() == 0 {
            gb.skip1();
            if gb.get(6) != 0 {
                return Err(AVERROR_INVALIDDATA);
            }
            if frame_size - 1 != nb_samples * channels {
                return Err(AVERROR_INVALIDDATA);
            }
            let out = &mut dsd_output[..nb_samples * channels];
            out.copy_from_slice(&dst_data[1..1 + nb_samples * channels]);
            return Ok(nb_samples * channels);
        }

        // Segmentation (10.4, 10.5, 10.6)
        if gb.get1() == 0 {
            return Err(AVERROR_PATCHWELCOME); // Not Same Segmentation
        }
        if gb.get1() == 0 {
            return Err(AVERROR_PATCHWELCOME); // Not Same Segmentation For All Channels
        }
        if gb.get1() == 0 {
            return Err(AVERROR_PATCHWELCOME); // Not End Of Channel Segmentation
        }

        // Mapping (10.7, 10.8, 10.9)
        let same_map = gb.get1();
        let ret = read_map(&mut gb, &mut self.fsets, &mut map_ch_to_felem, channels);
        if ret < 0 {
            return Err(ret);
        }
        if same_map != 0 {
            self.probs.elements = self.fsets.elements;
            map_ch_to_pelem.copy_from_slice(&map_ch_to_felem);
        } else {
            let ret = read_map(&mut gb, &mut self.probs, &mut map_ch_to_pelem, channels);
            if ret < 0 {
                return Err(ret);
            }
        }

        // Half Probability (10.10)
        for ch in 0..channels {
            half_prob[ch] = gb.get1();
        }

        // Filter Coef Sets (10.12)
        if read_table(&mut gb, &mut self.fsets, &FSETS_CODE_PRED_COEFF, 7, 9, true, 0) < 0 || gb.error {
            return Err(AVERROR_INVALIDDATA);
        }

        // Probability Tables (10.13)
        if read_table(&mut gb, &mut self.probs, &PROBS_CODE_PRED_COEFF, 6, 7, false, 1) < 0 || gb.error {
            return Err(AVERROR_INVALIDDATA);
        }

        // Arithmetic Coded Data (10.11)
        if gb.get1() != 0 {
            return Err(AVERROR_INVALIDDATA);
        }
        self.ac.init(&mut gb);

        if gb.error || build_filter(&mut self.filter, &self.fsets) < 0 {
            return Err(AVERROR_INVALIDDATA);
        }

        for row in self.status.iter_mut() {
            row.fill(0xAA);
        }
        dsd_output[..nb_samples * channels].fill(0);

        let mut dst_x_bit = 0i32;
        self.ac.get(&mut gb, prob_dst_x_bit(self.fsets.coeff[0][0]) as i32, &mut dst_x_bit);

        for i in 0..samples_per_frame {
            if gb.error {
                return Err(AVERROR_INVALIDDATA);
            }
            for ch in 0..channels {
                let felem = map_ch_to_felem[ch];
                let filter = &self.filter[felem];
                let status = &mut self.status[ch];

                macro_rules! f {
                    ($x:expr) => {
                        filter[$x as usize][status[$x as usize] as usize]
                    };
                }
                let predict: i32 = f!(0) as i32 + f!(1) as i32 + f!(2) as i32 + f!(3) as i32
                    + f!(4) as i32 + f!(5) as i32 + f!(6) as i32 + f!(7) as i32
                    + f!(8) as i32 + f!(9) as i32 + f!(10) as i32 + f!(11) as i32
                    + f!(12) as i32 + f!(13) as i32 + f!(14) as i32 + f!(15) as i32;

                let prob: i32 = if half_prob[ch] == 0 || i >= self.fsets.length[felem] {
                    let pelem = map_ch_to_pelem[ch];
                    let index = (ff_abs(predict) >> 3) as usize;
                    self.probs.coeff[pelem][sa_min(index, self.probs.length[pelem] - 1)]
                } else {
                    128
                };

                let mut residual = 0i32;
                self.ac.get(&mut gb, prob, &mut residual);
                let v = ((predict >> 15) ^ residual) & 1;
                dsd_output[(i >> 3) * channels + ch] |= (v as u8) << (7 - (i & 7));

                // status shift: 16-byte history; bytes 0..8 and 8..16 are two
                // u64s. Shift left by one, bringing bit from the low u64's top.
                let lo = u64::from_le_bytes(status[0..8].try_into().unwrap());
                let hi = u64::from_le_bytes(status[8..16].try_into().unwrap());
                let new_hi = (hi << 1) | ((lo >> 63) & 1);
                let new_lo = (lo << 1) | v as u64;
                status[0..8].copy_from_slice(&new_lo.to_le_bytes());
                status[8..16].copy_from_slice(&new_hi.to_le_bytes());
            }
        }

        if gb.error {
            return Err(AVERROR_INVALIDDATA);
        }
        Ok(nb_samples * channels)
    }
}

// ---------------------------------------------------------------------------
// JNI: identical symbols to the C build.

use jni::objects::{JByteArray, JObject};
use jni::sys::{jint, jlong};
use jni::JNIEnv;

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_music_bitchord_playback_dsd_DstDecoder_create<'local>(
    _env: JNIEnv<'local>,
    _thiz: JObject<'local>,
    channels: jint,
) -> jlong {
    match DstDecoder::init(channels as usize, 2822400) {
        Ok(d) => Box::into_raw(Box::new(d)) as jlong,
        Err(_) => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_music_bitchord_playback_dsd_DstDecoder_decode<'local>(
    mut env: JNIEnv<'local>,
    _thiz: JObject<'local>,
    handle: jlong,
    input: JByteArray<'local>,
    output: JByteArray<'local>,
) -> jint {
    if handle == 0 {
        return -1;
    }
    let size = match env.get_array_length(&input) {
        Ok(n) => n as usize,
        Err(_) => return -1,
    };
    let capacity = match env.get_array_length(&output) {
        Ok(n) => n as usize,
        Err(_) => return -1,
    };
    if size < 2 || size > 1048576 || capacity < 4704 || capacity > 9408 {
        return -1;
    }
    let mut raw = vec![0i8; size];
    if env.get_byte_array_region(&input, 0, &mut raw).is_err() {
        return -1;
    }
    let data: Vec<u8> = raw.iter().map(|b| *b as u8).collect();
    let mut buffer = [0u8; 9408];
    let d = unsafe { &mut *(handle as *mut DstDecoder) };
    match d.decode(&data, &mut buffer) {
        Ok(count) => {
            let out_slice: Vec<i8> = buffer[..count].iter().map(|b| *b as i8).collect();
            if env.set_byte_array_region(&output, 0, &out_slice).is_err() {
                return -1;
            }
            count as jint
        }
        Err(status) => status,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_music_bitchord_playback_dsd_DstDecoder_destroy<'local>(
    _env: JNIEnv<'local>,
    _thiz: JObject<'local>,
    handle: jlong,
) {
    if handle != 0 {
        drop(unsafe { Box::from_raw(handle as *mut DstDecoder) });
    }
}


// ---------------------------------------------------------------------------
// Host parity-test ABI (see dsd's note).

#[no_mangle]
pub extern "C" fn bitchord_dst_test_create(channels: i32) -> *mut DstDecoder {
    match DstDecoder::init(channels as usize, 2822400) {
        Ok(d) => Box::into_raw(Box::new(d)),
        Err(_) => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn bitchord_dst_test_destroy(h: *mut DstDecoder) {
    if !h.is_null() {
        drop(unsafe { Box::from_raw(h) });
    }
}

/// Returns bytes written (>=0) or the negative DST error code. Mirrors the
/// JNI layer's checks.
#[no_mangle]
pub extern "C" fn bitchord_dst_test_decode(
    h: *mut DstDecoder,
    input: *const u8,
    input_len: i32,
    output: *mut u8,
    output_cap: i32,
) -> i32 {
    if h.is_null() {
        return -1;
    }
    let size = input_len as usize;
    let capacity = output_cap as usize;
    if size < 2 || size > 1048576 || capacity < 4704 || capacity > 9408 {
        return -1;
    }
    let data = unsafe { std::slice::from_raw_parts(input, size) };
    let out = unsafe { std::slice::from_raw_parts_mut(output, capacity) };
    let d = unsafe { &mut *h };
    match d.decode(data, out) {
        Ok(n) => n as i32,
        Err(e) => e,
    }
}
