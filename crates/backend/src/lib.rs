//! The BitChord Listen Together party server, ported one-for-one from the Go
//! `backend/` module: six-character codes, up to five signed-in devices per
//! party, a WebSocket per device, no database.
//!
//! How devices stay in time: the server holds *a position and the server time
//! that position was true at*. Each device knows its own offset from that
//! clock (NTP-style, see `bitchord_shared::ServerClock`), so it can answer
//! "where should I be right now" locally. A delayed frame carries an anchor
//! that is correspondingly further in the past, so it still lands the device
//! in exactly the right place.

pub mod clock;
pub mod codes;
pub mod config;
pub mod hub;
pub mod party;
pub mod presence;
pub mod routes;
pub mod state;
pub mod app_shims;
