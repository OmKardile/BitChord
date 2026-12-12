#!/usr/bin/env bash
# Build one Gradle target with the session-proven 429/ENOSPC retry loop.
# v2: per-attempt log rotation. v1 kept appending to one log, so the failure
# classifiers re-matched stale content from earlier attempts (a build that
# once hit disk-full then burned every remaining retry on that phantom).
# Usage: retry-build.sh <logname> [env...]
set -uo pipefail
cd /home/z/my-project/bitchord
NAME="$1"; shift
mkdir -p build-logs
for a in 1 2 3 4 5 6 7 8 9 10; do
  ATTEMPT_LOG="build-logs/$NAME.attempt$a.log"
  : > "$ATTEMPT_LOG"
  echo "=== $NAME attempt $a $(date +%H:%M:%S)" >> "$ATTEMPT_LOG"
  if env "$@" bash scripts/build-apk.sh >> "$ATTEMPT_LOG" 2>&1; then
    echo "BUILD_OK attempt $a" >> "$ATTEMPT_LOG"
    cp "$ATTEMPT_LOG" "build-logs/$NAME.log"
    exit 0
  fi
  if grep -qE "429|Too Many Requests" "$ATTEMPT_LOG"; then
    echo "429; backoff 70s" | tee -a "$ATTEMPT_LOG"; sleep 70
  elif grep -qE "FileNotFoundException.*transforms" "$ATTEMPT_LOG"; then
    # transform jars vanished under us (external rm); clear + immediate retry
    echo "transform cache poisoned; clearing" | tee -a "$ATTEMPT_LOG"
    rm -rf .tools/gradle-home/caches/8.11.1/transforms 2>/dev/null
    sleep 3
  elif grep -qE "daemon disappeared|Killed" "$ATTEMPT_LOG"; then
    echo "OOM; backoff 40s" | tee -a "$ATTEMPT_LOG"; sleep 40
  elif grep -q "Failed to create parent" "$ATTEMPT_LOG"; then
    # ENOSPC. Free only what no live build is reading: the transforms dir is
    # REGENERATED at the start of the next attempt (re-transform is seconds),
    # but deleting it WHILE another attempt holds references caused the
    # media3 api.jar FileNotFoundException loop. Delete-then-immediately-retry.
    echo "disk; freeing (pre-attempt only)" | tee -a "$ATTEMPT_LOG"
    if pgrep -f "GradleDaemon|gradle-launcher" >/dev/null; then
      echo "live gradle running; only app/build intermediates" | tee -a "$ATTEMPT_LOG"
      rm -rf app/build/intermediates 2>/dev/null
    else
      rm -rf .tools/gradle-home/caches/8.11.1/transforms app/build/intermediates 2>/dev/null
    fi
    sleep 5
  else
    echo "hard failure:" | tee -a "$ATTEMPT_LOG"
    grep -E "What went wrong|error:|FAILED" "$ATTEMPT_LOG" | tail -6 >> "$ATTEMPT_LOG"
    cp "$ATTEMPT_LOG" "build-logs/$NAME.log"
    exit 1
  fi
done
exit 1
