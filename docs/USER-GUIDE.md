# BitChord user guide

## The player

- Click the **artwork** in the bar to open the full player; click the
  sleeve there to play/pause; the clock glyph toggles the synced lyrics.
- **Up Next** (the ⏭ glyph in the bar) opens the queue drawer: ⭐ marks
  songs you queued by hand, ▶ context, ∞ autoplay radio. Click any row to
  jump to it.
- Shuffle **rearranges the queue** (and toggling again restores the exact
  order); songs you queued by hand stay pinned at the front, always.
- The scrubber seeks; volume is a live slider.

## Sleep timer

Settings → Playback: presets (15/30/45/60 min), custom up to 12 h, or
**end of track**. The last 30 seconds fade the volume to zero. "End of
track" is an event, not a countdown, so seeks and crossfades can't make
it wrong.

## Listen Together

1. Start a party — you get a six-character code and an invite link
   (`…/invite/CODE`).
2. Share it. Up to five devices join; anyone can drive the music.
3. Sync is anchored to the server's clock: pausing on one phone lands on
   the same instant on all of them, wherever their networks put them.

Host tools: raise the cap (2–10), lock controls to yourself, kick. The
server holds no grudge — a kicked device can rejoin — but its client can
refuse for 24 h.

## Analyzer CLI

```bash
bitchord-tools analyze ~/music/track.flac
# → { "bpm": 174.2, "key": "A minor", "beatConfidence": 0.61, ... }
bitchord-tools code  o1iIl      # → 01111 (misreadings forgiven)
bitchord-tools invite ABC234    # → https://…/invite/ABC234
```

## Keyboard (TV build)

← → ↑ ↓ move focus, Enter/OK toggles play on the focused card.

## Where things are

| Setting | Path |
|---|---|
| Crossfade, speed, skip silence, normalization | Settings → Playback |
| EQ (sliders or tone pad) | Settings → Playback |
| Stats for nerds (codec/bitrate) | Settings → Playback, then the player |
| Scrobbling, Discord | Settings → Integrations / Discord |
| Wi-Fi vs mobile quality ceilings | Settings → Audio Quality |
