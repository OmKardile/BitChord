# Listen Together protocol (wire reference)

The server is the truth: it holds *a position and the server time that
position was true at*; every device computes "where should I be right
now" locally with its measured clock offset (NTP-style, smallest round
trip wins). A frame delayed 300 ms carries an anchor 300 ms older and
still lands exactly right.

## REST

| Method | Path | Notes |
|---|---|---|
| GET | `/` | service summary |
| GET | `/healthz` | liveness |
| GET | `/api/time` | `{serverMs}` — a first clock estimate before a socket exists |
| POST | `/api/parties` | create; body = identity (`userId`, `deviceId`, `displayName`, optional `avatarUrl`, `maxMembers` 2–10, `autoplayEnabled`) → `{code, token, you, party}` |
| POST | `/api/parties/{code}/join` | join; **Authorization: Bearer \<token\>** is the rejoin credential for an already-joined device |
| GET | `/api/parties/{code}` | full snapshot (bearer) |
| GET | `/api/parties/{code}/preview` | unauthenticated: who you'd join |
| POST | `/api/parties/{code}/leave` | give up the slot (bearer) |
| POST | `/api/presence` | open-app heartbeat `{id, platform: android|pc|browser, open}` |
| GET | `/api/stats/live` · `/badge.svg` | live counts + badge |
| GET | `/invite/{code}` | the frosted-glass invite page with deep links |

Errors: `401 unauthorized`, `404 no_such_party`, `409 party_full`,
`429 create_rate_limited`, `403 host_only`, `503 server_full`.

## WebSocket — `/ws/parties/{code}`

Token via `Authorization: Bearer` (native) or subprotocol
`bitchord.v1, bitchord.token.<token>` (browser). Browser origins must be
in `JAM_ALLOWED_ORIGINS`.

Client → server:

```jsonc
{"type":"ping","clientMs":1757630000000}
{"type":"sync"} / {"type":"syncQueue"}
{"type":"report","positionMs":42210,"isPlaying":true}      // logged, never obeyed
{"type":"control","action":"play"|"pause"|"seek"|"setTrack"|"setQueue"|
  "queueAdd"|"queueRemove"|"queueClear"|"queueMove"|"next"|"previous"|
  "setAutoplay"|"setMaxMembers"|"setHostOnlyControl"|"kick", ...}
```

Server → client: `welcome` (you + snapshot), `pong` (clientMs + serverMs),
`state` (`seq` monotonic — a frame whose seq isn't greater is dropped),
`queue` (travels on its own `queueSeq`), `members` (with `maxMembers`,
`hostOnlyControl`), `activity`, `error`, `bye` (`left` | `kicked`).

`hostOnlyControl` restricts every playback/queue action to the host —
enforced server-side, not by hiding buttons.

A track is `{videoId, title, artist, thumbnailUrl?, durationMs?,
fromAutoplay}` — enough to show and sync, never how each device gets its
audio. Two people can be on different sources at different bitrates and
still be in the same place in the same song.

## Clock math

```
serverNow  = deviceNow + clockOffset        // measured per ping, min-RTT sample
playhead   = positionMs + max(0, serverNow - anchorMs)   while playing
playhead   = positionMs                                  while paused
```

Play and seek anchor `JAM_PLAY_LEAD_MS` (350 ms) into the future so every
device aims at one common instant and has time to buffer.
