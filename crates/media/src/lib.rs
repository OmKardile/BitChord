//! The BitChord media engine, ported from the Android `playback/` package
//! and the native C++ DSP: the DSP chain (equalizer, limiter, loudness),
//! standard and smart crossfade, the sleep timer, the queue coordinator with
//! its edit-as-shuffle model, a WSOLA time-stretcher, the beat analyzer, and
//! a CPAL output stream that runs the whole chain on the audio thread.

pub mod analyzer;
pub mod crossfade;
pub mod dsp;
pub mod equalizer_processor;
pub mod output;
pub mod queue;
pub mod sleep_timer;
pub mod stream_stats;
pub mod wsola;

pub use crossfade::*;
pub use queue::{QueueCoordinator, RepeatMode};
pub use sleep_timer::SleepTimer;
