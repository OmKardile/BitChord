// C++ half of the parity test ABI. The harness links this together with the
// ORIGINAL, UNMODIFIED sources by including them here (single translation
// unit, compiled once — no ODR risk), then exports the same
// bitchord_cpp_test_* surface that the Rust half (libbitchord_analysis.so,
// libbitchord_usb.so — symbols bitchord_analysis_test_* /
// bitchord_usb_test_*) exports from its ports. Every function below is a
// straight pass-through to the production code; nothing is reimplemented.

#include <algorithm>
#include <cmath>
#include <complex>
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

// ---- original headers (usb logic is header-only, included whole) ----
#include "../../app/src/main/cpp/bitperfect/usb_stream.h"
#include "../../app/src/main/cpp/bitperfect/iso_packet_policy.h"
#include "../../native/analyzer/audio_analysis.h"
#include "../../native/analyzer/mel_spectrogram.h"
#include "../../native/analyzer/resampler.h"
#include "../../native/analyzer/vocal_spectrogram.h"

using bitchord::smart::AnalyzeAudio;
using bitchord::smart::Resample;
using bitchord::smart::ComputeBeatSpectrogram;
using bitchord::smart::ComputeVocalSpectrogram;

// ---- the analyzer cores are compiled as their own translation units (their
// anonymous namespaces collide if included together); shims.cpp only
// declares the production entry points and links them. These declarations
// mirror the public headers + the file-scope internals the harness needs.

// =========================================================================
// analyzer JSON — same field order and %.6g semantics as the production JNI
// bridge (app/src/main/cpp/jni/analysis_jni.cpp, AppendField chain).
// =========================================================================
namespace {

// Verbatim from app/src/main/cpp/jni/analysis_jni.cpp (the production
// serializer the Rust port was proven against).
void AppendString(std::string& out, const std::string& value) {
  out += '"';
  for (const char character : value) {
    if (character >= 32 && character < 127 && character != '"' && character != '\\') {
      out += character;
    }
  }
  out += '"';
}

void AppendNumber(std::string& out, double value) {
  if (!(value == value) || value > 1e308 || value < -1e308) {
    out += "null";
    return;
  }
  char buffer[32];
  snprintf(buffer, sizeof(buffer), "%.6g", value);
  out += buffer;
}

void AppendDoubles(std::string& out, const std::vector<double>& values) {
  out += '[';
  for (size_t index = 0; index < values.size(); ++index) {
    if (index > 0) out += ',';
    AppendNumber(out, values[index]);
  }
  out += ']';
}

void AppendEnergyCurve(std::string& out, const std::vector<bitchord::smart::EnergyPoint>& points) {
  out += '[';
  for (size_t index = 0; index < points.size(); ++index) {
    if (index > 0) out += ',';
    out += "{\"t\":";
    AppendNumber(out, points[index].time);
    out += ",\"e\":";
    AppendNumber(out, points[index].energy);
    out += '}';
  }
  out += ']';
}

void AppendCuePoints(std::string& out, const std::vector<bitchord::smart::MixCuePoint>& points) {
  out += '[';
  for (size_t index = 0; index < points.size(); ++index) {
    if (index > 0) out += ',';
    out += "{\"t\":";
    AppendNumber(out, points[index].time);
    out += ",\"s\":";
    AppendNumber(out, points[index].score);
    out += ",\"y\":";
    AppendString(out, points[index].type);
    out += '}';
  }
  out += ']';
}

void AppendField(std::string& out, const char* name, double value, bool first = false) {
  if (!first) out += ',';
  out += '"';
  out += name;
  out += "\":";
  AppendNumber(out, value);
}

}  // namespace

extern "C" {

// whole-track JSON — verbatim the production serializer (field order and
// %.6g semantics from app/src/main/cpp/jni/analysis_jni.cpp).
char* bitchord_cpp_test_analyze(const float* samples, int count,
                                double sample_rate, double duration) {
  const std::vector<float> input(samples, samples + count);
  const auto result = AnalyzeAudio(input, sample_rate, duration);

  std::string json;
  json.reserve(8192 + result.energy_curve.size() * 24);
  json += '{';
  AppendField(json, "duration", result.duration, true);
  AppendField(json, "bpm", result.bpm);
  AppendField(json, "beatInterval", result.beat_interval);
  AppendField(json, "firstBeat", result.first_beat);
  AppendField(json, "beatConfidence", result.beat_confidence);
  AppendField(json, "keyConfidence", result.key_confidence);
  AppendField(json, "audibleStartTime", result.audible_start_time);
  AppendField(json, "pickupTime", result.pickup_time);
  AppendField(json, "introEndTime", result.intro_end_time);
  AppendField(json, "outroStartTime", result.outro_start_time);
  AppendField(json, "contentEndTime", result.content_end_time);
  AppendField(json, "mixInTime", result.mix_in_time);
  AppendField(json, "mixOutTime", result.mix_out_time);
  AppendField(json, "vocalProbability", result.vocal_probability);
  json += ",\"key\":";
  AppendString(json, result.key);
  json += ",\"downbeats\":";
  AppendDoubles(json, result.downbeats);
  json += ",\"phraseBoundaries\":";
  AppendDoubles(json, result.phrase_boundaries);
  json += ",\"vocalActivityMask\":";
  AppendDoubles(json, result.vocal_activity_mask);
  json += ",\"energyCurve\":";
  AppendEnergyCurve(json, result.energy_curve);
  json += ",\"lowEnergyCurve\":";
  AppendEnergyCurve(json, result.low_energy_curve);
  json += ",\"mixInCandidates\":";
  AppendCuePoints(json, result.mix_in_candidates);
  json += ",\"mixOutCandidates\":";
  AppendCuePoints(json, result.mix_out_candidates);
  json += '}';
  return strdup(json.c_str());
}

void bitchord_cpp_test_free(char* p) { std::free(p); }

int bitchord_cpp_test_resample(const float* in, int count, double in_rate,
                               double out_rate, float* out, int cap) {
  const std::vector<float> input(in, in + count);
  const std::vector<float> r = Resample(input, in_rate, out_rate);
  const int n = static_cast<int>(r.size());
  if (n <= cap) std::memcpy(out, r.data(), n * sizeof(float));
  return n;
}

int bitchord_cpp_test_mel(const float* samples, int count, double sample_rate,
                          float* out, int cap) {
  const std::vector<float> input(samples, samples + count);
  const auto r = ComputeBeatSpectrogram(input, sample_rate);
  const int n = static_cast<int>(r.values.size());
  if (n <= cap) std::memcpy(out, r.values.data(), n * sizeof(float));
  return n;
}

int bitchord_cpp_test_vocal(const float* L, int nl, const float* R, int nr,
                            double sample_rate, float* out, int cap) {
  const std::vector<float> left(L, L + nl), right(R, R + nr);
  const auto r = ComputeVocalSpectrogram({left, right}, sample_rate);
  const int n = static_cast<int>(r.values.size());
  if (n <= cap) std::memcpy(out, r.values.data(), n * sizeof(float));
  return n;
}

// The production FFT from mel_spectrogram.cpp (host export).
void bitchord_cpp_test_fft(const double* re, const double* im, int n,
                            double* out_re, double* out_im) {
  extern void bitchord_fft_host(const double*, const double*, long, double*, double*);
  bitchord_fft_host(re, im, (long)n, out_re, out_im);
}

// One mel filter row, via the host export in mel_spectrogram.cpp.
void bitchord_cpp_test_melfilter(int mel, int* first, int* count,
                                 double* weights, int cap) {
  long ff = 0, cc = 0;
  extern void bitchord_melfilter_host(int, long*, long*, double*, long);
  bitchord_melfilter_host(mel, &ff, &cc, weights, cap);
  *first = (int)ff; *count = (int)cc;
}

// 250 ms RMS envelope levels via the host export in audio_analysis.cpp.
int bitchord_cpp_test_levels(const float* samples, int count,
                             double sample_rate, double duration,
                             double* out, int cap) {
  extern int bitchord_envelope_host(const float*, int, double, double, double*, int);
  return bitchord_envelope_host(samples, count, sample_rate, duration, out, cap);
}

double bitchord_cpp_test_percentile(const double* values, int count, double ratio) {
  extern double bitchord_percentile_host(double*, int, double);
  return bitchord_percentile_host(const_cast<double*>(values), count, ratio);
}

// ---- usb realtime logic (header-only, usbaudio:: / bitchord::usb::) ----
int bitchord_cpp_test_packet_clock_next(unsigned rate, unsigned interval_us, int steps) {
  usbaudio::PacketClock clock(rate, interval_us);
  size_t total = 0;
  for (int i = 0; i < steps; ++i) total += clock.next();
  return (int)total;
}

int bitchord_cpp_test_packet_clock_feedback(unsigned rate, unsigned interval_us,
                                            const uint8_t* bytes, int size,
                                            bool high_speed) {
  usbaudio::PacketClock clock(rate, interval_us);
  return clock.feedback(bytes, (size_t)size, high_speed, interval_us) ? 1 : 0;
}

void bitchord_cpp_test_finish(int total, int real_bytes, int channels,
                              int subslot, int encoding, uint8_t marker_in,
                              uint8_t* out, uint8_t* marker_out) {
  // Zeroed working buffer, mirroring the Rust half's contract so untouched
  // head bytes compare equal.
  std::vector<uint8_t> bytes((size_t)total, 0);
  usbaudio::Format format;
  format.channels = channels;
  format.subslot = subslot;
  format.encoding = (usbaudio::Encoding)encoding;
  uint8_t marker = marker_in;
  usbaudio::finishTransfer(bytes.data(), (size_t)total, (size_t)real_bytes,
                           format, marker);
  std::memcpy(out, bytes.data(), (size_t)total);
  *marker_out = marker;
}

void bitchord_cpp_test_policy(int completed, int outbound, unsigned length,
                              unsigned actual, size_t start, size_t music,
                              int* completed_out, int* short_out,
                              size_t* unsent_offset, size_t* unsent_len,
                              size_t* music_bytes) {
  const bitchord::usb::IsoPacketView p{(bool)completed, (bool)outbound, length, actual};
  *completed_out = bitchord::usb::packetCompleted(p) ? 1 : 0;
  *short_out = bitchord::usb::packetShort(p) ? 1 : 0;
  *unsent_offset = bitchord::usb::packetUnsentOffset(p, start);
  *unsent_len = bitchord::usb::packetUnsentLength(p);
  *music_bytes = bitchord::usb::packetMusicBytes(p, start, music);
}

}  // extern "C"
