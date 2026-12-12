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
    return (failures == 0 && dst_agree == dst_total) ? 0 : 1;
}
