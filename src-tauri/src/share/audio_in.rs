//! The sound of the shared computer, for the stream. It captures everything the system plays *except*
//! Quorum itself (Windows can include or exclude one program and its child processes). That matters:
//! Quorum's own output is the other people's voices, which the viewers already hear in the call, and the
//! other viewers' stream audio, which would otherwise loop back.
//!
//! Needs a recent Windows (10 version 2004 or later). If it is not available the stream goes out without
//! sound and the sharer is told.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use audiopus::coder::Encoder;
use audiopus::{Application, Bitrate, Channels, SampleRate};
use wasapi::{initialize_mta, AudioClient, Direction, SampleType, StreamMode, WaveFormat};

use super::manager::SourceCtl;
use super::net::{AudioPacket, Fanout};

const FRAME: usize = 960; // 20 ms at 48 kHz

/// Start capturing. Returns once the capture is running (or has failed).
pub fn start(ctl: SourceCtl, fanout: Arc<Fanout>) -> Result<JoinHandle<()>> {
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
    let handle = std::thread::Builder::new().name("share-audio".into()).spawn(move || {
        let setup = (|| -> Result<_> {
            let _ = initialize_mta();
            // Everything except this program (and the WebView processes it started).
            let mut client = AudioClient::new_application_loopback_client(std::process::id(), false)
                .map_err(|e| anyhow!("System audio capture is not available on this version of Windows ({e})"))?;
            let format = WaveFormat::new(32, 32, SampleType::Float, 48_000, 2, None);
            let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 0 };
            client
                .initialize_client(&format, Direction::Capture, mode, None)
                .map_err(|e| anyhow!("Could not start system audio capture ({e})"))?;
            let event = client.set_get_eventhandle().map_err(|e| anyhow!("audio event: {e}"))?;
            let capture = client.get_audiocaptureclient().map_err(|e| anyhow!("audio capture client: {e}"))?;
            client.start_stream().map_err(|e| anyhow!("Could not start the audio stream ({e})"))?;
            let mut enc = Encoder::new(SampleRate::Hz48000, Channels::Stereo, Application::Audio)
                .map_err(|e| anyhow!("Opus encoder: {e}"))?;
            let _ = enc.set_bitrate(Bitrate::BitsPerSecond(128_000));
            Ok((client, event, capture, enc))
        })();
        let (client, event, capture, enc) = match setup {
            Ok(v) => {
                let _ = ready_tx.send(Ok(()));
                v
            }
            Err(e) => {
                let _ = ready_tx.send(Err(e.to_string()));
                return;
            }
        };

        let t0 = Instant::now();
        let mut raw: VecDeque<u8> = VecDeque::new();
        let mut pcm: Vec<f32> = Vec::with_capacity(FRAME * 4);
        let mut sent_samples: u64 = 0;
        let mut out = vec![0u8; 4000];
        while !ctl.stop.load(Ordering::Relaxed) {
            if event.wait_for_event(100).is_err() {
                continue; // nothing playing right now
            }
            if capture.read_from_device_to_deque(&mut raw).is_err() {
                break;
            }
            // 8 bytes per frame: two little-endian f32 samples.
            while raw.len() >= 8 {
                let mut b = [0u8; 4];
                for x in b.iter_mut() {
                    *x = raw.pop_front().unwrap_or(0);
                }
                pcm.push(f32::from_le_bytes(b));
                for x in b.iter_mut() {
                    *x = raw.pop_front().unwrap_or(0);
                }
                pcm.push(f32::from_le_bytes(b));
            }
            while pcm.len() >= FRAME * 2 {
                let frame: Vec<f32> = pcm.drain(..FRAME * 2).collect();
                // After a silent stretch (nothing arrives while nothing plays) jump ahead to wall-clock time.
                let wall = (t0.elapsed().as_secs_f64() * 48_000.0) as u64;
                if wall > sent_samples + 4 * FRAME as u64 {
                    sent_samples = wall / FRAME as u64 * FRAME as u64;
                }
                match enc.encode_float(&frame, &mut out) {
                    Ok(n) => {
                        fanout.push_audio(Arc::new(AudioPacket { data: out[..n].to_vec().into(), pts_samples: sent_samples }));
                        sent_samples += FRAME as u64;
                    }
                    Err(e) => tracing::debug!("share: audio encode failed: {e}"),
                }
            }
            // Never fall far behind real time.
            if pcm.len() > FRAME * 2 * 20 {
                pcm.clear();
            }
        }
        let _ = client.stop_stream();
    })?;
    match ready_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(())) => Ok(handle),
        Ok(Err(e)) => Err(anyhow!(e)),
        Err(_) => Err(anyhow!("System audio capture did not start")),
    }
}
