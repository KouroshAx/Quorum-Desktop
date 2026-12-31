//! The Windows media source: capture, scale and convert, encode once, hand the result to every viewer.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};

use super::capture::{self, Capture, RawFrame};
use super::convert::{bgra_to_nv12, target_size, Nv12};
use super::encoder::H264Encoder;
use super::manager::{Quality, SourceCtl, SourceFactory, SourceInfo, SourceRequest};
use super::net::{Fanout, VideoFrame};

pub fn factory() -> SourceFactory {
    Arc::new(start)
}

fn start(req: SourceRequest, fanout: Arc<Fanout>, ctl: SourceCtl) -> Result<SourceInfo> {
    let quality = req.quality;
    let (tx, rx) = mpsc::sync_channel::<RawFrame>(2);
    let (capture, geo) = capture::start(&req.source, quality.fps, tx, ctl.clone())?;

    let mut warning = None;
    let mut audio = false;
    if req.audio {
        match super::audio_in::start(ctl.clone(), fanout.clone()) {
            Ok(_) => audio = true,
            Err(e) => {
                tracing::warn!("share: no audio in the stream: {e}");
                warning = Some(format!("The stream has no sound: {e}"));
            }
        }
    }

    let (tw, th) = target_size(geo.w as usize, geo.h as usize, quality.max_w as usize, quality.max_h as usize);
    let c = ctl.clone();
    std::thread::Builder::new()
        .name("share-encode".into())
        .spawn(move || {
            if let Err(e) = encode_loop(capture, rx, fanout, c.clone(), quality) {
                tracing::warn!("share: video stopped: {e}");
                c.fail(e.to_string());
            }
        })
        .map_err(|e| anyhow!("{e}"))?;

    Ok(SourceInfo { title: geo.title, w: tw as u32, h: th as u32, fps: quality.fps, audio, warning })
}

struct Running {
    encoder: H264Encoder,
    src: (usize, usize),
    bitrate: u32,
}

fn encode_loop(mut capture: Capture, rx: mpsc::Receiver<RawFrame>, fanout: Arc<Fanout>, ctl: SourceCtl, quality: Quality) -> Result<()> {
    let tick = Duration::from_micros(1_000_000 / quality.fps.max(1) as u64);
    let started = Instant::now();
    let mut next = Instant::now();
    let mut running: Option<Running> = None;
    let mut nv12 = Nv12::new(2, 2);
    let mut latest: Option<RawFrame> = None;
    let mut dirty = false;
    let mut last_adapt = Instant::now();
    let mut frames_out = 0u64;
    let mut last_report = Instant::now();

    while !ctl.stop.load(Ordering::Relaxed) {
        // Collect what the capture delivered until the next tick; the newest picture wins.
        let mut newest: Option<RawFrame> = None;
        loop {
            let left = next.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left.max(Duration::from_micros(200))) {
                Ok(f) => newest = Some(f),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => {
                    capture.stop();
                    return Err(anyhow!("The capture ended."));
                }
            }
            if Instant::now() >= next {
                break;
            }
        }
        let now = Instant::now();
        next += tick;
        if next + tick * 3 < now {
            next = now + tick; // do not try to catch up after a stall
        }

        // Always remember the newest picture: a quiet screen sends nothing new, and a viewer who arrives
        // then still needs something to look at.
        if let Some(f) = newest {
            latest = Some(f);
            dirty = true;
        }

        // Nobody is watching: do not spend processor or graphics time on encoding.
        if fanout.connected_keys().is_empty() {
            continue;
        }
        let Some(f) = latest.as_ref() else { continue };

        let (tw, th) = target_size(f.w, f.h, quality.max_w as usize, quality.max_h as usize);
        let rebuild = match &running {
            None => true,
            Some(r) => r.src != (f.w, f.h),
        };
        if rebuild {
            drop(running.take()); // release the old encoder first
            let bitrate = (quality.bitrate_bps / 2).clamp(800_000, 2_500_000).min(quality.bitrate_bps) as u32;
            let encoder = H264Encoder::new(tw as u32, th as u32, quality.fps, bitrate)?;
            tracing::info!("share: encoding {}x{} -> {}x{} at {} fps ({})", f.w, f.h, tw, th, quality.fps, encoder.name);
            running = Some(Running { encoder, src: (f.w, f.h), bitrate });
            nv12 = Nv12::new(tw, th);
            fanout.key_request.store(true, Ordering::Relaxed);
            dirty = true;
        }
        if dirty {
            bgra_to_nv12(&f.bgra, f.w, f.h, &mut nv12);
            dirty = false;
        }
        let Some(run) = running.as_mut() else { continue };

        // Follow what the slowest viewer can receive, up to the quality the sharer chose.
        if last_adapt.elapsed() >= Duration::from_secs(1) {
            last_adapt = Instant::now();
            let want = fanout
                .min_estimate_bps()
                .map(|e| (e as f64 * 0.8) as u64)
                .unwrap_or(quality.bitrate_bps)
                .clamp(400_000, quality.bitrate_bps) as u32;
            let diff = (want as f64 - run.bitrate as f64).abs() / run.bitrate as f64;
            if diff > 0.10 {
                tracing::debug!("share: bitrate {} -> {} kbps", run.bitrate / 1000, want / 1000);
                run.encoder.set_bitrate(want);
                run.bitrate = want;
            }
        }

        // The same picture is encoded again on quiet screens; that keeps the stream alive and costs
        // almost nothing in bits.
        let force_key = fanout.key_request.swap(false, Ordering::Relaxed);
        for (au, key) in run.encoder.encode(&nv12.data, force_key)? {
            frames_out += 1;
            fanout.push_video(Arc::new(VideoFrame { data: au.into(), key, pts_us: started.elapsed().as_micros() as u64 }));
        }
        if last_report.elapsed() >= Duration::from_secs(30) {
            tracing::info!("share: {} frames sent, bitrate {} kbps", frames_out, run.bitrate / 1000);
            last_report = Instant::now();
        }
    }
    capture.stop();
    Ok(())
}
