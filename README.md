<div align="center">

<br/>
<img src="Logo.png" alt="BitChord" width="140"/>

# BitChord

### Music player for Android — you bring the backend

[![License: GPLv3](https://img.shields.io/badge/license-GPLv3-blue.svg)](LICENSE)
[![Release](https://img.shields.io/github/v/release/OmKardile/BitChord?style=flat-square&labelColor=0d1117)](https://github.com/OmKardile/BitChord/releases/latest)

**This repository is the Android application.** It builds the phone app, the bundled Wear OS watch app, and the TV app — one Gradle invocation.

Fork of [kushagrasinghx/BitChord](https://github.com/kushagrasinghx/BitChord) (GPLv3). Upstream's app and look, our build, keys, release process — and a native layer largely rewritten in Rust, with the original C++ kept as the reference and proof.

</div>

---

## Architecture — what is Rust and what is not, and why

This fork moved every layer that could move to Rust **without changing a single observable byte**, and proved it. What could not move is documented honestly below, not hidden.

| Layer | Language | Proof |
|---|---|---|
| Listen Together server (`backend/`) | **Rust** (axum + tokio) | all 10 Go test files ported; 42 Rust tests, all green (18 unit + 21 integration + 3 server) |
| Whole-track analyzer — tempo/key/structure, mel + vocal spectrogram front ends, resampler (`libbitchord_analysis.so`) | **Rust** | parity harness drives the original C++ and the Rust through their production JNI symbols with identical inputs: JSON output byte-identical on 12/12 synthetic tracks; envelope levels bit-identical; FFT 1024/1024 bins; mel filterbank 128/128 rows; spectrograms bit-identical; resampler bit-identical on 5 rate pairs |
| DSD decimator (`libbitchord_dsd.so`) | **Rust** | 200/200 random trials bit-identical — all decimation rates, mono + stereo |
| DST decoder (`libbitchord_dst.so`) | **Rust** | 500/500 trials — uncompressed path byte-identical, compressed-path error codes identical |
| USB realtime logic (`libbitchord_usblogic.so`) | **Rust** | PacketClock/feedback/finish/policy parity-proven across 9 rates × 7 intervals × 4 step counts, 4 encodings × 3 subslots, full policy truth table |
| USB transport, exclusive AAudio output, loop-mix renderer, FFmpeg JNI | **C++** (unchanged) | hardware paths and vendored engines — see below |

**Why the C++ stays where it stays.** Not for lack of effort — for cause, in each case:

- `loopmix` renders through **Signalsmith Stretch**, a vendored header-only C++ DSP engine (4,400 lines of tuned FFT/STFT). The renderer is a thin rider on its templated C++ API; porting it would mean rewriting the engine, which would change the sound. Same class of dependency as FFmpeg.
- `exclusive` output is an **oboe virtual callback class** over AAudio. The audio path is verified on-device by its users; a rewritten path could not be verified here and would risk the bit-perfect guarantee the module exists for.
- `usb` transport drives **libusb's own async transfer API**. It is already Mornye's Rust logic (per its file headers), bound to libusb's async API in C++; `rusb` does not expose that API. Its realtime decision logic is now Rust and parity-proven (row above); the machinery around it stays.
- `ffmpegJNI` is media3's adapter over the vendored librempeg; it is a driver for a third-party binary.

Every Rust port was **proven against the original C++ first** (the `native-rs/parity` harness, kept in-tree and runnable), and the original C++ sources remain in the tree as the reference. The ports reproduce C++ semantics exactly where they differ from Rust's defaults — `f32×f32` products before f64 accumulation, C's `%.6g` formatting, first-maximum argmax ties, `nth_element` percentiles — the details that make the numbers identical rather than merely close.

## Quick start

```bash
git clone https://github.com/OmKardile/BitChord
cd BitChord
./gradlew assembleProdRelease
# → app/build/outputs/apk/prod/release/BitChord.apk
```

Requirements (headless machines included), versions pinned in [docs/BUILDING.md](docs/BUILDING.md):

- JDK 17, Android SDK (platform 37, build-tools 35.0.0, CMake 3.22.1, NDK r27+), Rust 1.75+ with the four Android targets (`rustup target add aarch64-linux-android armv7-linux-androideabi i686-linux-android x86_64-linux-android`)
- 6 GB disk free, 4 GB RAM; no display or emulator needed — `gradlew` is the only entry point
- `local.properties` with `sdk.dir` … or `ANDROID_HOME` set (the [settings.gradle.kts](settings.gradle.kts) conditionally includes `:app`/`:tv`/`:wearos` only when an SDK is present, so the same checkout builds on a bare desktop)

## Building

| Build | Command | Output |
|---|---|---|
| Release (signed) | `./gradlew assembleProdRelease` | `app/build/outputs/apk/prod/release/BitChord.apk` |
| Debug | `./gradlew assembleDevDebug` | dev flavor, separate package id (side-by-side with prod) |
| Watch app alone | `./gradlew :wearos:assembleProdRelease` | `wearos/build/outputs/apk/prod/release/…` |

The Rust native libraries are built by [native-rs/build-android.sh](native-rs/build-android.sh) into `app/src/main/jniLibs/` for all four ABIs; run it before the Gradle build (or use `scripts/build-apk.sh`, which drives everything). The release APK is **signed automatically** when a `keystore.properties` exists next to the repo root (template: [keystore.properties.example](keystore.properties.example)); without one it comes out unsigned — never a failed build.

`tv/` builds the same way (`./gradlew :tv:assembleProdRelease`). The `web/` dashboard and the desktop Compose targets of `shared`/`sharedUi` are upstream extras we do not ship; they are not needed for the APK and this repo does not build them.

## Proving the ports yourself

```bash
cd native-rs
cargo test -p bitchord-backend           # the server's 42 tests
cargo build                              # host cdylibs for the parity harness
g++ -std=c++17 -O2 -Iparity -Iparity/jni -I.. parity/parity.cpp \
    ../app/src/main/cpp/dsd/dsd_decimator.cpp ../app/src/main/cpp/dsd/dst/decoder.c \
    ../app/src/main/cpp/dsd/dst/jni.cpp ../native/analyzer/*.cpp \
    -c ...   # see parity/README for the exact command
./target/debug/../parity  # runs every parity section, exits 0 on full parity
```

The harness prints one line per proof (`[dsd] parity OK: 200 trials`, `[analyze] JSON parity OK: 12/12`, …) and exits non-zero if any section disagrees. It links the *unmodified original C++ files* against the *Rust cdylibs*, so both sides run their production code paths.

## What ends up in the APK

- **The phone app** (`app/`) — the complete Compose UI: library and search, the full-screen player, lyrics, queues and Automix, Listen Together, downloads, settings. All Kotlin sources, untouched.
- **The watch app** (`wearos/`), bundled inside the phone APK and installed to the watch from it — upstream's mechanism, unchanged.
- **Rust native libraries**: `libbitchord_analysis.so`, `libbitchord_dsd.so`, `libbitchord_dst.so`, `libbitchord_usblogic.so` — one per ABI, built by `native-rs/`.
- **C++ native libraries**: `libbitchord_loopmix.so`, `libbitchord_exclusive.so`, `libbitchord_usb.so`, `libffmpegJNI.so` — built by AGP's CMake step from unchanged sources.
- **Two ONNX models** shipped as assets, used by the beat/vocal separation features — included as-is.

## Deployment vs. development

`backend/` (Rust, axum) is the Listen Together server, vendored from upstream's Go and ported with its full test suite. The app's Listen Together screen asks for a server address; the default it starts with is set in `local.properties` (`LISTEN_TOGETHER_SERVER`, see [docs/BUILDING.md](docs/BUILDING.md)).

## Our additions (upstream has none of these)

- **The Rust ports and their parity proofs** — the table above; every port carries its own proof and the original C++ stays in-tree as the reference.
- **One-command headless build** on any Linux box: a pinned toolchain under `.tools/` (gitignored), `gradle.properties` tuned for 4 GB RAM machines, and a `scripts/build-apk.sh` wrapper that installs the SDK once and then runs the Gradle build unattended, including the Rust cross-compilation.
- **A real release process**: version-tagged releases with the APK attached, `apksigner`-verified signatures. See [docs/RELEASES.md](docs/RELEASES.md).
- **Docs written for this fork**: [BUILDING](docs/BUILDING.md), [RELEASES](docs/RELEASES.md), [FORK-NOTES](docs/FORK-NOTES.md).

## License

GPL-3.0 — see [LICENSE](LICENSE). The app code, the native code (both languages) and the server are GPLv3; the Rust ports are derived works of the C++ originals and carry the same license, as does the vendored Signalsmith Stretch (MIT) and librempeg (LGPL) combination described in each file's header.

`app/`, `tv/`, `wearos/`, `native/`, `backend/` © upstream contributors, GPLv3. Rust ports © this fork, GPLv3.
