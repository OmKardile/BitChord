# Architecture

One workspace, one language, layered exactly like the original repo:

```
        ┌────────────────────────────────────────────────┐
        │  app · tv · wearos · web        (the surfaces) │
        │  egui desktop / 10-foot / watch / HTML page    │
        └───────────────┬───────────────────┬────────────┘
                        │                   │
        ┌───────────────▼──────┐   ┌────────▼─────────┐
        │  shared-ui           │   │  backend (axum)  │
        │  palette · glass ·   │   │  party server +  │
        │  lyrics view          │   │  presence + WS   │
        └───────────────┬──────┘   └────────┬─────────┘
                        │                   │ wire protocol (camelCase)
        ┌───────────────▼───────────────────▼─────────┐
        │  shared: model · party types · ServerClock  │
        │           planner/policy · settings         │
        └───────────────┬─────────────────────────────┘
                        │
        ┌───────────────▼─────────────────────────────┐
        │  media: EQ · crossfade · WSOLA · analyzer   │
        │         queue · sleep timer · decode/output │
        └─────────────────────────────────────────────┘
```

## The three ports, and what stayed identical

**Backend (Go → Rust).** Party state is the same shape: a position, the
server time that position was true at, and per-member tokens. The clock
reads the wall once and advances monotonically after that, so an NTP step
on the host cannot rewrite the anchor under a room of phones. Frame and
control token buckets, host succession on leave, the sweep/grace expiry,
the invite landing page, and the live-badge SVG geometry all carried over
one-for-one; the wire format is byte-identical (verified live with the
Python smoke test against this server).

**Media (Kotlin + C++ → Rust).** The equalizer is the same ten-slot
state-variable cascade — a slot the current tab doesn't use is held at
0 dB rather than removed, so switching tabs glides instead of clicking;
its realized response is pinned to the analog prototype by test. The
C++ DSP replacements: WSOLA time-stretching (window similarity
overlap-add) for Automix's beat-matched decks, and a spectral-flux +
Goertzel-chroma analyzer for tempo/downbeats/key.

**UI (Compose → egui).** Same surfaces, same navigation model, same
edit-as-shuffle queue semantics (the queue shows what plays, in that
order; user-queued entries are never shuffled and stay pinned).

## Where a service client would plug in

The unported layer is the HTTP clients themselves (Innertube, Discord,
Spotify, the lyrics providers, WebDAV/SMB). Everything downstream of them
is in: `Song`/shelf/queue models parse into the shared crate, the planner
consumes `TrackAnalysis`, the UI binds `bitchord_shared::model`. A client
crate that produces `Vec<HomeShelf>` or `LyricsDoc` lights the app up
without touching the other layers.

## Threads

- **Backend**: tokio workers; each party is a `Mutex`-guarded state, one
  sender channel per WebSocket (a stalled client cannot hold the
  heartbeat), heartbeats fan out per-party.
- **Media**: the DSP chain runs on the audio thread under CPAL; analysis
  is offline (tools CLI) or on-demand at arm time.
- **UI**: egui's immediate mode; repaint on a 100 ms tick while playing.
