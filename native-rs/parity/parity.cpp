// Parity harness: ORIGINAL C++ (linked here, files unmodified) vs Rust port
// (dlopened cdylib). Both driven through their production Java_* JNI symbols
// with a fake JNIEnv; identical inputs; outputs compared byte-for-byte.

#include "jni/jni.h"
#include <cstdio>
#include <cstdint>
#include <cstring>
#include <cstdlib>
#include <dlfcn.h>
#include <random>
#include <vector>
#include <string>

struct FakeArrayHeader { int32_t length; };
struct FakeDoubleArray : FakeArrayHeader { std::vector<double> d; };
struct FakeByteArray : FakeArrayHeader { std::vector<uint8_t> b; };
struct FakeFloatArray : FakeArrayHeader { std::vector<float> f; };

static JNIEnv* g_env = nullptr;

// Opaque jstring registry: NewStringUTF stores, jstring_fetch reads.
static std::vector<std::string>& jstring_registry() {
    static std::vector<std::string> registry;
    return registry;
}
static std::string jstring_fetch(jstring h) {
    size_t index = (size_t)h;
    if (index == 0 || index > jstring_registry().size()) return "<bad-handle>";
    return jstring_registry()[index - 1];
}

static jint GetArrayLengthImpl(JNIEnv*, jarray a) { return reinterpret_cast<FakeArrayHeader*>(a)->length; }
static void GetDoubleArrayRegionImpl(JNIEnv*, jdoubleArray a, jsize s, jsize n, jdouble* buf) {
    auto* fa = reinterpret_cast<FakeDoubleArray*>(a); memcpy(buf, fa->d.data() + s, n * sizeof(double));
}
static void GetByteArrayRegionImpl(JNIEnv*, jbyteArray a, jsize s, jsize n, jbyte* buf) {
    auto* fa = reinterpret_cast<FakeByteArray*>(a); memcpy(buf, fa->b.data() + s, n);
}
static void SetByteArrayRegionImpl(JNIEnv*, jbyteArray a, jsize s, jsize n, const jbyte* buf) {
    auto* fa = reinterpret_cast<FakeByteArray*>(a); memcpy(fa->b.data() + s, buf, n);
}
static jfloat* GetFloatArrayElementsImpl(JNIEnv*, jfloatArray a, jboolean*) {
    auto* fa = reinterpret_cast<FakeFloatArray*>(a); return fa->f.data();
}
static void ReleaseFloatArrayElementsImpl(JNIEnv*, jfloatArray, jfloat*, jint) { }
static void SetFloatArrayRegionImpl(JNIEnv*, jfloatArray a, jsize s, jsize n, const jfloat* buf) {
    auto* fa = reinterpret_cast<FakeFloatArray*>(a); memcpy(fa->f.data() + s, buf, n * sizeof(float));
}
static jbyte* GetByteArrayElementsImpl(JNIEnv*, jbyteArray a, jboolean*) {
    auto* fa = reinterpret_cast<FakeByteArray*>(a); return (jbyte*)fa->b.data();
}
static void ReleaseByteArrayElementsImpl(JNIEnv*, jbyteArray, jbyte*, jint) { }
static jboolean ExceptionCheckImpl(JNIEnv*) { return JNI_FALSE; }
static jint ThrowNewImpl(JNIEnv*, jclass, const char*) { return 0; }

static void make_env() {
    auto* table = new JNINativeInterface_();
    memset(table, 0, sizeof(*table));
    table->GetArrayLength = GetArrayLengthImpl;
    table->GetDoubleArrayRegion = GetDoubleArrayRegionImpl;
    table->GetByteArrayRegion = GetByteArrayRegionImpl;
    table->SetByteArrayRegion = SetByteArrayRegionImpl;
    table->GetFloatArrayElements = GetFloatArrayElementsImpl;
    table->ReleaseFloatArrayElements = ReleaseFloatArrayElementsImpl;
    table->SetFloatArrayRegion = SetFloatArrayRegionImpl;
    table->GetByteArrayElements = GetByteArrayElementsImpl;
    table->ReleaseByteArrayElements = ReleaseByteArrayElementsImpl;
    table->ExceptionCheck = ExceptionCheckImpl;
    table->ThrowNew = ThrowNewImpl;
    auto* env = new JNIEnv_();
    env->functions = table;
    g_env = env;
}

typedef jlong (*dsd_create_fn)(JNIEnv*, jobject, jint, jint, jlong, jdoubleArray);
typedef void (*dsd_reset_fn)(JNIEnv*, jobject, jlong, jlong, jlong);
typedef jint (*dsd_decode_fn)(JNIEnv*, jobject, jlong, jbyteArray, jint, jfloatArray);
typedef void (*dsd_destroy_fn)(JNIEnv*, jobject, jlong);
typedef jlong (*dst_create_fn)(JNIEnv*, jobject, jint);
typedef jint (*dst_decode_fn)(JNIEnv*, jobject, jlong, jbyteArray, jbyteArray);
typedef void (*dst_destroy_fn)(JNIEnv*, jobject, jlong);

// provided by the linked originals
extern "C" {
jlong Java_com_music_bitchord_playback_dsd_DsdBlockDecoder_create(JNIEnv*, jobject, jint, jint, jlong, jdoubleArray);
void Java_com_music_bitchord_playback_dsd_DsdBlockDecoder_reset(JNIEnv*, jobject, jlong, jlong, jlong);
jint Java_com_music_bitchord_playback_dsd_DsdBlockDecoder_decode(JNIEnv*, jobject, jlong, jbyteArray, jint, jfloatArray);
void Java_com_music_bitchord_playback_dsd_DsdBlockDecoder_destroy(JNIEnv*, jobject, jlong);
jlong Java_com_music_bitchord_playback_dsd_DstDecoder_create(JNIEnv*, jobject, jint);
jint Java_com_music_bitchord_playback_dsd_DstDecoder_decode(JNIEnv*, jobject, jlong, jbyteArray, jbyteArray);
void Java_com_music_bitchord_playback_dsd_DstDecoder_destroy(JNIEnv*, jobject, jlong);
}
extern "C" {
char* bitchord_cpp_test_analyze(const float*, int, double, double);
void bitchord_cpp_test_free(char*);
int bitchord_cpp_test_resample(const float*, int, double, double, float*, int);
int bitchord_cpp_test_mel(const float*, int, double, float*, int);
int bitchord_cpp_test_vocal(const float*, int, const float*, int, double, float*, int);
void bitchord_cpp_test_fft(const double*, const double*, int, double*, double*);
int bitchord_cpp_test_melfilter(int, int*, int*, double*, int);
int bitchord_cpp_test_levels(const float*, int, double, double, double*, int);
double bitchord_cpp_test_percentile(const double*, int, double);
int bitchord_cpp_test_packet_clock_next(unsigned, unsigned, int);
int bitchord_cpp_test_packet_clock_feedback(unsigned, unsigned, const uint8_t*, int, bool);
void bitchord_cpp_test_finish(int, int, int, int, int, uint8_t, uint8_t*, uint8_t*);
void bitchord_cpp_test_policy(int, int, unsigned, unsigned, size_t, size_t, int*, int*, size_t*, size_t*, size_t*);
}

int main(int argc, char** argv) {
    if (argc < 2) { fprintf(stderr, "usage: parity <rust-lib-dir>\n"); return 2; }
    std::string dir = argv[1];
    make_env();

    void* dsd_so = dlopen((dir + "/libbitchord_dsd.so").c_str(), RTLD_NOW);
    void* dst_so = dlopen((dir + "/libbitchord_dst.so").c_str(), RTLD_NOW);
    if (!dsd_so || !dst_so) { fprintf(stderr, "dlopen: %s\n", dlerror()); return 2; }

    auto r_dsd_create = (dsd_create_fn)dlsym(dsd_so, "Java_com_music_bitchord_playback_dsd_DsdBlockDecoder_create");
    auto r_dsd_decode = (dsd_decode_fn)dlsym(dsd_so, "Java_com_music_bitchord_playback_dsd_DsdBlockDecoder_decode");
    auto r_dsd_destroy = (dsd_destroy_fn)dlsym(dsd_so, "Java_com_music_bitchord_playback_dsd_DsdBlockDecoder_destroy");
    auto r_dst_create = (dst_create_fn)dlsym(dst_so, "Java_com_music_bitchord_playback_dsd_DstDecoder_create");
    auto r_dst_decode = (dst_decode_fn)dlsym(dst_so, "Java_com_music_bitchord_playback_dsd_DstDecoder_decode");
    auto r_dst_destroy = (dst_destroy_fn)dlsym(dst_so, "Java_com_music_bitchord_playback_dsd_DstDecoder_destroy");
    if (!r_dsd_create || !r_dsd_decode || !r_dsd_destroy || !r_dst_create || !r_dst_decode || !r_dst_destroy) {
        fprintf(stderr, "missing rust symbols\n"); return 2;
    }

    printf("[harness] fake JNIEnv + dlopen OK\n");
    std::mt19937_64 rng(0xDECAFBAD);

    // =====================================================================
    // DSD parity: random FIR taps + random DSD bytes, both decimators, then
    // compare the float outputs bit-for-bit (memcmp: also catches NaN/-0).
    // =====================================================================
    int failures = 0;
    for (int trial = 0; trial < 200; trial++) {
        int channels = (trial % 2) ? 2 : 1;
        int decimation = 16u << (trial % 5);
        int64_t samples = 8 * (40 + (int)(rng() % 400));   // whole bytes
        int taps = 32 * decimation;

        FakeDoubleArray coeffs{{taps}, {}};
        coeffs.d.resize(taps);
        for (int i = 0; i < taps; i++) coeffs.d[i] = (double)(rng() % 2001) / 1000.0 - 1.0;

        FakeByteArray input{{0}, {}};
        int input_bytes = (int)(samples / 8);
        input.b.resize(input_bytes);
        input.length = input_bytes;
        for (auto& byte : input.b) byte = (uint8_t)(rng() & 0xFF);

        FakeFloatArray outC{{0}, {}}, outR{{0}, {}};
        outC.f.resize(16384); outC.length = 16384;
        outR.f.resize(16384); outR.length = 16384;

        jlong hC = Java_com_music_bitchord_playback_dsd_DsdBlockDecoder_create(g_env, nullptr, channels, decimation, samples, (jdoubleArray)&coeffs);
        jlong hR = r_dsd_create(g_env, nullptr, channels, decimation, samples, (jdoubleArray)&coeffs);
        if (!hC || !hR) { printf("[dsd] create failed trial %d (ch=%d dec=%d samples=%ld taps=%d hC=%ld hR=%ld)\n", trial, channels, decimation, (long)samples, taps, (long)hC, (long)hR); failures++; continue; }

        jint madeC = Java_com_music_bitchord_playback_dsd_DsdBlockDecoder_decode(g_env, nullptr, hC, (jbyteArray)&input, input.length, (jfloatArray)&outC);
        jint madeR = r_dsd_decode(g_env, nullptr, hR, (jbyteArray)&input, input.length, (jfloatArray)&outR);

        bool same = madeC == madeR
            && (madeC <= 0 || memcmp(outC.f.data(), outR.f.data(), (size_t)madeC * channels * sizeof(float)) == 0);
        if (!same) {
            printf("[dsd] MISMATCH trial %d (ch=%d dec=%d): C produced %d, Rust %d\n", trial, channels, decimation, madeC, madeR);
            failures++;
        }
        Java_com_music_bitchord_playback_dsd_DsdBlockDecoder_destroy(g_env, nullptr, hC);
        r_dsd_destroy(g_env, nullptr, hR);
    }
    printf(failures ? "[dsd] FAIL (%d)\n" : "[dsd] parity OK: 200 trials\n", failures);

    // =====================================================================
    // DST parity: random frames. DST's compressed path needs valid arithmetic
    // coding, which random bytes rarely satisfy — both sides must agree on the
    // SAME error code for the same input, and produce identical bytes on the
    // uncompressed path (nibble-stream frames).
    // =====================================================================
    // Uncompressed path first: bit0=0, then a 0 bit (skip), then 6 zero bits,
    // then nb_samples*channels bytes.
    for (int ch = 1; ch <= 2; ch++) {
        int nb_samples = 588 * (2822400 / 44100) / 8; // 3726? compute: 588*64=37632/8
        int frame_bytes = 1 + nb_samples * ch;
        FakeByteArray frameIn{{0}, {}};
        frameIn.b.resize(frame_bytes);
        frameIn.length = frame_bytes;
        frameIn.b[0] = 0x00; // bit0=0 -> uncompressed; bit1=0 (skip); 6 bits zero
        for (int i = 1; i < frame_bytes; i++) frameIn.b[i] = (uint8_t)(rng() & 0xFF);

        FakeByteArray outC{{0}, {}}, outR{{0}, {}};
        outC.b.resize(9408); outC.length = 9408;
        outR.b.resize(9408); outR.length = 9408;

        jlong hC = Java_com_music_bitchord_playback_dsd_DstDecoder_create(g_env, nullptr, ch);
        jlong hR = r_dst_create(g_env, nullptr, ch);
        jint madeC = Java_com_music_bitchord_playback_dsd_DstDecoder_decode(g_env, nullptr, hC, (jbyteArray)&frameIn, (jbyteArray)&outC);
        jint madeR = r_dst_decode(g_env, nullptr, hR, (jbyteArray)&frameIn, (jbyteArray)&outR);
        if (madeC != madeR || memcmp(outC.b.data(), outR.b.data(), madeC > 0 ? madeC : 0) != 0) {
            printf("[dst] uncompressed MISMATCH ch=%d: C=%d Rust=%d\n", ch, madeC, madeR);
            failures++;
        }
        Java_com_music_bitchord_playback_dsd_DstDecoder_destroy(g_env, nullptr, hC);
        r_dst_destroy(g_env, nullptr, hR);
    }

    // Compressed-path error agreement: 500 random frames; both sides must
    // return the same code (or same output) for the same bytes.
    int dst_agree = 0, dst_total = 0;
    for (int trial = 0; trial < 500; trial++) {
        int ch = (trial % 2) + 1;
        int size = 2 + (int)(rng() % 512);
        FakeByteArray frameIn{{0}, {}};
        frameIn.b.resize(size);
        for (auto& byte : frameIn.b) byte = (uint8_t)(rng() & 0xFF);

        FakeByteArray outC{{0}, {}}, outR{{0}, {}};
        outC.b.resize(9408); outC.length = 9408;
        outR.b.resize(9408); outR.length = 9408;

        jlong hC = Java_com_music_bitchord_playback_dsd_DstDecoder_create(g_env, nullptr, ch);
        jlong hR = r_dst_create(g_env, nullptr, ch);
        jint madeC = Java_com_music_bitchord_playback_dsd_DstDecoder_decode(g_env, nullptr, hC, (jbyteArray)&frameIn, (jbyteArray)&outC);
        jint madeR = r_dst_decode(g_env, nullptr, hR, (jbyteArray)&frameIn, (jbyteArray)&outR);
        bool same = madeC == madeR && (madeC <= 0 || memcmp(outC.b.data(), outR.b.data(), madeC) == 0);
        dst_total++;
        if (same) dst_agree++; else {
            printf("[dst] disagreement trial %d ch=%d size=%d: C=%d Rust=%d\n", trial, ch, size, madeC, madeR);
        }
        Java_com_music_bitchord_playback_dsd_DstDecoder_destroy(g_env, nullptr, hC);
        r_dst_destroy(g_env, nullptr, hR);
    }
    printf("[dst] agreement: %d/%d (uncompressed + compressed error codes)\n", dst_agree, dst_total);
    printf(dst_agree == dst_total ? "[dst] parity OK\n" : "[dst] FAIL\n");

    // =====================================================================
    // ANALYZER parity via symmetric test ABIs (no JNIEnv): the C++ cores and
    // the Rust cores, identical inputs, byte/JSON-identical outputs.
    // =====================================================================
    {
        void* ana = dlopen((dir + "/libbitchord_analysis.so").c_str(), RTLD_NOW);
        if (!ana) { fprintf(stderr, "dlopen analysis: %s\n", dlerror()); return 2; }
        auto r_analyze = (char* (*)(const float*, int, double, double))dlsym(ana, "bitchord_analysis_test_analyze");
        auto r_free = (void (*)(char*))dlsym(ana, "bitchord_analysis_test_free");
        auto r_resample = (int (*)(const float*, int, double, double, float*, int))dlsym(ana, "bitchord_analysis_test_resample");
        auto r_mel = (int (*)(const float*, int, double, float*, int))dlsym(ana, "bitchord_analysis_test_mel");
        auto r_vocal = (int (*)(const float*, int, const float*, int, double, float*, int))dlsym(ana, "bitchord_analysis_test_vocal");
        if (!r_analyze || !r_free || !r_resample || !r_mel || !r_vocal) { fprintf(stderr, "missing rust analysis test syms\n"); return 2; }

        // Envelope levels + percentile probe on trial-0 input, before the JSON loop.
        {
            double bpm = 90.0, sample_rate = 11025.0, seconds = 20.0;
            size_t n = (size_t)(sample_rate * seconds);
            std::vector<float> samples(n);
            double beat = 60.0 / bpm;
            for (size_t i = 0; i < n; i++) {
                double t = (double)i / sample_rate;
                double v = 0;
                for (double b = 0.8; b < seconds; b += beat) {
                    double d = t - b;
                    if (d >= 0 && d < 0.25) v += 0.6 * std::exp(-d * 30) * std::sin(2 * M_PI * 110 * t);
                }
                if (t < 1.0 || t > seconds - 0.8) v *= 0.0;
                samples[i] = (float)v;
            }
            std::vector<double> lc(4096, 0), lr(4096, 0);
            int nc = bitchord_cpp_test_levels(samples.data(), (int)samples.size(), sample_rate, seconds, lc.data(), (int)lc.size());
            auto r_levels = (int (*)(const float*, int, double, double, double*, int))dlsym(ana, "bitchord_analysis_test_levels");
            int nr = r_levels(samples.data(), (int)samples.size(), sample_rate, seconds, lr.data(), (int)lr.size());
            if (nc == nr && memcmp(lc.data(), lr.data(), nc * sizeof(double)) == 0) {
                printf("[levels] parity OK (%d windows bit-identical)\n", nc);
                double pc = bitchord_cpp_test_percentile(lc.data(), nc, 0.85);
                auto r_p = (double (*)(const double*, int, double))dlsym(ana, "bitchord_analysis_test_percentile");
                double pr = r_p(lr.data(), nr, 0.85);
                printf("[percentile] C %.17g R %.17g same=%d\n", pc, pr, pc == pr);
            } else {
                printf("[levels] MISMATCH C n=%d R n=%d\n", nc, nr);
                for (int k = 0; k < std::min(nc, nr); k++) if (lc[k] != lr[k]) { printf("  first diff %d: C %.17g R %.17g\n", k, lc[k], lr[k]); break; }
            }
        }
        int ana_fail = 0, ana_total = 0;
        for (int trial = 0; trial < 12; trial++) {
            double bpm = 90.0 + (trial * 13.0);
            double sample_rate = 11025.0;
            double seconds = 20.0 + (trial % 5) * 6.0;
            size_t n = (size_t)(sample_rate * seconds);
            std::vector<float> samples(n);
            double beat = 60.0 / bpm;
            for (size_t i = 0; i < n; i++) {
                double t = (double)i / sample_rate;
                double v = 0;
                for (double b = 0.8; b < seconds; b += beat) {
                    double d = t - b;
                    if (d >= 0 && d < 0.25) v += 0.6 * std::exp(-d * 30) * std::sin(2 * M_PI * (110 + (trial % 3) * 40) * t);
                }
                if (t > seconds * 0.4 && t < seconds * 0.7 && (trial & 1)) v += 0.2 * std::sin(2 * M_PI * 440 * t) * (0.5 + 0.5 * std::sin(2 * M_PI * 0.5 * t));
                if (t < 1.0 || t > seconds - 0.8) v *= 0.0;
                samples[i] = (float)v;
            }

            char* jc = bitchord_cpp_test_analyze(samples.data(), (int)samples.size(), sample_rate, seconds);
            char* jr = r_analyze(samples.data(), (int)samples.size(), sample_rate, seconds);
            std::string json_c(jc), json_r(jr);
            ana_total++;
            if (json_c != json_r) {
                size_t k = 0; while (k < json_c.size() && k < json_r.size() && json_c[k] == json_r[k]) k++;
                size_t show = k > 40 ? k - 40 : 0;
                printf("[analyze] MISMATCH trial %d at %zu\n  C: %s\n  R: %s\n", trial, k, json_c.substr(show, 90).c_str(), json_r.substr(show, 90).c_str());
                ana_fail++;
            }
            bitchord_cpp_test_free(jc);
            r_free(jr);
        }
        printf(ana_fail ? "[analyze] FAIL (%d/%d)\n" : "[analyze] JSON parity OK: %d/%d\n", ana_total - ana_fail, ana_total);

        int rs_fail = 0;
        const double pairs[5][2] = {{44100, 11025}, {48000, 22050}, {44100, 22050}, {22050, 22050}, {44100, 16000.5}};
        for (int t = 0; t < 5; t++) {
            std::vector<float> input(5000);
            for (size_t i = 0; i < input.size(); i++) input[i] = (float)(0.7 * std::sin(2 * M_PI * 440 * (double)i / pairs[t][0]) + 0.1 * (double)(i % 97) / 97.0);
            std::vector<float> oc(20000, 0.f), orr(20000, 0.f);
            int nc = bitchord_cpp_test_resample(input.data(), (int)input.size(), pairs[t][0], pairs[t][1], oc.data(), (int)oc.size());
            int nr = r_resample(input.data(), (int)input.size(), pairs[t][0], pairs[t][1], orr.data(), (int)orr.size());
            bool same = nc == nr && (nc <= 0 || memcmp(oc.data(), orr.data(), nc * sizeof(float)) == 0);
            if (!same) {
                printf("[resample] MISMATCH %g->%g: C n=%d Rust n=%d\n", pairs[t][0], pairs[t][1], nc, nr);
                for (int k = 0; k < std::min(nc, nr); k++) if (oc[k] != orr[k]) { printf("  first diff %d: %.9g vs %.9g\n", k, (double)oc[k], (double)orr[k]); break; }
                rs_fail++;
            }
        }
        printf(rs_fail ? "[resample] FAIL (%d)\n" : "[resample] parity OK: 5 pairs\n", rs_fail);

        int sp_fail = 0;
        {
            // FFT probe first: same 1024-frame input to both.
            std::vector<double> re(1024), im(1024);
            for (int i = 0; i < 1024; i++) { re[i] = 0.9 * std::sin(2 * M_PI * 3.0 * i / 1024.0); im[i] = 0; }
            std::vector<double> cr(1024, 0), ci(1024, 0), rr(1024, 0), ri(1024, 0);
            bitchord_cpp_test_fft(re.data(), im.data(), 1024, cr.data(), ci.data());
            auto r_fft = (void (*)(const double*, const double*, int, double*, double*))dlsym(ana, "bitchord_analysis_test_fft");
            if (!r_fft) { fprintf(stderr, "no rust fft abi\n"); return 2; }
            r_fft(re.data(), im.data(), 1024, rr.data(), ri.data());
            if (memcmp(cr.data(), rr.data(), 1024 * sizeof(double)) != 0 || memcmp(ci.data(), ri.data(), 1024 * sizeof(double)) != 0) {
                printf("[fft] MISMATCH\n");
                for (int k = 0; k < 1024; k++) if (cr[k] != rr[k] || ci[k] != ri[k]) { printf("  first diff bin %d: C %.17g+i%.17g R %.17g+i%.17g\n", k, cr[k], ci[k], rr[k], ri[k]); break; }
                sp_fail++;
            } else {
                printf("[fft] parity OK (1024 bins bit-identical)\n");
            }
            // mel filterbank parity: all 128 rows.
            {
                int ff = 0, fc = 0, rf = 0, rc = 0;
                std::vector<double> fw(4096), rw(4096);
                bool fb_same = true;
                for (int m = 0; m < 128; m++) {
                    bitchord_cpp_test_melfilter(m, &ff, &fc, fw.data(), (int)fw.size());
                    auto r_mf = (int (*)(int, int*, int*, double*, int))dlsym(ana, "bitchord_analysis_test_melfilter");
                    r_mf(m, &rf, &rc, rw.data(), (int)rw.size());
                    if (ff != rf || fc != rc || (fc > 0 && memcmp(fw.data(), rw.data(), fc * sizeof(double)) != 0)) {
                        printf("[melfilter] MISMATCH mel %d: C first=%d n=%d | R first=%d n=%d\n", m, ff, fc, rf, rc);
                        for (int k = 0; k < std::min(fc, rc); k++) if (fw[k] != rw[k]) { printf("  w[%d]: C %.17g R %.17g (memcmp-neq but ==? %d %d)\n", k, fw[k], rw[k], fw[k] == rw[k], memcmp(&fw[k], &rw[k], 8)); break; }
                        if (fw[0] == rw[0] && fc == rc) { printf("  bitwise dump:\n"); for (int k = 0; k < fc; k++) printf("   w[%d] C=%.17g (%a) R=%.17g (%a) eq=%d\n", k, fw[k], fw[k], rw[k], rw[k], fw[k] == rw[k]); }
                        fb_same = false;
                        break;
                    }
                }
                if (fb_same) printf("[melfilter] parity OK (128 rows bit-identical)\n");
                else sp_fail++;
            }
        }
        {
            std::vector<float> input(22050);
            for (size_t i = 0; i < input.size(); i++) input[i] = (float)(0.5 * std::sin(2 * M_PI * 440 * (double)i / 22050.0));
            std::vector<float> mc(4 << 20, 0.f), mr(4 << 20, 0.f);
            int nc = bitchord_cpp_test_mel(input.data(), (int)input.size(), 22050.0, mc.data(), (int)mc.size());
            int nr = r_mel(input.data(), (int)input.size(), 22050.0, mr.data(), (int)mr.size());
            if (nc != nr || memcmp(mc.data(), mr.data(), nc * sizeof(float)) != 0) {
                printf("[mel] MISMATCH C n=%d R n=%d\n", nc, nr);
                for (int k = 0; k < std::min(nc, nr); k++) if (mc[k] != mr[k]) { printf("  first diff %d: %.9g vs %.9g\n", k, (double)mc[k], (double)mr[k]); break; }
                sp_fail++;
            }
        }
        {
            std::vector<float> L(44100), R(44100);
            for (size_t i = 0; i < L.size(); i++) { L[i] = (float)(0.4 * std::sin(2 * M_PI * 440 * (double)i / 44100.0)); R[i] = (float)(0.4 * std::sin(2 * M_PI * 445 * (double)i / 44100.0)); }
            std::vector<float> vc(8 << 20, 0.f), vr(8 << 20, 0.f);
            int nc = bitchord_cpp_test_vocal(L.data(), (int)L.size(), R.data(), (int)R.size(), 44100.0, vc.data(), (int)vc.size());
            int nr = r_vocal(L.data(), (int)L.size(), R.data(), (int)R.size(), 44100.0, vr.data(), (int)vr.size());
            if (nc != nr || memcmp(vc.data(), vr.data(), nc * sizeof(float)) != 0) { printf("[vocal] MISMATCH C n=%d R n=%d\n", nc, nr); sp_fail++; }
        }
        printf(sp_fail ? "[spectro] FAIL\n" : "[spectro] parity OK (mel + vocal)\n");

        // USB pure-logic parity (see note in block).
        int usb_fail = 0;
        {
            void* usb = dlopen((dir + "/libbitchord_usblogic.so").c_str(), RTLD_NOW);
            if (!usb) { fprintf(stderr, "dlopen usb: %s\n", dlerror()); return 2; }
            auto r_clock = (int (*)(unsigned, unsigned, int))dlsym(usb, "bitchord_usb_test_packet_clock_next");
            auto r_feedback = (int (*)(unsigned, unsigned, const uint8_t*, int, bool))dlsym(usb, "bitchord_usb_test_packet_clock_feedback");
            auto r_finish = (void (*)(int, int, int, int, int, uint8_t, uint8_t*, uint8_t*))dlsym(usb, "bitchord_usb_test_finish");
            auto r_policy = (void (*)(int, int, unsigned, unsigned, size_t, size_t, int*, int*, size_t*, size_t*, size_t*))dlsym(usb, "bitchord_usb_test_policy");

            const unsigned rates[] = {44100, 48000, 88200, 96000, 176400, 192000, 384000, 8000, 768000};
            const unsigned intervals[] = {125, 250, 500, 1000, 2000, 4000, 8000};
            for (unsigned rate : rates) for (unsigned iv : intervals) {
                for (int steps : {1, 7, 1000, 100000}) {
                    int c = bitchord_cpp_test_packet_clock_next(rate, iv, steps);
                    int r = r_clock(rate, iv, steps);
                    if (c != r) { printf("[clock] MISMATCH %u/%u x%d: C=%d R=%d\n", rate, iv, steps, c, r); usb_fail++; }
                }
            }
            for (int size : {0, 1, 2, 3, 4, 5}) {
                uint8_t bytes[5] = {0x40, 0x0A, 0x14, 0x00, 0x02};
                for (bool hs : {false, true}) {
                    for (unsigned iv : {125u, 1000u}) {
                        int c = bitchord_cpp_test_packet_clock_feedback(48000, iv, bytes, size, hs);
                        int r = r_feedback(48000, iv, bytes, size, hs);
                        if (c != r) { printf("[feedback] MISMATCH size=%d hs=%d iv=%u: C=%d R=%d\n", size, hs, iv, c, r); usb_fail++; }
                    }
                }
            }
            {
                uint8_t oc[256], orr[256]; uint8_t mc = 0x05, mr = 0x05;
                for (int enc : {0, 1, 2, 3}) for (int sub : {2, 3, 4}) {
                    memset(oc, 0xAB, sizeof(oc)); memset(orr, 0xAB, sizeof(orr));
                    mc = 0x05; mr = 0x05;
                    bitchord_cpp_test_finish(240, 96, 2, sub, enc, 0x05, oc, &mc);
                    r_finish(240, 96, 2, sub, enc, 0x05, orr, &mr);
                    if (memcmp(oc, orr, 240) != 0 || mc != mr) { printf("[finish] MISMATCH enc=%d sub=%d marker C=%02x R=%02x\n", enc, sub, mc, mr); usb_fail++; }
                }
            }
            for (int completed : {0, 1}) for (int outbound : {0, 1}) for (unsigned length : {0u, 24u, 96u}) for (unsigned actual : {0u, 24u, 96u}) {
                for (size_t start : {0u, 24u}) for (size_t music : {0u, 48u, 1u << 20}) {
                    int cc = 0, cr = 0; int sc = 0, sr = 0;
                    size_t uoc = 0, uor = 0; size_t ulc = 0, ulr = 0; size_t mc2 = 0, mr2 = 0;
                    bitchord_cpp_test_policy(completed, outbound, length, actual, start, music, &cc, &sc, &uoc, &ulc, &mc2);
                    r_policy(completed, outbound, length, actual, start, music, &cr, &sr, &uor, &ulr, &mr2);
                    if (cc != cr || sc != sr || uoc != uor || ulc != ulr || mc2 != mr2) {
                        printf("[policy] MISMATCH c=%d o=%d len=%u act=%u start=%zu music=%zu\n", completed, outbound, length, actual, start, music);
                        usb_fail++;
                    }
                }
            }
            printf(usb_fail ? "[usb-logic] FAIL (%d)\n" : "[usb-logic] parity OK (clock+feedback+finish+policy)\n", usb_fail);
        }
        return (failures == 0 && dst_agree == dst_total && ana_fail == 0 && rs_fail == 0 && sp_fail == 0 && usb_fail == 0) ? 0 : 1;
    }
}
