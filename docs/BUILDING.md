# Building the APK

One command, once the toolchain exists:

```bash
./gradlew assembleProdRelease
```

This document is the full map of what that needs on a bare machine —
including the constraints that decide the pinned versions below.

## Pinned toolchain

| Component | Version | Why pinned / notes |
|---|---|---|
| JDK | 17 | `compileOptions` in `app/build.gradle.kts` is 17; AGP 8.10 supports 17 and 21, we use 17 |
| Gradle | 8.11.1 | `gradle/wrapper/gradle-wrapper.properties`; never change from the wrapper |
| AGP | 8.10.1 | root `build.gradle.kts` |
| Kotlin | 2.3.20 | root `build.gradle.kts` |
| compileSdk | 37 | required by the InnerTubeX AAR |
| build-tools | 35.0.0 | default for compileSdk 37; AGP does not require a system copy, but our scripts install it for `aapt2`/`zipalign` fallbacks |
| NDK | 27.0.12077973 | AGP 8.10 default; builds `libbitchord_analysis.so`; `version = "3.22.1"` is the **CMake** version, not NDK |
| CMake | 3.22.1 | `externalNativeBuild.cmake.version`; installed via sdkmanager |

`scripts/build-apk.sh` installs all of these under `.tools/` (gitignored)
on first run and reuses them after; set `ANDROID_HOME` if you already
have an SDK you'd rather use — the script defers to it.

## local.properties (all optional)

```properties
sdk.dir=/absolute/path/to/sdk        # or ANDROID_HOME
LISTEN_TOGETHER_SERVER=https://…     # default address the LT screen starts with; upstream default if unset
LASTFM_API_KEY=… LASTFM_SECRET=…    # scrobbling
ADDON_AUTH_SERVER=…                 # addon token issuer
keystore.properties                  # see below — separate file, see keystore.properties.example
```

None are required to *build*: an empty `local.properties` builds a
complete APK; the features they gate simply ask the user in-app (or use
upstream's public default) the first time.

## Signing

`keystore.properties` (gitignored) at the repo root:

```properties
storeFile=bitchord-release.jks
storePassword=…
keyAlias=bitchord
keyPassword=…
```

With it: `assembleProdRelease` signs and the output is
`BitChord.apk`. Without it: the same command produces
`app-release-unsigned.apk` — by design (upstream's), so a checkout never
fails for lacking a key. Create the key once:

```bash
keytool -genkeypair -keystore bitchord-release.jks -alias bitchord \
    -keyalg RSA -keysize 2048 -validity 10000
```

The keystore is **never committed** (`*.jks`, `*.keystore`,
`keystore.properties` all gitignored). Losing it means every user must
uninstall before installing a future update signed differently.

## Gradle daemon and RAM

The root `gradle.properties` sets `-Xmx4096m`. On a 4 GB machine that
plus the daemon's own overhead is the ceiling; on such hosts our
`scripts/build-apk.sh` passes no extra flags — Gradle reads that file.
Do not raise it on hosts with less than 6 GB free RAM.

## What gets built, in order

1. `:shared`, `:sharedUi` (Kotlin Multiplatform — Android targets only here)
2. `:app` — Kotlin/Compose compile → `libbitchord_analysis.so` via CMake+NDK → dex/R8 → resource shrink → **wear APK assembled and injected as an asset** → sign
3. Output: `app/build/outputs/apk/prod/release/BitChord.apk`

The dev flavor (`assembleDevDebug`) shares code, uses package id
`com.dev.bitchord`, and exists so dev and prod sit side-by-side on one
device.

## Troubleshooting

- **"No Android SDK found — building the desktop targets only"**:
  `settings.gradle.kts` didn't see an SDK. Provide `sdk.dir` or
  `ANDROID_HOME` pointing at a real directory.
- **CMake/NDK first build is slow**: it compiles the analyzer and the
  two ONNX-dependent sources once, then caches under `.cxx/`; later
  builds skip it.
- **OOM/killed daemon**: lower `org.gradle.jvmargs` (e.g. `-Xmx3072m`)
  on small hosts; keep `org.gradle.workers.max=2` there.
- **JitPack 404 for NewPipeExtractor/InnerTubeX**: transient; retry with
  `--refresh-dependencies`. Both are pinned to exact tags.
