# The audio engine

## Chain

```
decode (Symphonia → f32 interleaved)
  → loudness normalization (target −14 LUFS, glide + catch limiter)
  → equalizer (10 state-variable slots, gliding coefficients)
  → master volume × sleep-timer fade
  → CPAL sink
```

## Equalizer

Ten fixed slots, never rebuilt: manual tab = slots 0–6 (low shelf 60 Hz ·
bells 150/400/1k/2.5k/6k · high shelf 14 kHz, Q 1.0), tone pad = 7–9
(250 Hz / 1 kHz / 4 kHz; focused narrows Q). Switching tab or preset is a
gain change that *glides* (≈18 ms constant) — rebuilding the cascade would
drop filter state and click.

Make-up attenuation takes back **half** the curve's peak boost
(`EqCurve::preamp_db`); the limiter catches the overs the other half lets
through. The float path keeps headroom (no clamp to ±1); the realized
response is pinned to the analog prototype by test.

## Crossfade

Equal-power: the two decks' gains squared sum to one — constant perceived
loudness through the blend on any speaker. The midpoint sits both decks at
−3 dB. Standard fades run 0–12 s; a smart fade executes a `TransitionPlan`
(see below).

## Automix planning

`assess_transition_tier` degrades ambition on missing evidence, never
demands it:

1. **Beatmatched** — both beat confidences ≥ 0.55, tempi in the ±10 %/+25 %
   stretch window (after octave folding): tempo stretch + EQ handover.
2. **DJ-assisted** — beat-quantized anchors, a low-pass ride, no stretch.
3. **Plain crossfade** — anything else.

Refusals: tracks under 45 s, spoken word, live recordings (bracketed tags,
dash suffixes, *Live at …* albums — "Live It Up" is not a live recording),
same album, mix-out points that would skip > 12 s of remaining music.

Key compatibility is measured on the circle of fifths (C–G adjacent, not
chromatic distance): a fifth apart gets the DJ blend with a bass swap at
50 % of the overlap; otherwise the filter ride.

## WSOLA time-stretch

The pure-Rust replacement for Signalsmith-stretch. Output is laid out on
a lattice of window starts; each new window's read offset is chosen
(±256 frames, coarse 8-frame steps) to maximize correlation with the tail
already in the output buffer, then cross-faded over 512 frames in place.
The first half of every window overlaps what is already there, so nothing
is emitted twice and pitch survives (tested: a 1 kHz sine stays 1 kHz at
0.7×).

## Analyzer

Spectral flux (Goertzel bands, half-wave rectified) → onset envelope;
autocorrelation over 40–220 BPM with confidence = peak/median − 1;
downbeats by folding flux energy onto a 4/4 grid and picking the phase;
key by Goertzel chroma (5 octaves from A2) correlated against
Krumhansl–Kessler major/minor profiles.

Verified on synthetic material: 120 BPM click track → 120 ± 2 BPM; a
C–E–G chord reads C major. The output is the `TrackAnalysis` contract the
planner consumes — every field optional, the ladder degrades on absence.

## The queue

Shuffle is an **edit**, not a playback mode: toggling it rearranges the
queue itself, playback stays sequential — the queue shows what plays, in
that order. The pre-shuffle order is kept so the toggle undoes exactly.
USER_QUEUE entries are never shuffled: they reflect intent and stay
pinned after the current track.
