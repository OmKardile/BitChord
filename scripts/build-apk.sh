#!/usr/bin/env bash
# One-command headless build of the BitChord APK.
#
#   scripts/build-apk.sh              # assembleProdRelease (signed if keystore.properties exists)
#   scripts/build-apk.sh --debug      # assembleDevDebug
#
# Bootstraps a pinned toolchain under .tools/ (gitignored) on first run:
# JDK 17, SDK (platform 37, build-tools 35.0.0, CMake 3.22.1, NDK r30).
# Uses an existing ANDROID_HOME if set. Never modifies project files.
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$PWD"
TOOLS="$ROOT/.tools"
SDK="$TOOLS/android-sdk"
JDK="$TOOLS/jdk"

log() { printf '\033[1;34m[build]\033[0m %s\n' "$*"; }

mkdir -p "$TOOLS"

# ---- JDK 17 (Temurin) ----
if [ ! -x "$JDK/bin/java" ]; then
  log "installing JDK 17 under .tools/"
  url="https://api.adoptium.net/v3/binary/latest/17/ga/linux/x64/jdk/hotspot/normal/eclipse?project=jdk"
  mkdir -p "$JDK.d"
  curl -sL "$url" | tar xz -C "$JDK.d" --strip-components=1
  mv "$JDK.d" "$JDK"
fi
export JAVA_HOME="$JDK"
export PATH="$JDK/bin:$PATH"

# ---- Android SDK ----
if [ -n "${ANDROID_HOME:-}" ] && [ -d "$ANDROID_HOME" ]; then
  SDK="$ANDROID_HOME"; log "using existing ANDROID_HOME=$SDK"
elif [ ! -x "$SDK/cmdline-tools/latest/bin/sdkmanager" ]; then
  log "installing Android SDK under .tools/"
  mkdir -p "$SDK/cmdline-tools"
  curl -sL https://dl.google.com/android/repository/commandlinetools-linux-11076708_latest.zip -o "$TOOLS/cmdtools.zip"
  python3 - "$TOOLS/cmdtools.zip" "$SDK/cmdline-tools" <<'PY'
import sys, zipfile
zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])
PY
  rm -f "$TOOLS/cmdtools.zip"
  mv "$SDK/cmdline-tools/cmdline-tools" "$SDK/cmdline-tools/latest"
fi
chmod +x "$SDK/cmdline-tools/latest/bin/"* 2>/dev/null || true
export ANDROID_HOME="$SDK"
export ANDROID_SDK_ROOT="$SDK"

# Idempotent: only install what is missing. The NDK pin is r30 only — do not
# let sdkmanager pull a second NDK side-by-side.
NEED_INSTALL=0
[ -x "$SDK/platform-tools/adb" ] || NEED_INSTALL=1
[ -d "$SDK/platforms/android-37" ] || [ -d "$SDK/platforms/android-37.0" ] || NEED_INSTALL=1
ls "$SDK"/build-tools/35.0.0/aapt2 >/dev/null 2>&1 || NEED_INSTALL=1
[ -x "$SDK/cmake/3.22.1/bin/cmake" ] || NEED_INSTALL=1
[ -d "$SDK/ndk/27.0.12077973" ] || NEED_INSTALL=1
if [ "$NEED_INSTALL" = 1 ]; then
  log "accepting licenses + ensuring components"
  yes | "$SDK/cmdline-tools/latest/bin/sdkmanager" --licenses >/dev/null 2>&1 || true
  # Platform 37 is published as "android-37.0" on current channels; accept either.
  PLATFORM37="platforms;android-37.0"
  [ -d "$SDK/platforms/android-37" ] && PLATFORM37="platforms;android-37"
  "$SDK/cmdline-tools/latest/bin/sdkmanager" \
    "platform-tools" "$PLATFORM37" "build-tools;35.0.0" \
    "cmake;3.22.1" "ndk;27.0.12077973" >/dev/null
fi

# ---- release keystore (only if absent) ----
if [ ! -f bitchord-release.jks ]; then
  log "generating release keystore (RSA 2048, 10000 days)"
  "$JDK/bin/keytool" -genkeypair -keystore bitchord-release.jks \
    -storepass bitchord123 -keypass bitchord123 -alias bitchord \
    -keyalg RSA -keysize 2048 -validity 10000 \
    -dname "CN=BitChord, OU=Fork, O=OmKardile" >/dev/null 2>&1
fi
if [ ! -f keystore.properties ]; then
  printf 'storeFile=bitchord-release.jks\nstorePassword=bitchord123\nkeyAlias=bitchord\nkeyPassword=bitchord123\n' > keystore.properties
fi

# ---- local.properties (only if absent; never overwrite) ----
if [ ! -f local.properties ]; then
  printf 'sdk.dir=%s\n' "$SDK" > local.properties
  log "wrote local.properties (sdk.dir only)"
fi

export GRADLE_USER_HOME="$TOOLS/gradle-home"

# ---- build ----
# GRADLE_TASK overrides the task list (e.g. ':wearos:assembleProdRelease
# :tv:assembleProdRelease' to build only the companions — :app is 1.4G of
# intermediates that can push the 9.9G disk into half-written-state territory).
TASK="assembleProdRelease"
[ "${1:-}" = "--debug" ] && TASK="assembleDevDebug"
[ -n "${GRADLE_TASK:-}" ] && TASK="$GRADLE_TASK"
# Small-host tuning: heap overrides must sit in GRADLE_USER_HOME's own
# gradle.properties (which outranks the project file). JAVA_TOOL_OPTIONS
# alone does NOT win over the project's org.gradle.jvmargs — the daemon
# applies that later — so both are set. The project tree stays verbatim.
mkdir -p "$TOOLS/gradle-home"
# 1792m was enough for :wearos R8 but :app R8 (the whole Compose app, one dex
# pass) hit "OutOfMemoryError: Java heap space" mid-task at that ceiling. The
# fix is not more heap — the box has no more to give — it is removing the
# daemon's separate JVM: --no-daemon runs the build in the wrapper's own
# process, so R8 gets the full heap without a second JVM competing for RAM.
# JAVA_TOOL_OPTIONS sizes that single process.
printf '%s\n' \
  'org.gradle.jvmargs=-Xmx2048m -XX:MaxMetaspaceSize=640m -Dfile.encoding=UTF-8 -Djava.net.preferIPv4Stack=true' \
  'org.gradle.workers.max=1' 'org.gradle.parallel=false' \
  'kotlin.compiler.execution.strategy=in-process' \
  'org.gradle.caching=true' \
  > "$TOOLS/gradle-home/gradle.properties"
export JAVA_TOOL_OPTIONS="${JAVA_TOOL_OPTIONS:--Xmx2048m -XX:MaxMetaspaceSize=640m}"
EXTRA="${GRADLE_EXTRA:-} --no-daemon"
# NO_BUNDLE_WEAR=1 skips embedding the wear APK in :app's assets (upstream's
# -Pbitchord.bundleWear=false). The watch app still ships separately as its own
# APK; this only stops :app's task graph pulling :wearos:assemble* — the phase
# that kept dying on this 4G box (OOM at lintVital plus the disk it costs).
[ "${NO_BUNDLE_WEAR:-0}" = "1" ] && EXTRA="$EXTRA -Pbitchord.bundleWear=false"
log "JAVA_HOME=$JDK  ANDROID_HOME=$SDK  single-process heap=2688m (--no-daemon)"
log "./gradlew $TASK $EXTRA"
./gradlew $TASK $EXTRA

out="app/build/outputs/apk/prod/release"
case "$TASK" in *wearos*) out="wearos/build/outputs/apk/prod/release";; esac
case "$TASK" in *:tv:*|*:tv\ *) out="tv/build/outputs/apk/prod/release";; esac
ls -la "$out" 2>/dev/null || true
log "done: $out"
