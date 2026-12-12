//! Browser entry (wasm32-unknown-unknown): the same whole-track analyzer the
//! Android app runs in libbitchord_analysis.so, with the same JSON serializer
//! (jni_json). Compiled for the BitChord web player; the numbers are the
//! numbers the parity harness proved identical to the C++ build.

use crate::analyze::analyze_audio;
use crate::jni_json::*;
use crate::*;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn bitchord_analyze_json(
    samples: *const f32,
    count: i32,
    sample_rate: f64,
    duration: f64,
) -> *mut u8 {
    if samples.is_null() || count <= 0 {
        return leak_json(String::from("{}"));
    }
    let input = std::slice::from_raw_parts(samples, count as usize);
    let r = analyze_audio(input, sample_rate, duration);

    let mut json = String::with_capacity(8192 + r.energy_curve.len() * 24);
    json.push('{');
    append_field(&mut json, "duration", r.duration, true);
    field(&mut json, "bpm", r.bpm);
    field(&mut json, "beatInterval", r.beat_interval);
    field(&mut json, "firstBeat", r.first_beat);
    field(&mut json, "beatConfidence", r.beat_confidence);
    field(&mut json, "keyConfidence", r.key_confidence);
    field(&mut json, "audibleStartTime", r.audible_start_time);
    field(&mut json, "pickupTime", r.pickup_time);
    field(&mut json, "introEndTime", r.intro_end_time);
    field(&mut json, "outroStartTime", r.outro_start_time);
    field(&mut json, "contentEndTime", r.content_end_time);
    field(&mut json, "mixInTime", r.mix_in_time);
    field(&mut json, "mixOutTime", r.mix_out_time);
    field(&mut json, "loudnessLufs", r.loudness_lufs);
    field(&mut json, "peakDbfs", r.peak_dbfs);
    field(&mut json, "dynamicRangeDb", r.dynamic_range_db);
    field(&mut json, "vocalProbability", r.vocal_probability);
    json.push_str(",\"key\":");
    append_string(&mut json, &r.key);
    json.push_str(",\"downbeats\":");
    append_doubles(&mut json, &r.downbeats);
    json.push_str(",\"phraseBoundaries\":");
    append_doubles(&mut json, &r.phrase_boundaries);
    json.push_str(",\"vocalActivityMask\":");
    append_doubles(&mut json, &r.vocal_activity_mask);
    json.push_str(",\"energyCurve\":");
    append_energy_curve(&mut json, &r.energy_curve);
    json.push_str(",\"lowEnergyCurve\":");
    append_energy_curve(&mut json, &r.low_energy_curve);
    json.push_str(",\"mixInCandidates\":");
    append_cue_points(&mut json, &r.mix_in_candidates);
    json.push_str(",\"mixOutCandidates\":");
    append_cue_points(&mut json, &r.mix_out_candidates);
    json.push('}');

    leak_json(json)
}

/// Hand the String to JS as a NUL-terminated buffer; freed by
/// [bitchord_free_json] when the JS side is done with it.
fn leak_json(json: String) -> *mut u8 {
    let mut bytes = json.into_bytes();
    bytes.push(0);
    let mut boxed: Box<[u8]> = bytes.into_boxed_slice();
    let ptr = boxed.as_mut_ptr();
    let len = boxed.len();
    std::mem::forget(boxed);
    // store the length in a side table keyed by pointer, 1:1 with free
    LEN_TABLE.with(|t| t.borrow_mut().insert(ptr, len));
    ptr
}

thread_local! {
    static LEN_TABLE: std::cell::RefCell<std::collections::HashMap<*mut u8, usize>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn bitchord_free_json(ptr: *mut u8) {
    if ptr.is_null() {
        return;
    }
    let len = LEN_TABLE.with(|t| t.borrow_mut().remove(&ptr)).unwrap_or(1);
    if len == 0 {
        return;
    }
    drop(unsafe { Vec::from_raw_parts(ptr, len, len) });
}

/// Web player JS writes its one-shot sample buffer above this offset: the
/// analyzer does not allocate during a call, so the region above the heap
/// top is scratch space by contract.
#[unsafe(no_mangle)]
pub extern "C" fn bitchord_heap_top() -> u32 {
    // Far above anything the release build's heap reaches in practice
    // (peak observed under 2 MiB during whole-track analysis); the JS side
    // grows memory to fit the samples above it.
    16_777_216
}
