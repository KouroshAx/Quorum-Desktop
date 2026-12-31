//! A minimal STUN client (RFC 5389): asks a public server "what address do you see me at?", which is the
//! address a peer on the internet can reach us on through a typical home router.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

const COOKIE: u32 = 0x2112_A442;

/// Public servers tried in order.
pub const DEFAULT_SERVERS: &[&str] = &["stun.cloudflare.com:3478", "stun.l.google.com:19302"];

pub fn build_request(txid: [u8; 12]) -> [u8; 20] {
    let mut b = [0u8; 20];
    b[0..2].copy_from_slice(&0x0001u16.to_be_bytes()); // binding request
    b[2..4].copy_from_slice(&0u16.to_be_bytes()); // no attributes
    b[4..8].copy_from_slice(&COOKIE.to_be_bytes());
    b[8..20].copy_from_slice(&txid);
    b
}

/// The address from a binding success response to our request `txid`.
pub fn parse_response(buf: &[u8], txid: [u8; 12]) -> Option<SocketAddr> {
    if buf.len() < 20 || u16::from_be_bytes([buf[0], buf[1]]) != 0x0101 {
        return None;
    }
    if u32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]) != COOKIE || buf[8..20] != txid {
        return None;
    }
    let total = (u16::from_be_bytes([buf[2], buf[3]]) as usize).min(buf.len() - 20);
    let mut attrs = &buf[20..20 + total];
    let mut plain: Option<SocketAddr> = None;
    while attrs.len() >= 4 {
        let kind = u16::from_be_bytes([attrs[0], attrs[1]]);
        let len = u16::from_be_bytes([attrs[2], attrs[3]]) as usize;
        if attrs.len() < 4 + len {
            break;
        }
        let value = &attrs[4..4 + len];
        match kind {
            0x0020 => return parse_address(value, true, txid), // XOR-MAPPED-ADDRESS
            0x0001 => plain = parse_address(value, false, txid), // MAPPED-ADDRESS (old servers)
            _ => {}
        }
        let step = (4 + len + 3) & !3; // attributes are padded to a multiple of 4
        if step >= attrs.len() {
            break;
        }
        attrs = &attrs[step..];
    }
    plain
}

fn parse_address(v: &[u8], xor: bool, txid: [u8; 12]) -> Option<SocketAddr> {
    if v.len() < 8 {
        return None;
    }
    let mut port = u16::from_be_bytes([v[2], v[3]]);
    if xor {
        port ^= (COOKIE >> 16) as u16;
    }
    match v[1] {
        1 => {
            let mut a = [v[4], v[5], v[6], v[7]];
            if xor {
                for (x, c) in a.iter_mut().zip(COOKIE.to_be_bytes()) {
                    *x ^= c;
                }
            }
            Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::from(a)), port))
        }
        2 if v.len() >= 20 => {
            let mut a = [0u8; 16];
            a.copy_from_slice(&v[4..20]);
            if xor {
                let mut mask = [0u8; 16];
                mask[..4].copy_from_slice(&COOKIE.to_be_bytes());
                mask[4..].copy_from_slice(&txid);
                for (x, m) in a.iter_mut().zip(mask) {
                    *x ^= m;
                }
            }
            Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(a)), port))
        }
        _ => None,
    }
}

/// Ask `server` for our public address, using `socket` (it must be the socket the media will use, since
/// the router's mapping belongs to that one socket). Gives up after `timeout`.
pub fn mapped_address(socket: &UdpSocket, server: SocketAddr, timeout: Duration) -> Option<SocketAddr> {
    let mut txid = [0u8; 12];
    for b in txid.iter_mut() {
        *b = fastrand::u8(..);
    }
    let request = build_request(txid);
    let deadline = Instant::now() + timeout;
    let old = socket.read_timeout().ok().flatten();
    let mut found = None;
    let mut buf = [0u8; 600];
    let mut last_send: Option<Instant> = None;
    while Instant::now() < deadline {
        // UDP can drop the request, so ask again a few times.
        if last_send.map(|t| t.elapsed() > Duration::from_millis(250)).unwrap_or(true) {
            let _ = socket.send_to(&request, server);
            last_send = Some(Instant::now());
        }
        let left = deadline.saturating_duration_since(Instant::now()).min(Duration::from_millis(100));
        if socket.set_read_timeout(Some(left.max(Duration::from_millis(1)))).is_err() {
            break;
        }
        match socket.recv_from(&mut buf) {
            Ok((n, from)) if from == server => {
                if let Some(a) = parse_response(&buf[..n], txid) {
                    found = Some(a);
                    break;
                }
            }
            _ => {}
        }
    }
    let _ = socket.set_read_timeout(old);
    found
}

/// Resolve a "host:port" string to an IPv4 address (the sockets used here are IPv4).
pub fn resolve(server: &str) -> Option<SocketAddr> {
    server.to_socket_addrs().ok()?.find(|a| a.is_ipv4())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers one binding request with the address it saw, in the XOR form real servers use.
    fn fake_server() -> (SocketAddr, std::thread::JoinHandle<()>) {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = s.local_addr().unwrap();
        let h = std::thread::spawn(move || {
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut buf = [0u8; 100];
            let (n, from) = s.recv_from(&mut buf).unwrap();
            assert_eq!(n, 20);
            let mut resp = Vec::new();
            resp.extend(0x0101u16.to_be_bytes());
            resp.extend(12u16.to_be_bytes()); // one attribute of 4 + 8 bytes
            resp.extend(&buf[4..20]); // cookie + transaction id
            resp.extend(0x0020u16.to_be_bytes());
            resp.extend(8u16.to_be_bytes());
            resp.extend([0, 1]);
            let port = from.port() ^ (COOKIE >> 16) as u16;
            resp.extend(port.to_be_bytes());
            if let IpAddr::V4(ip) = from.ip() {
                for (o, c) in ip.octets().iter().zip(COOKIE.to_be_bytes()) {
                    resp.push(o ^ c);
                }
            }
            s.send_to(&resp, from).unwrap();
        });
        (addr, h)
    }

    #[test]
    fn learns_its_own_address() {
        let (server, handle) = fake_server();
        let me = UdpSocket::bind("127.0.0.1:0").unwrap();
        let expect = me.local_addr().unwrap();
        let got = mapped_address(&me, server, Duration::from_secs(3)).expect("an answer");
        assert_eq!(got, expect);
        handle.join().unwrap();
    }

    #[test]
    fn ignores_wrong_transaction() {
        let mut resp = vec![0x01, 0x01, 0, 0];
        resp.extend(COOKIE.to_be_bytes());
        resp.extend([9u8; 12]);
        assert_eq!(parse_response(&resp, [1u8; 12]), None);
    }

    #[test]
    fn times_out_quietly() {
        let silent = UdpSocket::bind("127.0.0.1:0").unwrap();
        let me = UdpSocket::bind("127.0.0.1:0").unwrap();
        assert_eq!(mapped_address(&me, silent.local_addr().unwrap(), Duration::from_millis(300)), None);
    }
}
