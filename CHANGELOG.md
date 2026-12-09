# Changelog

All notable changes to the Rust port. SemVer per tag; "Unreleased" tracks
the next milestone.

## Unreleased

- Innertube client (search/browse/watch) + po-token.
- Lyrics provider clients over the ported `LyricsDoc` view.
- Discord gateway + Spotify web clients.

## v1.0.0 — 2026-12-09

The complete initial port; 96 tests green.

### Workspace
- 9 crates replacing the Kotlin/Go/TS/C++ codebase, one toolchain.
- CI on every push; releases built per tag.

### shared
- Model layer from `Models.kt`: queue tiers, shelves, search filters,
  LIS-based playlist reorder, VersionTimeMap, artwork sizing hints.
- Party wire types (camelCase, one-for-one) + `ServerClock`
  (smallest-round-trip offset, stale-sample expiry).
- Transition policy tiers, `TransitionPlanner` (spoken/live/short/same-
  album refusals, circle-of-fifths compatibility, vocal-clash overlap
  halving), LoopMix with sung-span guards, `EqLayout`/`EqCurve` preamp,
  `PeakLimiter`.
- The settings document — all 139 persisted keys — as JSON.
- 37 tests.

### backend
- Full Listen Together port on axum: codes (31-char alphabet,
  confusion-tolerant normalisation), constant-time token auth, rejoin,
  host succession, token-bucket frame+control budgets, kick, host-only
  control, the sweep/grace expiry, heartbeat fan-out, presence with
  origin enforcement, invite landing page, live badge SVG.
- Wire-verified live: create/join/leave, WS welcome/pong/state/queue/
  members/activity/bye, all 16 control actions.
- 17 tests + the Python protocol smoke test.

### media
- `EqualizerProcessor`: the state-variable cascade, realized response
  pinned to the analog prototype; balance; denormal flushing.
- `CrossfadeController` + equal-power curves.
- `SleepTimer` (deadline model, end-of-track, 30 s fade).
- `QueueCoordinator`: edit-as-shuffle with exact undo, pinned user queue,
  tiered entries, history.
- Loudness normalization + catch limiter; `SkipSilence`.
- WSOLA time-stretcher; beat/key analyzer (spectral flux, autocorrelation
  tempo, downbeat phase, Krumhansl chroma).
- Symphonia decode → f32; CPAL output engine, two-deck blending.
- 35 tests.

### shared-ui
- `Palette::from_artwork` (hue-bucketed saturation/population), glass
  widgets, progress ring, waveform strip.
- Lyrics: per-syllable character sweeps, LRC parsing, active-line
  windows, offset setting. 6 tests.

### Android
- `bitchord-backend` cross-builds to aarch64 (NDK r30, verified ELF) and
  ships in a signed WebView-shell APK (`BitChord-v1.0.0.apk`, 1.5 MB)
  that runs the server on-device and points a WebView at it — the Termux
  model. The native-UI path is documented, not claimed.

### Surfaces
- Desktop app: sidebar, home shelves, filtered search, library rows,
  Up-Next drawer (tier glyphs), full-screen player (sleeve + lyrics),
  eight settings tabs, sleep-timer picker; `BITCHORD_TOUR` self-driving
  screenshot mode.
- TV 10-foot UI (arrow-key focus), Wear round remote.
- Web player page served from axum; tools CLI (analyze/code/invite).

### Verification
- 8 app states + TV + Wear captured; every screenshot asserted non-blank
  and pairwise-different.
