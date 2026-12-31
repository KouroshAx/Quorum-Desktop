//! Acoustic echo cancellation.
//!
//! When you listen on speakers, your microphone hears them too and everyone else hears themselves (or the
//! game you are playing) a second time. The canceller needs to know what is coming out of the speakers
//! (the "reference") so it can subtract it from what the microphone picked up.
//!
//! The algorithm is WebRTC's AEC3 (the echo canceller of Chrome and most video-call software), through
//! the pure-Rust port in the `aec3` crate. This file only wraps it. It depends on nothing else in the app,
//! so it can be tested on its own (see the tests at the bottom).
//!
//! Where the reference comes from (decided in `engine.rs` / `audio.rs`):
//! * `SRC_SYSTEM`: a loopback capture of the output device. That is everything the speakers play,
//!   other people's voices and game audio together. Windows (WASAPI) supports this.
//! * `SRC_VOICES`: only what Quorum itself plays. Used when loopback is not available. Cancels other
//!   people's voices, but not a game.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use aec3::voip::VoipAec3;

/// The microphone side always runs at 48 kHz mono.
pub const CAPTURE_RATE: usize = 48_000;
/// AEC3 works on 10 ms blocks: 480 samples at 48 kHz.
pub const CAPTURE_BLOCK: usize = CAPTURE_RATE / 100;

pub const SRC_NONE: u8 = 0;
pub const SRC_SYSTEM: u8 = 1;
pub const SRC_VOICES: u8 = 2;

/// If more than this much reference audio is waiting, the two audio clocks have drifted apart or the
/// microphone side stalled. Old audio is dropped so the reference does not lag behind.
const MAX_QUEUED_BLOCKS: usize = 10;
const KEEP_BLOCKS: usize = 3;
/// Reference blocks fed to the canceller per microphone block, at most.
const MAX_FEED: usize = 20;
/// A loopback capture delivers nothing while the system is silent. After this long without reference
/// audio the canceller is told "the far end is silent" instead of being left to guess.
const IDLE_MS: u64 = 40;

struct Inner {
    queue: VecDeque<f32>,
    /// Sample rate of the queued reference audio (after decimation).
    rate: usize,
    /// Average this many input frames into one (for devices running at 96 or 192 kHz).
    decimate: usize,
    acc: f32,
    acc_n: usize,
}

/// Reference audio shared between the thread that produces it (loopback capture or the playback
/// callback) and the microphone callback that consumes it.
pub struct EchoReference {
    inner: Mutex<Inner>,
    source: AtomicU8,
    epoch: Instant,
    last_push_ms: AtomicU64,
    dropped: AtomicU64,
}

impl Default for EchoReference {
    fn default() -> Self {
        Self::new()
    }
}

impl EchoReference {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner {
                queue: VecDeque::with_capacity(CAPTURE_RATE / 4),
                rate: CAPTURE_RATE,
                decimate: 1,
                acc: 0.0,
                acc_n: 0,
            }),
            source: AtomicU8::new(SRC_NONE),
            epoch: Instant::now(),
            last_push_ms: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Choose where the reference comes from. `rate` is the sample rate of the audio that will be
    /// pushed, `decimate` how many input frames are averaged into one (1 = none). Clears the queue.
    pub fn set_source(&self, source: u8, rate: usize, decimate: usize) {
        let mut g = self.lock();
        g.queue.clear();
        g.rate = rate.max(1);
        g.decimate = decimate.max(1);
        g.acc = 0.0;
        g.acc_n = 0;
        drop(g);
        self.source.store(source, Ordering::Relaxed);
    }

    pub fn source(&self) -> u8 {
        self.source.load(Ordering::Relaxed)
    }

    /// Sample rate of the reference audio after decimation.
    pub fn rate(&self) -> usize {
        self.lock().rate
    }

    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    /// Milliseconds since reference audio last arrived.
    pub fn idle_ms(&self) -> u64 {
        self.now_ms().saturating_sub(self.last_push_ms.load(Ordering::Relaxed))
    }

    /// Add interleaved audio. It is mixed down to mono (and decimated if configured).
    pub fn push(&self, data: &[f32], channels: usize) {
        if data.is_empty() || channels == 0 {
            return;
        }
        let mut g = self.lock();
        let decimate = g.decimate;
        for frame in data.chunks_exact(channels) {
            let mono = frame.iter().sum::<f32>() / channels as f32;
            if decimate == 1 {
                g.queue.push_back(mono);
            } else {
                g.acc += mono;
                g.acc_n += 1;
                if g.acc_n >= decimate {
                    let v = g.acc / decimate as f32;
                    g.queue.push_back(v);
                    g.acc = 0.0;
                    g.acc_n = 0;
                }
            }
        }
        let block = (g.rate / 100).max(1);
        if g.queue.len() > MAX_QUEUED_BLOCKS * block {
            let excess = g.queue.len() - KEEP_BLOCKS * block;
            g.queue.drain(..excess);
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        drop(g);
        self.last_push_ms.store(self.now_ms(), Ordering::Relaxed);
    }

    /// Take exactly one 10 ms block into `out` (`out.len()` must be rate / 100). False if there is not
    /// a whole block waiting.
    fn pop_block(&self, out: &mut [f32]) -> bool {
        let want = out.len();
        let mut g = self.lock();
        if g.queue.len() < want {
            return false;
        }
        for (o, s) in out.iter_mut().zip(g.queue.drain(..want)) {
            *o = s;
        }
        true
    }
}

struct Stats {
    blocks: u64,
    total_us: u64,
    max_us: u64,
    last_log: Instant,
    reported_error: bool,
}

/// The canceller itself. Lives inside the microphone callback.
pub struct EchoCanceller {
    reference: Arc<EchoReference>,
    aec: VoipAec3,
    render_rate: usize,
    render: Vec<f32>,
    out: [f32; CAPTURE_BLOCK],
    stats: Stats,
    last_erle: f64,
    last_delay_ms: i32,
}

// SAFETY: `VoipAec3` is only missing `Send` because it stores boxed trait objects without a `+ Send`
// bound. Its source was checked: it has no `Rc`, no thread-locals and no raw pointers shared with other
// objects (the only unsafe code is SIMD arithmetic, and the global statics are `Mutex`/atomics). The
// canceller is created and used inside one microphone callback and is only ever touched by one thread at
// a time (the audio thread, then whoever drops the stream after that thread has stopped).
unsafe impl Send for EchoCanceller {}

fn build(render_rate: usize) -> Option<VoipAec3> {
    VoipAec3::builder(CAPTURE_RATE, 1, 1)
        .render_sample_rate_hz(render_rate)
        // Quorum has its own noise suppression and gain control; only the echo part is wanted here.
        .enable_noise_suppression(false)
        .enable_gain_controller2(false)
        .enable_high_pass(true)
        .build()
        .map_err(|e| tracing::error!("echo canceller could not start: {e}"))
        .ok()
}

impl EchoCanceller {
    pub fn new(reference: Arc<EchoReference>) -> Option<Self> {
        let render_rate = reference.rate();
        let aec = build(render_rate)?;
        Some(Self {
            reference,
            aec,
            render_rate,
            render: vec![0.0; render_rate / 100],
            out: [0.0; CAPTURE_BLOCK],
            stats: Stats { blocks: 0, total_us: 0, max_us: 0, last_log: Instant::now(), reported_error: false },
            last_erle: 0.0,
            last_delay_ms: 0,
        })
    }

    /// Remove echo from `samples` (48 kHz mono, a whole number of 10 ms blocks) in place.
    pub fn process(&mut self, samples: &mut [f32]) {
        for block in samples.chunks_exact_mut(CAPTURE_BLOCK) {
            self.process_block(block);
        }
    }

    fn process_block(&mut self, block: &mut [f32]) {
        let started = Instant::now();

        // The reference source (and with it the sample rate) can change while running.
        let rate = self.reference.rate();
        if rate != self.render_rate {
            if let Some(aec) = build(rate) {
                self.aec = aec;
                self.render_rate = rate;
                self.render = vec![0.0; rate / 100];
            }
        }

        // Feed all reference audio that has arrived, in order. The canceller finds the delay between
        // what was played and what the microphone heard by itself and absorbs timing jitter.
        let mut fed = 0;
        while fed < MAX_FEED && self.reference.pop_block(&mut self.render) {
            let _ = self.aec.handle_render_frame(&self.render);
            fed += 1;
        }
        if fed == 0 && self.reference.idle_ms() >= IDLE_MS {
            self.render.fill(0.0);
            let _ = self.aec.handle_render_frame(&self.render);
        }

        match self.aec.process_capture_frame(block, false, &mut self.out) {
            Ok(m) => {
                block.copy_from_slice(&self.out);
                self.last_erle = m.echo_return_loss_enhancement;
                self.last_delay_ms = m.delay_ms;
            }
            Err(e) => {
                if !self.stats.reported_error {
                    self.stats.reported_error = true;
                    tracing::error!("echo canceller: {e}");
                }
            }
        }

        let us = started.elapsed().as_micros() as u64;
        self.stats.blocks += 1;
        self.stats.total_us += us;
        self.stats.max_us = self.stats.max_us.max(us);

        if self.stats.last_log.elapsed().as_secs() >= 15 {
            // Only worth reporting while something was actually being played.
            if self.reference.idle_ms() < 1000 {
                tracing::info!(
                    "echo cancellation: source {}, estimated delay {} ms, echo reduction {:.1} dB, \
                     {:.0} us per block (worst {} us), {} reference overflows",
                    match self.reference.source() {
                        SRC_SYSTEM => "system audio",
                        SRC_VOICES => "voices only",
                        _ => "none",
                    },
                    self.last_delay_ms,
                    self.last_erle,
                    self.stats.total_us as f64 / self.stats.blocks.max(1) as f64,
                    self.stats.max_us,
                    self.reference.dropped(),
                );
            }
            self.stats.blocks = 0;
            self.stats.total_us = 0;
            self.stats.max_us = 0;
            self.stats.last_log = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Small deterministic noise source (no extra crates needed).
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
        }
    }

    /// Speech-like signal: noise shaped by a slow on/off-ish envelope, band-limited by a one-pole
    /// low-pass. Two talkers get different `env_hz` and `phase` so their rhythms are independent.
    fn speech(len: usize, rate: usize, seed: u64, env_hz: f32, phase: f32) -> Vec<f32> {
        let mut rng = Rng(seed);
        let mut lp = 0.0f32;
        (0..len)
            .map(|i| {
                let t = i as f32 / rate as f32;
                let env = 0.15 + 0.85 * (t * 2.0 * std::f32::consts::PI * env_hz + phase).sin().max(0.0);
                lp += 0.35 * (rng.next() * env * 0.5 - lp);
                lp
            })
            .collect()
    }

    fn far_end(len: usize, rate: usize, seed: u64) -> Vec<f32> {
        speech(len, rate, seed, 3.1, 0.0)
    }

    /// A made-up room: a direct path after `delay` samples plus a few decaying reflections.
    fn room(input: &[f32], delay: usize, gain: f32) -> Vec<f32> {
        let taps = [(0usize, 1.0f32), (37, -0.45), (91, 0.3), (180, -0.18), (330, 0.1), (610, -0.05)];
        let mut out = vec![0.0f32; input.len()];
        for (i, o) in out.iter_mut().enumerate() {
            for (d, g) in taps {
                let k = delay + d;
                if i >= k {
                    *o += input[i - k] * g * gain;
                }
            }
        }
        out
    }

    fn power(x: &[f32]) -> f64 {
        x.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / x.len().max(1) as f64
    }

    /// Run `mic` through the canceller while feeding `reference` in chunks of `chunk` samples at
    /// `ref_rate`, the way a loopback callback would. Returns the processed signal.
    fn run(mic: &[f32], reference: &[f32], ref_rate: usize, chunk: usize) -> Vec<f32> {
        let r = Arc::new(EchoReference::new());
        r.set_source(SRC_SYSTEM, ref_rate, 1);
        let mut aec = EchoCanceller::new(r.clone()).expect("canceller");
        let mut out = mic.to_vec();
        let ref_per_block = ref_rate / 100;
        let mut pushed = 0usize;
        // Per 10 ms of microphone audio, deliver the matching 10 ms of reference, in uneven chunks.
        for (bi, block) in out.chunks_exact_mut(CAPTURE_BLOCK).enumerate() {
            let want = ((bi + 1) * ref_per_block).min(reference.len());
            while pushed < want {
                let end = (pushed + chunk).min(want);
                r.push(&reference[pushed..end], 1);
                pushed = end;
            }
            aec.process(block);
        }
        out
    }

    fn erle_db(mic: &[f32], out: &[f32], from: usize) -> f64 {
        10.0 * (power(&mic[from..]) / power(&out[from..]).max(1e-12)).log10()
    }

    #[test]
    fn canceller_can_move_into_the_audio_callback() {
        // cpal requires the microphone callback (and everything it owns) to be `Send`.
        fn assert_send<T: Send>() {}
        assert_send::<EchoCanceller>();
    }

    #[test]
    fn cancels_speaker_echo() {
        let secs = 12;
        let n = CAPTURE_RATE * secs;
        let far = far_end(n, CAPTURE_RATE, 1);
        // Echo arrives 60 ms after the reference at half the level.
        let mic = room(&far, 2880, 0.5);
        let out = run(&mic, &far, CAPTURE_RATE, 480);
        let erle = erle_db(&mic, &out, CAPTURE_RATE * 8);
        println!("echo only, 48 kHz reference: {erle:.1} dB reduction");
        assert!(erle > 15.0, "echo reduced by only {erle:.1} dB");
    }

    #[test]
    fn cancels_echo_with_uneven_reference_chunks_and_44k_reference() {
        let secs = 12;
        let n = CAPTURE_RATE * secs;
        // Far end generated at 44.1 kHz (a 44.1 kHz output device), played back and heard at 48 kHz.
        let far44 = far_end(44_100 * secs, 44_100, 2);
        let far48: Vec<f32> = (0..n)
            .map(|i| {
                let p = i as f32 * 44_100.0 / 48_000.0;
                let k = p as usize;
                let f = p - k as f32;
                far44[k.min(far44.len() - 1)] * (1.0 - f) + far44[(k + 1).min(far44.len() - 1)] * f
            })
            .collect();
        let mic = room(&far48, 4000, 0.4);
        let out = run(&mic, &far44, 44_100, 137);
        let erle = erle_db(&mic, &out, CAPTURE_RATE * 8);
        println!("echo only, 44.1 kHz reference, ragged chunks: {erle:.1} dB reduction");
        assert!(erle > 12.0, "echo reduced by only {erle:.1} dB");
    }

    #[test]
    fn keeps_the_users_own_voice() {
        let secs = 14;
        let n = CAPTURE_RATE * secs;
        let far = far_end(n, CAPTURE_RATE, 3);
        let echo = room(&far, 2400, 0.5);
        // The user starts talking after 8 s (a different signal at a similar level).
        let voice_full = speech(n, CAPTURE_RATE, 99, 1.7, 1.3);
        let voice: Vec<f32> = voice_full
            .iter()
            .enumerate()
            .map(|(i, v)| if i >= CAPTURE_RATE * 8 { *v * 1.5 } else { 0.0 })
            .collect();
        let mic: Vec<f32> = echo.iter().zip(&voice).map(|(a, b)| a + b).collect();
        let out = run(&mic, &far, CAPTURE_RATE, 480);
        let from = CAPTURE_RATE * 9;
        let kept = power(&out[from..]) / power(&voice[from..]);
        println!("double talk: output holds {:.0}% of the user's own voice power", kept * 100.0);
        // Some loss while both sides talk at once is normal for any echo canceller (and the built-in
        // high-pass takes the low end of this synthetic signal); the voice must clearly survive.
        assert!(kept > 0.4, "own voice was suppressed too much ({:.0}%)", kept * 100.0);
        assert!(kept < 2.0, "output is much louder than the user's voice ({:.0}%)", kept * 100.0);
    }

    #[test]
    fn silence_and_no_reference_pass_through() {
        let n = CAPTURE_RATE * 3;
        let voice = far_end(n, CAPTURE_RATE, 7);
        let r = Arc::new(EchoReference::new());
        r.set_source(SRC_SYSTEM, CAPTURE_RATE, 1);
        let mut aec = EchoCanceller::new(r).expect("canceller");
        let mut out = voice.clone();
        aec.process(&mut out);
        // Nothing is playing, so the microphone signal must survive (the built-in high-pass only
        // removes very low frequencies).
        let kept = power(&out[CAPTURE_RATE..]) / power(&voice[CAPTURE_RATE..]);
        println!("no reference: output holds {:.0}% of the power", kept * 100.0);
        assert!(kept > 0.8 && kept < 1.2, "signal changed by {kept:.2}x with no reference");
    }

    #[test]
    fn reference_queue_is_bounded_and_decimates() {
        let r = EchoReference::new();
        r.set_source(SRC_SYSTEM, 48_000, 2);
        // 96 kHz stereo input, 5 s, pushed without anyone consuming.
        let data = vec![0.25f32; 96_000 * 2];
        for _ in 0..5 {
            r.push(&data, 2);
        }
        assert!(r.dropped() > 0, "overflow should have dropped old audio");
        let mut blk = vec![0.0f32; 480];
        assert!(r.pop_block(&mut blk));
        assert!((blk[0] - 0.25).abs() < 1e-6);
    }
}
