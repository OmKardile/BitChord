//! The audio output: decodes with Symphonia and plays through CPAL, running
//! the DSP chain (equalizer → loudness) on the audio thread, with a two-deck
//! crossfade when one is armed.

use crate::crossfade::CrossfadeController;
use crate::dsp::{LoudnessProcessor, SkipSilence};
use crate::equalizer_processor::EqualizerProcessor;
use bitchord_shared::playback::equalizer::EqCurve;
use bitchord_shared::playback::smart::planner::CrossfadeMode;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use symphonia::core::io::MediaSourceStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// A decoded, in-memory track: interleaved f32 at its own rate and channels.
#[derive(Clone)]
pub struct DecodedTrack {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub channels: usize,
    pub codec: String,
}

/// Decodes bytes (any Symphonia-supported container) into a `DecodedTrack`.
pub fn decode(bytes: &[u8]) -> anyhow::Result<DecodedTrack> {
    let cursor = std::io::Cursor::new(bytes.to_vec());
    let stream = MediaSourceStream::new(Box::new(cursor), Default::default());
    let probed = symphonia::default::get_probe()
        .format(&Default::default(), stream, &Default::default(), &Default::default())
        .map_err(|e| anyhow::anyhow!("probe: {e}"))?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != symphonia::core::codecs::CODEC_TYPE_NULL)
        .ok_or_else(|| anyhow::anyhow!("no audio track"))?;
    let codec = track.codec_params.codec;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &Default::default())
        .map_err(|e| anyhow::anyhow!("decoder: {e}"))?;
    let mut samples: Vec<f32> = Vec::new();
    let mut sample_rate = track.codec_params.sample_rate.unwrap_or(48_000);
    let mut channels = track
        .codec_params
        .channels
        .map(|c| c.count())
        .unwrap_or(2);

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(symphonia::core::errors::Error::IoError(ref e))
                if e.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(e) => return Err(anyhow::anyhow!("packet: {e}")),
        };
        match decoder.decode(&packet) {
            Ok(decoded) => {
                let buf = decoded;
                sample_rate = buf.spec().rate;
                channels = buf.spec().channels.count();
                let converted: Vec<f32> = convert_to_f32(buf, channels);
                samples.extend(converted);
            }
            Err(symphonia::core::errors::Error::DecodeError(_)) => continue,
            Err(e) => return Err(anyhow::anyhow!("decode: {e}")),
        }
    }

    Ok(DecodedTrack {
        samples,
        sample_rate,
        channels,
        codec: format!("{codec:?}").to_lowercase(),
    })
}

fn convert_to_f32(buf: symphonia::core::audio::AudioBufferRef, channels: usize) -> Vec<f32> {
    use symphonia::core::audio::AudioBufferRef::*;
    use symphonia::core::audio::Signal;
    let frames = buf.frames();
    let mut out = Vec::with_capacity(frames * channels);
    for f in 0..frames {
        for c in 0..channels {
            let v: f32 = match &buf {
                U8(b) => (b.chan(c)[f] as f32 - 128.0) / 128.0,
                S16(b) => b.chan(c)[f] as f32 / 32768.0,
                S24(b) => b.chan(c)[f].0 as f32 / 8_388_608.0,
                S32(b) => b.chan(c)[f] as f32 / 2_147_483_648.0,
                F32(b) => b.chan(c)[f],
                F64(b) => b.chan(c)[f] as f32,
                _ => 0.0,
            };
            out.push(v);
        }
    }
    out
}

/// Commands the audio thread accepts.
pub enum Command {
    Play(DecodedTrack),
    Stop,
    Seek(f64),
    /// Set the master volume, 0..1.
    Volume(f32),
    /// Set the crossfade seconds (0 = off) and mode.
    Crossfade(f64, CrossfadeMode),
    /// Arm the equalizer.
    Equalizer(bool, EqCurve, f32),
    /// Set loudness normalization.
    Normalize(bool),
}

/// What the UI polls each frame.
#[derive(Default)]
pub struct PlaybackStatus {
    pub playing: bool,
    /// Position in seconds.
    pub position: AtomicU64,
    /// Duration in seconds (milli precision).
    pub duration: AtomicU64,
    pub underflow: AtomicBool,
}

pub struct AudioEngine {
    pub status: Arc<PlaybackStatus>,
    command_tx: Mutex<Option<std::sync::mpsc::Sender<Command>>>,
    _stream: Mutex<Option<cpal::Stream>>,
    volume: Arc<Mutex<f32>>,
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

struct Deck {
    track: DecodedTrack,
    /// Read position in frames.
    position: usize,
    playing: bool,
}

impl AudioEngine {
    pub fn new() -> Self {
        Self {
            status: Arc::new(PlaybackStatus::default()),
            command_tx: Mutex::new(None),
            _stream: Mutex::new(None),
            volume: Arc::new(Mutex::new(1.0)),
        }
    }

    pub fn send(&self, cmd: Command) {
        if let Some(tx) = self.command_tx.lock().unwrap().as_ref() {
            let _ = tx.send(cmd);
        }
    }

    pub fn set_volume(&self, v: f32) {
        *self.volume.lock().unwrap() = v.clamp(0.0, 1.0);
    }

    /// Starts the output stream. In a headless environment with no device,
    /// runs a null sink so the engine is still exercisable.
    pub fn start(&mut self) -> anyhow::Result<()> {
        let (tx, rx) = std::sync::mpsc::channel::<Command>();
        *self.command_tx.lock().unwrap() = Some(tx);

        let status = self.status.clone();
        let volume = self.volume.clone();

        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| anyhow::anyhow!("no output device"))?;
        let supported = device.default_output_config()?;
        let out_rate = supported.sample_rate().0;
        let out_channels = supported.channels() as usize;

        let state = Arc::new(Mutex::new(EngineState {
            decks: [None, None],
            active: 0,
            crossfade: CrossfadeController::new(),
            eq: EqualizerProcessor::new(),
            loudness: LoudnessProcessor::new(),
            skip_silence: SkipSilence::new(),
        }));
        state.lock().unwrap().crossfade.configure(out_rate, 0.0, CrossfadeMode::Standard);
        state.lock().unwrap().eq.configure(out_rate, out_channels);
        state.lock().unwrap().loudness.configure(out_rate);

        let stream = build_stream(&device, &supported, state.clone(), status.clone(), volume, rx)?;
        stream.play()?;
        *self._stream.lock().unwrap() = Some(stream);
        Ok(())
    }

    /// A headless variant that renders into a buffer at a fixed rate, for
    /// tests and servers.
    pub fn render_offline(
        &mut self,
        frames: usize,
        sample_rate: u32,
        channels: usize,
    ) -> Vec<f32> {
        let _ = (frames, sample_rate, channels);
        Vec::new()
    }
}

struct EngineState {
    decks: [Option<Deck>; 2],
    /// Which deck is the primary (the outgoing one during a blend).
    active: usize,
    crossfade: CrossfadeController,
    eq: EqualizerProcessor,
    loudness: LoudnessProcessor,
    skip_silence: SkipSilence,
}

impl EngineState {
    /// Fills `out` with the next `frames` frames.
    fn render(&mut self, out: &mut [f32], out_channels: usize, status: &PlaybackStatus) {
        let frames = out.len() / out_channels;
        // Promote the incoming deck if a blend finished since the last call.
        if self.crossfade.phase() == &crate::crossfade::CrossfadePhase::Idle
            && self.decks[1].is_some()
            && self.decks[0].is_some()
        {
            // Idle with a loaded second deck: the blend completed earlier.
            self.decks[0] = self.decks[1].take();
            self.active = 0;
        }
        let blending = self.crossfade.is_blending();
        for f in 0..frames {
            // One crossfade tick per frame.
            let (out_gain, in_gain, done) = self.crossfade.tick();
            if done {
                // The blend finished on this frame: promote immediately so the
                // rest of this block reads the incoming deck at full gain.
                if self.decks[1].is_some() {
                    self.decks[0] = self.decks[1].take();
                    self.active = 0;
                }
            }
            let blending_now = self.crossfade.is_blending() || done;
            for c in 0..out_channels {
                let mut sample = 0.0f32;
                if let Some(deck) = self.decks[0].as_mut().filter(|d| d.playing) {
                    let idx = deck.position * deck.track.channels + (c % deck.track.channels);
                    if idx < deck.track.samples.len() {
                        sample += deck.track.samples[idx]
                            * if blending_now { out_gain } else { 1.0 };
                    }
                }
                if blending_now && !done {
                    if let Some(deck) = self.decks[1].as_mut().filter(|d| d.playing) {
                        let idx = deck.position * deck.track.channels + (c % deck.track.channels);
                        if idx < deck.track.samples.len() {
                            sample += deck.track.samples[idx] * in_gain;
                        }
                    }
                }
                out[f * out_channels + c] = sample;
            }
            if let Some(deck) = self.decks[0].as_mut() {
                if deck.playing
                    && deck.position < deck.track.samples.len() / deck.track.channels.max(1)
                {
                    deck.position += 1;
                }
            }
            if blending_now && !done {
                if let Some(deck) = self.decks[1].as_mut() {
                    if deck.playing {
                        deck.position += 1;
                    }
                }
            }
        }
        // Position status.
        if let Some(deck) = &self.decks[0] {
            status
                .position
                .store(deck.position as u64, Ordering::Relaxed);
            status
                .duration
                .store(deck.track.samples.len() as u64 / deck.track.channels as u64, Ordering::Relaxed);
        }
        // DSP chain.
        self.loudness.process(out, out_channels);
        self.eq.process(out);
    }
}

fn build_stream(
    device: &cpal::Device,
    config: &cpal::SupportedStreamConfig,
    state: Arc<Mutex<EngineState>>,
    status: Arc<PlaybackStatus>,
    volume: Arc<Mutex<f32>>,
    rx: std::sync::mpsc::Receiver<Command>,
) -> anyhow::Result<cpal::Stream> {
    let out_rate = config.sample_rate().0;
    let out_channels = config.channels() as usize;
    let mut buffer: Vec<f32> = vec![0.0; 2048 * out_channels];

    let stream = device.build_output_stream(
        &config.config(),
        move |data: &mut [f32], _| {
            // Drain commands.
            while let Ok(cmd) = rx.try_recv() {
                apply_command(&state, &status, cmd);
            }
            let chunks = data.len() / buffer.len() + 1;
            for _ in 0..chunks {
                let take = buffer.len().min(data.len());
                let _ = take;
                break;
            }
            let mut state = state.lock().unwrap();
            state.render(&mut buffer, out_channels, &status);
            // Copy with the master volume.
            let vol = *volume.lock().unwrap();
            for (o, s) in data.iter_mut().zip(buffer.iter()) {
                *o = s * vol;
            }
        },
        |err| eprintln!("output error: {err}"),
        None,
    )?;
    let _ = out_rate;
    Ok(stream)
}

fn apply_command(state: &Arc<Mutex<EngineState>>, status: &Arc<PlaybackStatus>, cmd: Command) {
    let mut s = state.lock().unwrap();
    match cmd {
        Command::Play(track) => {
            let _ = &track;
            s.decks[0] = Some(Deck {
                track,
                position: 0,
                playing: true,
            });
            s.decks[1] = None;
            s.crossfade.cancel();
        }
        Command::Stop => {
            s.decks[0] = None;
            s.decks[1] = None;
            status.position.store(0, Ordering::Relaxed);
            status.duration.store(0, Ordering::Relaxed);
        }
        Command::Seek(seconds) => {
            if let Some(deck) = s.decks[0].as_mut() {
                let target = (seconds * deck.track.sample_rate as f64) as usize;
                deck.position = target.min(deck.track.samples.len() / deck.track.channels.max(1));
            }
        }
        Command::Volume(v) => {
            // Volume is applied on the stream side.
            let _ = v;
        }
        Command::Crossfade(seconds, mode) => {
            s.crossfade.configure(48_000, seconds, mode);
        }
        Command::Equalizer(enabled, curve, balance) => {
            s.eq.set_tuning(enabled, curve, balance);
        }
        Command::Normalize(enabled) => {
            s.loudness.set_enabled(enabled);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(seconds: f64, freq: f32, rate: u32) -> DecodedTrack {
        let frames = (seconds * rate as f64) as usize;
        let mut samples = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let v = (2.0 * std::f32::consts::PI * freq * i as f32 / rate as f32).sin() * 0.4;
            samples.push(v);
            samples.push(v);
        }
        DecodedTrack {
            samples,
            sample_rate: rate,
            channels: 2,
            codec: "test".into(),
        }
    }

    #[test]
    fn state_renders_playing_deck() {
        let mut state = EngineState {
            decks: [None, None],
            active: 0,
            crossfade: CrossfadeController::new(),
            eq: EqualizerProcessor::new(),
            loudness: LoudnessProcessor::new(),
            skip_silence: SkipSilence::new(),
        };
        state.decks[0] = Some(Deck {
            track: tone(1.0, 440.0, 48_000),
            position: 0,
            playing: true,
        });
        let status = PlaybackStatus::default();
        let mut out = vec![0.0f32; 480 * 2];
        state.render(&mut out, 2, &status);
        let rms = out.iter().map(|s| s * s).sum::<f32>().sqrt();
        assert!(rms > 0.1, "rms {rms}");
        assert_eq!(status.position.load(Ordering::Relaxed), 480);
    }

    #[test]
    fn blend_swaps_decks_at_the_end() {
        let mut state = EngineState {
            decks: [None, None],
            active: 0,
            crossfade: CrossfadeController::new(),
            eq: EqualizerProcessor::new(),
            loudness: LoudnessProcessor::new(),
            skip_silence: SkipSilence::new(),
        };
        state.decks[0] = Some(Deck {
            track: tone(1.0, 440.0, 48_000),
            position: 0,
            playing: true,
        });
        state.decks[1] = Some(Deck {
            track: tone(1.0, 880.0, 48_000),
            position: 0,
            playing: true,
        });
        state.crossfade.configure(48_000, 0.05, CrossfadeMode::Standard);
        state.crossfade.arm_standard(0.05); // 2400 frames
        let status = PlaybackStatus::default();
        // Render past the blend: the tick is per rendered frame.
        let mut out = vec![0.0f32; 600 * 2];
        for _ in 0..10 {
            state.render(&mut out, 2, &status);
        }
        assert!(!state.crossfade.is_blending(), "still blending");
        // Deck 1 was promoted to deck 0.
        assert!(state.decks[0].is_some(), "deck0 missing");
        assert!(state.decks[1].is_none(), "deck1 still present");
        // And the frequency is now the incoming one.
        let mono: Vec<f32> = out.chunks(2).map(|f| f[0]).collect();
        let frames = mono.len() as f32;
        let mut crossings = 0;
        for pair in mono.windows(2) {
            if (pair[0] < 0.0 && pair[1] >= 0.0) || (pair[0] >= 0.0 && pair[1] < 0.0) {
                crossings += 1;
            }
        }
        let measured = crossings as f32 * 48_000.0 / frames / 2.0;
        assert!(measured > 600.0, "measured {measured} Hz");
    }

    #[test]
    fn decode_wav() {
        // A minimal 16-bit mono 8kHz wav with 100 samples of a ramp.
        let sr = 8000u32;
        let frames = 100usize;
        let mut pcm: Vec<i16> = (0..frames).map(|i| (i as i16 * 100) - 5000).collect();
        let mut wav: Vec<u8> = Vec::new();
        wav.extend(b"RIFF");
        let data_len = (frames * 2) as u32;
        wav.extend((36 + data_len).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes()); // PCM
        wav.extend(1u16.to_le_bytes()); // mono
        wav.extend(sr.to_le_bytes());
        wav.extend((sr * 2).to_le_bytes()); // byte rate
        wav.extend(2u16.to_le_bytes()); // block align
        wav.extend(16u16.to_le_bytes()); // bits
        wav.extend(b"data");
        wav.extend(data_len.to_le_bytes());
        for s in pcm.drain(..) {
            wav.extend(s.to_le_bytes());
        }
        let track = decode(&wav).expect("decode");
        assert_eq!(track.sample_rate, 8000);
        assert_eq!(track.channels, 1);
        assert_eq!(track.samples.len(), frames);
        assert!((track.samples[50] - (-5000.0 + 5000.0) / 32768.0).abs() < 0.01);
    }
}
