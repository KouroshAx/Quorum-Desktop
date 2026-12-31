//! Screensharing (peer to peer).
//!
//! * `annexb`, `convert`, `signal`, `stun`, `net`, `manager`: everything that does not depend on the
//!   operating system. Tested on its own (including a real two-endpoint connection).
//! * `capture`, `encoder`, `audio_in`, `winsource`: Windows only (Graphics Capture, Media Foundation,
//!   WASAPI). Other systems can watch but not share.

// Much of this is only used by the Windows capture code, which is compiled out elsewhere.
#![cfg_attr(not(windows), allow(dead_code))]

pub mod annexb;
pub mod convert;
pub mod manager;
pub mod net;
pub mod relay;
pub mod signal;
pub mod stream;
pub mod stun;
pub mod transfer;
pub mod turn;

#[cfg(windows)]
pub mod audio_in;
#[cfg(windows)]
pub mod capture;
#[cfg(windows)]
pub mod encoder;
#[cfg(windows)]
pub mod winsource;

/// The platform's media source, if it can share at all.
pub fn platform_source() -> Option<manager::SourceFactory> {
    #[cfg(windows)]
    {
        Some(winsource::factory())
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Displays and windows that can be shared, as JSON for the interface.
pub fn list_sources() -> serde_json::Value {
    #[cfg(windows)]
    {
        serde_json::to_value(capture::list_sources()).unwrap_or_default()
    }
    #[cfg(not(windows))]
    {
        serde_json::json!({ "monitors": [], "windows": [] })
    }
}
