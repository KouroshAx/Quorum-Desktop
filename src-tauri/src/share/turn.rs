//! A TURN client (RFC 8656) over UDP. TURN is the "relay" that lets two computers talk when neither can
//! reach the other directly: both connect outward to a public relay server, which passes their (already
//! encrypted) packets along.
//!
//! Only what screensharing needs is here: ask for an address on the relay (Allocate), say whom may send to
//! it (CreatePermission), keep it alive (Refresh), and wrap/unwrap packets (Send and Data indications).
//! Authentication is the standard long-term kind (username, realm, password through MD5 + HMAC-SHA1).
//!
//! The client does no I/O of its own after the allocation: callers hand it received packets and get back
//! packets to send to the relay server. That keeps it usable inside the connection loops in `net.rs`.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use hmac::{Hmac, KeyInit, Mac};
use rmd5::{Digest, Md5};
use sha1::Sha1;

use super::stream::StreamLink;

const COOKIE: u32 = 0x2112_A442;

// Message types (method and class combined).
const ALLOCATE_REQUEST: u16 = 0x0003;
const ALLOCATE_SUCCESS: u16 = 0x0103;
const ALLOCATE_ERROR: u16 = 0x0113;
const REFRESH_REQUEST: u16 = 0x0004;
const REFRESH_SUCCESS: u16 = 0x0104;
const REFRESH_ERROR: u16 = 0x0114;
const SEND_INDICATION: u16 = 0x0016;
const DATA_INDICATION: u16 = 0x0017;
const PERMISSION_REQUEST: u16 = 0x0008;
const PERMISSION_SUCCESS: u16 = 0x0108;
const PERMISSION_ERROR: u16 = 0x0118;

// Attributes.
const ATTR_USERNAME: u16 = 0x0006;
const ATTR_INTEGRITY: u16 = 0x0008;
const ATTR_ERROR_CODE: u16 = 0x0009;
const ATTR_LIFETIME: u16 = 0x000D;
const ATTR_PEER_ADDRESS: u16 = 0x0012;
const ATTR_DATA: u16 = 0x0013;
const ATTR_REALM: u16 = 0x0014;
const ATTR_NONCE: u16 = 0x0015;
const ATTR_RELAYED_ADDRESS: u16 = 0x0016;
const ATTR_REQUESTED_TRANSPORT: u16 = 0x0019;
const ATTR_MAPPED_ADDRESS: u16 = 0x0020;

/// Permissions last 5 minutes on the server; they are renewed after this long.
const PERMISSION_RENEW: Duration = Duration::from_secs(240);
/// A request with no answer is repeated once after this long and forgotten after twice that.
const RETRY_AFTER: Duration = Duration::from_millis(1200);

fn random_txid() -> [u8; 12] {
    let mut t = [0u8; 12];
    for b in t.iter_mut() {
        *b = fastrand::u8(..);
    }
    t
}

// ------------------------------------------------------------- messages

fn new_message(kind: u16, txid: [u8; 12]) -> Vec<u8> {
    let mut b = Vec::with_capacity(128);
    b.extend_from_slice(&kind.to_be_bytes());
    b.extend_from_slice(&0u16.to_be_bytes());
    b.extend_from_slice(&COOKIE.to_be_bytes());
    b.extend_from_slice(&txid);
    b
}

fn set_length(b: &mut [u8]) {
    let len = (b.len() - 20) as u16;
    b[2..4].copy_from_slice(&len.to_be_bytes());
}

fn add_attr(b: &mut Vec<u8>, kind: u16, value: &[u8]) {
    b.extend_from_slice(&kind.to_be_bytes());
    b.extend_from_slice(&(value.len() as u16).to_be_bytes());
    b.extend_from_slice(value);
    while b.len() % 4 != 0 {
        b.push(0);
    }
    set_length(b);
}

fn xor_address(addr: SocketAddr, txid: &[u8; 12]) -> Vec<u8> {
    let mut v = vec![0u8];
    let port = addr.port() ^ (COOKIE >> 16) as u16;
    match addr.ip() {
        IpAddr::V4(ip) => {
            v.push(1);
            v.extend_from_slice(&port.to_be_bytes());
            for (o, c) in ip.octets().iter().zip(COOKIE.to_be_bytes()) {
                v.push(o ^ c);
            }
        }
        IpAddr::V6(ip) => {
            v.push(2);
            v.extend_from_slice(&port.to_be_bytes());
            let mut mask = [0u8; 16];
            mask[..4].copy_from_slice(&COOKIE.to_be_bytes());
            mask[4..].copy_from_slice(txid);
            for (o, m) in ip.octets().iter().zip(mask) {
                v.push(o ^ m);
            }
        }
    }
    v
}

fn parse_xor_address(v: &[u8], txid: &[u8; 12]) -> Option<SocketAddr> {
    if v.len() < 8 {
        return None;
    }
    let port = u16::from_be_bytes([v[2], v[3]]) ^ (COOKIE >> 16) as u16;
    match v[1] {
        1 => {
            let mut a = [v[4], v[5], v[6], v[7]];
            for (x, c) in a.iter_mut().zip(COOKIE.to_be_bytes()) {
                *x ^= c;
            }
            Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::from(a)), port))
        }
        2 if v.len() >= 20 => {
            let mut a = [0u8; 16];
            a.copy_from_slice(&v[4..20]);
            let mut mask = [0u8; 16];
            mask[..4].copy_from_slice(&COOKIE.to_be_bytes());
            mask[4..].copy_from_slice(txid);
            for (x, m) in a.iter_mut().zip(mask) {
                *x ^= m;
            }
            Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(a)), port))
        }
        _ => None,
    }
}

type HmacSha1 = Hmac<Sha1>;

fn hmac_sha1(key: &[u8], data: &[u8]) -> [u8; 20] {
    let mut mac = <HmacSha1 as KeyInit>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    let out = mac.finalize().into_bytes();
    let mut r = [0u8; 20];
    r.copy_from_slice(&out[..20]);
    r
}

/// Append MESSAGE-INTEGRITY. The length field must already count the attribute (4 + 20 bytes) while the
/// checksum is computed over everything before it.
fn add_integrity(b: &mut Vec<u8>, key: &[u8; 16]) {
    let len = (b.len() - 20 + 24) as u16;
    b[2..4].copy_from_slice(&len.to_be_bytes());
    let mac = hmac_sha1(key, b);
    b.extend_from_slice(&ATTR_INTEGRITY.to_be_bytes());
    b.extend_from_slice(&20u16.to_be_bytes());
    b.extend_from_slice(&mac);
}

/// MD5(username:realm:password), the key of the long-term credential mechanism.
fn long_term_key(user: &str, realm: &str, pass: &str) -> [u8; 16] {
    let digest = Md5::digest(format!("{user}:{realm}:{pass}").as_bytes());
    let mut k = [0u8; 16];
    k.copy_from_slice(&digest[..16]);
    k
}

struct Parsed {
    kind: u16,
    txid: [u8; 12],
    attrs: Vec<(u16, Vec<u8>)>,
}

impl Parsed {
    fn attr(&self, kind: u16) -> Option<&[u8]> {
        self.attrs.iter().find(|(k, _)| *k == kind).map(|(_, v)| &v[..])
    }

    fn error_code(&self) -> Option<u16> {
        let v = self.attr(ATTR_ERROR_CODE)?;
        if v.len() < 4 {
            return None;
        }
        Some((v[2] & 7) as u16 * 100 + v[3] as u16)
    }
}

fn parse(buf: &[u8]) -> Option<Parsed> {
    if buf.len() < 20 || buf[0] & 0xC0 != 0 {
        return None;
    }
    if u32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]) != COOKIE {
        return None;
    }
    let len = u16::from_be_bytes([buf[2], buf[3]]) as usize;
    if 20 + len > buf.len() {
        return None;
    }
    let mut txid = [0u8; 12];
    txid.copy_from_slice(&buf[8..20]);
    let mut attrs = Vec::new();
    let mut rest = &buf[20..20 + len];
    while rest.len() >= 4 {
        let kind = u16::from_be_bytes([rest[0], rest[1]]);
        let alen = u16::from_be_bytes([rest[2], rest[3]]) as usize;
        if rest.len() < 4 + alen {
            return None;
        }
        attrs.push((kind, rest[4..4 + alen].to_vec()));
        let step = (4 + alen + 3) & !3;
        if step >= rest.len() {
            break;
        }
        rest = &rest[step..];
    }
    Some(Parsed { kind: u16::from_be_bytes([buf[0], buf[1]]), txid, attrs })
}

// --------------------------------------------------------------- client

/// A relay server and the login to use on it.
#[derive(Clone, Debug)]
pub struct TurnServer {
    pub addr: SocketAddr,
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone)]
pub struct Allocation {
    /// The public address on the relay that peers send to.
    pub relayed: SocketAddr,
    /// Our address as the relay sees it.
    pub mapped: Option<SocketAddr>,
}

enum Pending {
    Permission(IpAddr),
    Refresh,
}

pub struct TurnClient {
    server: TurnServer,
    realm: String,
    nonce: Vec<u8>,
    key: [u8; 16],
    pub allocation: Option<Allocation>,
    lifetime: Duration,
    refresh_at: Instant,
    permissions: HashMap<IpAddr, Instant>,
    pending: HashMap<[u8; 12], (Pending, Instant, bool)>,
    /// Set when the relay refused us in a way that will not fix itself (for example expired credentials).
    pub failure: Option<String>,
    /// How we reach the relay when UDP is blocked: a TCP or TLS stream. `None` means plain UDP on the socket.
    link: Option<StreamLink>,
}

impl TurnClient {
    pub fn new(server: TurnServer) -> Self {
        Self {
            server,
            realm: String::new(),
            nonce: Vec::new(),
            key: [0; 16],
            allocation: None,
            lifetime: Duration::from_secs(600),
            refresh_at: Instant::now() + Duration::from_secs(300),
            permissions: HashMap::new(),
            pending: HashMap::new(),
            failure: None,
            link: None,
        }
    }

    /// A client that talks to the relay over a stream instead of UDP.
    pub fn new_stream(server: TurnServer, link: StreamLink) -> Self {
        let mut me = Self::new(server);
        me.link = Some(link);
        me
    }

    /// Send a message to the relay by whichever way we reach it.
    pub fn send(&self, socket: &UdpSocket, data: &[u8]) {
        match &self.link {
            None => {
                let _ = socket.send_to(data, self.server.addr);
            }
            Some(l) => {
                let _ = l.send(data);
            }
        }
    }

    /// The next message the relay sent over the stream, if any (always `None` for UDP, where the socket delivers them).
    pub fn stream_recv(&self) -> Option<Vec<u8>> {
        self.link.as_ref().and_then(|l| l.try_recv())
    }

    pub fn is_stream(&self) -> bool {
        self.link.is_some()
    }

    /// Wait up to `wait` for a message from the relay.
    fn recv_wait(&self, socket: &UdpSocket, buf: &mut [u8], wait: Duration) -> Option<Vec<u8>> {
        match &self.link {
            Some(l) => l.recv_timeout(wait),
            None => {
                let _ = socket.set_read_timeout(Some(wait));
                let (n, from) = socket.recv_from(buf).ok()?;
                (from == self.server.addr).then(|| buf[..n].to_vec())
            }
        }
    }

    pub fn server_addr(&self) -> SocketAddr {
        self.server.addr
    }

    fn authenticated(&self, kind: u16, txid: [u8; 12]) -> Vec<u8> {
        let mut m = new_message(kind, txid);
        add_attr(&mut m, ATTR_USERNAME, self.server.username.as_bytes());
        add_attr(&mut m, ATTR_REALM, self.realm.as_bytes());
        add_attr(&mut m, ATTR_NONCE, &self.nonce);
        m
    }

    fn finish(&self, mut m: Vec<u8>) -> Vec<u8> {
        add_integrity(&mut m, &self.key);
        m
    }

    fn allocate_request(&self, authenticated: bool) -> ([u8; 12], Vec<u8>) {
        let txid = random_txid();
        let mut m = if authenticated { self.authenticated(ALLOCATE_REQUEST, txid) } else { new_message(ALLOCATE_REQUEST, txid) };
        add_attr(&mut m, ATTR_REQUESTED_TRANSPORT, &[17, 0, 0, 0]); // UDP
        if authenticated {
            m = self.finish(m);
        }
        (txid, m)
    }

    fn take_challenge(&mut self, p: &Parsed) -> bool {
        let (Some(realm), Some(nonce)) = (p.attr(ATTR_REALM), p.attr(ATTR_NONCE)) else { return false };
        self.realm = String::from_utf8_lossy(realm).into_owned();
        self.nonce = nonce.to_vec();
        self.key = long_term_key(&self.server.username, &self.realm, &self.server.password);
        true
    }

    /// Ask the relay for an address, using `socket` (the same socket the connection will use: the relay
    /// ties the allocation to it). Blocks for up to `timeout`.
    pub fn allocate(&mut self, socket: &UdpSocket, timeout: Duration) -> Result<Allocation, String> {
        let deadline = Instant::now() + timeout;
        let old_timeout = socket.read_timeout().ok().flatten();
        let result = self.allocate_inner(socket, deadline);
        let _ = socket.set_read_timeout(old_timeout);
        result
    }

    fn allocate_inner(&mut self, socket: &UdpSocket, deadline: Instant) -> Result<Allocation, String> {
        let mut challenges = 0;
        let (mut txid, mut request) = self.allocate_request(false);
        let mut buf = [0u8; 1500];
        let mut last_send: Option<Instant> = None;
        loop {
            if Instant::now() >= deadline {
                return Err("The relay did not answer in time".into());
            }
            // A stream is reliable, so the request is sent once; UDP repeats it until answered.
            let repeat = !self.is_stream() && last_send.map(|t| t.elapsed() > Duration::from_millis(400)).unwrap_or(true);
            if last_send.is_none() || repeat {
                self.send(socket, &request);
                last_send = Some(Instant::now());
            }
            let Some(msg) = self.recv_wait(socket, &mut buf, Duration::from_millis(100)) else {
                if self.link.as_ref().map(|l| l.is_closed()).unwrap_or(false) {
                    return Err("The relay closed the connection".into());
                }
                continue;
            };
            let Some(p) = parse(&msg) else { continue };
            if p.txid != txid {
                continue;
            }
            match p.kind {
                ALLOCATE_SUCCESS => {
                    let relayed = p
                        .attr(ATTR_RELAYED_ADDRESS)
                        .and_then(|v| parse_xor_address(v, &p.txid))
                        .ok_or("The relay's answer had no relay address")?;
                    let mapped = p.attr(ATTR_MAPPED_ADDRESS).and_then(|v| parse_xor_address(v, &p.txid));
                    if let Some(l) = p.attr(ATTR_LIFETIME).filter(|v| v.len() == 4) {
                        let secs = u32::from_be_bytes([l[0], l[1], l[2], l[3]]).max(60);
                        self.lifetime = Duration::from_secs(secs as u64);
                    }
                    self.refresh_at = Instant::now() + self.lifetime / 2;
                    let a = Allocation { relayed, mapped };
                    self.allocation = Some(a.clone());
                    return Ok(a);
                }
                ALLOCATE_ERROR => match p.error_code() {
                    // First answer asks us to authenticate; later ones can ask for a fresh nonce.
                    Some(401) | Some(438) if challenges < 3 => {
                        if !self.take_challenge(&p) {
                            return Err("The relay's login challenge was incomplete".into());
                        }
                        challenges += 1;
                        let (t, r) = self.allocate_request(true);
                        txid = t;
                        request = r;
                        last_send = None;
                    }
                    Some(401) => return Err("The relay refused the login (wrong or expired credentials)".into()),
                    Some(403) => return Err("The relay forbids this (403)".into()),
                    Some(437) => return Err("An allocation already exists for this connection (437)".into()),
                    Some(486) => return Err("The relay says the quota is used up (486)".into()),
                    Some(code) => return Err(format!("The relay refused the request (error {code})")),
                    None => return Err("The relay refused the request".into()),
                },
                _ => {}
            }
        }
    }

    // ---- data path

    /// Wrap a packet for a peer into a Send indication, to be sent to the relay server.
    pub fn wrap(&self, peer: SocketAddr, data: &[u8]) -> Vec<u8> {
        let txid = random_txid();
        let mut m = new_message(SEND_INDICATION, txid);
        add_attr(&mut m, ATTR_PEER_ADDRESS, &xor_address(peer, &txid));
        add_attr(&mut m, ATTR_DATA, data);
        m
    }

    /// Say that `ip` may send to our relay address. Adds the request to `out` unless it is current.
    pub fn ensure_permission(&mut self, ip: IpAddr, now: Instant, out: &mut Vec<Vec<u8>>) {
        if self.allocation.is_none() {
            return;
        }
        if let Some(t) = self.permissions.get(&ip) {
            if now.duration_since(*t) < PERMISSION_RENEW {
                return;
            }
        }
        self.permissions.insert(ip, now);
        out.push(self.permission_request(ip, now));
    }

    fn permission_request(&mut self, ip: IpAddr, now: Instant) -> Vec<u8> {
        let txid = random_txid();
        let mut m = self.authenticated(PERMISSION_REQUEST, txid);
        add_attr(&mut m, ATTR_PEER_ADDRESS, &xor_address(SocketAddr::new(ip, 0), &txid));
        self.pending.insert(txid, (Pending::Permission(ip), now, false));
        self.finish(m)
    }

    fn refresh_request(&mut self, now: Instant) -> Vec<u8> {
        let txid = random_txid();
        let mut m = self.authenticated(REFRESH_REQUEST, txid);
        add_attr(&mut m, ATTR_LIFETIME, &(self.lifetime.as_secs() as u32).to_be_bytes());
        self.pending.insert(txid, (Pending::Refresh, now, false));
        self.finish(m)
    }

    /// Housekeeping: renew the allocation and permissions, repeat unanswered requests.
    pub fn poll(&mut self, now: Instant, out: &mut Vec<Vec<u8>>) {
        if self.allocation.is_none() || self.failure.is_some() {
            return;
        }
        if self.link.as_ref().map(|l| l.is_closed()).unwrap_or(false) {
            self.failure = Some("The connection to the relay was closed".into());
            return;
        }
        if now >= self.refresh_at {
            self.refresh_at = now + self.lifetime / 2;
            let r = self.refresh_request(now);
            out.push(r);
        }
        let due: Vec<IpAddr> = self.permissions.iter().filter(|(_, t)| now.duration_since(**t) >= PERMISSION_RENEW).map(|(ip, _)| *ip).collect();
        for ip in due {
            self.permissions.insert(ip, now);
            let r = self.permission_request(ip, now);
            out.push(r);
        }
        // Unanswered requests: one repeat, then give up (they are asked for again when due).
        let stale: Vec<[u8; 12]> = self.pending.iter().filter(|(_, (_, t, _))| now.duration_since(*t) > RETRY_AFTER).map(|(k, _)| *k).collect();
        for txid in stale {
            if let Some((what, _, retried)) = self.pending.remove(&txid) {
                if retried {
                    if let Pending::Permission(ip) = what {
                        self.permissions.remove(&ip);
                    }
                    continue;
                }
                let req = match &what {
                    Pending::Permission(ip) => self.permission_request(*ip, now),
                    Pending::Refresh => self.refresh_request(now),
                };
                // Mark the new entry as already repeated.
                let mut t = [0u8; 12];
                t.copy_from_slice(&req[8..20]);
                if let Some(e) = self.pending.get_mut(&t) {
                    e.2 = true;
                }
                out.push(req);
            }
        }
    }

    /// Handle a datagram that came from the relay server. Returns relayed data as `(peer, bytes)`; packets
    /// to send back to the server (retries with a fresh nonce) are added to `out`.
    pub fn handle_packet(&mut self, buf: &[u8], now: Instant, out: &mut Vec<Vec<u8>>) -> Option<(SocketAddr, Vec<u8>)> {
        let p = parse(buf)?;
        match p.kind {
            DATA_INDICATION => {
                let peer = parse_xor_address(p.attr(ATTR_PEER_ADDRESS)?, &p.txid)?;
                Some((peer, p.attr(ATTR_DATA)?.to_vec()))
            }
            PERMISSION_SUCCESS => {
                self.pending.remove(&p.txid);
                None
            }
            REFRESH_SUCCESS => {
                self.pending.remove(&p.txid);
                if let Some(l) = p.attr(ATTR_LIFETIME).filter(|v| v.len() == 4) {
                    let secs = u32::from_be_bytes([l[0], l[1], l[2], l[3]]).max(60);
                    self.lifetime = Duration::from_secs(secs as u64);
                }
                None
            }
            PERMISSION_ERROR | REFRESH_ERROR | ALLOCATE_ERROR => {
                let Some((what, _, retried)) = self.pending.remove(&p.txid) else { return None };
                match p.error_code() {
                    Some(438) if !retried => {
                        // The server wants a newer nonce: take it and ask again.
                        if self.take_challenge(&p) {
                            let req = match what {
                                Pending::Permission(ip) => self.permission_request(ip, now),
                                Pending::Refresh => self.refresh_request(now),
                            };
                            let mut t = [0u8; 12];
                            t.copy_from_slice(&req[8..20]);
                            if let Some(e) = self.pending.get_mut(&t) {
                                e.2 = true;
                            }
                            out.push(req);
                        }
                    }
                    Some(401) | Some(438) => {
                        self.failure = Some("The relay refused our login (credentials expired?)".into());
                    }
                    Some(code) => {
                        tracing::debug!("relay: request refused with error {code}");
                        if let Pending::Permission(ip) = what {
                            self.permissions.remove(&ip);
                        }
                    }
                    None => {}
                }
                None
            }
            _ => None,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
use super::*;
    use std::io::Read;
    use std::process::{Child, Command, Stdio};

    #[test]
    fn xor_addresses_round_trip() {
        let txid = [7u8; 12];
        for a in ["203.0.113.9:4000", "[2001:db8::1]:5000"] {
            let addr: SocketAddr = a.parse().unwrap();
            assert_eq!(parse_xor_address(&xor_address(addr, &txid), &txid), Some(addr));
        }
    }

    #[test]
    fn messages_parse_and_integrity_covers_the_message() {
        let txid = random_txid();
        let key = long_term_key("user", "realm", "pass");
        let mut m = new_message(PERMISSION_REQUEST, txid);
        add_attr(&mut m, ATTR_USERNAME, b"user");
        add_attr(&mut m, ATTR_PEER_ADDRESS, &xor_address("10.1.2.3:0".parse().unwrap(), &txid));
        add_integrity(&mut m, &key);
        let p = parse(&m).expect("parses");
        assert_eq!(p.kind, PERMISSION_REQUEST);
        assert_eq!(p.txid, txid);
        assert_eq!(p.attr(ATTR_USERNAME), Some(&b"user"[..]));
        let mi = p.attr(ATTR_INTEGRITY).expect("integrity");
        // Recompute the way a server does: length field as sent, MAC over everything before the attribute.
        let before = m.len() - 24;
        assert_eq!(mi, &hmac_sha1(&key, &m[..before])[..]);
        // Message length counts the integrity attribute.
        assert_eq!(u16::from_be_bytes([m[2], m[3]]) as usize, m.len() - 20);
        assert_ne!(mi, &hmac_sha1(&long_term_key("user", "realm", "other"), &m[..before])[..]);
    }

    #[test]
    fn garbage_is_ignored() {
        assert!(parse(&[1, 2, 3]).is_none());
        let mut c = TurnClient::new(TurnServer { addr: "127.0.0.1:3478".parse().unwrap(), username: "u".into(), password: "p".into() });
        let mut out = Vec::new();
        assert!(c.handle_packet(&[0u8; 40], Instant::now(), &mut out).is_none());
        assert!(out.is_empty());
    }

    /// A real TURN server for testing, if `turnserver` (coturn) is installed. Tests that need it are skipped
    /// (with a message) when it is not.
    pub struct TestRelay {
        child: Child,
        pub addr: SocketAddr,
        pub user: &'static str,
        pub pass: &'static str,
    }

    impl Drop for TestRelay {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    pub fn start_test_relay() -> Option<TestRelay> {
        let port = {
            let s = UdpSocket::bind("127.0.0.1:0").ok()?;
            s.local_addr().ok()?.port()
        };
        let min = 49_000 + (port % 1000) * 10;
        let child = Command::new("turnserver")
            .args([
                "-n", "--no-cli", "--no-tls", "--no-dtls", "--lt-cred-mech", "--realm=quorum.test", "--user=test:secret",
                "--listening-ip=127.0.0.1", "--relay-ip=127.0.0.1", "--allow-loopback-peers", "--no-multicast-peers",
                "--log-file=/dev/null", "--simple-log", "--no-software-attribute",
            ])
            .arg(format!("--listening-port={port}"))
            .arg(format!("--min-port={min}"))
            .arg(format!("--max-port={}", min + 9))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut relay = TestRelay { child, addr: format!("127.0.0.1:{port}").parse().ok()?, user: "test", pass: "secret" };
        // Wait until it answers a STUN request.
        let probe = UdpSocket::bind("127.0.0.1:0").ok()?;
        for _ in 0..40 {
            if super::super::stun::mapped_address(&probe, relay.addr, Duration::from_millis(200)).is_some() {
                return Some(relay);
            }
            if relay.child.try_wait().ok().flatten().is_some() {
                let mut s = String::new();
                if let Some(mut e) = relay.child.stderr.take() {
                    let _ = e.read_to_string(&mut s);
                }
                return None;
            }
        }
        None
    }

    fn server(r: &TestRelay) -> TurnServer {
        TurnServer { addr: r.addr, username: r.user.into(), password: r.pass.into() }
    }

    #[test]
    fn relays_packets_both_ways_through_a_real_server() {
        let Some(relay) = start_test_relay() else {
            eprintln!("SKIPPED: turnserver (coturn) is not installed");
            return;
        };
        // A allocates on the relay; B is an ordinary peer that only knows A's relay address.
        let a = UdpSocket::bind("127.0.0.1:0").unwrap();
        let b = UdpSocket::bind("127.0.0.1:0").unwrap();
        let mut client = TurnClient::new(server(&relay));
        let alloc = client.allocate(&a, Duration::from_secs(5)).expect("allocation");
        println!("allocated {} (relay sees us as {:?})", alloc.relayed, alloc.mapped);
        assert_eq!(alloc.mapped, Some(a.local_addr().unwrap()));

        // Allow B's address, then B sends to the relay address.
        let mut out = Vec::new();
        client.ensure_permission(b.local_addr().unwrap().ip(), Instant::now(), &mut out);
        assert_eq!(out.len(), 1);
        a.send_to(&out[0], relay.addr).unwrap();
        a.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut buf = [0u8; 1500];
        let (n, _) = a.recv_from(&mut buf).expect("permission answer");
        assert!(client.handle_packet(&buf[..n], Instant::now(), &mut out).is_none());
        assert!(client.pending.is_empty(), "the permission request should be answered");

        b.send_to(b"hello through the relay", alloc.relayed).unwrap();
        let (n, from) = a.recv_from(&mut buf).expect("data from the relay");
        assert_eq!(from, relay.addr);
        let (peer, data) = client.handle_packet(&buf[..n], Instant::now(), &mut out).expect("a data indication");
        assert_eq!(peer, b.local_addr().unwrap());
        assert_eq!(data, b"hello through the relay");

        // And back: A wraps a reply, the relay delivers it to B from the relay address.
        a.send_to(&client.wrap(peer, b"and back"), relay.addr).unwrap();
        b.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let (n, from) = b.recv_from(&mut buf).expect("reply at B");
        assert_eq!(&buf[..n], b"and back");
        assert_eq!(from, alloc.relayed);
    }

    #[test]
    fn wrong_password_is_reported() {
        let Some(relay) = start_test_relay() else {
            eprintln!("SKIPPED: turnserver (coturn) is not installed");
            return;
        };
        let a = UdpSocket::bind("127.0.0.1:0").unwrap();
        let mut bad = server(&relay);
        bad.password = "wrong".into();
        let err = TurnClient::new(bad).allocate(&a, Duration::from_secs(5)).unwrap_err();
        println!("error shown to the user: {err}");
        assert!(err.contains("login") || err.contains("credentials"), "{err}");
    }

    #[test]
    fn refresh_and_permission_renewal_work_against_a_real_server() {
        let Some(relay) = start_test_relay() else {
            eprintln!("SKIPPED: turnserver (coturn) is not installed");
            return;
        };
        let a = UdpSocket::bind("127.0.0.1:0").unwrap();
        let mut client = TurnClient::new(server(&relay));
        client.allocate(&a, Duration::from_secs(5)).expect("allocation");
        let mut out = Vec::new();
        let ip: IpAddr = "127.0.0.1".parse().unwrap();
        client.ensure_permission(ip, Instant::now(), &mut out);
        // Jump the clock past the refresh and permission renewal times.
        let later = Instant::now() + Duration::from_secs(400);
        client.poll(later, &mut out);
        assert!(out.len() >= 3, "expected permission, refresh and renewal, got {}", out.len());
        for r in &out {
            a.send_to(r, relay.addr).unwrap();
        }
        a.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
        let mut buf = [0u8; 1500];
        let mut answers = 0;
        while let Ok((n, _)) = a.recv_from(&mut buf) {
            let mut more = Vec::new();
            client.handle_packet(&buf[..n], later, &mut more);
            answers += 1;
        }
        assert!(answers >= 3, "server answered only {answers} requests");
        assert!(client.failure.is_none());
    }
}
