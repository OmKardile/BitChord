#!/usr/bin/env bash
# Build one Gradle target with the session-proven 429-retry loop.
# Usage: retry-build.sh <logname> [env...]
set -uo pipefail
cd /home/z/my-project/bitchord
LOG="build-logs/$1.log"; shift
for a in 1 2 3 4 5 6 7 8 9 10; do
  echo "=== $1 attempt $a $(date +%H:%M:%S)" >> "$LOG"
  if env "$@" bash scripts/build-apk.sh >> "$LOG" 2>&1; then
    echo "BUILD_OK attempt $a" >> "$LOG"; exit 0
  fi
  if grep -qE "429|Too Many Requests" "$LOG"; then
    echo "429; backoff 70s" >> "$LOG"; sleep 70
  elif grep -q "daemon disappeared" "$LOG"; then
    echo "OOM; backoff 40s" >> "$LOG"; sleep 40
  elif grep -q "Failed to create parent" "$LOG"; then
    echo "disk; freeing" >> "$LOG"; rm -rf .tools/gradle-home/caches/8.11.1/transforms
  else
    echo "hard failure:" >> "$LOG"; grep -E "error|FAILED" "$LOG" | tail -5 >> "$LOG"; exit 1
  fi
done
exit 1
