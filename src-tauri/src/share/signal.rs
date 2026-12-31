//! Signaling for screensharing. The TeamSpeak server carries these little messages between clients as
//! "plugin commands"; it never sees the video. Everything here is plain data, so it can be tested alone.

use std::io::{Read, Write};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::{Deserialize, Serialize};

/// Name of the plugin command. The version is part of the name so a future incompatible change is simply
/// ignored by older clients instead of being misread.
pub const PLUGIN_NAME: &str = "quorum.share.v1";

/// Characters of base64 per message. TeamSpeak escapes some characters and has size limits per command,
/// so a session description (a few KB) is split into pieces of this size.
const CHUNK: usize = 600;
/// Most pieces accepted for one description.
const MAX_CHUNKS: u32 = 24;
/// Largest session description accepted after decompression.
const MAX_SDP: u64 = 64 * 1024;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum Msg {
    /// "I am sharing" (sent to the channel every few seconds and when someone arrives).
    Ann { sid: String, title: String, audio: bool, w: u32, h: u32, fps: u32 },
    /// "I stopped sharing."
    End { sid: String },
    /// Viewer to sharer: "I want to watch."
    Watch { sid: String },
    /// Viewer to sharer: "I stopped watching."
    Leave { sid: String },
    /// Sharer to viewer: "no room."
    Busy { sid: String },
    /// Sharer to viewer: piece of the offer.
    Offer { sid: String, n: u32, of: u32, d: String },
    /// Viewer to sharer: piece of the answer.
    Answer { sid: String, n: u32, of: u32, d: String },
}

impl Msg {
    pub fn to_data(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn from_data(data: &str) -> Option<Msg> {
        serde_json::from_str(data).ok()
    }
}

/// Keep titles short and free of control characters.
pub fn clean_title(t: &str) -> String {
    t.chars().filter(|c| !c.is_control()).take(80).collect()
}

/// Compress a session description and cut it into pieces that fit in plugin commands.
pub fn encode_sdp(sdp: &str) -> Vec<String> {
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    let _ = z.write_all(sdp.as_bytes());
    let packed = z.finish().unwrap_or_default();
    let b64 = URL_SAFE_NO_PAD.encode(packed);
    b64.as_bytes().chunks(CHUNK).map(|c| String::from_utf8_lossy(c).into_owned()).collect()
}

/// Collects the pieces of one description, in any order.
#[derive(Default)]
pub struct Assembler {
    parts: Vec<Option<String>>,
}

impl Assembler {
    /// Add a piece. Returns the finished description once every piece has arrived.
    pub fn push(&mut self, n: u32, of: u32, d: String) -> Option<Result<String, String>> {
        if of == 0 || of > MAX_CHUNKS || n >= of {
            return Some(Err("bad piece numbers".into()));
        }
        if self.parts.len() != of as usize {
            self.parts = vec![None; of as usize];
        }
        self.parts[n as usize] = Some(d);
        if self.parts.iter().any(|p| p.is_none()) {
            return None;
        }
        let joined: String = self.parts.iter().flatten().map(|s| s.as_str()).collect();
        self.parts.clear();
        Some(decode(&joined))
    }
}

fn decode(b64: &str) -> Result<String, String> {
    let packed = URL_SAFE_NO_PAD.decode(b64).map_err(|e| format!("bad encoding: {e}"))?;
    let mut out = String::new();
    flate2::read::ZlibDecoder::new(&packed[..])
        .take(MAX_SDP)
        .read_to_string(&mut out)
        .map_err(|e| format!("bad data: {e}"))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_sdp() -> String {
        let mut s = String::from("v=0\r\no=- 123 2 IN IP4 127.0.0.1\r\ns=-\r\nt=0 0\r\n");
        for i in 0..60 {
            s.push_str(&format!("a=candidate:{i} 1 udp 2130706431 192.168.1.{i} {} typ host\r\n", 40000 + i * 7));
            s.push_str(&format!("a=fmtp:{i} level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e0{i:02x}\r\n"));
        }
        s
    }

    #[test]
    fn messages_round_trip() {
        let m = Msg::Ann { sid: "ab12".into(), title: "Game \"quoted\" ; | title".into(), audio: true, w: 1920, h: 1080, fps: 30 };
        assert_eq!(Msg::from_data(&m.to_data()), Some(m));
        assert_eq!(Msg::from_data("not json"), None);
        assert_eq!(Msg::from_data("{\"t\":\"unknown\"}"), None);
    }

    #[test]
    fn sdp_round_trips_in_any_order() {
        let sdp = fake_sdp();
        let chunks = encode_sdp(&sdp);
        assert!(chunks.len() > 1, "should need several pieces, got {}", chunks.len());
        assert!(chunks.iter().all(|c| c.len() <= CHUNK));
        let of = chunks.len() as u32;
        let mut a = Assembler::default();
        let mut result = None;
        for (i, c) in chunks.iter().enumerate().rev() {
            result = a.push(i as u32, of, c.clone());
        }
        assert_eq!(result.unwrap().unwrap(), sdp);
    }

    #[test]
    fn rejects_garbage() {
        let mut a = Assembler::default();
        assert!(a.push(5, 3, "x".into()).unwrap().is_err());
        assert!(a.push(0, 1000, "x".into()).unwrap().is_err());
        assert!(a.push(0, 1, "!!!not base64!!!".into()).unwrap().is_err());
    }

    #[test]
    fn titles_are_cleaned() {
        assert_eq!(clean_title("a\u{0}b\nc"), "abc");
        assert_eq!(clean_title(&"x".repeat(200)).len(), 80);
    }
}
