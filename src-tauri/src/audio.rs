//! Microphone capture (-> Opus -> TeamSpeak) and playback (TeamSpeak -> speakers).
//!
//! Streams are not `Send`, so everything here is created and kept on the engine thread.
//! The callbacks talk to the rest of the app only through `Shared` atomics and a channel.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::collections::VecDeque;
use std::sync::{mpsc as std_mpsc, Arc, Mutex};

use anyhow::{anyhow, Result};
use audiopus::coder::Encoder;
use cpal::traits::{DeviceTrait, HostTrait};
use cpal::{BufferSize, Device, Stream, StreamConfig};
use nnnoiseless::DenoiseState;
use tokio::sync::mpsc;

use crate::echo::{EchoCanceller, EchoReference, SRC_SYSTEM, SRC_VOICES};
use tsclientlib::audio::AudioHandler;
use tsclientlib::ClientId;
use tsproto_packets::packets::{AudioData, CodecType, OutAudio, OutPacket};

/// 20 ms of 48 kHz mono audio.
pub const FRAME: usize = 960;
const MAX_OPUS_FRAME: usize = 1275;
/// Keep the gate open this many frames (20 ms each) after the last loud one.
const VAD_HANG_FRAMES: u32 = 15;

pub const MODE_PTT: u8 = 0;
pub const MODE_VAD: u8 = 1;
pub const MODE_ALWAYS: u8 = 2;

/// State shared between the UI thread, the global hotkey and the audio callbacks.
pub struct Shared {
    pub ptt_active: AtomicBool,
    pub mode: AtomicU8,
    pub vad_threshold: AtomicU32,
    pub input_muted: AtomicBool,
    pub output_muted: AtomicBool,
    pub input_gain: AtomicU32,
    pub output_gain: AtomicU32,
    /// Smoothed microphone level, 0.0 - 1.0.
    pub level: AtomicU32,
    /// True while the capture gate is open.
    pub transmitting: AtomicBool,
    pub noise_suppression: AtomicBool,
    pub auto_gain: AtomicBool,
    /// Remove what comes out of the speakers from the microphone signal.
    pub echo_cancellation: AtomicBool,
    /// What the speakers are playing, as far as the echo canceller is concerned.
    pub echo: Arc<EchoReference>,
    /// Sound of a screenshare being watched.
    pub stream: StreamAudio,
    /// Whisper key held.
    pub whisper_active: AtomicBool,
    /// (channel ids, client ids) that whispers go to.
    pub whisper_targets: Mutex<(Vec<u64>, Vec<u16>)>,
    /// Recorder channels: heard audio (interleaved stereo) and our own microphone (mono).
    pub rec_heard: Mutex<Option<std_mpsc::Sender<Vec<f32>>>>,
    pub rec_mic: Mutex<Option<std_mpsc::Sender<Vec<f32>>>>,
    /// Voice message recorder: our own microphone after processing, whether or not the gate is open.
    pub voice_tap: Mutex<Option<std_mpsc::Sender<Vec<f32>>>>,
}

fn f(v: f32) -> AtomicU32 {
    AtomicU32::new(v.to_bits())
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            ptt_active: AtomicBool::new(false),
            mode: AtomicU8::new(MODE_PTT),
            vad_threshold: f(0.02),
            input_muted: AtomicBool::new(false),
            output_muted: AtomicBool::new(false),
            input_gain: f(1.0),
            output_gain: f(1.0),
            level: f(0.0),
            transmitting: AtomicBool::new(false),
            noise_suppression: AtomicBool::new(false),
            auto_gain: AtomicBool::new(false),
            echo_cancellation: AtomicBool::new(false),
            echo: Arc::new(EchoReference::new()),
            stream: StreamAudio::new(),
            whisper_active: AtomicBool::new(false),
            whisper_targets: Mutex::new((Vec::new(), Vec::new())),
            rec_heard: Mutex::new(None),
            rec_mic: Mutex::new(None),
            voice_tap: Mutex::new(None),
        }
    }
}

impl Shared {
    pub fn get(a: &AtomicU32) -> f32 {
        f32::from_bits(a.load(Ordering::Relaxed))
    }
    pub fn set(a: &AtomicU32, v: f32) {
        a.store(v.to_bits(), Ordering::Relaxed);
    }
}

pub type Playback = Arc<Mutex<AudioHandler<ClientId>>>;

pub fn new_playback() -> Playback {
    Arc::new(Mutex::new(AudioHandler::new()))
}

/// Device names exactly as cpal prints them. These double as stable-enough identifiers.
pub fn list_devices() -> (Vec<String>, Vec<String>) {
    let host = cpal::default_host();
    let inputs = host
        .input_devices()
        .map(|d| d.map(|d| d.to_string()).collect())
        .unwrap_or_default();
    let outputs = host
        .output_devices()
        .map(|d| d.map(|d| d.to_string()).collect())
        .unwrap_or_default();
    (inputs, outputs)
}

fn pick_device(name: Option<&str>, input: bool) -> Option<Device> {
    let host = cpal::default_host();
    if let Some(name) = name.filter(|n| !n.is_empty() && *n != "default") {
        let all: Vec<Device> = if input {
            host.input_devices().ok()?.collect()
        } else {
            host.output_devices().ok()?.collect()
        };
        if let Some(d) = all.into_iter().find(|d| d.to_string() == name) {
            return Some(d);
        }
    }
    if input {
        host.default_input_device()
    } else {
        host.default_output_device()
    }
}

// ---------------------------------------------------------------- capture

struct Capture {
    encoder: Encoder,
    shared: Arc<Shared>,
    tx: mpsc::Sender<OutPacket>,
    channels: usize,
    acc: Vec<f32>,
    hang: u32,
    was_open: bool,
    was_whisper: bool,
    denoise: Box<DenoiseState<'static>>,
    agc_gain: f32,
    out: [u8; MAX_OPUS_FRAME],
    echo: Option<EchoCanceller>,
    echo_failed: bool,
}

impl Capture {
    fn feed(&mut self, data: &[f32]) {
        for frame in data.chunks(self.channels) {
            self.acc.push(frame.iter().sum::<f32>() / self.channels as f32);
        }
        while self.acc.len() >= FRAME {
            let mut chunk = [0f32; FRAME];
            chunk.copy_from_slice(&self.acc[..FRAME]);
            self.acc.drain(..FRAME);
            self.process(&mut chunk);
        }
    }

    fn process(&mut self, chunk: &mut [f32; FRAME]) {
        // Echo cancellation comes first, on the untouched microphone signal. Gain, noise suppression,
        // the level meter and the voice gate all then see a signal without the speakers in it.
        if self.shared.echo_cancellation.load(Ordering::Relaxed) {
            if self.echo.is_none() && !self.echo_failed {
                self.echo = EchoCanceller::new(self.shared.echo.clone());
                self.echo_failed = self.echo.is_none();
            }
            if let Some(echo) = self.echo.as_mut() {
                echo.process(&mut chunk[..]);
            }
        } else if self.echo.is_some() {
            self.echo = None;
            self.echo_failed = false;
        }

        let gain = Shared::get(&self.shared.input_gain);
        for s in chunk.iter_mut() {
            *s = (*s * gain).clamp(-1.0, 1.0);
        }

        // RNNoise works on 480-sample frames in the 16-bit range.
        if self.shared.noise_suppression.load(Ordering::Relaxed) {
            let mut input = [0f32; FRAME];
            for (o, s) in input.iter_mut().zip(chunk.iter()) {
                *o = *s * 32767.0;
            }
            let mut output = [0f32; FRAME];
            let half = FRAME / 2;
            self.denoise.process_frame(&mut output[..half], &input[..half]);
            self.denoise.process_frame(&mut output[half..], &input[half..]);
            for (s, o) in chunk.iter_mut().zip(output.iter()) {
                *s = (*o / 32767.0).clamp(-1.0, 1.0);
            }
        }

        // Simple automatic gain control: nudge towards a steady speaking level.
        if self.shared.auto_gain.load(Ordering::Relaxed) {
            let rms = (chunk.iter().map(|s| s * s).sum::<f32>() / FRAME as f32).sqrt();
            if rms > 0.01 {
                let wanted = (0.12 / rms).clamp(0.5, 6.0);
                self.agc_gain += (wanted - self.agc_gain) * 0.05;
            }
            for s in chunk.iter_mut() {
                *s = (*s * self.agc_gain).clamp(-1.0, 1.0);
            }
        } else {
            self.agc_gain = 1.0;
        }

        let rms = (chunk.iter().map(|s| s * s).sum::<f32>() / FRAME as f32).sqrt();

        // Meter: fast attack, slow release.
        let prev = Shared::get(&self.shared.level);
        Shared::set(&self.shared.level, rms.max(prev * 0.85));

        let muted = self.shared.input_muted.load(Ordering::Relaxed)
            || self.shared.output_muted.load(Ordering::Relaxed);
        let whisper_targets = if self.shared.whisper_active.load(Ordering::Relaxed) {
            self.shared.whisper_targets.try_lock().map(|t| t.clone()).ok().filter(|t| !t.0.is_empty() || !t.1.is_empty())
        } else {
            None
        };
        let normal = match self.shared.mode.load(Ordering::Relaxed) {
            MODE_PTT => self.shared.ptt_active.load(Ordering::Relaxed),
            MODE_VAD => {
                if rms >= Shared::get(&self.shared.vad_threshold) {
                    self.hang = VAD_HANG_FRAMES;
                }
                let open = self.hang > 0;
                self.hang = self.hang.saturating_sub(1);
                open
            }
            _ => true,
        };
        let open = !muted && (whisper_targets.is_some() || normal);
        self.shared.transmitting.store(open, Ordering::Relaxed);

        // Voice message in progress: the processed microphone, regardless of mute and push-to-talk.
        if let Ok(g) = self.shared.voice_tap.try_lock() {
            if let Some(tx) = g.as_ref() {
                let _ = tx.send(chunk.to_vec());
            }
        }

        // Recorder: our own microphone, silent while the gate is closed.
        if let Ok(g) = self.shared.rec_mic.try_lock() {
            if let Some(tx) = g.as_ref() {
                let _ = tx.send(if open { chunk.to_vec() } else { vec![0.0; FRAME] });
            }
        }

        if open {
            match self.encoder.encode_float(&chunk[..], &mut self.out[..]) {
                Ok(len) => {
                    let data = &self.out[..len];
                    let pkt = match &whisper_targets {
                        Some((channels, clients)) => OutAudio::new(&AudioData::C2SWhisper {
                            id: 0,
                            codec: CodecType::OpusVoice,
                            channels: channels.clone(),
                            clients: clients.clone(),
                            data,
                        }),
                        None => OutAudio::new(&AudioData::C2S { id: 0, codec: CodecType::OpusVoice, data }),
                    };
                    let _ = self.tx.try_send(pkt);
                }
                Err(e) => tracing::error!("opus encode failed: {e}"),
            }
            self.was_open = true;
            self.was_whisper = whisper_targets.is_some();
        } else if self.was_open {
            // An empty packet tells the server (and listeners) that we stopped talking.
            let pkt = if self.was_whisper {
                let (channels, clients) = self.shared.whisper_targets.lock().map(|t| t.clone()).unwrap_or_default();
                OutAudio::new(&AudioData::C2SWhisper { id: 0, codec: CodecType::OpusVoice, channels, clients, data: &[] })
            } else {
                OutAudio::new(&AudioData::C2S { id: 0, codec: CodecType::OpusVoice, data: &[] })
            };
            let _ = self.tx.try_send(pkt);
            self.was_open = false;
            self.was_whisper = false;
        }
    }
}

pub fn open_capture(
    device_name: Option<&str>, shared: Arc<Shared>, tx: mpsc::Sender<OutPacket>,
) -> Result<Stream> {
    let device = pick_device(device_name, true).ok_or_else(|| anyhow!("No input device found"))?;
    let mut last_err = None;

    // 48 kHz is what Opus voice wants. Prefer mono, accept stereo and downmix.
    for channels in [1u16, 2] {
        let encoder = Encoder::new(
            audiopus::SampleRate::Hz48000,
            audiopus::Channels::Mono,
            audiopus::Application::Voip,
        )
        .map_err(|e| anyhow!("Could not create Opus encoder: {e}"))?;

        let mut cap = Capture {
            encoder,
            shared: shared.clone(),
            tx: tx.clone(),
            channels: channels as usize,
            acc: Vec::with_capacity(FRAME * 4),
            hang: 0,
            was_open: false,
            was_whisper: false,
            denoise: DenoiseState::new(),
            agc_gain: 1.0,
            out: [0; MAX_OPUS_FRAME],
            echo: None,
            echo_failed: false,
        };
        let config = StreamConfig { channels, sample_rate: 48000, buffer_size: BufferSize::Default };
        let built = device.build_input_stream(
            config,
            move |data: &[f32], _: &cpal::InputCallbackInfo| cap.feed(data),
            |e| tracing::error!("capture error: {e}"),
            None,
        );
        match built {
            Ok(stream) => {
                use cpal::traits::StreamTrait;
                stream.play().map_err(|e| anyhow!("Could not start capture: {e}"))?;
                return Ok(stream);
            }
            Err(e) => last_err = Some(e.to_string()),
        }
    }
    Err(anyhow!(
        "Input device does not support 48 kHz capture ({})",
        last_err.unwrap_or_default()
    ))
}

// --------------------------------------------------------------- playback

pub fn open_playback(
    device_name: Option<&str>, shared: Arc<Shared>, handler: Playback,
) -> Result<Stream> {
    let device = pick_device(device_name, false).ok_or_else(|| anyhow!("No output device found"))?;
    let config = StreamConfig { channels: 2, sample_rate: 48000, buffer_size: BufferSize::Default };
    let stream = device
        .build_output_stream(
            config,
            move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
                out.fill(0.0);
                if let Ok(mut h) = handler.lock() {
                    h.fill_buffer(out);
                }
                shared.stream.mix_into(out);
                if let Ok(g) = shared.rec_heard.try_lock() {
                    if let Some(tx) = g.as_ref() {
                        let _ = tx.send(out.to_vec());
                    }
                }
                let gain = if shared.output_muted.load(Ordering::Relaxed) {
                    0.0
                } else {
                    Shared::get(&shared.output_gain)
                };
                if gain != 1.0 {
                    for s in out.iter_mut() {
                        *s = (*s * gain).clamp(-1.0, 1.0);
                    }
                }
                // Without a system loopback the echo canceller can still be told about the voices.
                if shared.echo.source() == SRC_VOICES {
                    shared.echo.push(out, 2);
                }
            },
            |e| tracing::error!("playback error: {e}"),
            None,
        )
        .map_err(|e| anyhow!("Output device does not support 48 kHz stereo ({e})"))?;
    use cpal::traits::StreamTrait;
    stream.play().map_err(|e| anyhow!("Could not start playback: {e}"))?;
    Ok(stream)
}

// ------------------------------------------------------ stream audio

/// The sound of a screenshare the user is watching. The network side pushes decoded 48 kHz stereo audio,
/// the playback callback mixes it in with the voices. A little buffering smooths out timing jitter.
pub struct StreamAudio {
    inner: Mutex<StreamInner>,
    pub volume: AtomicU32,
    pub muted: AtomicBool,
}

struct StreamInner {
    buf: VecDeque<f32>,
    /// False until enough audio has gathered to start playing; goes false again if it runs dry.
    primed: bool,
}

/// Samples (both channels) to gather before playing: 60 ms.
const STREAM_PRIME: usize = 48_000 * 2 * 60 / 1000;
/// Most audio kept: 250 ms. More than that means the sender runs ahead of the speakers; old audio is dropped.
const STREAM_MAX: usize = 48_000 * 2 / 4;

impl StreamAudio {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(StreamInner { buf: VecDeque::with_capacity(STREAM_MAX), primed: false }),
            volume: f(1.0),
            muted: AtomicBool::new(false),
        }
    }

    /// Interleaved stereo samples.
    pub fn push(&self, pcm: &[f32]) {
        let Ok(mut g) = self.inner.lock() else { return };
        g.buf.extend(pcm.iter().copied());
        if g.buf.len() > STREAM_MAX {
            let excess = g.buf.len() - STREAM_PRIME;
            g.buf.drain(..excess);
        }
    }

    pub fn clear(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.buf.clear();
            g.primed = false;
        }
    }

    /// Add what is due into `out` (interleaved stereo).
    pub fn mix_into(&self, out: &mut [f32]) {
        let Ok(mut g) = self.inner.try_lock() else { return };
        if g.buf.is_empty() {
            g.primed = false;
            return;
        }
        if !g.primed {
            if g.buf.len() < STREAM_PRIME {
                return;
            }
            g.primed = true;
        }
        let vol = if self.muted.load(Ordering::Relaxed) { 0.0 } else { Shared::get(&self.volume) };
        for o in out.iter_mut() {
            match g.buf.pop_front() {
                Some(v) => *o = (*o + v * vol).clamp(-1.0, 1.0),
                None => {
                    g.primed = false;
                    break;
                }
            }
        }
    }
}

// ------------------------------------------------------- echo reference

/// Record everything the output device is playing (voices and game audio together) as the reference
/// for the echo canceller. On Windows, opening an output device as an input is WASAPI loopback.
/// Returns an error where that is not possible; the caller then falls back to the voices only.
pub fn open_echo_reference(device_name: Option<&str>, reference: Arc<EchoReference>) -> Result<Stream> {
    use cpal::traits::StreamTrait;
    use cpal::SampleFormat;

    let device = pick_device(device_name, false).ok_or_else(|| anyhow!("No output device found"))?;
    let supported = device
        .default_output_config()
        .map_err(|e| anyhow!("Could not read the output device format ({e})"))?;
    let config = StreamConfig {
        channels: supported.channels(),
        sample_rate: supported.sample_rate(),
        buffer_size: BufferSize::Default,
    };
    let native = config.sample_rate as usize;
    let channels = config.channels as usize;

    // The canceller takes 16 to 48 kHz. Faster devices (96/192 kHz) are averaged down by a whole factor.
    let (rate, decimate) = if (16_000..=48_000).contains(&native) {
        (native, 1)
    } else if native % 48_000 == 0 {
        (48_000, native / 48_000)
    } else if native % 44_100 == 0 {
        (44_100, native / 44_100)
    } else {
        return Err(anyhow!("Unsupported output sample rate {native} Hz"));
    };

    reference.set_source(SRC_SYSTEM, rate, decimate);
    let r = reference.clone();
    let err = |e: cpal::Error| tracing::error!("echo reference error: {e}");
    let built = match supported.sample_format() {
        SampleFormat::F32 => device.build_input_stream(
            config,
            move |data: &[f32], _: &cpal::InputCallbackInfo| r.push(data, channels),
            err,
            None,
        ),
        SampleFormat::I16 => device.build_input_stream(
            config,
            move |data: &[i16], _: &cpal::InputCallbackInfo| {
                let f: Vec<f32> = data.iter().map(|v| *v as f32 / 32768.0).collect();
                r.push(&f, channels);
            },
            err,
            None,
        ),
        other => return Err(anyhow!("Unsupported output sample format {other:?}")),
    };
    let stream = built.map_err(|e| anyhow!("Could not capture system audio ({e})"))?;
    stream.play().map_err(|e| anyhow!("Could not start system audio capture: {e}"))?;
    Ok(stream)
}

// -------------------------------------------------------------- recorder

/// Spawn a thread that writes whatever arrives on the returned sender to a 16-bit WAV file.
/// The file is finalised when the sender is dropped.
pub fn start_wav_writer(
    path: std::path::PathBuf, channels: u16,
) -> Result<std_mpsc::Sender<Vec<f32>>> {
    let spec = hound::WavSpec {
        channels,
        sample_rate: 48000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&path, spec)
        .map_err(|e| anyhow!("Could not create {}: {e}", path.display()))?;
    let (tx, rx) = std_mpsc::channel::<Vec<f32>>();
    std::thread::Builder::new().name("wav-writer".into()).spawn(move || {
        while let Ok(block) = rx.recv() {
            for s in block {
                let _ = writer.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16);
            }
        }
        let _ = writer.finalize();
    })?;
    Ok(tx)
}
