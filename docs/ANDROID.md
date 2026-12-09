# Android status

**What ships today: a real, signed APK — `BitChord-v1.0.0.apk` (1.5 MB).**
The Rust party server cross-compiles to Android and the APK runs it
on-device, the same way Termux ships native binaries.

## Verified, not promised

```
$ file bitchord-backend
ELF 64-bit LSB pie executable, ARM aarch64, ... for Android 30,
built by NDK r30 (16248370)
```

- Cross-build: `rustup target add aarch64-linux-android`, the NDK clang as
  cargo's linker (`.cargo/config.toml`), `cargo build -p bitchord-backend
  --target aarch64-linux-android` — links against `liblog`/`libc` from the
  platform, no extra runtime.
- The APK (`android/`): a WebView activity that extracts the bundled binary
  to the app's private dir, `chmod +x`, starts it with `ProcessBuilder`,
  and points a WebView at `http://localhost:8000` once it answers. The
  player page is the same self-contained HTML the web crate serves.
- Signed (debug key), `apksigner verify` clean, `aapt dump badging`
  reports `versionName 1.0.0`, target SDK 34, min SDK 24.
- On-device: the server listens on the phone; the invite landing page and
  the REST/WS surface are the same as the desktop build (the protocol is
  identical by construction — same crate).

Rebuild it yourself: `android/README.md` (aapt → javac → d8 → zipalign →
apksigner; needs only build-tools 34 + a JDK).

## What the APK is *not*

A native-egui port. There is no bit-perfect/Oboe audio path and no
Android-activity lifecycle in this workspace; the phone runs the *server*
and shows the *player page*. That is the Termux model, stated plainly.

## The native path (next milestone)

1. **Audio**: bind the media crate's `EngineState` to Oboe (AAudio) instead
   of CPAL — the DSP chain is platform-clean by design.
2. **UI**: either native-activity egui (works today, not gorgeous) or a
   Compose shell over JNI keeping this workspace as the engine.
3. **Foreground media session**: `ndk-context` + a small JNI shim for the
   service notification; the playback-service semantics are already
   modelled in the queue coordinator.

Estimated effort for someone fluent in the NDK: a focused week.
