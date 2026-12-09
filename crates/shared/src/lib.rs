//! BitChord shared core, ported from the Kotlin `shared` module.
//!
//! Everything here is platform-independent: the data model the app and the web
//! player share, the party (Listen Together) wire protocol spoken with the
//! backend, the NTP-style server clock, and the pure playback planning code
//! (transition planner, equalizer curve, peak limiter, loop mix).

pub mod model;
pub mod party;
pub mod server_clock;
pub mod playback {
    pub mod equalizer;
    pub mod limiter;
    pub mod automix_visual;
    pub mod smart {
        pub mod analysis;
        pub mod policy;
        pub mod planner;
        pub mod loop_mix;
    }
    pub mod settings;
}

pub use model::*;
pub use server_clock::ServerClock;
