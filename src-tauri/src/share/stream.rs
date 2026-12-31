//! A connection to a relay server over TCP or TLS, for networks that block UDP. The relay still talks UDP to
//! the other side; only the hop between this computer and the relay uses a stream. Messages on a stream are
//! cut out of it by their own length fields (RFC 5766 section 2.1).

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};

enum Conn {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

impl Conn {
    fn socket(&self) -> &TcpStream {
        match self {
            Conn::Plain(s) => s,
            Conn::Tls(s) => &s.sock,
        }
    }
    fn write_all(&mut self, data: &[u8]) -> std::io::Result<()> {
        match self {
            Conn::Plain(s) => s.write_all(data).and_then(|_| s.flush()),
            Conn::Tls(s) => s.write_all(data).and_then(|_| s.flush()),
        }
    }
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Conn::Plain(s) => s.read(buf),
            Conn::Tls(s) => s.read(buf),
        }
    }
}

pub struct StreamLink {
    conn: Arc<Mutex<Conn>>,
    rx: Receiver<Vec<u8>>,
    closed: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

/// TLS settings that trust the operating system's certificate store.
pub fn platform_tls() -> Result<Arc<ClientConfig>, String> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = rustls_platform_verifier::Verifier::new(provider.clone()).map_err(|e| format!("Could not load the system certificates ({e})"))?;
    tls_with_verifier(provider, Arc::new(verifier))
}

fn tls_with_verifier(
    provider: Arc<rustls::crypto::CryptoProvider>, verifier: Arc<dyn rustls::client::danger::ServerCertVerifier>,
) -> Result<Arc<ClientConfig>, String> {
    let cfg = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("TLS is not available ({e})"))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    Ok(Arc::new(cfg))
}

/// TLS settings that trust the system store and, in addition, one given certificate (for tests).
#[cfg(test)]
pub fn tls_trusting(extra: rustls::pki_types::CertificateDer<'static>) -> Arc<ClientConfig> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = rustls_platform_verifier::Verifier::new_with_extra_roots([extra], provider.clone()).unwrap();
    tls_with_verifier(provider, Arc::new(verifier)).unwrap()
}

impl StreamLink {
    /// Open the connection. `tls` carries the settings and the name the certificate must be valid for.
    pub fn connect(addr: SocketAddr, tls: Option<(Arc<ClientConfig>, String)>, timeout: Duration) -> Result<Self, String> {
        let sock = TcpStream::connect_timeout(&addr, timeout).map_err(|e| {
            if e.kind() == std::io::ErrorKind::TimedOut { "The relay did not answer in time".to_string() } else { format!("Could not connect to the relay ({e})") }
        })?;
        let _ = sock.set_nodelay(true);
        let conn = match tls {
            None => Conn::Plain(sock),
            Some((cfg, host)) => {
                let name = ServerName::try_from(host.clone()).map_err(|_| format!("{host} is not a valid server name"))?;
                let _ = sock.set_read_timeout(Some(timeout));
                let _ = sock.set_write_timeout(Some(timeout));
                let c = ClientConnection::new(cfg, name).map_err(|e| format!("TLS could not start ({e})"))?;
                let mut stream = StreamOwned::new(c, sock);
                // Finish the handshake now so a bad certificate is reported here, not later.
                while stream.conn.is_handshaking() {
                    stream.conn.complete_io(&mut stream.sock).map_err(|e| format!("The secure connection to the relay failed ({e})"))?;
                }
                Conn::Tls(Box::new(stream))
            }
        };
        let _ = conn.socket().set_write_timeout(Some(Duration::from_secs(5)));
        // Plain TCP reads and writes independently. TLS keeps its state in one object, so the reader and the
        // writer take turns on it and the reader only waits a few milliseconds at a time.
        let half = match &conn {
            Conn::Plain(s) => {
                let _ = s.set_read_timeout(Some(Duration::from_millis(100)));
                ReadHalf::Plain(s.try_clone().map_err(|e| format!("Could not use the relay connection ({e})"))?)
            }
            Conn::Tls(s) => {
                let _ = s.sock.set_read_timeout(Some(Duration::from_millis(4)));
                ReadHalf::Shared
            }
        };
        let conn = Arc::new(Mutex::new(conn));
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        let closed = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let (c2, closed2, stop2) = (conn.clone(), closed.clone(), stop.clone());
        std::thread::Builder::new()
            .name("relay-stream".into())
            .spawn(move || reader(half, c2, tx, closed2, stop2))
            .map_err(|e| format!("Could not start the relay reader ({e})"))?;
        Ok(Self { conn, rx, closed, stop })
    }

    pub fn send(&self, data: &[u8]) -> Result<(), String> {
        if self.closed.load(Ordering::Relaxed) {
            return Err("The relay connection is closed".into());
        }
        let mut g = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        g.write_all(data).map_err(|e| {
            self.closed.store(true, Ordering::Relaxed);
            format!("Sending to the relay failed ({e})")
        })
    }

    pub fn recv_timeout(&self, wait: Duration) -> Option<Vec<u8>> {
        match self.rx.recv_timeout(wait) {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => None,
        }
    }

    pub fn try_recv(&self) -> Option<Vec<u8>> {
        match self.rx.try_recv() {
            Ok(m) => Some(m),
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => None,
        }
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }
}

impl Drop for StreamLink {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Where the first message in `buf` ends, if all of it is here. STUN messages are 20 bytes of header plus the
/// length in bytes 2-3; channel data (first two bits 01) is a 4-byte header plus its length, padded to 4.
/// `Err` means the stream carries something else.
fn frame_len(buf: &[u8]) -> Result<Option<usize>, ()> {
    if buf.len() < 4 {
        return Ok(None);
    }
    let len = u16::from_be_bytes([buf[2], buf[3]]) as usize;
    let total = match buf[0] >> 6 {
        0 => 20 + len,
        1 => 4 + len.div_ceil(4) * 4,
        _ => return Err(()),
    };
    Ok(if buf.len() >= total { Some(total) } else { None })
}

enum ReadHalf {
    Plain(TcpStream),
    Shared,
}

fn reader(mut half: ReadHalf, conn: Arc<Mutex<Conn>>, tx: mpsc::Sender<Vec<u8>>, closed: Arc<AtomicBool>, stop: Arc<AtomicBool>) {
    let mut pending: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4096];
    while !stop.load(Ordering::Relaxed) {
        let got = match &mut half {
            ReadHalf::Plain(s) => s.read(&mut buf),
            ReadHalf::Shared => {
                let mut g = conn.lock().unwrap_or_else(|e| e.into_inner());
                g.read(&mut buf)
            }
        };
        match got {
            Ok(0) => break,
            Ok(n) => pending.extend_from_slice(&buf[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                if matches!(half, ReadHalf::Shared) {
                    // Let a sender have the lock before the next read.
                    std::thread::sleep(Duration::from_millis(1));
                }
                continue;
            }
            Err(_) => break,
        }
        loop {
            match frame_len(&pending) {
                Ok(Some(total)) => {
                    let msg: Vec<u8> = pending.drain(..total).collect();
                    if tx.send(msg).is_err() {
                        closed.store(true, Ordering::Relaxed);
                        return;
                    }
                }
                Ok(None) => break,
                Err(()) => {
                    closed.store(true, Ordering::Relaxed);
                    return;
                }
            }
        }
    }
    closed.store(true, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_cut_out_of_a_stream() {
        // Two STUN messages (header 20 bytes, body 8 and 0) and one channel data message (body 5, padded to 8).
        let mut a = vec![0x00, 0x01, 0x00, 0x08];
        a.extend_from_slice(&[0u8; 16]);
        a.extend_from_slice(&[1u8; 8]);
        let mut b = vec![0x01, 0x01, 0x00, 0x00];
        b.extend_from_slice(&[0u8; 16]);
        let mut c = vec![0x40, 0x00, 0x00, 0x05];
        c.extend_from_slice(&[9u8; 8]);
        let mut all = Vec::new();
        for m in [&a, &b, &c] {
            all.extend_from_slice(m);
        }
        assert_eq!(frame_len(&all[..3]), Ok(None), "not even a header yet");
        assert_eq!(frame_len(&all[..27]), Ok(None), "message cut in the middle");
        assert_eq!(frame_len(&all), Ok(Some(28)));
        assert_eq!(frame_len(&all[28..]), Ok(Some(20)));
        assert_eq!(frame_len(&all[48..]), Ok(Some(12)));
        assert_eq!(frame_len(&[0xC0, 0, 0, 0]), Err(()), "not STUN or channel data");
    }
}
