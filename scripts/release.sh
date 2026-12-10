#!/usr/bin/env bash
# Build, verify, and publish a tagged release. Usage:
#   scripts/release.sh v1.10.1-build.1
set -euo pipefail
cd "$(dirname "$0")/.."
TAG="${1:?usage: scripts/release.sh <tag>}"
TOKEN="${GITHUB_TOKEN:?set GITHUB_TOKEN (repo scope)}"
REPO="OmKardile/BitChord"

log() { printf '\033[1;35m[release]\033[0m %s\n' "$*"; }

log "building $TAG"
scripts/build-apk.sh

APK="$(ls app/build/outputs/apk/prod/release/*.apk | head -1)"
case "$APK" in *unsigned*) log "WARNING: no keystore.properties — APK is UNSIGNED"; esac

BT="$(ls -d .tools/android-sdk/build-tools/* | sort -V | tail -1)"
[ -n "${ANDROID_HOME:-}" ] && BT="$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)"
log "apksigner verify"
"$BT/apksigner" verify --print-certs "$APK"

mkdir -p dist
OUT="dist/BitChord-${TAG#v}.apk"
cp "$APK" "$OUT"

log "creating GitHub release $TAG"
python3 - "$TAG" "$OUT" "$TOKEN" "$REPO" <<'PY'
import json, os, sys, urllib.request
tag, path, token, repo = sys.argv[1:]
def gh(method, url, body=None, raw=False, ctype="application/json"):
    headers = {"Authorization": f"token {token}", "Accept": "application/vnd.github+json"}
    data = None
    if body is not None:
        data = body if raw else json.dumps(body).encode()
        headers["Content-Type"] = ctype
    req = urllib.request.Request(url, data=data, method=method, headers=headers)
    with urllib.request.urlopen(req) as r:
        t = r.read()
    return json.loads(t) if t and not raw else t
rel = gh("POST", f"https://api.github.com/repos/{repo}/releases",
         {"tag_name": tag, "name": tag})
with open(path, "rb") as f: blob = f.read()
gh("POST", f"{rel['upload_url'].split('{')[0]}?name={os.path.basename(path)}",
   blob, raw=True, ctype="application/vnd.android.package-archive")
print("uploaded:", rel["html_url"])
PY
log "done: $OUT → $TAG"
