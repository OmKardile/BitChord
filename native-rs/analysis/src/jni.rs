//! JNI bridges: analysis_jni.cpp, mel_jni.cpp, vocal_jni.cpp.
//! Symbols identical: Java_com_music_bitchord_playback_smart_*.

use crate::analyze::analyze_audio;
use crate::jni_json::*;
use crate::resample::resample;
use crate::spectro::*;

use jni::objects::{JClass, JFloatArray, JString};

/// A null array handle, for the C++ `return nullptr` paths.
#[allow(unused)]
fn null_float_array<'local>() -> JFloatArray<'local> {
    unsafe { JFloatArray::from_raw(std::ptr::null_mut()) }
}
use jni::sys::{jdouble, jint, jstring};
use jni::JNIEnv;

// ---------------------------------------------------------------------------
// TrackFeatures (analysis_jni.cpp)

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_music_bitchord_playback_smart_TrackFeatures_nativeAnalyze<'local>(
    mut env: JNIEnv<'local>,
    _clazz: JClass<'local>,
    samples: JFloatArray<'local>,
    sample_rate: jdouble,
    duration: jdouble,
) -> jstring {
    if samples.as_raw() as usize == 0 { return 0 as jstring; }
    let count = match env.get_array_length(&samples) { Ok(c) => c, Err(_) => return 0 as jstring };
    let mut input = vec![0f32; count as usize];
    if count > 0 {
        if env.get_float_array_region(&samples, 0, &mut input).is_err() { return 0 as jstring; }
    }

    let result = analyze_audio(&input, sample_rate, duration);

    let mut json = String::with_capacity(8192 + result.energy_curve.len() * 24);
    json.push('{');
    append_field(&mut json, "duration", result.duration, true);
    field(&mut json, "bpm", result.bpm);
    field(&mut json, "beatInterval", result.beat_interval);
    field(&mut json, "firstBeat", result.first_beat);
    field(&mut json, "beatConfidence", result.beat_confidence);
    field(&mut json, "keyConfidence", result.key_confidence);
    field(&mut json, "audibleStartTime", result.audible_start_time);
    field(&mut json, "pickupTime", result.pickup_time);
    field(&mut json, "introEndTime", result.intro_end_time);
    field(&mut json, "outroStartTime", result.outro_start_time);
    field(&mut json, "contentEndTime", result.content_end_time);
    field(&mut json, "mixInTime", result.mix_in_time);
    field(&mut json, "mixOutTime", result.mix_out_time);
    field(&mut json, "vocalProbability", result.vocal_probability);

    json.push_str(",\"key\":");
    append_string(&mut json, &result.key);
    json.push_str(",\"downbeats\":");
    append_doubles(&mut json, &result.downbeats);
    json.push_str(",\"phraseBoundaries\":");
    append_doubles(&mut json, &result.phrase_boundaries);
    json.push_str(",\"vocalActivityMask\":");
    append_doubles(&mut json, &result.vocal_activity_mask);
    json.push_str(",\"energyCurve\":");
    append_energy_curve(&mut json, &result.energy_curve);
    json.push_str(",\"lowEnergyCurve\":");
    append_energy_curve(&mut json, &result.low_energy_curve);
    json.push_str(",\"mixInCandidates\":");
    append_cue_points(&mut json, &result.mix_in_candidates);
    json.push_str(",\"mixOutCandidates\":");
    append_cue_points(&mut json, &result.mix_out_candidates);
    json.push('}');

    match env.new_string(json) {
        Ok(s) => s.into_raw(),
        Err(_) => 0 as jstring,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_music_bitchord_playback_smart_TrackFeatures_nativeSampleRate<'local>(
    _env: JNIEnv<'local>,
    _clazz: JClass<'local>,
) -> jdouble {
    11025.0
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_music_bitchord_playback_smart_TrackFeatures_nativeResample<'local>(
    mut env: JNIEnv<'local>,
    _clazz: JClass<'local>,
    samples: JFloatArray<'local>,
    input_rate: jdouble,
    output_rate: jdouble,
) -> JFloatArray<'local> {
    if samples.as_raw() as usize == 0 { return null_float_array(); }
    let count = match env.get_array_length(&samples) { Ok(c) => c, Err(_) => return null_float_array() };
    let mut input = vec![0f32; count as usize];
    if count > 0 {
        if env.get_float_array_region(&samples, 0, &mut input).is_err() { return null_float_array(); }
    }
    let resampled = resample(&input, input_rate, output_rate);
    let produced = resampled.len() as i32;
    let out = match env.new_float_array(produced) { Ok(a) => a, Err(_) => return null_float_array() };
    if produced > 0 {
        let _ = env.set_float_array_region(&out, 0, &resampled);
    }
    out
}

// ---------------------------------------------------------------------------
// MelSpectrogram (mel_jni.cpp)

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_music_bitchord_playback_smart_MelSpectrogram_nativeResample<'local>(
    mut env: JNIEnv<'local>,
    _clazz: JClass<'local>,
    samples: JFloatArray<'local>,
    input_rate: jdouble,
    output_rate: jdouble,
) -> JFloatArray<'local> {
    if samples.as_raw() as usize == 0 { return null_float_array(); }
    let count = match env.get_array_length(&samples) { Ok(c) => c, Err(_) => return null_float_array() };
    let mut input = vec![0f32; count as usize];
    if count > 0 {
        if env.get_float_array_region(&samples, 0, &mut input).is_err() { return null_float_array(); }
    }
    let resampled = resample(&input, input_rate, output_rate);
    let produced = resampled.len() as i32;
    let out = match env.new_float_array(produced) { Ok(a) => a, Err(_) => return null_float_array() };
    if produced > 0 { let _ = env.set_float_array_region(&out, 0, &resampled); }
    out
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_music_bitchord_playback_smart_MelSpectrogram_nativeCompute<'local>(
    mut env: JNIEnv<'local>,
    _clazz: JClass<'local>,
    samples: JFloatArray<'local>,
    sample_rate: jdouble,
) -> JFloatArray<'local> {
    if samples.as_raw() as usize == 0 { return null_float_array(); }
    let count = match env.get_array_length(&samples) { Ok(c) => c, Err(_) => return null_float_array() };
    let mut input = vec![0f32; count as usize];
    if count > 0 {
        if env.get_float_array_region(&samples, 0, &mut input).is_err() { return null_float_array(); }
    }
    let spectrogram = compute_beat_spectrogram(&input, sample_rate);
    let produced = spectrogram.values.len() as i32;
    let out = match env.new_float_array(produced) { Ok(a) => a, Err(_) => return null_float_array() };
    if produced > 0 { let _ = env.set_float_array_region(&out, 0, &spectrogram.values); }
    out
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_music_bitchord_playback_smart_MelSpectrogram_nativeMelCount<'local>(
    _env: JNIEnv<'local>, _clazz: JClass<'local>,
) -> jint {
    K_BEAT_SPECTROGRAM_MELS as jint
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_music_bitchord_playback_smart_MelSpectrogram_nativeSampleRate<'local>(
    _env: JNIEnv<'local>, _clazz: JClass<'local>,
) -> jdouble {
    K_BEAT_SPECTROGRAM_SAMPLE_RATE
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_music_bitchord_playback_smart_MelSpectrogram_nativeHop<'local>(
    _env: JNIEnv<'local>, _clazz: JClass<'local>,
) -> jint {
    K_BEAT_SPECTROGRAM_HOP as jint
}

// ---------------------------------------------------------------------------
// VocalSpectrogram (vocal_jni.cpp)

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_music_bitchord_playback_smart_VocalSpectrogram_nativeCompute<'local>(
    mut env: JNIEnv<'local>,
    _clazz: JClass<'local>,
    left: JFloatArray<'local>,
    right: JFloatArray<'local>,
    sample_rate: jdouble,
) -> JFloatArray<'local> {
    if left.as_raw() as usize == 0 || right.as_raw() as usize == 0 { return null_float_array(); }
    let left_count = env.get_array_length(&left).unwrap_or(0);
    let right_count = env.get_array_length(&right).unwrap_or(0);
    let mut channels = vec![vec![0f32; left_count as usize], vec![0f32; right_count as usize]];
    if left_count > 0 { let _ = env.get_float_array_region(&left, 0, &mut channels[0]); }
    if right_count > 0 { let _ = env.get_float_array_region(&right, 0, &mut channels[1]); }

    let spectrogram = compute_vocal_spectrogram(&channels, sample_rate);
    let produced = spectrogram.values.len() as i32;
    let out = match env.new_float_array(produced) { Ok(a) => a, Err(_) => return null_float_array() };
    if produced > 0 { let _ = env.set_float_array_region(&out, 0, &spectrogram.values); }
    out
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_music_bitchord_playback_smart_VocalSpectrogram_nativeBins<'local>(
    _env: JNIEnv<'local>, _clazz: JClass<'local>,
) -> jint {
    K_VOCAL_SPECTROGRAM_BINS as jint
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_music_bitchord_playback_smart_VocalSpectrogram_nativeSampleRate<'local>(
    _env: JNIEnv<'local>, _clazz: JClass<'local>,
) -> jdouble {
    K_VOCAL_SPECTROGRAM_SAMPLE_RATE
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_music_bitchord_playback_smart_VocalSpectrogram_nativeHop<'local>(
    _env: JNIEnv<'local>, _clazz: JClass<'local>,
) -> jint {
    K_VOCAL_SPECTROGRAM_HOP as jint
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_music_bitchord_playback_smart_VocalSpectrogram_nativeFftSize<'local>(
    _env: JNIEnv<'local>, _clazz: JClass<'local>,
) -> jint {
    K_VOCAL_SPECTROGRAM_FFT as jint
}

// silence unused-import warnings for JString (kept: signature parity not needed)
#[allow(unused)]
fn _touch(_s: Option<JString>) {}


// ---------------------------------------------------------------------------
// Host parity-test ABI: same computation, C-friendly shapes, no JNIEnv.

/// Returns a malloc'd NUL-terminated JSON string; caller frees.
/// Identical output to nativeAnalyze.
#[no_mangle]
pub extern "C" fn bitchord_analysis_test_analyze(
    samples: *const f32,
    samples_len: i32,
    sample_rate: f64,
    duration: f64,
) -> *mut std::ffi::c_char {
    let samples = if samples.is_null() || samples_len <= 0 {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(samples, samples_len as usize) }
    };
    let result = analyze_audio(samples, sample_rate, duration);
    let mut json = String::with_capacity(8192 + result.energy_curve.len() * 24);
    json.push('{');
    append_field(&mut json, "duration", result.duration, true);
    field(&mut json, "bpm", result.bpm);
    field(&mut json, "beatInterval", result.beat_interval);
    field(&mut json, "firstBeat", result.first_beat);
    field(&mut json, "beatConfidence", result.beat_confidence);
    field(&mut json, "keyConfidence", result.key_confidence);
    field(&mut json, "audibleStartTime", result.audible_start_time);
    field(&mut json, "pickupTime", result.pickup_time);
    field(&mut json, "introEndTime", result.intro_end_time);
    field(&mut json, "outroStartTime", result.outro_start_time);
    field(&mut json, "contentEndTime", result.content_end_time);
    field(&mut json, "mixInTime", result.mix_in_time);
    field(&mut json, "mixOutTime", result.mix_out_time);
    field(&mut json, "vocalProbability", result.vocal_probability);
    json.push_str(",\"key\":");
    append_string(&mut json, &result.key);
    json.push_str(",\"downbeats\":");
    append_doubles(&mut json, &result.downbeats);
    json.push_str(",\"phraseBoundaries\":");
    append_doubles(&mut json, &result.phrase_boundaries);
    json.push_str(",\"vocalActivityMask\":");
    append_doubles(&mut json, &result.vocal_activity_mask);
    json.push_str(",\"energyCurve\":");
    append_energy_curve(&mut json, &result.energy_curve);
    json.push_str(",\"lowEnergyCurve\":");
    append_energy_curve(&mut json, &result.low_energy_curve);
    json.push_str(",\"mixInCandidates\":");
    append_cue_points(&mut json, &result.mix_in_candidates);
    json.push_str(",\"mixOutCandidates\":");
    append_cue_points(&mut json, &result.mix_out_candidates);
    json.push('}');

    let c = std::ffi::CString::new(json).unwrap();
    c.into_raw()
}

#[no_mangle]
pub extern "C" fn bitchord_analysis_test_free(ptr: *mut std::ffi::c_char) {
    if !ptr.is_null() {
        unsafe { drop(std::ffi::CString::from_raw(ptr)); }
    }
}

#[no_mangle]
pub extern "C" fn bitchord_analysis_test_resample(
    input: *const f32,
    input_len: i32,
    input_rate: f64,
    output_rate: f64,
    out: *mut f32,
    out_cap: i32,
) -> i32 {
    let input = if input.is_null() || input_len <= 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(input, input_len as usize) } };
    let resampled = resample(input, input_rate, output_rate);
    let n = resampled.len().min(out_cap.max(0) as usize);
    if !out.is_null() {
        unsafe { std::ptr::copy_nonoverlapping(resampled.as_ptr(), out, n); }
    }
    n as i32
}

#[no_mangle]
pub extern "C" fn bitchord_analysis_test_mel(
    samples: *const f32,
    samples_len: i32,
    sample_rate: f64,
    out: *mut f32,
    out_cap: i32,
) -> i32 {
    let samples = if samples.is_null() || samples_len <= 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(samples, samples_len as usize) } };
    let spec = compute_beat_spectrogram(samples, sample_rate);
    let n = spec.values.len().min(out_cap.max(0) as usize);
    if !out.is_null() { unsafe { std::ptr::copy_nonoverlapping(spec.values.as_ptr(), out, n); } }
    n as i32
}

#[no_mangle]
pub extern "C" fn bitchord_analysis_test_vocal(
    left: *const f32,
    left_len: i32,
    right: *const f32,
    right_len: i32,
    sample_rate: f64,
    out: *mut f32,
    out_cap: i32,
) -> i32 {
    if left.is_null() || right.is_null() { return -1; }
    let l = unsafe { std::slice::from_raw_parts(left, left_len.max(0) as usize) };
    let r = unsafe { std::slice::from_raw_parts(right, right_len.max(0) as usize) };
    let spec = compute_vocal_spectrogram(&[l.to_vec(), r.to_vec()], sample_rate);
    let n = spec.values.len().min(out_cap.max(0) as usize);
    if !out.is_null() { unsafe { std::ptr::copy_nonoverlapping(spec.values.as_ptr(), out, n); } }
    n as i32
}


/// FFT parity probe: unnormalized radix-2 on a caller-provided power-of-two frame.
#[no_mangle]
pub extern "C" fn bitchord_analysis_test_fft(re: *const f64, im: *const f64, n: i32, out_re: *mut f64, out_im: *mut f64) {
    let n = n as usize;
    let mut v: Vec<crate::C64> = Vec::with_capacity(n);
    for i in 0..n {
        v.push(crate::C64::new(unsafe { *re.add(i) }, unsafe { *im.add(i) }));
    }
    crate::fft(&mut v);
    for (i, c) in v.iter().enumerate() {
        unsafe { *out_re.add(i) = c.re; *out_im.add(i) = c.im; }
    }
}


/// Envelope levels probe: dump the raw RMS window levels.
#[no_mangle]
pub extern "C" fn bitchord_analysis_test_levels(samples: *const f32, n: i32, sample_rate: f64, duration: f64, out: *mut f64, cap: i32) -> i32 {
    let samples = unsafe { std::slice::from_raw_parts(samples, n as usize) };
    let env = crate::envelope::analyze_envelope(samples, sample_rate, duration);
    let count = env.levels.len().min(cap as usize);
    for i in 0..count { unsafe { *out.add(i) = env.levels[i]; } }
    count as i32
}

/// Percentile probe.
#[no_mangle]
pub extern "C" fn bitchord_analysis_test_percentile(values: *const f64, n: i32, ratio: f64) -> f64 {
    let v = unsafe { std::slice::from_raw_parts(values, n as usize) }.to_vec();
    crate::percentile(v, ratio)
}
