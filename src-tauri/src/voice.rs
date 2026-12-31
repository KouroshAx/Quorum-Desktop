//! Voice messages: record the microphone (after the same noise suppression, gain and echo handling as live
//! voice) into an Ogg Opus file. Opus is what the call audio already uses, a minute is only a few hundred
//! kilobytes, and the web view plays Ogg Opus in a plain audio element.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc as std_mpsc, Arc};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::{anyhow, Result};
use audiopus::coder::Encoder;

use crate::audio::Shared;

/// Samples in one 20 ms packet at 48 kHz.
pub const FRAME: usize = 960;
/// Longest voice message.
pub const MAX_MS: u64 = 5 * 60 * 1000;
/// Packets per Ogg page (one second of audio).
const PACKETS_PER_PAGE: usize = 50;
/// The Opus encoder's delay at 48 kHz, which players skip at the start.
const PRE_SKIP: u16 = 312;

// ------------------------------------------------------------------ ogg

fn crc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    for (i, e) in t.iter_mut().enumerate() {
        let mut r = (i as u32) << 24;
        for _ in 0..8 {
            r = if r & 0x8000_0000 != 0 { (r << 1) ^ 0x04C1_1DB7 } else { r << 1 };
        }
        *e = r;
    }
    t
}

/// Writes an Ogg Opus stream (RFC 7845), one 20 ms packet at a time.
pub struct OggOpusWriter<W: Write> {
    w: W,
    crc: [u32; 256],
    serial: u32,
    seq: u32,
    samples: u64,
    packets: Vec<Vec<u8>>,
}

impl<W: Write> OggOpusWriter<W> {
    pub fn new(w: W) -> std::io::Result<Self> {
        let mut head = Vec::with_capacity(19);
        head.extend_from_slice(b"OpusHead");
        head.push(1); // version
        head.push(1); // channels
        head.extend_from_slice(&PRE_SKIP.to_le_bytes());
        head.extend_from_slice(&48_000u32.to_le_bytes());
        head.extend_from_slice(&0i16.to_le_bytes()); // output gain
        head.push(0); // channel mapping family
        let mut tags = Vec::new();
        tags.extend_from_slice(b"OpusTags");
        let vendor = b"Quorum";
        tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
        tags.extend_from_slice(vendor);
        tags.extend_from_slice(&0u32.to_le_bytes()); // no comments

        let mut me = Self { w, crc: crc_table(), serial: fastrand::u32(..), seq: 0, samples: 0, packets: Vec::new() };
        me.page(&[head], 0x02, 0)?; // beginning of stream
        me.page(&[tags], 0x00, 0)?;
        Ok(me)
    }

    /// Add one packet that covers `FRAME` samples.
    pub fn push(&mut self, packet: &[u8]) -> std::io::Result<()> {
        // A full page is written only when the next packet arrives, so the page that ends the stream is
        // never empty (players warn about an empty last page).
        if self.packets.len() >= PACKETS_PER_PAGE {
            self.flush(0x00)?;
        }
        self.packets.push(packet.to_vec());
        self.samples += FRAME as u64;
        Ok(())
    }

    /// Write what is left, mark the end of the stream and flush.
    pub fn finish(mut self) -> std::io::Result<W> {
        self.flush(0x04)?;
        self.w.flush()?;
        Ok(self.w)
    }

    fn flush(&mut self, kind: u8) -> std::io::Result<()> {
        let packets = std::mem::take(&mut self.packets);
        let granule = PRE_SKIP as u64 + self.samples;
        self.page(&packets, kind, granule)
    }

    fn page(&mut self, packets: &[Vec<u8>], kind: u8, granule: u64) -> std::io::Result<()> {
        // Each packet is cut into segments of 255 bytes; one shorter than 255 ends it.
        let mut table: Vec<u8> = Vec::new();
        for p in packets {
            let mut left = p.len();
            while left >= 255 {
                table.push(255);
                left -= 255;
            }
            table.push(left as u8);
        }
        // A page holds at most 255 segments. One second of speech is far below that.
        if table.len() > 255 {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "ogg page too large"));
        }
        let mut page = Vec::with_capacity(27 + table.len() + packets.iter().map(|p| p.len()).sum::<usize>());
        page.extend_from_slice(b"OggS");
        page.push(0);
        page.push(kind);
        page.extend_from_slice(&granule.to_le_bytes());
        page.extend_from_slice(&self.serial.to_le_bytes());
        page.extend_from_slice(&self.seq.to_le_bytes());
        page.extend_from_slice(&[0, 0, 0, 0]); // checksum, filled in below
        page.push(table.len() as u8);
        page.extend_from_slice(&table);
        for p in packets {
            page.extend_from_slice(p);
        }
        let mut crc = 0u32;
        for b in &page {
            crc = (crc << 8) ^ self.crc[(((crc >> 24) as u8) ^ b) as usize];
        }
        page[22..26].copy_from_slice(&crc.to_le_bytes());
        self.seq += 1;
        self.w.write_all(&page)
    }
}

// ------------------------------------------------------------- recorder

/// What a finished recording is.
#[derive(Debug, Clone)]
pub struct Recorded {
    pub path: PathBuf,
    pub duration_ms: u64,
    pub size: u64,
}

/// A recording in progress. The microphone signal reaches it through `Shared::voice_tap`.
pub struct Recorder {
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<Result<Recorded>>>,
}

/// `on_level` is called about ten times a second with the level (0.0 - 1.0) and the length so far in ms.
/// The recorder ends by itself at `MAX_MS` and then calls `on_limit`.
pub fn start(
    shared: Arc<Shared>, path: PathBuf, on_level: impl Fn(f32, u64) + Send + 'static, on_limit: impl Fn() + Send + 'static,
) -> Result<Recorder> {
    let mut encoder = Encoder::new(audiopus::SampleRate::Hz48000, audiopus::Channels::Mono, audiopus::Application::Voip)
        .map_err(|e| anyhow!("Could not create the Opus encoder: {e}"))?;
    let _ = encoder.set_bitrate(audiopus::Bitrate::BitsPerSecond(32_000));
    let _ = encoder.set_complexity(10);
    let file = File::create(&path).map_err(|e| anyhow!("Could not create {}: {e}", path.display()))?;
    let mut ogg = OggOpusWriter::new(BufWriter::new(file)).map_err(|e| anyhow!("Could not write the file: {e}"))?;

    let (tx, rx) = std_mpsc::channel::<Vec<f32>>();
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let path2 = path.clone();
    let join = std::thread::Builder::new().name("voice-record".into()).spawn(move || -> Result<Recorded> {
        let mut out = [0u8; 1500];
        let mut acc: Vec<f32> = Vec::new();
        let mut frames = 0u64;
        let mut since_report = 0u32;
        let mut peak = 0f32;
        loop {
            // Read the stop flag first: everything sent before it was set is already in the queue, so after
            // taking all of it nothing recorded is lost.
            let stopping = stop2.load(Ordering::Relaxed);
            let mut disconnected = false;
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(block) => acc.extend_from_slice(&block),
                Err(std_mpsc::RecvTimeoutError::Disconnected) => disconnected = true,
                Err(std_mpsc::RecvTimeoutError::Timeout) => {}
            }
            while let Ok(block) = rx.try_recv() {
                acc.extend_from_slice(&block);
            }
            while acc.len() >= FRAME {
                let chunk: Vec<f32> = acc.drain(..FRAME).collect();
                let rms = (chunk.iter().map(|s| s * s).sum::<f32>() / FRAME as f32).sqrt();
                peak = peak.max(rms);
                let len = encoder.encode_float(&chunk, &mut out).map_err(|e| anyhow!("Opus encoding failed: {e}"))?;
                ogg.push(&out[..len]).map_err(|e| anyhow!("Could not write the file: {e}"))?;
                frames += 1;
                since_report += 1;
                if since_report >= 5 {
                    since_report = 0;
                    on_level((peak * 4.0).min(1.0), frames * 20);
                    peak = 0.0;
                }
                if frames * 20 >= MAX_MS {
                    on_limit();
                    break;
                }
            }
            if stopping || disconnected || frames * 20 >= MAX_MS {
                break;
            }
        }
        ogg.finish().map_err(|e| anyhow!("Could not finish the file: {e}"))?;
        let size = std::fs::metadata(&path2).map(|m| m.len()).unwrap_or(0);
        Ok(Recorded { path: path2, duration_ms: frames * 20, size })
    })?;

    if let Ok(mut g) = shared.voice_tap.lock() {
        *g = Some(tx);
    }
    Ok(Recorder { shared, stop, join: Some(join) })
}

impl Recorder {
    /// End the recording and return the finished file.
    pub fn finish(mut self) -> Result<Recorded> {
        self.close_tap();
        self.stop.store(true, Ordering::Relaxed);
        match self.join.take() {
            Some(j) => j.join().map_err(|_| anyhow!("The recorder stopped unexpectedly"))?,
            None => Err(anyhow!("Not recording")),
        }
    }

    /// End the recording and delete the file.
    pub fn cancel(self) {
        if let Ok(r) = self.finish() {
            let _ = std::fs::remove_file(r.path);
        }
    }

    fn close_tap(&self) {
        if let Ok(mut g) = self.shared.voice_tap.lock() {
            *g = None;
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.close_tap();
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read the pages back and check the things a player relies on.
    fn parse(bytes: &[u8]) -> Vec<(u8, u64, Vec<Vec<u8>>)> {
        let crc = crc_table();
        let mut pages = Vec::new();
        let mut i = 0;
        let mut seq = 0u32;
        while i < bytes.len() {
            assert_eq!(&bytes[i..i + 4], b"OggS", "page {seq} does not start with OggS");
            let kind = bytes[i + 5];
            let granule = u64::from_le_bytes(bytes[i + 6..i + 14].try_into().unwrap());
            assert_eq!(u32::from_le_bytes(bytes[i + 18..i + 22].try_into().unwrap()), seq, "page numbers must count up");
            let stored = u32::from_le_bytes(bytes[i + 22..i + 26].try_into().unwrap());
            let n = bytes[i + 26] as usize;
            let table = &bytes[i + 27..i + 27 + n];
            let body_len: usize = table.iter().map(|&b| b as usize).sum();
            let end = i + 27 + n + body_len;
            let mut copy = bytes[i..end].to_vec();
            copy[22..26].copy_from_slice(&[0, 0, 0, 0]);
            let mut c = 0u32;
            for b in &copy {
                c = (c << 8) ^ crc[(((c >> 24) as u8) ^ b) as usize];
            }
            assert_eq!(c, stored, "checksum of page {seq} is wrong");
            let mut packets = Vec::new();
            let mut cur = Vec::new();
            let mut off = i + 27 + n;
            for &seg in table {
                cur.extend_from_slice(&bytes[off..off + seg as usize]);
                off += seg as usize;
                if seg < 255 {
                    packets.push(std::mem::take(&mut cur));
                }
            }
            pages.push((kind, granule, packets));
            seq += 1;
            i = end;
        }
        pages
    }

    #[test]
    fn the_ogg_structure_is_what_players_expect() {
        let mut w = OggOpusWriter::new(Vec::new()).unwrap();
        let big = vec![7u8; 600]; // longer than one segment
        for i in 0..120 {
            w.push(if i == 3 { &big } else { &[1, 2, 3, 4, 5] }).unwrap();
        }
        let bytes = w.finish().unwrap();
        let pages = parse(&bytes);
        assert_eq!(pages[0].0, 0x02, "first page is marked as the start");
        assert_eq!(&pages[0].2[0][..8], b"OpusHead");
        assert_eq!(&pages[1].2[0][..8], b"OpusTags");
        let last = pages.last().unwrap();
        assert_eq!(last.0 & 0x04, 0x04, "last page is marked as the end");
        assert_eq!(last.1, PRE_SKIP as u64 + 120 * FRAME as u64, "granule position counts all samples");
        let audio: usize = pages[2..].iter().map(|p| p.2.len()).sum();
        assert_eq!(audio, 120, "every packet must come back");
        assert!(pages[2].2.iter().any(|p| p.len() == 600), "a packet longer than 255 bytes must survive");
    }

    #[test]
    fn a_recording_comes_out_as_a_playable_file() {
        let shared = Arc::new(Shared::default());
        let path = std::env::temp_dir().join(format!("quorum-voice-test-{}.ogg", std::process::id()));
        let rec = start(shared.clone(), path.clone(), |_, _| {}, || {}).unwrap();
        // Feed one second of a 440 Hz tone the way the capture does: 20 ms blocks.
        let tx = shared.voice_tap.lock().unwrap().clone().unwrap();
        for b in 0..50 {
            let block: Vec<f32> = (0..FRAME).map(|i| ((b * FRAME + i) as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.3).collect();
            tx.send(block).unwrap();
        }
        let done = rec.finish().unwrap();
        assert_eq!(done.duration_ms, 1000);
        assert!(done.size > 1000 && done.size < 20_000, "a second of speech-grade audio is a few KB, got {}", done.size);
        assert!(shared.voice_tap.lock().unwrap().is_none(), "the microphone tap must be released");
        let pages = parse(&std::fs::read(&done.path).unwrap());
        assert_eq!(pages.iter().skip(2).map(|p| p.2.len()).sum::<usize>(), 50);
        println!("voice test file: {} ({} bytes)", done.path.display(), done.size);
    }
}
