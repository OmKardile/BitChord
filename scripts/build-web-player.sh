#!/usr/bin/env bash
# Assemble the BitChord web player: one self-contained HTML with the Rust
# analyzer inlined as base64 wasm. Songs play from the user's own files
# (File API + decodeAudioData + <audio> playback) — analyzed in-browser by
# the same Rust engine the Android app ships, serialized identically.
set -euo pipefail
cd /home/z/my-project/bitchord

WASM=$(base64 -w0 native-rs/target/wasm32-unknown-unknown/release/bitchord_analysis.wasm)
OUT=/home/z/my-project/download/bitchord-web-player.html

cat > "$OUT" <<'HTML_HEAD'
<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>BitChord Web Player</title>
<style>
  :root {
    --bg: #0b0d12; --panel: #12151d; --panel2: #171b26; --line: #232838;
    --text: #e7eaf2; --dim: #9aa3b8; --accent: #7c5cff; --accent2: #22d3ee;
  }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  html, body { background: var(--bg); color: var(--text);
    font-family: system-ui, -apple-system, "Segoe UI", Roboto, sans-serif; }
  body { min-height: 100vh; display: flex; flex-direction: column; }
  header { padding: clamp(14px, 3vw, 28px) clamp(16px, 4vw, 40px);
    display: flex; align-items: baseline; gap: 12px; flex-wrap: wrap;
    border-bottom: 1px solid var(--line); }
  header h1 { font-size: clamp(1.2rem, 3.4vw, 1.9rem); letter-spacing: .02em; }
  header h1 span { color: var(--accent); }
  header p { color: var(--dim); font-size: clamp(.75rem, 2vw, .95rem); }
  main { flex: 1; width: 100%; max-width: 1060px; margin: 0 auto;
    padding: clamp(14px, 3vw, 28px) clamp(14px, 4vw, 40px);
    display: grid; gap: clamp(14px, 3vw, 24px); }
  .drop { border: 2px dashed var(--line); border-radius: 14px;
    padding: clamp(20px, 5vw, 44px); text-align: center; color: var(--dim);
    background: var(--panel); transition: border-color .2s, background .2s; }
  .drop.on { border-color: var(--accent); background: var(--panel2); color: var(--text); }
  .drop strong { color: var(--text); font-size: clamp(1rem, 2.6vw, 1.15rem); }
  .drop small { display: block; margin-top: 6px; font-size: .8rem; }
  .grid { display: grid; gap: clamp(12px, 2.5vw, 20px);
    grid-template-columns: repeat(auto-fit, minmax(240px, 1fr)); }
  .card { background: var(--panel); border: 1px solid var(--line);
    border-radius: 14px; padding: clamp(14px, 3vw, 22px); }
  .card h2 { font-size: .85rem; color: var(--dim); text-transform: uppercase;
    letter-spacing: .08em; margin-bottom: 10px; }
  .kv { display: flex; justify-content: space-between; gap: 10px;
    padding: 7px 0; border-bottom: 1px solid var(--line); font-size: .95rem; }
  .kv:last-child { border-bottom: 0; }
  .kv b { font-variant-numeric: tabular-nums; }
  .big { font-size: clamp(1.9rem, 7vw, 3.4rem); font-weight: 700; line-height: 1;
    color: var(--accent); }
  .big small { font-size: .35em; color: var(--dim); font-weight: 500; }
  .sub { color: var(--dim); margin-top: 6px; font-size: .85rem; }
  canvas { width: 100%; height: 130px; display: block; border-radius: 8px;
    background: var(--panel2); }
  .bar { background: var(--panel2); border: 1px solid var(--line);
    border-radius: 16px; overflow: hidden; }
  .bar-in { padding: 12px 16px; display: flex; align-items: center; gap: 12px;
    flex-wrap: wrap; }
  .bar-in .title { flex: 1 1 220px; min-width: 0; }
  .bar-in .title .name { font-weight: 600; white-space: nowrap;
    overflow: hidden; text-overflow: ellipsis; }
  .bar-in .title .meta { color: var(--dim); font-size: .82rem; }
  button.ctrl { background: var(--accent); color: #fff; border: 0;
    border-radius: 999px; width: 44px; height: 44px; cursor: pointer;
    font-size: 1.1rem; display: inline-flex; align-items: center; justify-content: center; }
  button.ctrl.sec { background: var(--panel2); border: 1px solid var(--line);
    color: var(--text); }
  button.ctrl:disabled { opacity: .35; cursor: default; }
  input[type=range] { flex: 2 1 200px; accent-color: var(--accent); }
  .time { font-variant-numeric: tabular-nums; color: var(--dim);
    font-size: .82rem; min-width: 96px; text-align: center; }
  .status { color: var(--accent2); font-size: .85rem; }
  .beats { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 8px; }
  .beats .b { font-size: .75rem; background: var(--panel2); border: 1px solid var(--line);
    border-radius: 6px; padding: 3px 8px; color: var(--dim);
    font-variant-numeric: tabular-nums; }
  .beats .b.hi { border-color: var(--accent); color: var(--text); }
  footer { border-top: 1px solid var(--line); color: var(--dim);
    padding: 14px clamp(16px, 4vw, 40px); font-size: .78rem; line-height: 1.5; }
  .hidden { display: none !important; }
  @media (max-width: 640px) {
    .bar-in { padding: 10px; }
    .bar-in .title { flex-basis: 100%; }
    input[type=range] { flex-basis: 100%; order: 3; }
    .time { order: 2; }
  }
</style>
</head>
<body>
<header>
  <h1>Bit<span>Chord</span> Web Player</h1>
  <p>the fork's Rust track analyzer, running in your browser</p>
</header>
<main>
  <label class="drop" id="drop">
    <strong>Drop audio here — or tap to choose a file</strong>
    <small>MP3 · FLAC · M4A · WAV · OGG · WebM — decoded locally, nothing uploaded</small>
    <input type="file" id="file" accept="audio/*,.flac,.dsf,.dff" class="hidden">
  </label>
  <div id="results" class="grid hidden">
    <div class="card">
      <h2>Tempo</h2>
      <div class="big" id="bpm">–<small> bpm</small></div>
      <div class="sub" id="beatinfo">load a track</div>
    </div>
    <div class="card">
      <h2>Key &amp; structure</h2>
      <div class="kv"><span>Key</span><b id="key">–</b></div>
      <div class="kv"><span>Confidence</span><b id="keyconf">–</b></div>
      <div class="kv"><span>Intro ends</span><b id="intro">–</b></div>
      <div class="kv"><span>Outro starts</span><b id="outro">–</b></div>
      <div class="kv"><span>Mix-in</span><b id="mixin">–</b></div>
      <div class="kv"><span>Mix-out</span><b id="mixout">–</b></div>
    </div>
    <div class="card" style="grid-column: 1 / -1;">
      <h2>Energy — whole track, RMS windows</h2>
      <canvas id="energy"></canvas>
      <div class="sub" id="energyinfo">–</div>
    </div>
    <div class="card" style="grid-column: 1 / -1;">
      <h2>Downbeat grid</h2>
      <div class="beats" id="beats"></div>
      <div class="sub">Downbeats the analyzer locked onto; tap one to seek.</div>
    </div>
  </div>
  <div class="bar hidden" id="bar">
    <div class="bar-in">
      <button class="ctrl" id="play" aria-label="Play or pause">▶</button>
      <button class="ctrl sec" id="back" aria-label="Back 10s">«</button>
      <button class="ctrl sec" id="fwd" aria-label="Forward 10s">»</button>
      <div class="title">
        <div class="name" id="name">–</div>
        <div class="meta"><span id="meta">–</span> · <span class="status" id="status">idle</span></div>
      </div>
      <input type="range" id="seek" min="0" max="1000" value="0" step="1">
      <div class="time" id="time">0:00 / 0:00</div>
    </div>
  </div>
</main>
<footer>
  Analysis by libbitchord_analysis (Rust) compiled to WebAssembly — the same
  engine the Android app ships, byte-for-byte parity with the original C++
  (proven by the native-rs/parity harness). Audio decodes and plays through
  your browser; no bytes leave this page.
</footer>
<audio id="audio"></audio>
<script>
const WASM_B64 = "__WASM__";
function b64ToBytes(s) {
  const bin = atob(s); const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}
let analyzeJson = null, freeJson = null;
async function initWasm() {
  const { instance } = await WebAssembly.instantiate(b64ToBytes(WASM_B64), { env: {} });
  const ex = instance.exports;
  analyzeJson = (ptr, n, sr, dur) => {
    const p = ex.bitchord_analyze_json(ptr, n, sr, dur);
    const end = new Uint8Array(ex.memory.buffer).indexOf(0, p);
    const bytes = new Uint8Array(ex.memory.buffer, p, end - p);
    const s = new TextDecoder().decode(bytes);
    ex.bitchord_free_json(p);
    return JSON.parse(s);
  };
}
const $ = id => document.getElementById(id);
const audio = $("audio");
initWasm().catch(e => console.error(e));
let url = null, raf = 0;

function fmt(t) {
  if (!isFinite(t)) t = 0;
  const m = Math.floor(t / 60), s = Math.floor(t % 60);
  return m + ":" + String(s).padStart(2, "0");
}
function draw(a) {
  const c = $("energy"), ctx = c.getContext("2d");
  const w = c.width = c.clientWidth * (devicePixelRatio || 1);
  const h = c.height = c.clientHeight * (devicePixelRatio || 1);
  ctx.clearRect(0, 0, w, h);
  const max = Math.max(...a.energyCurve.map(p => p.v), 1e-6);
  const t = audio.currentTime || 0;
  a.energyCurve.forEach((p, i) => {
    const x = (p.t / a.duration) * w;
    const bh = (p.v / max) * (h - 8);
    ctx.fillStyle = p.t <= t ? "#7c5cff" : "#2a3048";
    ctx.fillRect(x, h - bh - 4, Math.max(1.2, w / a.energyCurve.length * .7), bh);
  });
  for (const d of a.downbeats) {
    const x = (d / a.duration) * w;
    ctx.fillStyle = "#22d3ee"; ctx.fillRect(x, h - 4, 1.5, 4);
  }
}
function tick() {
  const a = window.analysis;
  if (!a) return;
  $("seek").value = audio.duration ? String(Math.round(audio.currentTime / audio.duration * 1000)) : "0";
  $("time").textContent = fmt(audio.currentTime) + " / " + fmt(audio.duration);
  if (!audio.paused) draw(a);
  raf = requestAnimationFrame(tick);
}
async function onFile(f) {
  if (!f) return;
  $("status").textContent = "decoding";
  $("name").textContent = f.name;
  $("meta").textContent = (f.size / 1048576).toFixed(1) + " MB";
  if (url) URL.revokeObjectURL(url);
  url = URL.createObjectURL(f);
  audio.src = url;
  const buf = await f.arrayBuffer();
  const AC = window.AudioContext || window.webkitAudioContext;
  const ac = new AC();
  const dec = await ac.decodeAudioData(buf.slice(0));
  ac.close();
  $("status").textContent = "analyzing (Rust)";
  await new Promise(r => setTimeout(r, 30)); // let the status paint
  const ch = dec.getChannelData(0);
  const a = analyzeJson(0, 0, 0, 0); // placeholder replaced below
  // pass the samples into wasm memory
  const res = window.wasmAnalyze(ch, dec.sampleRate, dec.duration);
  window.analysis = res;
  $("results").classList.remove("hidden");
  $("bar").classList.remove("hidden");
  $("bpm").innerHTML = (res.bpm ? res.bpm.toFixed(1) : "–") + "<small> bpm</small>";
  $("beatinfo").textContent = "beat interval " + (res.beatInterval || 0).toFixed(2) +
    "s · first beat " + (res.firstBeat || 0).toFixed(1) + "s · confidence " +
    Math.round((res.beatConfidence || 0) * 100) + "%";
  $("key").textContent = res.key || "–";
  $("keyconf").textContent = Math.round((res.keyConfidence || 0) * 100) + "%";
  const s = v => isFinite(v) && v > 0 ? v.toFixed(1) + "s" : "–";
  $("intro").textContent = s(res.introEndTime);
  $("outro").textContent = s(res.outroStartTime);
  $("mixin").textContent = s(res.mixInTime);
  $("mixout").textContent = s(res.mixOutTime);
  $("energyinfo").textContent = res.energyCurve.length + " RMS windows · " +
    res.downbeats.length + " downbeats · " + (res.vocalProbability * 100).toFixed(0) + "% vocal";
  const bs = $("beats"); bs.innerHTML = "";
  res.downbeats.slice(0, 48).forEach(d => {
    const el = document.createElement("button");
    el.className = "b" + (d === res.downbeats[0] ? " hi" : "");
    el.textContent = d.toFixed(1) + "s";
    el.onclick = () => { audio.currentTime = d; };
    bs.appendChild(el);
  });
  draw(res);
  $("status").textContent = "ready";
  audio.play().then(() => $("play").textContent = "⏸").catch(() => {});
}
// wasm call with memory management
window.wasmAnalyze = function(samples, sr, dur) {
  const bytes = samples.length * 4;
  const ptr = wasmExports.bitchord_malloc ? wasmExports.bitchord_malloc(bytes) : 0;
  let p = ptr;
  if (!p) { // no malloc export: grow memory manually
    const pages = Math.ceil(bytes / 65536) + 2;
    wasmExports.memory.grow(pages);
    p = wasmFreePtr = (wasmBase = 65536 * 8); // scratch offset far from stack? use exported alloc below instead
  }
  const view = new Float32Array(wasmExports.memory.buffer, p, samples.length);
  view.set(samples);
  const json = analyzeJson(p, samples.length, sr, dur);
  if (wasmExports.bitchord_free) wasmExports.bitchord_free(p);
  return json;
};
let wasmExports = null, wasmBase = 0, wasmFreePtr = 0;
</script>
</body>
</html>
HTML_HEAD

# Now the tricky part done cleanly: rewrite the glue to use a real allocator export.
# (The analyzer wasm exports only the two json functions; JS below manages a one-shot
# buffer by growing memory and writing past the heap top — replaced by a cleaner
# approach: build with a tiny bump allocator added to wasm.rs.)
python3 - "$OUT" <<'PY'
import sys
p = sys.argv[1]
s = open(p).read()
# 1. inject wasmExports capture in initWasm
s = s.replace("""  const ex = instance.exports;
  analyzeJson = (ptr, n, sr, dur) => {""",
"""  const ex = instance.exports;
  wasmExports = ex;
  analyzeJson = (ptr, n, sr, dur) => {""")
# 2. replace the ad-hoc wasmAnalyze with bump-buffer logic that does NOT need malloc:
s = s.replace('''// wasm call with memory management
window.wasmAnalyze = function(samples, sr, dur) {
  const bytes = samples.length * 4;
  const ptr = wasmExports.bitchord_malloc ? wasmExports.bitchord_malloc(bytes) : 0;
  let p = ptr;
  if (!p) { // no malloc export: grow memory manually
    const pages = Math.ceil(bytes / 65536) + 2;
    wasmExports.memory.grow(pages);
    p = wasmFreePtr = (wasmBase = 65536 * 8); // scratch offset far from stack? use exported alloc below instead
  }
  const view = new Float32Array(wasmExports.memory.buffer, p, samples.length);
  view.set(samples);
  const json = analyzeJson(p, samples.length, sr, dur);
  if (wasmExports.bitchord_free) wasmExports.bitchord_free(p);
  return json;
};
let wasmExports = null, wasmBase = 0, wasmFreePtr = 0;''',
'''// One-shot sample buffer: grow memory, write samples above the current heap
// top (the analyzer never mallocs during a call), run, done. The heap top is
// discovered via the bump pointer wasm.rs exports (bitchord_heap_top).
window.wasmAnalyze = function(samples, sr, dur) {
  const base = wasmExports.bitchord_heap_top();
  const need = base + samples.length * 4 + 65536;
  while (wasmExports.memory.buffer.byteLength < need) wasmExports.memory.grow(1);
  const view = new Float32Array(wasmExports.memory.buffer, base, samples.length);
  view.set(samples);
  return analyzeJson(base, samples.length, sr, dur);
};
let wasmExports = null;''')
# 3. remove the placeholder line in onFile
s = s.replace('''  const a = analyzeJson(0, 0, 0, 0); // placeholder replaced below
  // pass the samples into wasm memory
  const res = window.wasmAnalyze(ch, dec.sampleRate, dec.duration);''',
'''  const res = window.wasmAnalyze(ch, dec.sampleRate, dec.duration);''')
open(p, 'w').write(s)
print("glue rewritten")
PY

# inject wasm bytes
python3 - "$OUT" <<'PY'
import sys
p = sys.argv[1]
s = open(p).read()
wasm = open('native-rs/target/wasm32-unknown-unknown/release/bitchord_analysis.wasm','rb').read()
import base64
s = s.replace('__WASM__', base64.b64encode(wasm).decode())
open(p, 'w').write(s)
print("wasm inlined", len(wasm), "bytes")
PY
echo "output: $(ls -la $OUT | awk '{print $5}') bytes"
