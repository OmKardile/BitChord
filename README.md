<div align="center">

<br/>

<img src="Logo.png" alt="BitChord app icon" width="140"/>

# BitChord · Rust

### Aesthetic YouTube Music client — every layer in Rust: backend, media engine, and UI

A from-scratch port of [BitChord](https://github.com/kushagrasinghx/BitChord) to a single-language Rust workspace: the Go **Listen Together** party server, the Kotlin + C++ **media engine** (DSP, crossfade, time-stretch, beat/key analysis), and every **UI** (desktop, TV, watch, web) — 9 crates, one toolchain.

[![CI](https://github.com/OmKardile/BitChord/actions/workflows/ci.yml/badge.svg)](https://github.com/OmKardile/BitChord/actions/workflows/ci.yml)
[![License: GPLv3](https://img.shields.io/badge/license-GPLv3-blue.svg)](LICENSE)
[![Crates](https://img.shields.io/badge/crates-9-orange)](crates)
[![Tests](https://img.shields.io/badge/tests-96%20passing-brightgreen)](#testing)

**[Screenshots](#screenshots)** · [Building](docs/BUILD.md) · [Architecture](docs/ARCHITECTURE.md) · [Listen Together protocol](docs/PROTOCOL.md) · [Audio engine](docs/AUDIO.md) · [User guide](docs/USER-GUIDE.md)

</div>

---

> [!IMPORTANT]
> BitChord is not affiliated with, endorsed by, or connected to YouTube or Google in any way. Use at your own discretion. Original project © its contributors, GPLv3; this port carries the same license.

## What's in the box

| Crate | Was | Now |
|---|---|---|
| [`bitchord-shared`](crates/shared) | Kotlin `shared/` | Models, party wire protocol, NTP-style `ServerClock`, Automix planner/policy, LoopMix, EQ curve, settings (139 keys) |
| [`bitchord-backend`](crates/backend) | Go `backend/` | The complete Listen Together server: axum REST + WebSocket, presence, invite pages, live badge |
| [`bitchord-media`](crates/media) | Kotlin `playback/` + C++ DSP | EQ (state-variable filters), crossfade, sleep timer, queue coordinator, WSOLA time-stretch, beat/key analyzer, Symphonia decode, CPAL output |
| [`bitchord-shared-ui`](crates/shared-ui) | Compose `sharedUi/` | Artwork-driven M3 palette extraction, glass widgets, syllable-synced lyrics |
| [`bitchord-app`](crates/app) | Android app | The desktop player: shelves, search, library, Up-Next, full-screen player with lyrics, settings |
| [`bitchord-tv`](crates/tv) · [`bitchord-wear`](crates/wearos) | Android TV / Wear OS | The 10-foot UI and the round watch remote |
| [`bitchord-web`](crates/web) | React `web/` | The player page, served from one axum binary |
| [`bitchord-tools`](crates/tools) | `tools/` | Analyzer CLI: BPM/key/structure as JSON, party-code utilities |

## Quick start

```bash
git clone https://github.com/OmKardile/BitChord
cd BitChord
cargo run -p bitchord-app          # desktop player
cargo run -p bitchord-backend      # Listen Together server  → http://localhost:8000
cargo run -p bitchord-web          # web player              → http://localhost:8088
cargo run -p bitchord-tools -- analyze song.flac   # tempo, key, structure
```

Everything else — toolchains, ALSA headers, headless runs — is in [docs/BUILD.md](docs/BUILD.md).

## Features carried over

**Playback** — queue with three tiers (user ⭐ / context ▶ / autoplay ∞), edit-as-shuffle with undo (user-queue pinned, never shuffled), repeat modes, crossfade with equal-power curves, loudness normalization + catch limiter, skip-silence, sleep timer with 30-second fade-out and "end of track", the EQ's two tabs (7 sliders · tone pad) over ten gliding filter slots.

**Listen Together** — six-character party codes, up to 5 (–10) devices, position **anchored to a server timestamp** so a delayed frame still lands every device in the same place; per-member token auth with constant-time comparison, host succession, host-only control, kick; heartbeats re-state the truth every 5 s; presence heartbeats feed a live badge SVG.

**Automix** (planning layer) — spoken/live/short-track guards, tempo octave folding into the ±10 %/+25 % stretch window, key compatibility on the circle of fifths, ranked mix-in/out candidates with a discarded-music budget, the loop-mix planner with sung-span guards from the lyrics.

**Analysis** — spectral-flux onsets, autocorrelation tempo with median-based confidence, downbeat phase folding, Goertzel chroma against Krumhansl profiles; verified: a 120 BPM click track comes back 120 ± 2, a C-major chord reads C major.

**Time-stretch** — WSOLA (window similarity overlap-add): pitch preserved under 0.7× stretch (tested at 1 kHz), stereo stays phase-locked.

## Screenshots

All captures are programmatic: each state is asserted non-blank, then pairwise-compared so a wrong screen can't pass as a right one.

| | |
|---|---|
| ![Home](docs/screenshots/app-home.png) | ![Player](docs/screenshots/app-player.png) |
| **Home** — shelves, sidebar | **Full player** — sleeve, progress ring |
| ![Lyrics](docs/screenshots/app-lyrics.png) | ![Up Next](docs/screenshots/app-queue.png) |
| **Lyrics** — word-synced, active-line stack | **Up Next** — tier glyphs, now-playing highlight |
| ![TV](docs/screenshots/tv.png) | ![Wear](docs/screenshots/wearos.png) |
| **TV** — 10-foot focus cards | **Wear OS** — the round remote |

More in [docs/screenshots](docs/screenshots/).

## Testing

```bash
cargo test --workspace        # 96 unit tests across 4 crates
python3 scripts/ws_smoke_test.py   # live party protocol (needs the backend running)
```

Every numeric claim above is pinned by a test: the EQ's realized response vs its analog prototype, WSOLA's pitch retention, the analyzer's BPM on synthetic click tracks, the planner's tier ladder, the queue's shuffle invariants, the party server's anchor math.

## Status & honest limits

Ported and tested: the model layer, the whole party server (verified live end-to-end), the DSP/analysis/queue engine, the theming/lyrics UI layer, and all five UIs (captured and verified).

**Not ported** — anything that needs a live third-party service: the Innertube client itself (search/browse/auth against YouTube Music), po-token, NewPipeExtractor, Discord gateway, Spotify, the ten lyrics *provider* clients (the lyrics view and LRC parsing are ported), WebDAV/SMB, the downloads engine. The app runs on a demonstration library where those clients would plug in; the ports of their consumers (queue model, planner, UI) are ready for them.

## Versioning

SemVer, releases tagged `vMAJOR.MINOR.PATCH` with notes in [CHANGELOG.md](CHANGELOG.md); CI runs `cargo test --workspace` per PR and builds every tag.

## License

GPL-3.0-or-later — see [LICENSE](LICENSE). The upstream project and its AGPL-licensed Automix components are credited in the source headers; section 13 combining applies.
