//! File transfer between two clients for chat attachments and voice messages. It uses the same connection
//! machinery as screensharing (ICE with the relay as a fallback, encrypted), but carries one reliable data
//! channel instead of video. The TeamSpeak server only forwards the offer and answer; it never sees a file.
//!
//! Protocol on the channel `quorum-file`, all from the sender unless noted:
//!   text   `{"size":N}`      first, so the receiver can check it against what the chat message said
//!   binary the file, in pieces
//!   text   `{"end":true}`    after the last piece
//!   text   `{"ok":true}`     receiver to sender once everything arrived and was checked

use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::channel::ChannelId;
use str0m::{Event, IceConnectionState, Rtc};

use super::net::{build_data_rtc, drive, open_endpoint, Handler, NetConfig, PeerMsg, PeerShared, ReceiverHandle, SenderHandle, CONNECT_TIMEOUT};

const LABEL: &str = "quorum-file";
/// Size of one piece. Small enough to interleave with the connection's own housekeeping.
const PIECE: usize = 16 * 1024;
/// Stop writing while this much is waiting to be sent, so memory stays small and the loop stays responsive.
const MAX_BUFFERED: usize = 512 * 1024;
/// How long the sender waits for the receiver's confirmation after the last piece.
const CONFIRM_TIMEOUT: Duration = Duration::from_secs(30);
/// A transfer that moves nothing for this long is given up.
const STALL_TIMEOUT: Duration = Duration::from_secs(30);

/// What the receiving side is told.
pub trait TransferSink: Send + 'static {
    /// Bytes received so far.
    fn progress(&mut self, done: u64);
    /// Called exactly once. On success the file is complete at the destination.
    fn finished(&mut self, result: std::result::Result<(), String>);
}

// ================================================================== sender

/// Open a connection for one receiver and return the offer text to deliver to them.
/// Blocks briefly (public address lookup and relay allocation), so call it from a worker thread.
pub fn create_sender(cfg: &NetConfig, path: PathBuf, size: u64) -> Result<(SenderHandle, String)> {
    let file = File::open(&path).map_err(|e| anyhow!("Could not open the file: {e}"))?;
    let ep = open_endpoint(cfg)?;
    let mut rtc = build_data_rtc();
    for c in &ep.candidates {
        rtc.add_local_candidate(c.clone());
    }
    let mut api = rtc.sdp_api();
    let cid = api.add_channel(LABEL.to_string());
    let (offer, pending) = api.apply().ok_or_else(|| anyhow!("could not create the offer"))?;
    let offer_text = offer.to_sdp_string();

    let (tx, rx) = mpsc::sync_channel::<PeerMsg>(4);
    let shared = PeerShared::new();
    let sh = shared.clone();
    let join = std::thread::Builder::new()
        .name("media-send".into())
        .spawn(move || run_sender(rtc, ep, rx, sh, cid, pending, file, size))?;
    Ok((SenderHandle { tx, shared, join: Some(join) }, offer_text))
}

#[allow(clippy::too_many_arguments)]
fn run_sender(
    mut rtc: Rtc, mut ep: super::net::Endpoint, rx: Receiver<PeerMsg>, shared: Arc<PeerShared>, cid: ChannelId,
    pending: SdpPendingOffer, file: File, size: u64,
) {
    // Wait for the receiver's answer.
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    let answer = loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(PeerMsg::Answer(text)) => break text,
            Ok(PeerMsg::Close) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                shared.finish("closed");
                return;
            }
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if Instant::now() > deadline || shared.dead.load(Ordering::Relaxed) {
                    shared.finish("the other side did not answer");
                    return;
                }
            }
        }
    };
    ep.permit_peers(&answer);
    let accepted = SdpAnswer::from_sdp_string(&answer).map_err(|e| e.to_string()).and_then(|a| rtc.sdp_api().accept_answer(pending, a).map_err(|e| e.to_string()));
    if let Err(e) = accepted {
        shared.finish(&format!("the answer was not usable: {e}"));
        return;
    }

    struct Sender {
        rx: Receiver<PeerMsg>,
        shared: Arc<PeerShared>,
        cid: ChannelId,
        file: File,
        size: u64,
        started: Instant,
        open: bool,
        header_sent: bool,
        end_sent: Option<Instant>,
        sent: u64,
        /// A piece that was read but not accepted yet.
        piece: Vec<u8>,
        confirmed: bool,
        stopped: bool,
        last_move: Instant,
    }
    impl Sender {
        /// Write as much as the channel will take.
        fn pump(&mut self, rtc: &mut Rtc) {
            let Some(mut ch) = rtc.channel(self.cid) else { return };
            if !self.header_sent {
                match ch.write(false, format!("{{\"size\":{}}}", self.size).as_bytes()) {
                    Ok(true) => self.header_sent = true,
                    _ => return,
                }
            }
            while self.sent < self.size {
                if ch.buffered_amount() > MAX_BUFFERED {
                    return;
                }
                if self.piece.is_empty() {
                    let want = PIECE.min((self.size - self.sent) as usize);
                    self.piece.resize(want, 0);
                    if let Err(e) = self.file.read_exact(&mut self.piece) {
                        self.shared.finish(&format!("the file could not be read: {e}"));
                        self.stopped = true;
                        return;
                    }
                }
                match ch.write(true, &self.piece) {
                    Ok(true) => {
                        self.sent += self.piece.len() as u64;
                        self.piece.clear();
                        self.last_move = Instant::now();
                    }
                    Ok(false) => return,
                    Err(e) => {
                        self.shared.finish(&format!("sending failed: {e}"));
                        self.stopped = true;
                        return;
                    }
                }
            }
            if self.end_sent.is_none() && matches!(ch.write(false, b"{\"end\":true}"), Ok(true)) {
                self.end_sent = Some(Instant::now());
            }
        }
    }
    impl Handler for Sender {
        fn tick(&mut self, rtc: &mut Rtc) -> bool {
            if self.stopped || self.shared.dead.load(Ordering::Relaxed) {
                return false;
            }
            if !self.shared.connected.load(Ordering::Relaxed) && self.started.elapsed() > CONNECT_TIMEOUT {
                self.shared.finish("could not reach the other side (a firewall or router may be in the way)");
                return false;
            }
            loop {
                match self.rx.try_recv() {
                    Ok(PeerMsg::Close) => return false,
                    Ok(_) => {}
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return false,
                }
            }
            if self.confirmed {
                self.shared.finish("done");
                return false;
            }
            if self.open {
                self.pump(rtc);
                if self.stopped {
                    return false;
                }
                if let Some(t) = self.end_sent {
                    if t.elapsed() > CONFIRM_TIMEOUT {
                        self.shared.finish("the other side did not confirm");
                        return false;
                    }
                } else if self.last_move.elapsed() > STALL_TIMEOUT {
                    self.shared.finish("the transfer stalled");
                    return false;
                }
            }
            true
        }

        fn event(&mut self, _rtc: &mut Rtc, event: Event) {
            match event {
                Event::Connected => self.shared.connected.store(true, Ordering::Relaxed),
                Event::ChannelOpen(id, _) if id == self.cid => {
                    self.open = true;
                    self.last_move = Instant::now();
                }
                Event::ChannelData(d) if d.id == self.cid && !d.binary => {
                    if std::str::from_utf8(&d.data).map(|t| t.contains("\"ok\"")).unwrap_or(false) {
                        self.confirmed = true;
                    }
                }
                Event::ChannelClose(id) if id == self.cid && self.end_sent.is_none() => {
                    self.stopped = true;
                    self.shared.finish("the other side closed the connection");
                }
                Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                    self.stopped = true;
                    self.shared.finish("the connection was lost");
                }
                _ => {}
            }
        }
    }

    let mut h = Sender {
        rx,
        shared: shared.clone(),
        cid,
        file,
        size,
        started: Instant::now(),
        open: false,
        header_sent: false,
        end_sent: None,
        sent: 0,
        piece: Vec::new(),
        confirmed: false,
        stopped: false,
        last_move: Instant::now(),
    };
    drive(rtc, ep, &shared, &mut h);
}

// ================================================================ receiver

/// Accept a sender's offer and save what arrives to `dest`. Returns the handle and the answer text to send
/// back. Blocks briefly, so call it from a worker thread.
pub fn create_receiver(cfg: &NetConfig, offer_text: &str, dest: PathBuf, expect: u64, sink: Box<dyn TransferSink>) -> Result<(ReceiverHandle, String)> {
    let offer = SdpOffer::from_sdp_string(offer_text).map_err(|e| anyhow!("the offer was not usable: {e}"))?;
    let out = File::create(&dest).map_err(|e| anyhow!("Could not create the file: {e}"))?;
    let mut ep = open_endpoint(cfg)?;
    ep.permit_peers(offer_text);
    let mut rtc = build_data_rtc();
    for c in &ep.candidates {
        rtc.add_local_candidate(c.clone());
    }
    let answer = rtc.sdp_api().accept_offer(offer).map_err(|e| anyhow!("could not accept the offer: {e}"))?;
    let answer_text = answer.to_sdp_string();

    let (tx, rx) = mpsc::sync_channel::<PeerMsg>(4);
    let shared = PeerShared::new();
    let sh = shared.clone();
    let join = std::thread::Builder::new()
        .name("media-recv".into())
        .spawn(move || run_receiver(rtc, ep, rx, sh, BufWriter::with_capacity(256 * 1024, out), expect, sink))?;
    Ok((ReceiverHandle { tx, shared, join: Some(join) }, answer_text))
}

fn run_receiver(
    rtc: Rtc, ep: super::net::Endpoint, rx: Receiver<PeerMsg>, shared: Arc<PeerShared>, out: BufWriter<File>, expect: u64,
    sink: Box<dyn TransferSink>,
) {
    struct Receiver_ {
        rx: Receiver<PeerMsg>,
        shared: Arc<PeerShared>,
        out: Option<BufWriter<File>>,
        sink: Option<Box<dyn TransferSink>>,
        expect: u64,
        got: u64,
        header_seen: bool,
        started: Instant,
        last_move: Instant,
        last_report: Instant,
        /// Set once the result is known; the loop then runs a moment longer so the confirmation gets out.
        result: Option<std::result::Result<(), String>>,
        finished_at: Option<Instant>,
    }
    impl Receiver_ {
        fn fail(&mut self, why: &str) {
            if self.result.is_none() {
                self.result = Some(Err(why.to_string()));
                self.finished_at = Some(Instant::now());
            }
        }
    }
    impl Handler for Receiver_ {
        fn tick(&mut self, _rtc: &mut Rtc) -> bool {
            if self.shared.dead.load(Ordering::Relaxed) {
                return false;
            }
            if let Some(t) = self.finished_at {
                return t.elapsed() < Duration::from_millis(500);
            }
            if !self.shared.connected.load(Ordering::Relaxed) && self.started.elapsed() > CONNECT_TIMEOUT {
                self.shared.finish("could not reach the sender (a firewall or router may be in the way)");
                return false;
            }
            if self.last_move.elapsed() > STALL_TIMEOUT {
                self.fail("the transfer stalled");
                return true;
            }
            !matches!(self.rx.try_recv(), Ok(PeerMsg::Close) | Err(TryRecvError::Disconnected))
        }

        fn event(&mut self, rtc: &mut Rtc, event: Event) {
            if self.result.is_some() {
                return;
            }
            match event {
                Event::Connected => self.shared.connected.store(true, Ordering::Relaxed),
                Event::ChannelOpen(..) => self.last_move = Instant::now(),
                Event::ChannelData(d) => {
                    self.last_move = Instant::now();
                    if !d.binary {
                        let text = String::from_utf8_lossy(&d.data).into_owned();
                        let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                        if let Some(n) = v.get("size").and_then(|n| n.as_u64()) {
                            if n != self.expect {
                                self.fail("the file is not the size that was announced");
                                return;
                            }
                            self.header_seen = true;
                        } else if v.get("end").is_some() {
                            if !self.header_seen || self.got != self.expect {
                                self.fail("the file arrived incomplete");
                                return;
                            }
                            let flushed = self.out.take().map(|mut o| o.flush()).unwrap_or(Ok(()));
                            if let Err(e) = flushed {
                                self.fail(&format!("the file could not be saved: {e}"));
                                return;
                            }
                            if let Some(mut ch) = rtc.channel(d.id) {
                                let _ = ch.write(false, b"{\"ok\":true}");
                            }
                            self.result = Some(Ok(()));
                            self.finished_at = Some(Instant::now());
                        }
                        return;
                    }
                    if !self.header_seen {
                        self.fail("data arrived before the file header");
                        return;
                    }
                    if self.got + d.data.len() as u64 > self.expect {
                        self.fail("more data arrived than was announced");
                        return;
                    }
                    let written = self.out.as_mut().map(|o| o.write_all(&d.data)).unwrap_or(Ok(()));
                    if let Err(e) = written {
                        self.fail(&format!("the file could not be saved: {e}"));
                        return;
                    }
                    self.got += d.data.len() as u64;
                    if self.last_report.elapsed() >= Duration::from_millis(150) {
                        self.last_report = Instant::now();
                        let got = self.got;
                        if let Some(s) = self.sink.as_mut() {
                            s.progress(got);
                        }
                    }
                }
                Event::ChannelClose(_) => self.fail("the sender closed the connection"),
                Event::IceConnectionStateChange(IceConnectionState::Disconnected) => self.fail("the connection was lost"),
                _ => {}
            }
        }
    }

    let mut h = Receiver_ {
        rx,
        shared: shared.clone(),
        out: Some(out),
        sink: Some(sink),
        expect,
        got: 0,
        header_seen: false,
        started: Instant::now(),
        last_move: Instant::now(),
        last_report: Instant::now(),
        result: None,
        finished_at: None,
    };
    drive(rtc, ep, &shared, &mut h);
    // Report once, whichever way it ended.
    let result = h.result.take().unwrap_or_else(|| {
        let why = shared.reason();
        Err(if why.is_empty() || why == "closed" { "the transfer was cancelled".to_string() } else { why })
    });
    shared.finish(if result.is_ok() { "done" } else { "failed" });
    if let Some(mut s) = h.sink.take() {
        s.finished(result);
    }
}

#[cfg(test)]
mod tests {
    use super::super::relay::{Relay, RelayMode, RelayServerSpec, Transport};
    use super::super::signal::{encode_sdp, Assembler};
    use super::super::turn::tests::start_test_relay;
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Result_ {
        done: Option<std::result::Result<(), String>>,
        progress: u64,
    }
    struct Sink(Arc<Mutex<Result_>>);
    impl TransferSink for Sink {
        fn progress(&mut self, done: u64) {
            self.0.lock().unwrap().progress = done;
        }
        fn finished(&mut self, result: std::result::Result<(), String>) {
            self.0.lock().unwrap().done = Some(result);
        }
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("quorum-transfer-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    fn run(cfg: impl Fn() -> NetConfig, size: usize, announced: Option<u64>) -> (std::result::Result<(), String>, PathBuf, Vec<u8>) {
        let src = temp(&format!("src-{size}-{}", announced.unwrap_or(0)));
        let dst = temp(&format!("dst-{size}-{}", announced.unwrap_or(0)));
        let data: Vec<u8> = (0..size).map(|i| (i.wrapping_mul(31) ^ (i >> 7)) as u8).collect();
        std::fs::write(&src, &data).unwrap();

        let (mut sender, offer) = create_sender(&cfg(), src, size as u64).expect("sender");
        // The offer travels the way it does through TeamSpeak: compressed, cut up and reassembled.
        let chunks = encode_sdp(&offer);
        let mut asm = Assembler::default();
        let mut back = None;
        for (i, c) in chunks.iter().enumerate() {
            back = asm.push(i as u32, chunks.len() as u32, c.clone());
        }
        let offer_back = back.unwrap().unwrap();
        assert_eq!(offer_back, offer);

        let collected = Arc::new(Mutex::new(Result_::default()));
        let (mut receiver, answer) =
            create_receiver(&cfg(), &offer_back, dst.clone(), announced.unwrap_or(size as u64), Box::new(Sink(collected.clone()))).expect("receiver");
        sender.tx.try_send(PeerMsg::Answer(answer)).unwrap();

        let start = Instant::now();
        loop {
            if collected.lock().unwrap().done.is_some() {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "transfer did not finish in 60 s");
            std::thread::sleep(Duration::from_millis(20));
        }
        let result = collected.lock().unwrap().done.clone().unwrap();
        let elapsed = start.elapsed();
        println!("{size} bytes: {result:?} in {elapsed:?}");
        // The sender hears the confirmation and ends by itself.
        let t = Instant::now();
        while !sender.shared.dead.load(Ordering::Relaxed) && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        if result.is_ok() {
            assert_eq!(sender.shared.reason(), "done", "the sender should hear the confirmation");
        }
        sender.close();
        receiver.close();
        (result, dst, data)
    }

    fn loopback() -> NetConfig {
        NetConfig { stun: vec![], include_loopback: true, relay: None }
    }

    #[test]
    fn a_file_crosses_a_real_connection_intact() {
        let (r, dst, data) = run(loopback, 3 * 1024 * 1024 + 123, None);
        assert_eq!(r, Ok(()));
        assert_eq!(std::fs::read(dst).unwrap(), data);
    }

    #[test]
    fn a_tiny_file_and_an_empty_one_work() {
        let (r, dst, data) = run(loopback, 5, None);
        assert_eq!(r, Ok(()));
        assert_eq!(std::fs::read(dst).unwrap(), data);
        let (r, dst, _) = run(loopback, 0, None);
        assert_eq!(r, Ok(()));
        assert_eq!(std::fs::metadata(dst).unwrap().len(), 0);
    }

    #[test]
    fn a_file_that_is_not_the_announced_size_is_refused() {
        let (r, _, _) = run(loopback, 100_000, Some(99_999));
        assert!(r.is_err(), "a size mismatch must fail, got {r:?}");
    }

    /// Same, but the only path is a real relay server (coturn).
    #[test]
    fn a_file_crosses_a_relay_when_it_is_the_only_path() {
        let Some(tr) = start_test_relay() else {
            eprintln!("SKIPPED: turnserver (coturn) is not installed");
            return;
        };
        let relay = Relay::fixed(
            vec![RelayServerSpec { host: "127.0.0.1".into(), port: tr.addr.port(), username: tr.user.into(), credential: tr.pass.into(), transport: super::super::relay::Transport::Udp }],
            RelayMode::Always,
        );
        let (r, dst, data) = run(move || NetConfig { stun: vec![], include_loopback: true, relay: Some(relay.clone()) }, 2 * 1024 * 1024 + 7, None);
        assert_eq!(r, Ok(()));
        assert_eq!(std::fs::read(dst).unwrap(), data);
    }

    /// The relay is reached over TCP, as on a network that blocks UDP: every packet to and from it goes over
    /// the stream.
    #[test]
    fn a_file_crosses_a_relay_over_tcp() {
        let Some(tr) = start_test_relay() else {
            eprintln!("SKIPPED: turnserver (coturn) is not installed");
            return;
        };
        let relay = Relay::fixed(
            vec![RelayServerSpec { host: "127.0.0.1".into(), port: tr.addr.port(), username: tr.user.into(), credential: tr.pass.into(), transport: Transport::Tcp }],
            RelayMode::Always,
        );
        let (r, dst, data) = run(move || NetConfig { stun: vec![], include_loopback: true, relay: Some(relay.clone()) }, 2 * 1024 * 1024 + 11, None);
        assert_eq!(r, Ok(()));
        assert_eq!(std::fs::read(dst).unwrap(), data);
    }

    /// Same over TLS, with a real certificate that the client has to accept.
    #[test]
    fn a_file_crosses_a_relay_over_tls_and_a_wrong_certificate_is_refused() {
        use std::process::{Command, Stdio};
        let dir = temp("tls");
        std::fs::create_dir_all(&dir).unwrap();
        let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
        let made = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).expect("certificate");
        std::fs::write(&cert, made.cert.pem()).unwrap();
        std::fs::write(&key, made.signing_key.serialize_pem()).unwrap();
        let free = || std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let (plain, tls_port) = (free(), free());
        let min = 51_000 + (tls_port % 1000) * 10;
        let child = Command::new("turnserver")
            .args(["-n", "--no-cli", "--no-dtls", "--lt-cred-mech", "--realm=quorum.test", "--user=test:secret", "--listening-ip=127.0.0.1", "--relay-ip=127.0.0.1",
                   "--allow-loopback-peers", "--no-multicast-peers", "--log-file=/dev/null", "--simple-log", "--no-software-attribute"])
            .arg(format!("--listening-port={plain}")).arg(format!("--tls-listening-port={tls_port}"))
            .arg(format!("--cert={}", cert.display())).arg(format!("--pkey={}", key.display()))
            .arg(format!("--min-port={min}")).arg(format!("--max-port={}", min + 9))
            .stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        let Ok(mut child) = child else {
            eprintln!("SKIPPED: turnserver (coturn) is not installed");
            return;
        };
        struct Kill(std::process::Child);
        impl Drop for Kill {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let _ = child.try_wait();
        let _guard = Kill(child);
        let up = (0..50).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            std::net::TcpStream::connect(("127.0.0.1", tls_port)).is_ok()
        });
        assert!(up, "the test TLS relay did not start");

        let der = rustls::pki_types::CertificateDer::from(made.cert.der().to_vec());
        *super::super::relay::TEST_TLS.lock().unwrap() = Some(super::super::stream::tls_trusting(der));

        let spec = |host: &str| RelayServerSpec { host: host.into(), port: tls_port, username: "test".into(), credential: "secret".into(), transport: Transport::Tls };
        let relay = Relay::fixed(vec![spec("localhost")], RelayMode::Always);
        let (r, dst, data) = run(move || NetConfig { stun: vec![], include_loopback: true, relay: Some(relay.clone()) }, 1024 * 1024 + 3, None);
        assert_eq!(r, Ok(()), "over TLS");
        assert_eq!(std::fs::read(dst).unwrap(), data);

        // The same server under a name the certificate is not valid for must be refused, not trusted.
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let wrong = super::super::relay::allocate_any(&[spec("127.0.0.1")], &socket);
        assert!(wrong.is_err(), "a certificate for another name must not be accepted");
        println!("refused as expected: {}", wrong.err().unwrap());
        *super::super::relay::TEST_TLS.lock().unwrap() = None;
    }
}
