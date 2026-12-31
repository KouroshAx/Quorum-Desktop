//! Who is sharing, who is watching, and the conversation (over TeamSpeak plugin commands) that connects
//! them. It lives inside the engine and is only ever touched from the engine's thread. Slow work (opening
//! sockets, starting capture) happens on worker threads that hand their results back through
//! [`ShareOut::Run`].

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use audiopus::coder::Decoder as OpusDecoder;
use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedSender;

use super::annexb::{self, ParamSets};
use super::net::{create_receiver, create_sender, Fanout, NetConfig, ReceiverHandle, SenderConfig, ViewerSink};
use super::signal::{clean_title, encode_sdp, Assembler, Msg};

/// Most viewers at once. Every viewer costs the sharer upload bandwidth.
pub const MAX_VIEWERS: usize = 4;
const ANNOUNCE_EVERY: Duration = Duration::from_secs(5);
const ANNOUNCE_STALE: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalTarget {
    /// Everyone in the sender's current channel.
    Channel,
    Client(u16),
}

pub enum ShareOut {
    /// Send this message as a plugin command.
    Signal { target: SignalTarget, data: String },
    /// Something changed; tell the interface.
    Changed,
    /// Run this on the manager (results of worker threads).
    Run(Box<dyn FnOnce(&mut ShareManager) + Send>),
}

/// How good a stream to make.
#[derive(Debug, Clone, Copy)]
pub struct Quality {
    pub max_w: u32,
    pub max_h: u32,
    pub fps: u32,
    pub bitrate_bps: u64,
}

impl Quality {
    pub fn preset(name: &str) -> Quality {
        match name {
            "720p30" => Quality { max_w: 1280, max_h: 720, fps: 30, bitrate_bps: 2_500_000 },
            "1080p60" => Quality { max_w: 1920, max_h: 1080, fps: 60, bitrate_bps: 8_000_000 },
            "1440p30" => Quality { max_w: 2560, max_h: 1440, fps: 30, bitrate_bps: 8_000_000 },
            _ => Quality { max_w: 1920, max_h: 1080, fps: 30, bitrate_bps: 5_000_000 },
        }
    }
}

#[derive(Debug, Clone)]
pub enum SourceSpec {
    /// 1-based monitor number as listed by `sources()`.
    Monitor(usize),
    /// Window handle.
    Window(isize),
}

pub struct SourceRequest {
    pub source: SourceSpec,
    pub quality: Quality,
    pub audio: bool,
}

pub struct SourceInfo {
    pub title: String,
    pub w: u32,
    pub h: u32,
    pub fps: u32,
    /// Whether sound is actually part of the stream.
    pub audio: bool,
    /// Something the sharer should know although the share works (for example: no sound).
    pub warning: Option<String>,
}

/// Shared with the capture threads so they can be stopped and can report why they died.
#[derive(Clone)]
pub struct SourceCtl {
    pub stop: Arc<AtomicBool>,
    pub failed: Arc<Mutex<Option<String>>>,
}

impl SourceCtl {
    pub fn fail(&self, why: String) {
        if let Ok(mut f) = self.failed.lock() {
            if f.is_none() {
                *f = Some(why);
            }
        }
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Starts capturing and encoding and pushes frames into the fan-out. Provided by the platform code.
pub type SourceFactory = Arc<dyn Fn(SourceRequest, Arc<Fanout>, SourceCtl) -> Result<SourceInfo> + Send + Sync>;

/// Where a viewer's video and audio go.
#[derive(Clone)]
pub struct ViewerOutput {
    /// Binary messages for the interface (see `msg_*`).
    pub video: Arc<dyn Fn(Vec<u8>) + Send + Sync>,
    /// Interleaved stereo 48 kHz samples for the speakers.
    pub audio: Arc<dyn Fn(&[f32]) + Send + Sync>,
}

/// A small hash, to tell parameter sets apart.
fn fnv32(data: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in data {
        h ^= *b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Decoder setup message: `"<codec>|<tag>"`.
pub fn msg_config(codec: &str) -> Vec<u8> {
    let mut v = vec![3u8];
    v.extend_from_slice(codec.as_bytes());
    v
}

pub fn msg_frame(key: bool, pts_us: u64, data: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(9 + data.len());
    v.push(if key { 1 } else { 0 });
    v.extend_from_slice(&pts_us.to_le_bytes());
    v.extend_from_slice(data);
    v
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Starting,
    Live,
    Failed,
}

struct ViewerInfo {
    name: String,
    assembler: Assembler,
    asked: Instant,
}

struct Sharing {
    sid: String,
    title: String,
    audio: bool,
    w: u32,
    h: u32,
    fps: u32,
    target_bps: u64,
    phase: Phase,
    message: Option<String>,
    fanout: Arc<Fanout>,
    ctl: SourceCtl,
    viewers: HashMap<u16, ViewerInfo>,
    last_announce: Option<Instant>,
}

struct Remote {
    sid: String,
    title: String,
    audio: bool,
    w: u32,
    h: u32,
    fps: u32,
    name: String,
    seen: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WatchPhase {
    Connecting,
    Live,
    Ended,
    Failed,
}

struct Watching {
    /// Unique per attempt, so a late message from an earlier connection to the same share is ignored.
    wid: u64,
    sid: String,
    sharer: u16,
    name: String,
    title: String,
    phase: WatchPhase,
    message: Option<String>,
    assembler: Assembler,
    handle: Option<ReceiverHandle>,
    output: ViewerOutput,
    started: Instant,
}

pub struct ShareManager {
    out: UnboundedSender<ShareOut>,
    net: Arc<NetConfig>,
    factory: Option<SourceFactory>,
    sharing: Option<Sharing>,
    available: HashMap<u16, Remote>,
    watching: Option<Watching>,
    next_wid: u64,
    own_id: u16,
}

impl ShareManager {
    pub fn new(out: UnboundedSender<ShareOut>, net: NetConfig, factory: Option<SourceFactory>) -> Self {
        Self { out, net: Arc::new(net), factory, sharing: None, available: HashMap::new(), watching: None, next_wid: 1, own_id: 0 }
    }

    pub fn supported(&self) -> bool {
        self.factory.is_some()
    }

    pub fn set_own_id(&mut self, id: u16) {
        self.own_id = id;
    }

    fn changed(&self) {
        let _ = self.out.send(ShareOut::Changed);
    }

    fn signal(&self, target: SignalTarget, msg: Msg) {
        let _ = self.out.send(ShareOut::Signal { target, data: msg.to_data() });
    }

    // ----------------------------------------------------------- sharing

    pub fn start_share(&mut self, req: SourceRequest) -> Result<(), String> {
        let Some(factory) = self.factory.clone() else {
            return Err("Screensharing is only available on Windows.".into());
        };
        if self.sharing.is_some() {
            return Err("You are already sharing.".into());
        }
        let sid = format!("{:016x}", fastrand::u64(..));
        let fanout = Arc::new(Fanout::default());
        let ctl = SourceCtl { stop: Arc::new(AtomicBool::new(false)), failed: Arc::new(Mutex::new(None)) };
        let audio = req.audio;
        let quality = req.quality;
        self.sharing = Some(Sharing {
            sid: sid.clone(),
            title: String::new(),
            audio,
            w: 0,
            h: 0,
            fps: quality.fps,
            target_bps: quality.bitrate_bps,
            phase: Phase::Starting,
            message: None,
            fanout: fanout.clone(),
            ctl: ctl.clone(),
            viewers: HashMap::new(),
            last_announce: None,
        });
        self.changed();

        // Opening the capture and the encoder can take a second; do it off the engine's thread.
        let out = self.out.clone();
        std::thread::Builder::new()
            .name("share-start".into())
            .spawn(move || {
                let result = factory(req, fanout, ctl.clone());
                let _ = out.send(ShareOut::Run(Box::new(move |m: &mut ShareManager| m.on_source_started(&sid, result))));
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn on_source_started(&mut self, sid: &str, result: Result<SourceInfo>) {
        let Some(s) = self.sharing.as_mut() else {
            return;
        };
        if s.sid != sid {
            return;
        }
        match result {
            Ok(info) => {
                if s.ctl.stop.load(Ordering::Relaxed) {
                    // Stopped while starting.
                    return;
                }
                s.title = clean_title(&info.title);
                s.audio = info.audio;
                s.message = info.warning;
                s.w = info.w;
                s.h = info.h;
                s.fps = info.fps;
                s.phase = Phase::Live;
                s.last_announce = None;
                tracing::info!("screenshare: started {}x{} @ {} fps", info.w, info.h, info.fps);
            }
            Err(e) => {
                tracing::warn!("screenshare: could not start: {e}");
                s.phase = Phase::Failed;
                s.message = Some(e.to_string());
                s.ctl.stop.store(true, Ordering::Relaxed);
            }
        }
        self.changed();
    }

    pub fn stop_share(&mut self) {
        let Some(s) = self.sharing.take() else { return };
        s.ctl.stop.store(true, Ordering::Relaxed);
        s.fanout.close_all();
        if s.phase == Phase::Live {
            self.signal(SignalTarget::Channel, Msg::End { sid: s.sid.clone() });
            for id in s.viewers.keys() {
                self.signal(SignalTarget::Client(*id), Msg::End { sid: s.sid.clone() });
            }
        }
        tracing::info!("screenshare: stopped");
        self.changed();
    }

    fn announce(&self, target: SignalTarget) {
        if let Some(s) = &self.sharing {
            if s.phase == Phase::Live {
                self.signal(
                    target,
                    Msg::Ann { sid: s.sid.clone(), title: s.title.clone(), audio: s.audio, w: s.w, h: s.h, fps: s.fps },
                );
            }
        }
    }

    // ----------------------------------------------------------- watching

    pub fn watch(&mut self, sharer: u16, output: ViewerOutput) -> Result<(), String> {
        let Some(remote) = self.available.get(&sharer) else {
            return Err("That share is no longer available.".into());
        };
        let (sid, name, title) = (remote.sid.clone(), remote.name.clone(), remote.title.clone());
        self.stop_watching();
        let wid = self.next_wid;
        self.next_wid += 1;
        self.watching = Some(Watching {
            wid,
            sid: sid.clone(),
            sharer,
            name,
            title,
            phase: WatchPhase::Connecting,
            message: None,
            assembler: Assembler::default(),
            handle: None,
            output,
            started: Instant::now(),
        });
        self.signal(SignalTarget::Client(sharer), Msg::Watch { sid });
        self.changed();
        Ok(())
    }

    pub fn stop_watching(&mut self) {
        if let Some(mut w) = self.watching.take() {
            if let Some(mut h) = w.handle.take() {
                h.close();
            }
            if w.phase != WatchPhase::Ended {
                self.signal(SignalTarget::Client(w.sharer), Msg::Leave { sid: w.sid });
            }
            self.changed();
        }
    }

    // ------------------------------------------------------- signaling in

    /// A plugin command from another client arrived. `in_channel`: that client is in our channel now.
    pub fn handle_signal(&mut self, from: u16, name: &str, in_channel: bool, data: &str) {
        if from == self.own_id {
            return;
        }
        let Some(msg) = Msg::from_data(data) else { return };
        match msg {
            Msg::Ann { sid, title, audio, w, h, fps } => {
                if !in_channel {
                    return;
                }
                let is_new = !self.available.contains_key(&from);
                self.available.insert(
                    from,
                    Remote { sid, title: clean_title(&title), audio, w, h, fps, name: name.to_string(), seen: Instant::now() },
                );
                if is_new {
                    self.changed();
                }
            }
            Msg::End { sid } => {
                if self.available.get(&from).map(|r| r.sid == sid).unwrap_or(false) {
                    self.available.remove(&from);
                    self.changed();
                }
                let ended = self.watching.as_ref().map(|w| w.sharer == from && w.sid == sid).unwrap_or(false);
                if ended {
                    self.finish_watching(WatchPhase::Ended, Some(format!("{name} stopped sharing.")));
                }
            }
            Msg::Watch { sid } => self.on_watch_request(from, name, in_channel, &sid),
            Msg::Leave { sid } => {
                if let Some(s) = self.sharing.as_mut() {
                    if s.sid == sid && s.viewers.remove(&from).is_some() {
                        s.fanout.remove(&from.to_string());
                        self.changed();
                    }
                }
            }
            Msg::Busy { sid } => {
                if self.watching.as_ref().map(|w| w.sharer == from && w.sid == sid).unwrap_or(false) {
                    self.finish_watching(WatchPhase::Failed, Some("The sharer has no room for more viewers.".into()));
                }
            }
            Msg::Offer { sid, n, of, d } => self.on_offer_piece(from, &sid, n, of, d),
            Msg::Answer { sid, n, of, d } => self.on_answer_piece(from, &sid, n, of, d),
        }
    }

    fn on_watch_request(&mut self, viewer: u16, name: &str, in_channel: bool, sid: &str) {
        let Some(s) = self.sharing.as_mut() else { return };
        if s.sid != sid || s.phase != Phase::Live {
            return;
        }
        if !in_channel {
            return;
        }
        // Someone asking over and over would make the sharer open sockets endlessly.
        if s.viewers.get(&viewer).map(|v| v.asked.elapsed() < Duration::from_secs(2)).unwrap_or(false) {
            return;
        }
        let replacing = s.viewers.contains_key(&viewer);
        if !replacing && s.viewers.len() >= MAX_VIEWERS {
            self.signal(SignalTarget::Client(viewer), Msg::Busy { sid: sid.to_string() });
            return;
        }
        let key = viewer.to_string();
        s.fanout.remove(&key);
        s.viewers.insert(viewer, ViewerInfo { name: name.to_string(), assembler: Assembler::default(), asked: Instant::now() });
        let fanout = s.fanout.clone();
        let sid = s.sid.clone();
        let audio = s.audio;
        let quality_target = s.fps; // only for the log
        self.changed();

        let net = self.net.clone();
        let out = self.out.clone();
        let target = self.sharing.as_ref().map(|s| s.target_bps).unwrap_or(5_000_000);
        let initial = (target / 2).clamp(800_000, 2_500_000);
        std::thread::Builder::new()
            .name("share-offer".into())
            .spawn(move || {
                let cfg = SenderConfig {
                    net: (*net).clone(),
                    audio,
                    initial_bitrate_bps: initial,
                    target_bitrate_bps: target,
                    label: format!("quorum-{sid}"),
                };
                match create_sender(cfg, fanout.key_request.clone()) {
                    Ok((handle, offer)) => {
                        let _ = out.send(ShareOut::Run(Box::new(move |m: &mut ShareManager| {
                            m.on_offer_ready(viewer, &sid, key, handle, offer);
                        })));
                    }
                    Err(e) => {
                        tracing::warn!("screenshare: could not prepare a connection for viewer {viewer}: {e}");
                        let _ = out.send(ShareOut::Run(Box::new(move |m: &mut ShareManager| m.drop_viewer(viewer, &sid))));
                    }
                }
            })
            .ok();
        tracing::info!("screenshare: viewer {name} ({viewer}) asked to watch; target {quality_target} fps");
    }

    fn drop_viewer(&mut self, viewer: u16, sid: &str) {
        if let Some(s) = self.sharing.as_mut() {
            if s.sid == sid {
                s.viewers.remove(&viewer);
                s.fanout.remove(&viewer.to_string());
                self.changed();
            }
        }
    }

    fn on_offer_ready(&mut self, viewer: u16, sid: &str, key: String, handle: super::net::SenderHandle, offer: String) {
        let still_wanted = self.sharing.as_ref().map(|s| s.sid == sid && s.viewers.contains_key(&viewer)).unwrap_or(false);
        if !still_wanted {
            let mut h = handle;
            h.close();
            return;
        }
        if let Some(s) = &self.sharing {
            s.fanout.add(key, handle);
        }
        let chunks = encode_sdp(&offer);
        let of = chunks.len() as u32;
        for (n, d) in chunks.into_iter().enumerate() {
            self.signal(SignalTarget::Client(viewer), Msg::Offer { sid: sid.to_string(), n: n as u32, of, d });
        }
    }

    fn on_answer_piece(&mut self, from: u16, sid: &str, n: u32, of: u32, d: String) {
        let Some(s) = self.sharing.as_mut() else { return };
        if s.sid != sid {
            return;
        }
        let Some(v) = s.viewers.get_mut(&from) else { return };
        match v.assembler.push(n, of, d) {
            Some(Ok(sdp)) => s.fanout.answer(&from.to_string(), sdp),
            Some(Err(e)) => {
                tracing::warn!("screenshare: bad answer from {from}: {e}");
                let sid = s.sid.clone();
                self.drop_viewer(from, &sid);
            }
            None => {}
        }
    }

    fn on_offer_piece(&mut self, from: u16, sid: &str, n: u32, of: u32, d: String) {
        let Some(w) = self.watching.as_mut() else { return };
        if w.sharer != from || w.sid != sid || w.handle.is_some() {
            return;
        }
        match w.assembler.push(n, of, d) {
            Some(Ok(offer)) => {
                let net = self.net.clone();
                let out = self.out.clone();
                let sid = sid.to_string();
                let output = w.output.clone();
                let wid = w.wid;
                std::thread::Builder::new()
                    .name("share-answer".into())
                    .spawn(move || {
                        let sink = Box::new(ViewerPipeline::new(out.clone(), wid, output));
                        let cfg = (*net).clone();
                        match create_receiver(&cfg, &offer, sink) {
                            Ok((handle, answer)) => {
                                let _ = out.send(ShareOut::Run(Box::new(move |m: &mut ShareManager| {
                                    m.on_answer_ready(from, &sid, wid, handle, answer);
                                })));
                            }
                            Err(e) => {
                                let msg = e.to_string();
                                let _ = out.send(ShareOut::Run(Box::new(move |m: &mut ShareManager| {
                                    if m.watching.as_ref().map(|w| w.wid == wid).unwrap_or(false) {
                                        m.finish_watching(WatchPhase::Failed, Some(msg));
                                    }
                                })));
                            }
                        }
                    })
                    .ok();
            }
            Some(Err(e)) => self.finish_watching(WatchPhase::Failed, Some(format!("Bad data from the sharer ({e})."))),
            None => {}
        }
    }

    fn on_answer_ready(&mut self, sharer: u16, sid: &str, wid: u64, handle: ReceiverHandle, answer: String) {
        let ok = self.watching.as_ref().map(|w| w.wid == wid && w.sharer == sharer).unwrap_or(false);
        if !ok {
            let mut h = handle;
            h.close();
            return;
        }
        if let Some(w) = self.watching.as_mut() {
            w.handle = Some(handle);
        }
        let chunks = encode_sdp(&answer);
        let of = chunks.len() as u32;
        for (n, d) in chunks.into_iter().enumerate() {
            self.signal(SignalTarget::Client(sharer), Msg::Answer { sid: sid.to_string(), n: n as u32, of, d });
        }
    }

    fn finish_watching(&mut self, phase: WatchPhase, message: Option<String>) {
        if let Some(w) = self.watching.as_mut() {
            w.phase = phase;
            w.message = message;
            if let Some(mut h) = w.handle.take() {
                h.close();
            }
        }
        self.changed();
    }

    fn on_viewer_connected(&mut self, wid: u64) {
        if let Some(w) = self.watching.as_mut() {
            if w.wid == wid && w.phase == WatchPhase::Connecting {
                w.phase = WatchPhase::Live;
                tracing::info!("screenshare: connected to {} after {:?}", w.name, w.started.elapsed());
                self.changed();
            }
        }
    }

    fn on_viewer_closed(&mut self, wid: u64, reason: &str) {
        let matches = self.watching.as_ref().map(|w| w.wid == wid && matches!(w.phase, WatchPhase::Connecting | WatchPhase::Live)).unwrap_or(false);
        if matches {
            let r = if reason.is_empty() || reason == "closed" { "The connection ended.".to_string() } else { format!("The connection ended: {reason}.") };
            self.finish_watching(WatchPhase::Ended, Some(r));
        }
    }

    // ------------------------------------------------------------- upkeep

    /// Called about once a second. `members` are the client ids in our channel, `names` all known names.
    pub fn tick(&mut self, members: &HashSet<u16>, names: &HashMap<u16, String>) {
        let mut changed = false;

        // Sharing: report capture failures, drop viewers that left, drop dead connections, announce.
        let mut announce = false;
        let mut failed_message: Option<String> = None;
        if let Some(s) = self.sharing.as_mut() {
            if s.phase == Phase::Live {
                if let Some(why) = s.ctl.failed.lock().ok().and_then(|f| f.clone()) {
                    failed_message = Some(why);
                }
            }
            let gone: Vec<u16> = s.viewers.keys().copied().filter(|id| !members.contains(id)).collect();
            for id in gone {
                s.viewers.remove(&id);
                s.fanout.remove(&id.to_string());
                changed = true;
            }
            for (key, reason) in s.fanout.reap() {
                if let Ok(id) = key.parse::<u16>() {
                    tracing::info!("screenshare: viewer {id} ended: {reason}");
                    s.viewers.remove(&id);
                    changed = true;
                }
            }
            if s.phase == Phase::Live && s.last_announce.map(|t| t.elapsed() >= ANNOUNCE_EVERY).unwrap_or(true) {
                s.last_announce = Some(Instant::now());
                announce = true;
            }
        }
        if let Some(why) = failed_message {
            tracing::warn!("screenshare: capture stopped: {why}");
            if let Some(s) = self.sharing.as_mut() {
                s.message = Some(why);
                s.phase = Phase::Failed;
            }
            // Tell viewers it is over, then keep the failed state visible until the user dismisses it.
            if let Some(s) = self.sharing.as_ref() {
                s.fanout.close_all();
                let sid = s.sid.clone();
                self.signal(SignalTarget::Channel, Msg::End { sid });
            }
            changed = true;
        }
        if announce {
            self.announce(SignalTarget::Channel);
        }

        // Shares seen: forget stale ones and ones whose owner left the channel; refresh names.
        let before = self.available.len();
        self.available.retain(|id, r| members.contains(id) && r.seen.elapsed() < ANNOUNCE_STALE);
        for (id, r) in self.available.iter_mut() {
            if let Some(n) = names.get(id) {
                r.name = n.clone();
            }
        }
        if self.available.len() != before {
            changed = true;
        }

        // Watching: the sharer left the channel or stopped announcing.
        let lost = self.watching.as_ref().map(|w| matches!(w.phase, WatchPhase::Connecting | WatchPhase::Live) && !members.contains(&w.sharer)).unwrap_or(false);
        if lost {
            self.finish_watching(WatchPhase::Ended, Some("The sharer left the channel.".into()));
        }
        let timed_out = self.watching.as_ref().map(|w| w.phase == WatchPhase::Connecting && w.started.elapsed() > Duration::from_secs(35)).unwrap_or(false);
        if timed_out {
            self.finish_watching(WatchPhase::Failed, Some("Could not connect to the sharer. If this keeps happening, set up a relay in Settings, Screen sharing.".into()));
        }

        if changed {
            self.changed();
        }
    }

    /// A new client joined our channel: tell them about our share right away.
    pub fn client_entered_channel(&mut self, id: u16) {
        if id != self.own_id {
            self.announce(SignalTarget::Client(id));
        }
    }

    /// We moved to another channel: the old channel's shares and viewers no longer apply.
    pub fn own_channel_changed(&mut self) {
        self.available.clear();
        if let Some(s) = self.sharing.as_mut() {
            s.last_announce = None;
        }
        self.changed();
    }

    /// Dismiss a failed share or ended watch from the interface.
    pub fn dismiss(&mut self) {
        if self.sharing.as_ref().map(|s| s.phase == Phase::Failed).unwrap_or(false) {
            self.stop_share();
        }
        if self.watching.as_ref().map(|w| matches!(w.phase, WatchPhase::Ended | WatchPhase::Failed)).unwrap_or(false) {
            self.watching = None;
            self.changed();
        }
    }

    /// Everything (connection lost, app closing).
    pub fn shutdown(&mut self) {
        if let Some(s) = self.sharing.take() {
            s.ctl.stop.store(true, Ordering::Relaxed);
            s.fanout.close_all();
        }
        if let Some(mut w) = self.watching.take() {
            if let Some(mut h) = w.handle.take() {
                h.close();
            }
        }
        self.available.clear();
        self.changed();
    }

    pub fn snapshot(&self) -> Value {
        let sharing = self.sharing.as_ref().map(|s| {
            let live: HashSet<String> = s.fanout.connected_keys().into_iter().collect();
            let mut viewers: Vec<Value> = s
                .viewers
                .iter()
                .map(|(id, v)| json!({ "id": id, "name": v.name, "live": live.contains(&id.to_string()) }))
                .collect();
            viewers.sort_by_key(|v| v["id"].as_u64());
            json!({
                "title": s.title, "audio": s.audio, "w": s.w, "h": s.h, "fps": s.fps,
                "state": match s.phase { Phase::Starting => "starting", Phase::Live => "live", Phase::Failed => "error" },
                "message": s.message,
                "viewers": viewers,
                "maxViewers": MAX_VIEWERS,
            })
        });
        let mut available: Vec<Value> = self
            .available
            .iter()
            .map(|(id, r)| {
                json!({
                    "clientId": id, "name": r.name, "title": r.title, "audio": r.audio, "w": r.w, "h": r.h, "fps": r.fps,
                    "watching": self.watching.as_ref().map(|w| w.sharer == *id && matches!(w.phase, WatchPhase::Connecting | WatchPhase::Live)).unwrap_or(false),
                })
            })
            .collect();
        available.sort_by_key(|v| v["clientId"].as_u64());
        let watching = self.watching.as_ref().map(|w| {
            json!({
                "clientId": w.sharer, "name": w.name, "title": w.title,
                "state": match w.phase { WatchPhase::Connecting => "connecting", WatchPhase::Live => "live", WatchPhase::Ended => "ended", WatchPhase::Failed => "error" },
                "message": w.message,
            })
        });
        json!({ "supported": self.supported(), "sharing": sharing, "available": available, "watching": watching })
    }

    #[cfg(test)]
    fn sharing_viewer_count(&self) -> usize {
        self.sharing.as_ref().map(|s| s.viewers.len()).unwrap_or(0)
    }

    #[cfg(test)]
    fn is_watching_live(&self) -> bool {
        self.watching.as_ref().map(|w| w.phase == WatchPhase::Live).unwrap_or(false)
    }
}

// ------------------------------------------------------------- viewer side

/// Turns what the connection delivers into what the interface and speakers need.
struct ViewerPipeline {
    out: UnboundedSender<ShareOut>,
    wid: u64,
    output: ViewerOutput,
    params: ParamSets,
    codec: Option<String>,
    last_sps: Vec<u8>,
    got_key: bool,
    opus: Option<OpusDecoder>,
    pcm: Vec<f32>,
}

impl ViewerPipeline {
    fn new(out: UnboundedSender<ShareOut>, wid: u64, output: ViewerOutput) -> Self {
        let opus = OpusDecoder::new(audiopus::SampleRate::Hz48000, audiopus::Channels::Stereo).ok();
        Self { out, wid, output, params: ParamSets::default(), codec: None, last_sps: Vec::new(), got_key: false, opus, pcm: vec![0.0; 5760 * 2] }
    }
}

impl ViewerSink for ViewerPipeline {
    fn video(&mut self, data: &[u8], pts_us: u64) {
        let (au, key) = self.params.process(data);
        if key {
            // The decoder setup is repeated with every keyframe, so a viewer panel that opened late or
            // recovered from an error can still start. The tag changes when the parameter set does (for
            // example when the shared window is resized), which tells the panel to set the decoder up again.
            if let Some(sps) = self.params.sps.as_deref() {
                if let Some(codec) = annexb::codec_string(sps) {
                    (self.output.video)(msg_config(&format!("{codec}|{:08x}", fnv32(sps))));
                    self.codec = Some(codec);
                    self.last_sps = sps.to_vec();
                }
            }
            self.got_key = true;
        }
        if !self.got_key || self.codec.is_none() {
            return;
        }
        (self.output.video)(msg_frame(key, pts_us, &au));
    }

    fn audio(&mut self, data: &[u8]) {
        let Some(dec) = self.opus.as_mut() else { return };
        let Ok(packet) = audiopus::packet::Packet::try_from(data) else { return };
        let Ok(out) = audiopus::MutSignals::try_from(&mut self.pcm[..]) else { return };
        match dec.decode_float(Some(packet), out, false) {
            Ok(frames) => (self.output.audio)(&self.pcm[..frames * 2]),
            Err(e) => tracing::debug!("screenshare: audio decode failed: {e}"),
        }
    }

    fn connected(&mut self) {
        let wid = self.wid;
        let _ = self.out.send(ShareOut::Run(Box::new(move |m: &mut ShareManager| m.on_viewer_connected(wid))));
    }

    fn closed(&mut self, reason: &str) {
        let (wid, reason) = (self.wid, reason.to_string());
        let _ = self.out.send(ShareOut::Run(Box::new(move |m: &mut ShareManager| m.on_viewer_closed(wid, &reason))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::share::net::{AudioPacket, VideoFrame};
    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

    /// A "TeamSpeak server" for two clients: carries signals between two managers and runs worker results.
    struct Rig {
        a: ShareManager,
        b: ShareManager,
        a_rx: UnboundedReceiver<ShareOut>,
        b_rx: UnboundedReceiver<ShareOut>,
        a_changes: usize,
        b_changes: usize,
    }

    const A: u16 = 11; // the sharer
    const B: u16 = 22; // the viewer

    impl Rig {
        fn pump(&mut self) {
            loop {
                let mut busy = false;
                while let Ok(o) = self.a_rx.try_recv() {
                    busy = true;
                    match o {
                        ShareOut::Signal { data, .. } => self.b.handle_signal(A, "Alice", true, &data),
                        ShareOut::Changed => self.a_changes += 1,
                        ShareOut::Run(f) => f(&mut self.a),
                    }
                }
                while let Ok(o) = self.b_rx.try_recv() {
                    busy = true;
                    match o {
                        ShareOut::Signal { data, .. } => self.a.handle_signal(B, "Bob", true, &data),
                        ShareOut::Changed => self.b_changes += 1,
                        ShareOut::Run(f) => f(&mut self.b),
                    }
                }
                if !busy {
                    break;
                }
            }
        }

        fn wait(&mut self, what: &str, mut cond: impl FnMut(&mut Rig) -> bool) {
            let start = Instant::now();
            loop {
                self.pump();
                if cond(self) {
                    return;
                }
                assert!(start.elapsed() < Duration::from_secs(15), "timed out waiting for: {what}");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    /// A source that pushes synthetic frames until stopped.
    fn fake_source() -> SourceFactory {
        Arc::new(|req, fanout, ctl| {
            let fps = req.quality.fps;
            std::thread::spawn(move || {
                let t0 = Instant::now();
                let mut i = 0u64;
                while !ctl.stop.load(Ordering::Relaxed) {
                    let key = i % 30 == 0 || fanout.key_request.swap(false, Ordering::Relaxed);
                    let body: Vec<u8> = (0..if key { 15_000 } else { 1_200 }).map(|k| ((k as u64 * 7 + i) % 250) as u8 + 1).collect();
                    let mut nals: Vec<Vec<u8>> = Vec::new();
                    if key {
                        nals.push([&[0x67u8, 0x64, 0x00, 0x28][..], &body[..12]].concat());
                        nals.push([&[0x68u8][..], &body[..5]].concat());
                        nals.push([&[0x65u8][..], &body].concat());
                    } else {
                        nals.push([&[0x41u8][..], &body].concat());
                    }
                    let data = annexb::join_nals(nals.iter().map(|n| &n[..]));
                    fanout.push_video(Arc::new(VideoFrame { data: data.into(), key, pts_us: t0.elapsed().as_micros() as u64 }));
                    if i % 2 == 0 {
                        fanout.push_audio(Arc::new(AudioPacket { data: vec![0u8; 3].into(), pts_samples: i * 480 }));
                    }
                    i += 1;
                    std::thread::sleep(Duration::from_millis(1000 / fps as u64));
                }
            });
            Ok(SourceInfo { title: "Test Window".into(), w: 1280, h: 720, fps, audio: req.audio, warning: None })
        })
    }

    #[test]
    fn share_discover_watch_and_stop() {
        let (a_tx, a_rx) = unbounded_channel();
        let (b_tx, b_rx) = unbounded_channel();
        let net = || NetConfig { stun: vec![], include_loopback: true, relay: None };
        let mut rig = Rig {
            a: ShareManager::new(a_tx, net(), Some(fake_source())),
            b: ShareManager::new(b_tx, net(), None),
            a_rx,
            b_rx,
            a_changes: 0,
            b_changes: 0,
        };
        rig.a.set_own_id(A);
        rig.b.set_own_id(B);
        let members: HashSet<u16> = [A, B].into_iter().collect();
        let names: HashMap<u16, String> = [(A, "Alice".to_string()), (B, "Bob".to_string())].into_iter().collect();

        // Alice starts sharing; the next tick announces it; Bob sees it.
        rig.a.start_share(SourceRequest { source: SourceSpec::Monitor(1), quality: Quality::preset("720p30"), audio: true }).unwrap();
        rig.wait("share to go live", |r| r.a.snapshot()["sharing"]["state"] == "live");
        rig.a.tick(&members, &names);
        rig.wait("Bob to see the share", |r| !r.b.snapshot()["available"].as_array().unwrap().is_empty());
        let avail = rig.b.snapshot()["available"][0].clone();
        assert_eq!(avail["name"], "Alice");
        assert_eq!(avail["title"], "Test Window");

        // Bob watches; frames and audio arrive at his outputs.
        let frames: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
        let audio_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (f2, a2) = (frames.clone(), audio_calls.clone());
        let output = ViewerOutput {
            video: Arc::new(move |m| f2.lock().unwrap().push(m)),
            audio: Arc::new(move |_| {
                a2.fetch_add(1, Ordering::Relaxed);
            }),
        };
        rig.b.watch(A, output).unwrap();
        rig.wait("Bob to be live", |r| r.b.is_watching_live());
        assert_eq!(rig.a.sharing_viewer_count(), 1);
        rig.wait("some frames", |_r| frames.lock().unwrap().len() >= 30);
        {
            let f = frames.lock().unwrap();
            assert_eq!(f[0][0], 3, "the first message must be the decoder configuration");
            assert!(std::str::from_utf8(&f[0][1..]).unwrap().starts_with("avc1.640028|"));
            assert_eq!(f[1][0], 1, "then a keyframe");
            assert!(f.iter().skip(1).all(|m| m[0] == 0 || m[0] == 1));
        }

        // Bob stops; Alice's viewer list empties. Then Bob watches again, and Alice stops sharing.
        rig.b.stop_watching();
        rig.wait("Alice to drop Bob", |r| r.a.sharing_viewer_count() == 0);
        let (f3, a3) = (frames.clone(), audio_calls.clone());
        let output = ViewerOutput { video: Arc::new(move |m| f3.lock().unwrap().push(m)), audio: Arc::new(move |_| { a3.fetch_add(1, Ordering::Relaxed); }) };
        rig.b.watch(A, output).unwrap();
        rig.wait("Bob live again", |r| r.b.is_watching_live());
        rig.a.stop_share();
        rig.wait("Bob to be told", |r| r.b.snapshot()["watching"]["state"] == "ended");
        assert!(rig.b.snapshot()["available"].as_array().unwrap().is_empty());
        rig.b.dismiss();
        assert!(rig.b.snapshot()["watching"].is_null());
        println!("changes seen: alice {} bob {}; audio callbacks {}", rig.a_changes, rig.b_changes, audio_calls.load(Ordering::Relaxed));
    }

    #[test]
    fn leaving_the_channel_removes_a_viewer() {
        let (a_tx, a_rx) = unbounded_channel();
        let (b_tx, b_rx) = unbounded_channel();
        let net = || NetConfig { stun: vec![], include_loopback: true, relay: None };
        let mut rig = Rig { a: ShareManager::new(a_tx, net(), Some(fake_source())), b: ShareManager::new(b_tx, net(), None), a_rx, b_rx, a_changes: 0, b_changes: 0 };
        rig.a.set_own_id(A);
        rig.b.set_own_id(B);
        let both: HashSet<u16> = [A, B].into_iter().collect();
        let only_a: HashSet<u16> = [A].into_iter().collect();
        let only_b: HashSet<u16> = [B].into_iter().collect();
        let names = HashMap::new();
        rig.a.start_share(SourceRequest { source: SourceSpec::Monitor(1), quality: Quality::preset("720p30"), audio: false }).unwrap();
        rig.wait("live", |r| r.a.snapshot()["sharing"]["state"] == "live");
        rig.a.tick(&both, &names);
        rig.wait("seen", |r| !r.b.snapshot()["available"].as_array().unwrap().is_empty());
        let output = ViewerOutput { video: Arc::new(|_| {}), audio: Arc::new(|_| {}) };
        rig.b.watch(A, output).unwrap();
        rig.wait("watching", |r| r.b.is_watching_live());
        rig.a.tick(&only_a, &names);
        assert_eq!(rig.a.sharing_viewer_count(), 0);
        // Bob's own view: he is now somewhere without Alice.
        rig.b.tick(&only_b, &names);
        assert_eq!(rig.b.snapshot()["watching"]["state"], "ended");
        rig.a.stop_share();
    }

    #[test]
    fn full_room_says_busy() {
        let (a_tx, mut a_rx) = unbounded_channel();
        let mut a = ShareManager::new(a_tx, NetConfig { stun: vec![], include_loopback: true, relay: None }, Some(fake_source()));
        a.set_own_id(1);
        a.start_share(SourceRequest { source: SourceSpec::Monitor(1), quality: Quality::preset("720p30"), audio: false }).unwrap();
        // Let the start finish.
        let start = Instant::now();
        while a.snapshot()["sharing"]["state"] != "live" {
            while let Ok(o) = a_rx.try_recv() {
                if let ShareOut::Run(f) = o {
                    f(&mut a);
                }
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        let sid = a.sharing.as_ref().unwrap().sid.clone();
        for id in 10..10 + MAX_VIEWERS as u16 {
            a.handle_signal(id, "v", true, &Msg::Watch { sid: sid.clone() }.to_data());
        }
        assert_eq!(a.sharing_viewer_count(), MAX_VIEWERS);
        while a_rx.try_recv().is_ok() {}
        a.handle_signal(99, "late", true, &Msg::Watch { sid: sid.clone() }.to_data());
        let mut busy = false;
        while let Ok(o) = a_rx.try_recv() {
            if let ShareOut::Signal { target: SignalTarget::Client(99), data } = o {
                busy = matches!(Msg::from_data(&data), Some(Msg::Busy { .. }));
            }
        }
        assert!(busy, "the fifth viewer must be told there is no room");
        // Someone outside the channel is ignored.
        let before = a.sharing_viewer_count();
        a.handle_signal(77, "stranger", false, &Msg::Watch { sid }.to_data());
        assert_eq!(a.sharing_viewer_count(), before);
        a.shutdown();
    }
}
