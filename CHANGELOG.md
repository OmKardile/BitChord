# Changelog

All notable changes to **this fork**. Upstream's own history lives in its
repository; entries here are about what this fork does differently.
Format: Keep a Changelog, and this project follows the app's own
versioning (`versionCode`/`versionName` in the root build script).

## [1.10.1-build.1] — 2026-12-10

The fork's first release: upstream 1.10.1 (versionCode 43), built as-is.

### Added (fork process, not app code)
- One-command headless build: pinned toolchain under `.tools/`
  (gitignored), `scripts/build-apk.sh` (installs the SDK once, then
  `./gradlew assembleProdRelease` unattended).
- Release automation: `scripts/release.sh` builds, verifies with
  `apksigner`, attaches the APK to a tagged GitHub Release.
- Docs written for this fork: BUILDING, RELEASES, FORK-NOTES.

### Kept from upstream, unchanged
- `app/`, `shared/`, `sharedUi/`, `wearos/`, `tv/`, `native/` at
  upstream 1.10.1 — zero app-code modifications.
- `backend/` (Go) vendored verbatim; not built into the app, not
  modified.
- The default Listen Together server address remains upstream's
  deployment; override via `LISTEN_TOGETHER_SERVER` in
  `local.properties`.

### Not shipped from upstream
- `web/` (browser dashboard) — not needed for the APK; dropped from
  this repo.
- Desktop Compose targets of `shared`/`sharedUi` — not needed for the
  APK; the modules still build for Android inside this repo.
