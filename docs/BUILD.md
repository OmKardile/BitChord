# Building BitChord (Rust)

## Toolchain

Rust 1.75+ (stable). Install via rustup:

```bash
curl --sSf https://sh.rustup.rs | sh
```

## Linux audio prerequisites

`cpal` needs ALSA headers; `cpal`+`libudev` cover output device enumeration:

```bash
# Debian/Ubuntu
sudo apt install libasound2-dev libudev-dev pkg-config
# Fedora: dnf install alsa-lib-devel systemd-devel
```

No other native dependencies — decoding is Symphonia (pure Rust), the GUI is
egui/eframe, the server is axum.

## Build & run

```bash
cargo build --workspace            # everything, debug
cargo build --release              # optimized (LTO, 1 CGU)

cargo run -p bitchord-app          # desktop player
cargo run -p bitchord-backend      # party server on :8000 (PORT to change)
cargo run -p bitchord-web          # web player on :8088
cargo run -p bitchord-tv           # TV UI (arrow keys + Enter)
cargo run -p bitchord-wear         # watch remote
```

### Environment knobs (backend, all optional — Go defaults)

| Variable | Default | Meaning |
|---|---|---|
| `PORT` | 8000 | listen port |
| `JAM_MAX_MEMBERS` | 5 | devices per party (2–10) |
| `JAM_STATE_HEARTBEAT_MS` | 5000 | state frame re-statement interval |
| `JAM_PLAY_LEAD_MS` | 350 | play/seek anchor lead time |
| `JAM_ALLOWED_ORIGINS` | *(empty)* | browser origins allowed on WS/presence |
| `JAM_TRUST_PROXY` | false | honour `X-Forwarded-For` |
| `JAM_MAX_PARTIES` | 50 | service-wide room cap |
| `JAM_MAX_UPCOMING_QUEUE` | 25 | queue length cap |

See `crates/backend/src/config.rs` for the rest.

## Headless / CI runs

The UIs run under Xvfb; the screenshot suite drives them:

```bash
Xvfb :99 -screen 0 1280x800x24 &
python3 scripts/screenshot_suite.py    # boots app/TV/wear, captures, verifies
python3 scripts/drive_screens.py       # tours the app's screens (BITCHORD_TOUR=1)
```

The player bar and engine work with a null sink when no audio device exists
(CPAL falls back; the DSP chain is unit-tested off-thread regardless).

## Cross-compile

```bash
rustup target add aarch64-unknown-linux-gnu
cargo build --release --target aarch64-unknown-linux-gnu
```

Static musl builds of the *server* and *tools* work with the
`x86_64-unknown-linux-musl` target (the desktop UI needs a matching
X/ALSA sysroot, so prefer glibc for those).

## Project layout

```
crates/
  shared/      model + party protocol + planner/policy + settings  (no I/O)
  backend/     axum party server (bin: bitchord-backend)
  media/       DSP, WSOLA, analyzer, queue, decoder, CPAL output
  shared-ui/   palette extraction, glass widgets, lyrics
  app/         egui desktop player (bin: bitchord)
  tv/ wearos/  TV + watch UIs
  web/         web player (axum serves one self-contained page)
  tools/       analyzer CLI (bin: bitchord-tools)
scripts/       WS smoke test, screenshot suites
docs/          these documents + screenshots
```
