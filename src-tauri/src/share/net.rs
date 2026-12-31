//! The network side of screensharing: one WebRTC-style connection (ICE, DTLS, SRTP) per viewer, using the
//! `str0m` library. The sharer encodes once and every viewer's connection sends the same frames.
//!
//! Each connection runs on its own thread with its own UDP socket. Nothing here knows about TeamSpeak,
//! capture or the user interface: the offer and answer are plain text that the caller delivers (through
//! the TeamSpeak server), and decoded-side data leaves through the `ViewerSink` trait.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use str0m::bwe::{Bitrate, BweKind};
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, KeyframeRequestKind, MediaKind, MediaTime, Mid};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc};

use super::relay::{self, Relay, RelayMode};
use super::stun;
use super::turn::TurnClient;

/// How long a connection may take to come up before it is abandoned.
pub(super) const CONNECT_TIMEOUT: Duration = Duration::from_secs(25);
/// Video frames waiting for a slow viewer before frames are dropped for that viewer.
const QUEUE_FRAMES: usize = 6;

/// One encoded video frame (an H.264 access unit in Annex B form).
pub struct VideoFrame {
    pub data: Arc<[u8]>,
    pub key: bool,
    /// Microseconds since the share started.
    pub pts_us: u64,
}

/// One Opus audio packet (20 ms of 48 kHz stereo).
pub struct AudioPacket {
    pub data: Arc<[u8]>,
    /// 48 kHz samples since the share started.
    pub pts_samples: u64,
}

pub enum PeerMsg {
    Video(Arc<VideoFrame>),
    Audio(Arc<AudioPacket>),
    Answer(String),
    Close,
}

/// State shared between a connection's thread and the code that manages it.
pub struct PeerShared {
    pub connected: AtomicBool,
    pub dead: AtomicBool,
    /// The sender's estimate of how much this viewer can receive (bits per second), 0 = unknown.
    pub estimate_bps: AtomicU64,
    /// Why it ended, for the log and the user.
    pub reason: std::sync::Mutex<String>,
}

impl PeerShared {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            connected: AtomicBool::new(false),
            dead: AtomicBool::new(false),
            estimate_bps: AtomicU64::new(0),
            reason: std::sync::Mutex::new(String::new()),
        })
    }

    pub(super) fn finish(&self, why: &str) {
        if let Ok(mut r) = self.reason.lock() {
            if r.is_empty() {
                *r = why.to_string();
            }
        }
        self.connected.store(false, Ordering::Relaxed);
        self.dead.store(true, Ordering::Relaxed);
    }

    pub fn reason(&self) -> String {
        self.reason.lock().map(|r| r.clone()).unwrap_or_default()
    }
}

#[derive(Clone)]
pub struct NetConfig {
    /// STUN servers ("host:port") used to learn the public address.
    pub stun: Vec<String>,
    /// Offer loopback addresses too. Only for tests.
    pub include_loopback: bool,
    /// The relay to fall back on (or insist on), if one is set up.
    pub relay: Option<Arc<Relay>>,
}

impl Default for NetConfig {
    fn default() -> Self {
        Self { stun: stun::DEFAULT_SERVERS.iter().map(|s| s.to_string()).collect(), include_loopback: false, relay: None }
    }
}

/// The local IPv4 addresses worth offering to the other side.
fn local_ips(include_loopback: bool) -> Vec<Ipv4Addr> {
    let mut out: Vec<Ipv4Addr> = Vec::new();
    if let Ok(list) = if_addrs::get_if_addrs() {
        for i in list {
            if let IpAddr::V4(v4) = i.ip() {
                let ok = !v4.is_link_local() && !v4.is_unspecified() && (include_loopback || !v4.is_loopback());
                if ok && !out.contains(&v4) {
                    out.push(v4);
                }
            }
        }
    }
    // Generous: a PC with virtual adapters (Hyper-V, WSL, VPNs) can have many, and the useful one must not be cut off.
    out.truncate(12);
    out
}

/// Socket plus the candidates for it, all gathered before the offer or answer is written.
pub(super) struct Endpoint {
    pub(super) socket: UdpSocket,
    pub(super) hosts: Vec<SocketAddr>,
    pub(super) candidates: Vec<Candidate>,
    /// Our allocation on the relay, if we asked for one, and the address peers reach it at.
    pub(super) turn: Option<TurnClient>,
    pub(super) relayed: Option<SocketAddr>,
}

pub(super) fn open_endpoint(cfg: &NetConfig) -> Result<Endpoint> {
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| anyhow!("Could not open a network port: {e}"))?;
    let port = socket.local_addr()?.port();
    let hosts: Vec<SocketAddr> = local_ips(cfg.include_loopback).into_iter().map(|ip| SocketAddr::new(IpAddr::V4(ip), port)).collect();
    if hosts.is_empty() {
        return Err(anyhow!("No network connection found"));
    }
    let mut candidates: Vec<Candidate> = hosts.iter().filter_map(|a| Candidate::host(*a, "udp").ok()).collect();
    let mode = cfg.relay.as_ref().map(|r| r.mode()).unwrap_or(RelayMode::Off);

    // The address the internet sees us at, through the router. Skipped for tests (loopback only) and when
    // everything goes through the relay anyway.
    if !cfg.include_loopback && mode != RelayMode::Always {
        for server in &cfg.stun {
            let Some(addr) = stun::resolve(server) else { continue };
            if let Some(mapped) = stun::mapped_address(&socket, addr, Duration::from_millis(900)) {
                if !hosts.contains(&mapped) {
                    if let Ok(c) = Candidate::server_reflexive(mapped, hosts[0], "udp") {
                        candidates.push(c);
                    }
                }
                break;
            }
        }
    }

    // An address on the relay. It costs nothing while the direct path works: the relay only carries packets
    // if the connection ends up using that path.
    let mut turn = None;
    let mut relayed = None;
    if mode != RelayMode::Off {
        if let Some(r) = &cfg.relay {
            match r.servers().and_then(|list| relay::allocate_any(&list, &socket)) {
                Ok(client) => {
                    if let Some(a) = &client.allocation {
                        if let Ok(c) = Candidate::relayed(a.relayed, hosts[0], "udp") {
                            // "Always relay": offer nothing else, so the other side only ever sees the relay.
                            if mode == RelayMode::Always {
                                candidates.clear();
                            }
                            candidates.push(c);
                            relayed = Some(a.relayed);
                        }
                    }
                    turn = Some(client);
                }
                Err(e) => {
                    tracing::warn!("share: the relay is not available: {e}");
                    if mode == RelayMode::Always {
                        return Err(anyhow!("The relay is not available ({e})"));
                    }
                }
            }
        }
    }
    Ok(Endpoint { socket, hosts, candidates, turn, relayed })
}

/// Addresses named in the `a=candidate:` lines of a session description.
fn candidate_ips(sdp: &str) -> Vec<IpAddr> {
    let mut out = Vec::new();
    for line in sdp.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("a=candidate:") {
            // foundation component transport priority address port typ ...
            if let Some(ip) = rest.split_whitespace().nth(4).and_then(|a| a.parse::<IpAddr>().ok()) {
                if !out.contains(&ip) {
                    out.push(ip);
                }
            }
        }
    }
    out
}

impl Endpoint {
    /// Tell the relay which addresses may send to our relay address (the peer's candidates).
    pub(super) fn permit_peers(&mut self, sdp: &str) {
        let Some(turn) = self.turn.as_mut() else { return };
        let mut out = Vec::new();
        let now = Instant::now();
        for ip in candidate_ips(sdp) {
            turn.ensure_permission(ip, now, &mut out);
        }
        for p in out {
            turn.send(&self.socket, &p);
        }
    }
}

fn pick_destination(hosts: &[SocketAddr], source: SocketAddr) -> SocketAddr {
    if let IpAddr::V4(s) = source.ip() {
        let so = s.octets();
        for h in hosts {
            if let IpAddr::V4(l) = h.ip() {
                let lo = l.octets();
                if lo[0] == so[0] && lo[1] == so[1] && lo[2] == so[2] {
                    return *h;
                }
            }
        }
        if s.is_loopback() {
            if let Some(h) = hosts.iter().find(|h| h.ip().is_loopback()) {
                return *h;
            }
        }
    }
    hosts[0]
}

pub(super) trait Handler {
    /// Called every cycle. False ends the connection.
    fn tick(&mut self, rtc: &mut Rtc) -> bool;
    fn event(&mut self, rtc: &mut Rtc, event: Event);
}

/// Windows wakes a waiting thread only on its clock tick (about 15 ms) unless a program asks for finer ticks.
/// The send loop waits for packets for a few milliseconds at a time, so without this it sends in bursts,
/// which adds delay and makes the bandwidth estimate read low.
struct FineTimer;

impl FineTimer {
    fn new() -> Self {
        #[cfg(windows)]
        unsafe {
            windows::Win32::Media::timeBeginPeriod(1);
        }
        FineTimer
    }
}

impl Drop for FineTimer {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            windows::Win32::Media::timeEndPeriod(1);
        }
    }
}

/// The loop every connection runs: send what the library wants sent, hand events to the handler, wait a
/// moment for packets, feed them in.
pub(super) fn drive(mut rtc: Rtc, mut ep: Endpoint, shared: &PeerShared, handler: &mut dyn Handler) {
    let _fine_timer = FineTimer::new();
    let mut buf = vec![0u8; 2048];
    let mut relay_out: Vec<Vec<u8>> = Vec::new();
    let mut relay_failure_logged = false;
    let mut stream_burst = 0u32;
    'outer: loop {
        if !handler.tick(&mut rtc) {
            shared.finish("closed");
            break;
        }
        let timeout = loop {
            match rtc.poll_output() {
                Ok(Output::Timeout(t)) => break t,
                Ok(Output::Transmit(t)) => {
                    // Packets that leave from our relay address go to the relay server, wrapped, which
                    // passes them on to the peer. Everything else is sent directly.
                    match (ep.turn.as_mut(), ep.relayed) {
                        (Some(turn), Some(relayed)) if t.source == relayed => {
                            turn.ensure_permission(t.destination.ip(), Instant::now(), &mut relay_out);
                            relay_out.push(turn.wrap(t.destination, &t.contents));
                            for p in relay_out.drain(..) {
                                turn.send(&ep.socket, &p);
                            }
                        }
                        _ => {
                            let _ = ep.socket.send_to(&t.contents, t.destination);
                        }
                    }
                }
                Ok(Output::Event(e)) => handler.event(&mut rtc, e),
                Err(e) => {
                    shared.finish(&format!("connection error: {e}"));
                    break 'outer;
                }
            }
        };
        if !rtc.is_alive() {
            shared.finish("connection ended");
            break;
        }

        // Keep the relay allocation and permissions alive.
        if let Some(turn) = ep.turn.as_mut() {
            turn.poll(Instant::now(), &mut relay_out);
            for p in relay_out.drain(..) {
                turn.send(&ep.socket, &p);
            }
            if let Some(f) = &turn.failure {
                if !relay_failure_logged {
                    relay_failure_logged = true;
                    tracing::warn!("share: relay problem: {f}");
                }
            }
        }

        // Messages from a relay that is reached over TCP or TLS arrive on their own connection, not the socket.
        // One at a time, with the connection's output handled in between like for datagrams: it holds only a
        // few incoming packets at once. Every eighth, the socket gets a turn too.
        if let Some(msg) = ep.turn.as_ref().and_then(|t| t.stream_recv()) {
            let now = Instant::now();
            let relayed = ep.relayed;
            let Some(turn) = ep.turn.as_mut() else { break };
            let got = turn.handle_packet(&msg, now, &mut relay_out);
            for p in relay_out.drain(..) {
                turn.send(&ep.socket, &p);
            }
            if let (Some((peer, bytes)), Some(r)) = (got, relayed) {
                if let Ok(contents) = bytes.as_slice().try_into() {
                    let input = Input::Receive(now, Receive { proto: Protocol::Udp, source: peer, destination: r, contents });
                    if let Err(e) = rtc.handle_input(input) {
                        shared.finish(&format!("connection error: {e}"));
                        break 'outer;
                    }
                }
            }
            stream_burst += 1;
            if stream_burst < 8 {
                continue 'outer;
            }
        }
        stream_burst = 0;

        let wait = timeout.saturating_duration_since(Instant::now()).min(Duration::from_millis(4)).max(Duration::from_millis(1));
        let _ = ep.socket.set_read_timeout(Some(wait));
        match ep.socket.recv_from(&mut buf) {
            Ok((n, source)) => {
                let now = Instant::now();
                // From the relay server: either an answer to one of our requests, or data from a peer.
                let from_relay = ep.turn.as_ref().map(|t| t.server_addr() == source).unwrap_or(false);
                let (source, destination, data): (SocketAddr, SocketAddr, Option<Vec<u8>>) = if from_relay {
                    let turn = ep.turn.as_mut().expect("checked above");
                    let relayed = ep.relayed;
                    let got = turn.handle_packet(&buf[..n], now, &mut relay_out);
                    for p in relay_out.drain(..) {
                        turn.send(&ep.socket, &p);
                    }
                    match (got, relayed) {
                        (Some((peer, bytes)), Some(r)) => (peer, r, Some(bytes)),
                        _ => (source, source, None),
                    }
                } else {
                    (source, pick_destination(&ep.hosts, source), Some(buf[..n].to_vec()))
                };
                if let Some(bytes) = data {
                    if let Ok(contents) = bytes.as_slice().try_into() {
                        let input = Input::Receive(now, Receive { proto: Protocol::Udp, source, destination, contents });
                        if let Err(e) = rtc.handle_input(input) {
                            shared.finish(&format!("connection error: {e}"));
                            break;
                        }
                    }
                }
            }
            Err(e) => match e.kind() {
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => {}
                // Windows reports an earlier "port unreachable" on the next read; harmless.
                std::io::ErrorKind::ConnectionReset => {}
                _ => {
                    shared.finish(&format!("network error: {e}"));
                    break;
                }
            },
        }
        if let Err(e) = rtc.handle_input(Input::Timeout(Instant::now())) {
            shared.finish(&format!("connection error: {e}"));
            break;
        }
    }
    rtc.disconnect();
}

fn build_rtc(initial_bitrate: Option<u64>) -> Rtc {
    let mut b = Rtc::builder().clear_codecs().enable_h264(true).enable_opus(true, false).set_send_buffer_video(3000);
    if let Some(bps) = initial_bitrate {
        // Unsmoothed: the default averages the last three seconds, which reacts too slowly to a connection that
        // gets worse and lets a queue (delay) build up before the encoder is told to slow down.
        b = b.enable_bwe(Some(Bitrate::bps(bps))).set_bwe_smoothing(false);
    }
    b.build(Instant::now())
}

/// A connection that only carries files and voice messages: no media, just one reliable data channel.
pub(super) fn build_data_rtc() -> Rtc {
    Rtc::builder().set_sctp_max_buffered_amount(1024 * 1024).build(Instant::now())
}

// ================================================================== sender

pub struct SenderHandle {
    pub tx: SyncSender<PeerMsg>,
    pub shared: Arc<PeerShared>,
    pub(super) join: Option<JoinHandle<()>>,
}

impl SenderHandle {
    /// Queue a frame for this viewer. Frames are dropped for a viewer that cannot keep up; the caller
    /// then asks for a new keyframe (see `Fanout`).
    pub fn try_send(&self, msg: PeerMsg) -> bool {
        self.tx.try_send(msg).is_ok()
    }

    pub fn close(&mut self) {
        let _ = self.tx.try_send(PeerMsg::Close);
        self.shared.dead.store(true, Ordering::Relaxed);
        if let Some(j) = self.join.take() {
            // The thread ends within a few milliseconds of the Close message.
            std::thread::spawn(move || {
                let _ = j.join();
            });
        }
    }
}

pub struct SenderConfig {
    pub net: NetConfig,
    pub audio: bool,
    pub initial_bitrate_bps: u64,
    pub target_bitrate_bps: u64,
    /// Stream label inside the connection.
    pub label: String,
}

/// Start a connection for one viewer. Returns the handle and the offer text to deliver to the viewer.
/// Blocks for up to a second or two while the public address is looked up, so call it from a worker thread.
pub fn create_sender(cfg: SenderConfig, key_request: Arc<AtomicBool>) -> Result<(SenderHandle, String)> {
    let ep = open_endpoint(&cfg.net)?;
    let mut rtc = build_rtc(Some(cfg.initial_bitrate_bps));
    for c in &ep.candidates {
        rtc.add_local_candidate(c.clone());
    }
    let mut api = rtc.sdp_api();
    let vmid = api.add_media(MediaKind::Video, Direction::SendOnly, Some(cfg.label.clone()), None, None);
    let amid = if cfg.audio { Some(api.add_media(MediaKind::Audio, Direction::SendOnly, Some(cfg.label.clone()), None, None)) } else { None };
    let (offer, pending) = api.apply().ok_or_else(|| anyhow!("could not create the offer"))?;
    let offer_text = offer.to_sdp_string();

    let (tx, rx) = mpsc::sync_channel::<PeerMsg>(QUEUE_FRAMES);
    let shared = PeerShared::new();
    let sh = shared.clone();
    let target = cfg.target_bitrate_bps;
    let join = std::thread::Builder::new().name("share-send".into()).spawn(move || {
        run_sender(rtc, ep, rx, sh, key_request, vmid, amid, pending, target);
    })?;
    Ok((SenderHandle { tx, shared, join: Some(join) }, offer_text))
}

#[allow(clippy::too_many_arguments)]
fn run_sender(
    mut rtc: Rtc,
    ep: Endpoint,
    rx: Receiver<PeerMsg>,
    shared: Arc<PeerShared>,
    key_request: Arc<AtomicBool>,
    vmid: Mid,
    amid: Option<Mid>,
    pending: SdpPendingOffer,
    target_bps: u64,
) {
    // Wait for the viewer's answer.
    let answer_deadline = Instant::now() + CONNECT_TIMEOUT;
    let answer = loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(PeerMsg::Answer(text)) => break text,
            Ok(PeerMsg::Close) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                shared.finish("closed");
                return;
            }
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if Instant::now() > answer_deadline || shared.dead.load(Ordering::Relaxed) {
                    shared.finish("the viewer did not answer");
                    return;
                }
            }
        }
    };
    let mut ep = ep;
    ep.permit_peers(&answer);
    let accepted = SdpAnswer::from_sdp_string(&answer).map_err(|e| e.to_string()).and_then(|a| rtc.sdp_api().accept_answer(pending, a).map_err(|e| e.to_string()));
    if let Err(e) = accepted {
        shared.finish(&format!("the viewer's answer was not usable: {e}"));
        return;
    }

    struct Sender {
        rx: Receiver<PeerMsg>,
        shared: Arc<PeerShared>,
        key_request: Arc<AtomicBool>,
        vmid: Mid,
        amid: Option<Mid>,
        started: Instant,
        /// After a dropped frame, only a keyframe can restart this viewer.
        need_key: bool,
        stopped: bool,
        target_bps: u64,
    }
    impl Handler for Sender {
        fn tick(&mut self, rtc: &mut Rtc) -> bool {
            if self.stopped || self.shared.dead.load(Ordering::Relaxed) {
                return false;
            }
            if !self.shared.connected.load(Ordering::Relaxed) && self.started.elapsed() > CONNECT_TIMEOUT {
                self.shared.finish("could not reach the viewer (a firewall or router may be in the way)");
                return false;
            }
            loop {
                match self.rx.try_recv() {
                    Ok(PeerMsg::Video(f)) => {
                        if !self.shared.connected.load(Ordering::Relaxed) {
                            continue;
                        }
                        if self.need_key && !f.key {
                            continue;
                        }
                        self.need_key = false;
                        let Some(w) = rtc.writer(self.vmid) else { continue };
                        let Some(pt) = w.payload_params().find(|p| p.spec().codec == Codec::H264).map(|p| p.pt()) else { continue };
                        let time = MediaTime::new(f.pts_us * 9 / 100, Frequency::NINETY_KHZ);
                        if let Err(e) = w.write(pt, Instant::now(), time, f.data.clone()) {
                            tracing::debug!("share: video write failed: {e}");
                        }
                    }
                    Ok(PeerMsg::Audio(a)) => {
                        let Some(mid) = self.amid else { continue };
                        if !self.shared.connected.load(Ordering::Relaxed) {
                            continue;
                        }
                        let Some(w) = rtc.writer(mid) else { continue };
                        let Some(pt) = w.payload_params().find(|p| p.spec().codec == Codec::Opus).map(|p| p.pt()) else { continue };
                        let time = MediaTime::new(a.pts_samples, Frequency::FORTY_EIGHT_KHZ);
                        let _ = w.write(pt, Instant::now(), time, a.data.clone());
                    }
                    Ok(PeerMsg::Answer(_)) => {}
                    Ok(PeerMsg::Close) => return false,
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return false,
                }
            }
            true
        }

        fn event(&mut self, rtc: &mut Rtc, event: Event) {
            match event {
                Event::Connected => {
                    self.shared.connected.store(true, Ordering::Relaxed);
                    self.need_key = true;
                    self.key_request.store(true, Ordering::Relaxed);
                    rtc.bwe().set_bitrate(Bitrate::bps(0), Bitrate::bps(self.target_bps));
                }
                Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                    self.stopped = true;
                    self.shared.finish("the connection to the viewer was lost");
                }
                Event::KeyframeRequest(_) => {
                    self.need_key = true;
                    self.key_request.store(true, Ordering::Relaxed);
                }
                Event::EgressBitrateEstimate(BweKind::Twcc { estimate, .. }) => {
                    self.shared.estimate_bps.store(estimate.as_u64(), Ordering::Relaxed);
                }
                _ => {}
            }
        }
    }

    let mut h = Sender { rx, shared: shared.clone(), key_request, vmid, amid, started: Instant::now(), need_key: true, stopped: false, target_bps };
    drive(rtc, ep, &shared, &mut h);
}

// ================================================================ receiver

/// What a viewer's connection delivers.
pub trait ViewerSink: Send + 'static {
    /// One video frame (Annex B access unit).
    fn video(&mut self, data: &[u8], pts_us: u64);
    /// One Opus packet.
    fn audio(&mut self, data: &[u8]);
    fn connected(&mut self);
    fn closed(&mut self, reason: &str);
}

pub struct ReceiverHandle {
    pub tx: SyncSender<PeerMsg>,
    pub shared: Arc<PeerShared>,
    pub(super) join: Option<JoinHandle<()>>,
}

impl ReceiverHandle {
    pub fn close(&mut self) {
        let _ = self.tx.try_send(PeerMsg::Close);
        self.shared.dead.store(true, Ordering::Relaxed);
        if let Some(j) = self.join.take() {
            std::thread::spawn(move || {
                let _ = j.join();
            });
        }
    }
}

/// Accept a sharer's offer. Returns the handle and the answer text to send back.
/// Blocks briefly (public address lookup), so call it from a worker thread.
pub fn create_receiver(cfg: &NetConfig, offer_text: &str, sink: Box<dyn ViewerSink>) -> Result<(ReceiverHandle, String)> {
    let offer = SdpOffer::from_sdp_string(offer_text).map_err(|e| anyhow!("the offer was not usable: {e}"))?;
    let mut ep = open_endpoint(cfg)?;
    ep.permit_peers(offer_text);
    let mut rtc = build_rtc(None);
    for c in &ep.candidates {
        rtc.add_local_candidate(c.clone());
    }
    let answer = rtc.sdp_api().accept_offer(offer).map_err(|e| anyhow!("could not accept the offer: {e}"))?;
    let answer_text = answer.to_sdp_string();

    let (tx, rx) = mpsc::sync_channel::<PeerMsg>(4);
    let shared = PeerShared::new();
    let sh = shared.clone();
    let join = std::thread::Builder::new().name("share-recv".into()).spawn(move || run_receiver(rtc, ep, rx, sh, sink))?;
    Ok((ReceiverHandle { tx, shared, join: Some(join) }, answer_text))
}

fn run_receiver(rtc: Rtc, ep: Endpoint, rx: Receiver<PeerMsg>, shared: Arc<PeerShared>, sink: Box<dyn ViewerSink>) {
    struct Receiver_ {
        rx: Receiver<PeerMsg>,
        shared: Arc<PeerShared>,
        sink: Box<dyn ViewerSink>,
        started: Instant,
        last_key_request: Option<Instant>,
        stopped: bool,
    }
    impl Handler for Receiver_ {
        fn tick(&mut self, _rtc: &mut Rtc) -> bool {
            if self.stopped || self.shared.dead.load(Ordering::Relaxed) {
                return false;
            }
            if !self.shared.connected.load(Ordering::Relaxed) && self.started.elapsed() > CONNECT_TIMEOUT {
                self.shared.finish("could not reach the sharer (a firewall or router may be in the way)");
                return false;
            }
            !matches!(self.rx.try_recv(), Ok(PeerMsg::Close) | Err(TryRecvError::Disconnected))
        }

        fn event(&mut self, rtc: &mut Rtc, event: Event) {
            match event {
                Event::Connected => {
                    self.shared.connected.store(true, Ordering::Relaxed);
                    self.sink.connected();
                }
                Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                    self.stopped = true;
                    self.shared.finish("the connection to the sharer was lost");
                }
                Event::MediaData(d) => match d.params.spec().codec {
                    Codec::H264 => {
                        let freq = d.time.frequency().get() as u64;
                        let pts_us = if freq > 0 { d.time.numer() * 1_000_000 / freq } else { 0 };
                        let broken = !d.contiguous;
                        self.sink.video(&d.data, pts_us);
                        if broken && self.last_key_request.map(|t| t.elapsed() > Duration::from_millis(800)).unwrap_or(true) {
                            if let Some(mut w) = rtc.writer(d.mid) {
                                let _ = w.request_keyframe(None, KeyframeRequestKind::Pli);
                            }
                            self.last_key_request = Some(Instant::now());
                        }
                    }
                    Codec::Opus => self.sink.audio(&d.data),
                    _ => {}
                },
                _ => {}
            }
        }
    }

    let mut h = Receiver_ { rx, shared: shared.clone(), sink, started: Instant::now(), last_key_request: None, stopped: false };
    drive(rtc, ep, &shared, &mut h);
    let why = shared.reason();
    h.sink.closed(&why);
}

// ================================================================= fan-out

/// Sends each encoded frame to every viewer's connection and tracks what the encoder has to do for them.
pub struct Fanout {
    peers: std::sync::Mutex<Vec<(String, SenderHandle)>>,
    /// Set when a viewer needs a keyframe (new viewer, lost frames, picture loss reports).
    pub key_request: Arc<AtomicBool>,
}

impl Default for Fanout {
    fn default() -> Self {
        Self { peers: std::sync::Mutex::new(Vec::new()), key_request: Arc::new(AtomicBool::new(false)) }
    }
}

impl Fanout {
    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<(String, SenderHandle)>> {
        self.peers.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn add(&self, key: String, handle: SenderHandle) {
        self.lock().push((key, handle));
    }

    pub fn remove(&self, key: &str) {
        let mut g = self.lock();
        if let Some(i) = g.iter().position(|(k, _)| k == key) {
            let (_, mut h) = g.remove(i);
            h.close();
        }
    }

    pub fn answer(&self, key: &str, sdp: String) {
        if let Some((_, h)) = self.lock().iter().find(|(k, _)| k == key) {
            let _ = h.tx.try_send(PeerMsg::Answer(sdp));
        }
    }

    /// Keys of connections that ended, removed from the list. Returns `(key, reason)`.
    pub fn reap(&self) -> Vec<(String, String)> {
        let mut g = self.lock();
        let mut gone = Vec::new();
        let mut i = 0;
        while i < g.len() {
            if g[i].1.shared.dead.load(Ordering::Relaxed) {
                let (k, mut h) = g.remove(i);
                gone.push((k, h.shared.reason()));
                h.close();
            } else {
                i += 1;
            }
        }
        gone
    }

    /// Keys of viewers whose connection is up.
    pub fn connected_keys(&self) -> Vec<String> {
        self.lock().iter().filter(|(_, h)| h.shared.connected.load(Ordering::Relaxed)).map(|(k, _)| k.clone()).collect()
    }

    pub fn push_video(&self, frame: Arc<VideoFrame>) {
        let g = self.lock();
        for (_, h) in g.iter() {
            if !h.shared.connected.load(Ordering::Relaxed) {
                continue;
            }
            if !h.try_send(PeerMsg::Video(frame.clone())) {
                // This viewer fell behind; it needs a fresh keyframe to continue.
                self.key_request.store(true, Ordering::Relaxed);
            }
        }
    }

    pub fn push_audio(&self, packet: Arc<AudioPacket>) {
        let g = self.lock();
        for (_, h) in g.iter() {
            if h.shared.connected.load(Ordering::Relaxed) {
                let _ = h.try_send(PeerMsg::Audio(packet.clone()));
            }
        }
    }

    /// The lowest bandwidth estimate among connected viewers, if any has one.
    pub fn min_estimate_bps(&self) -> Option<u64> {
        self.lock()
            .iter()
            .filter(|(_, h)| h.shared.connected.load(Ordering::Relaxed))
            .map(|(_, h)| h.shared.estimate_bps.load(Ordering::Relaxed))
            .filter(|e| *e > 0)
            .min()
    }

    pub fn close_all(&self) {
        let mut g = self.lock();
        for (_, mut h) in g.drain(..) {
            h.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::annexb;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Collected {
        video: Vec<(Vec<u8>, u64)>,
        audio: Vec<Vec<u8>>,
        connected: bool,
        closed: Option<String>,
    }
    struct Sink(Arc<Mutex<Collected>>);
    impl ViewerSink for Sink {
        fn video(&mut self, data: &[u8], pts_us: u64) {
            self.0.lock().unwrap().video.push((data.to_vec(), pts_us));
        }
        fn audio(&mut self, data: &[u8]) {
            self.0.lock().unwrap().audio.push(data.to_vec());
        }
        fn connected(&mut self) {
            self.0.lock().unwrap().connected = true;
        }
        fn closed(&mut self, reason: &str) {
            self.0.lock().unwrap().closed = Some(reason.to_string());
        }
    }

    /// A fake encoded picture: SPS, PPS and an IDR slice (or just a delta slice), random-looking but with
    /// no zero bytes so the start-code splitter is not fooled.
    fn fake_frame(key: bool, size: usize, seed: u8) -> Vec<u8> {
        let body: Vec<u8> = (0..size).map(|i| ((i as u32 * 31 + seed as u32) % 250) as u8 + 1).collect();
        let mut nals: Vec<Vec<u8>> = Vec::new();
        if key {
            nals.push([&[0x67u8, 0x64, 0x00, 0x28][..], &body[..16]].concat());
            nals.push([&[0x68u8][..], &body[..6]].concat());
            nals.push([&[0x65u8][..], &body].concat());
        } else {
            nals.push([&[0x41u8][..], &body].concat());
        }
        annexb::join_nals(nals.iter().map(|n| &n[..]))
    }

    use super::super::relay::{Relay, RelayServerSpec};
    use super::super::turn::tests::start_test_relay;

    #[test]
    fn video_and_audio_cross_a_real_connection() {
        stream_over(|| NetConfig { stun: vec![], include_loopback: true, relay: None });
    }

    /// Same stream, but the only path offered is through a real relay server (coturn), so every packet has
    /// to be wrapped, relayed and unwrapped on both sides.
    #[test]
    fn video_and_audio_cross_a_relay_when_it_is_the_only_path() {
        let Some(tr) = start_test_relay() else {
            eprintln!("SKIPPED: turnserver (coturn) is not installed");
            return;
        };
        let relay = Relay::fixed(
            vec![RelayServerSpec { host: "127.0.0.1".into(), port: tr.addr.port(), username: tr.user.into(), credential: tr.pass.into(), transport: super::super::relay::Transport::Udp }],
            RelayMode::Always,
        );
        stream_over(move || NetConfig { stun: vec![], include_loopback: true, relay: Some(relay.clone()) });
    }

    #[test]
    fn an_unreachable_relay_is_ignored_in_auto_mode_and_an_error_in_always_mode() {
        // A port nobody listens on.
        let dead = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let spec = || vec![RelayServerSpec { host: "127.0.0.1".into(), port: dead, username: "u".into(), credential: "p".into(), transport: super::super::relay::Transport::Udp }];
        let key = Arc::new(AtomicBool::new(false));
        let mk = |mode| SenderConfig {
            net: NetConfig { stun: vec![], include_loopback: true, relay: Some(Relay::fixed(spec(), mode)) },
            audio: false,
            initial_bitrate_bps: 1_000_000,
            target_bitrate_bps: 2_000_000,
            label: "t".into(),
        };
        let (mut h, offer) = create_sender(mk(RelayMode::Auto), key.clone()).expect("auto mode carries on without the relay");
        assert!(offer.contains("typ host"));
        assert!(!offer.contains("typ relay"));
        h.close();
        let err = create_sender(mk(RelayMode::Always), key).err().expect("always mode must fail");
        println!("error shown to the user: {err}");
        assert!(err.to_string().contains("relay"));
    }

    fn stream_over(cfg: impl Fn() -> NetConfig) {
        let fanout = Fanout::default();
        let collected = Arc::new(Mutex::new(Collected::default()));

        let (sender, offer) = create_sender(
            SenderConfig { net: cfg(), audio: true, initial_bitrate_bps: 2_000_000, target_bitrate_bps: 4_000_000, label: "test".into() },
            fanout.key_request.clone(),
        )
        .expect("sender");
        fanout.add("viewer".into(), sender);

        // The offer travels the way it does through TeamSpeak: compressed, cut up and reassembled.
        let chunks = super::super::signal::encode_sdp(&offer);
        let mut asm = super::super::signal::Assembler::default();
        let mut offer_back = None;
        for (i, c) in chunks.iter().enumerate() {
            offer_back = asm.push(i as u32, chunks.len() as u32, c.clone());
        }
        let offer_back = offer_back.unwrap().unwrap();
        assert_eq!(offer_back, offer);

        let (mut receiver, answer) = create_receiver(&cfg(), &offer_back, Box::new(Sink(collected.clone()))).expect("receiver");
        fanout.answer("viewer", answer);

        // Wait for the connection, then stream: a keyframe first, then delta frames, and audio.
        let start = Instant::now();
        while fanout.connected_keys().is_empty() {
            assert!(start.elapsed() < Duration::from_secs(10), "no connection after 10 s: {:?}", fanout.reap());
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(fanout.key_request.swap(false, Ordering::Relaxed), "a new viewer must trigger a keyframe request");

        let mut sent: Vec<Vec<u8>> = Vec::new();
        let t0 = Instant::now();
        for i in 0..90u32 {
            let key = i % 30 == 0;
            let data = fake_frame(key, if key { 20_000 } else { 1_500 }, i as u8);
            sent.push(data.clone());
            fanout.push_video(Arc::new(VideoFrame { data: data.into(), key, pts_us: t0.elapsed().as_micros() as u64 }));
            if i % 2 == 0 {
                fanout.push_audio(Arc::new(AudioPacket { data: vec![0xAB; 120].into(), pts_samples: i as u64 * 480 }));
            }
            std::thread::sleep(Duration::from_millis(16));
        }
        std::thread::sleep(Duration::from_millis(1500));

        {
            let c = collected.lock().unwrap();
            assert!(c.connected, "viewer was never told it is connected");
            let got = c.video.len();
            println!("viewer received {got} of {} video frames and {} audio packets", sent.len(), c.audio.len());
            let which: Vec<usize> = c
                .video
                .iter()
                .filter_map(|(d, _)| {
                    let n = annexb::split_nals(d);
                    sent.iter().position(|s| annexb::split_nals(s) == n)
                })
                .collect();
            println!("frames received (index): {which:?}");
            assert!(got >= 80, "too few frames arrived: {got}");
            assert!(c.audio.len() >= 35, "too few audio packets arrived: {}", c.audio.len());
            // The first thing a viewer gets must be a keyframe, and every frame must be bit-exact.
            assert!(annexb::is_keyframe(&c.video[0].0), "first frame must be a keyframe");
            for (data, _) in &c.video {
                let nals = annexb::split_nals(data);
                assert!(sent.iter().any(|s| annexb::split_nals(s) == nals), "a received frame does not match anything sent");
            }
            assert!(c.audio.iter().all(|a| a == &vec![0xAB; 120]));
        }

        receiver.close();
        std::thread::sleep(Duration::from_millis(300));
        fanout.close_all();
    }
}
