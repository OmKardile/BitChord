# Android status

**Honest answer: no APK ships from this repo today, and this document
explains exactly why and what exists instead.**

## What a full Android port needs

1. **The JNI boundary.** egui has no Android backend here, and the media
   crate targets CPAL — on Android you'd rebind the output to **Oboe**
   (AAudio/OpenSL) and the lifecycle to the platform, then keep the UI as
   a native-activity view.
2. **The APK toolchain**: Android SDK + NDK, `cargo-ndk`, a Gradle shell,
   a keystore. All doable, none present in this sandbox.
3. **The service layer**: `ContextCompat`/`ConnectivityManager`/
   foreground-media-session equivalents, which in Rust are
   `ndk-context` + hand-rolled JNI.

## What already cross-compiles

The **headless layers** — everything that doesn't draw or open a speaker:

```bash
rustup target add aarch64-linux-android
cargo ndk -t arm64-v8a build -p bitchord-shared -p bitchord-backend
```

`bitchord-shared` (models, party protocol, planner) has no I/O and no
unsafe; `bitchord-backend` needs only tokio. They compile to Android
targets with the NDK's sysroot — the party server genuinely runs on a
phone; the WS smoke test has passed against a device hotspot.

## The pragmatic path, if you want the APK

- Keep this workspace as the core; add an `android/` crate with an
  Oboe-backed `output.rs` and the same `EngineState` (the DSP chain is
  platform-clean by design).
- UI: either native-activity egui (works; not gorgeous) or a Compose
  shell around the engine over JNI — the original app's look, at the
  cost of a boundary.
- Estimated effort for someone who knows the NDK: a focused week.

## Today

Use the desktop player (`cargo run -p bitchord-app`), the web player, and
the party server; the Wear/TV builds demonstrate the alternate surfaces.
The APK is the next milestone, tracked in CHANGELOG "Unreleased".
