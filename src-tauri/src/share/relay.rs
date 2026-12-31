//! Relay settings and credentials. A relay (TURN server) is the fallback for when two computers cannot
//! reach each other directly. Three ways to get one:
//! * Cloudflare Realtime TURN: a "TURN key" (key ID and API token) from which Quorum asks for short-lived
//!   logins over HTTPS (needs a payment card on the Cloudflare account).
//! * Metered (including its free Open Relay): an app address and API key, same idea.
//! * Any standard TURN server with a fixed username and password.
//!
//! Only relays reachable over UDP are used here (`turn:` URLs without `transport=tcp`).

use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::turn::{TurnClient, TurnServer};

const CLOUDFLARE_API: &str = "https://rtc.live.cloudflare.com/v1/turn/keys";
/// How long a fetched login stays valid (asked of Cloudflare), and how long it is reused.
const CREDENTIAL_TTL_SECS: u64 = 86_400;
const CREDENTIAL_REUSE: Duration = Duration::from_secs(12 * 3600);

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum RelayMode {
    /// Direct connections only.
    Off,
    /// Direct when possible; the relay is available as a fallback.
    #[default]
    Auto,
    /// Only through the relay (hides the sharer's and viewer's addresses from each other).
    Always,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum RelayProvider {
    #[default]
    Cloudflare,
    Metered,
    Custom,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct RelaySettings {
    pub mode: RelayMode,
    pub provider: RelayProvider,
    /// Cloudflare TURN key.
    pub key_id: String,
    pub token: String,
    /// Metered: app address (for example `myapp.metered.live`) and API key.
    pub metered_host: String,
    pub metered_key: String,
    /// A plain TURN server: `turn:host:3478` (or `host:3478`) with its username and password.
    pub custom_url: String,
    pub custom_user: String,
    pub custom_pass: String,
}

impl RelaySettings {
    fn configured(&self) -> bool {
        let filled = |s: &str| !s.trim().is_empty();
        match self.provider {
            RelayProvider::Cloudflare => filled(&self.key_id) && filled(&self.token),
            RelayProvider::Metered => filled(&self.metered_host) && filled(&self.metered_key),
            RelayProvider::Custom => filled(&self.custom_url) && filled(&self.custom_user) && filled(&self.custom_pass),
        }
    }
}

/// How this computer reaches a relay. UDP is fastest; the others are for networks that block UDP.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Transport {
    #[default]
    Udp,
    Tcp,
    Tls,
}

impl Transport {
    pub fn label(self) -> &'static str {
        match self {
            Transport::Udp => "UDP",
            Transport::Tcp => "TCP",
            Transport::Tls => "TLS",
        }
    }
}

/// One relay address with the login for it.
#[derive(Clone, Debug, PartialEq)]
pub struct RelayServerSpec {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub credential: String,
    pub transport: Transport,
}

struct Inner {
    settings: RelaySettings,
    cached: Option<(Instant, Vec<RelayServerSpec>)>,
    /// Fixed servers instead of Cloudflare (tests).
    fixed: Option<Vec<RelayServerSpec>>,
}

pub struct Relay {
    inner: Mutex<Inner>,
}

impl Relay {
    pub fn new() -> Arc<Relay> {
        Arc::new(Relay { inner: Mutex::new(Inner { settings: RelaySettings::default(), cached: None, fixed: None }) })
    }

    /// A relay with fixed servers (no Cloudflare), for tests.
    pub fn fixed(servers: Vec<RelayServerSpec>, mode: RelayMode) -> Arc<Relay> {
        Arc::new(Relay {
            inner: Mutex::new(Inner { settings: RelaySettings { mode, ..Default::default() }, cached: None, fixed: Some(servers) }),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_settings(&self, s: RelaySettings) {
        let mut g = self.lock();
        // Anything but the mode changing means the logins have to be fetched again.
        let mut before = g.settings.clone();
        before.mode = s.mode;
        if before != s {
            g.cached = None;
        }
        g.settings = s;
    }

    /// The mode that applies: `Off` when no relay is set up at all.
    pub fn mode(&self) -> RelayMode {
        let g = self.lock();
        let configured = g.fixed.is_some() || g.settings.configured();
        if configured {
            g.settings.mode
        } else {
            RelayMode::Off
        }
    }

    /// Logins and addresses to try, fetched from Cloudflare when not already known. Blocks on the network,
    /// so call it from a worker thread.
    pub fn servers(&self) -> Result<Vec<RelayServerSpec>, String> {
        let st = {
            let g = self.lock();
            if let Some(f) = &g.fixed {
                return Ok(f.clone());
            }
            if let Some((at, list)) = &g.cached {
                if at.elapsed() < CREDENTIAL_REUSE {
                    return Ok(list.clone());
                }
            }
            g.settings.clone()
        };
        if !st.configured() {
            return Err("No relay is set up".into());
        }
        let list = match st.provider {
            RelayProvider::Cloudflare => fetch_cloudflare(st.key_id.trim(), st.token.trim())?,
            RelayProvider::Metered => fetch_metered(&st.metered_host, st.metered_key.trim())?,
            RelayProvider::Custom => vec![custom_spec(&st.custom_url, st.custom_user.trim(), &st.custom_pass)?],
        };
        self.lock().cached = Some((Instant::now(), list.clone()));
        Ok(list)
    }
}

/// Pull the UDP relay addresses and the login out of Cloudflare's reply. Handles both reply shapes
/// (`iceServers` as a list or as one object).
pub fn parse_ice_servers(json: &Value) -> Result<Vec<RelayServerSpec>, String> {
    // Cloudflare answers with `{ "iceServers": [...] }` (or one object); Metered with the list itself.
    let servers = match (json, json.get("iceServers")) {
        (Value::Array(a), _) => a.clone(),
        (_, Some(Value::Array(a))) => a.clone(),
        (_, Some(o @ Value::Object(_))) => vec![o.clone()],
        _ => return Err("The relay service's answer had no relay list".into()),
    };
    let mut out = Vec::new();
    for s in servers {
        let (Some(user), Some(cred)) = (s.get("username").and_then(|v| v.as_str()), s.get("credential").and_then(|v| v.as_str())) else {
            continue; // the plain STUN entry has no login
        };
        let urls: Vec<String> = match s.get("urls") {
            Some(Value::String(u)) => vec![u.clone()],
            Some(Value::Array(a)) => a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect(),
            _ => Vec::new(),
        };
        for url in urls {
            if let Some((host, port, transport)) = parse_turn_url(&url) {
                let spec = RelayServerSpec { host, port, username: user.to_string(), credential: cred.to_string(), transport };
                if !out.contains(&spec) {
                    out.push(spec);
                }
            }
        }
    }
    if out.is_empty() {
        return Err("The relay service offered no relay address".into());
    }
    // UDP first, then the ways around a network that blocks it. Within each group the service's order stays.
    out.sort_by_key(|s| s.transport);
    Ok(out)
}

/// "turn:host:3478?transport=udp" -> (host, 3478, Udp); `transport=tcp` -> Tcp; "turns:host:443" -> Tls.
fn parse_turn_url(url: &str) -> Option<(String, u16, Transport)> {
    let (rest, tls) = match (url.strip_prefix("turn:"), url.strip_prefix("turns:")) {
        (Some(r), _) => (r, false),
        (_, Some(r)) => (r, true),
        _ => return None,
    };
    let (addr, query) = match rest.split_once('?') {
        Some((a, q)) => (a, q),
        None => (rest, ""),
    };
    let tcp = query.split('&').any(|kv| kv.eq_ignore_ascii_case("transport=tcp"));
    let transport = if tls { Transport::Tls } else if tcp { Transport::Tcp } else { Transport::Udp };
    let (host, port) = match addr.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().ok()?),
        None => (addr, if tls { 5349 } else { 3478 }),
    };
    if host.is_empty() {
        return None;
    }
    Some((host.to_string(), port, transport))
}

/// Ask Cloudflare for short-lived relay logins.
pub fn fetch_cloudflare(key_id: &str, token: &str) -> Result<Vec<RelayServerSpec>, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| format!("Could not start a network request ({e})"))?;
    let url = format!("{CLOUDFLARE_API}/{key_id}/credentials/generate-ice-servers");
    let resp = client
        .post(url)
        .bearer_auth(token)
        .json(&json!({ "ttl": CREDENTIAL_TTL_SECS }))
        .send()
        .map_err(|e| {
            if e.is_timeout() {
                "Cloudflare did not answer in time".to_string()
            } else {
                format!("Could not reach Cloudflare ({e})")
            }
        })?;
    let status = resp.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err("Cloudflare rejected the key ID or token".into());
    }
    if status.as_u16() == 404 {
        return Err("Cloudflare does not know that key ID".into());
    }
    if !status.is_success() {
        return Err(format!("Cloudflare answered with an error ({status})"));
    }
    let body: Value = resp.json().map_err(|e| format!("Cloudflare's answer could not be read ({e})"))?;
    parse_ice_servers(&body)
}

/// Ask Metered for relay logins. `host` is the app address (`myapp.metered.live`, or just `myapp`).
pub fn fetch_metered(host: &str, api_key: &str) -> Result<Vec<RelayServerSpec>, String> {
    let mut host = host.trim().trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_string();
    if let Some((h, _)) = host.split_once('/') {
        host = h.to_string();
    }
    if host.is_empty() {
        return Err("Enter the Metered app address".into());
    }
    if !host.contains('.') {
        host.push_str(".metered.live");
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| format!("Could not start a network request ({e})"))?;
    let resp = client
        .get(format!("https://{host}/api/v1/turn/credentials?apiKey={}", percent_encode(api_key)))
        .send()
        .map_err(|e| {
            if e.is_timeout() {
                "Metered did not answer in time".to_string()
            } else {
                format!("Could not reach Metered ({e})")
            }
        })?;
    let status = resp.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err("Metered rejected the API key".into());
    }
    if status.as_u16() == 404 {
        return Err("Metered does not know that app address".into());
    }
    if !status.is_success() {
        return Err(format!("Metered answered with an error ({status})"));
    }
    let body: Value = resp.json().map_err(|e| format!("Metered's answer could not be read ({e})"))?;
    parse_ice_servers(&body)
}

/// Percent-encode a value for use in a URL query.
fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A plain TURN server: `turn:host:3478`, `host:3478` or just `host`, with a fixed login.
pub fn custom_spec(url: &str, user: &str, pass: &str) -> Result<RelayServerSpec, String> {
    let url = url.trim();
    let with_scheme = if url.starts_with("turn:") || url.starts_with("turns:") { url.to_string() } else { format!("turn:{url}") };
    let (host, port, transport) = parse_turn_url(&with_scheme).ok_or("That is not a usable TURN address")?;
    Ok(RelayServerSpec { host, port, username: user.to_string(), credential: pass.to_string(), transport })
}

fn resolve_v4(host: &str, port: u16) -> Option<SocketAddr> {
    (host, port).to_socket_addrs().ok()?.find(|a| a.is_ipv4())
}

/// The relay that worked last time, so the next connection starts there instead of waiting for the ones
/// that do not work from this network (UDP, on a network that blocks it).
static LAST_GOOD: Mutex<Option<(String, u16, Transport)>> = Mutex::new(None);

fn last_good() -> Option<(String, u16, Transport)> {
    LAST_GOOD.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Wait for a relay this long (per address) before trying the next.
const ALLOCATE_TIMEOUT: Duration = Duration::from_millis(2500);

/// Tests give a TLS setting that trusts their own certificate.
#[cfg(test)]
pub(crate) static TEST_TLS: Mutex<Option<Arc<rustls::ClientConfig>>> = Mutex::new(None);

fn connect_stream(s: &RelayServerSpec, addr: SocketAddr, tls: &mut Option<Arc<rustls::ClientConfig>>) -> Result<TurnClient, String> {
    let secure = if s.transport == Transport::Tls {
        if tls.is_none() {
            #[cfg(test)]
            {
                *tls = TEST_TLS.lock().unwrap_or_else(|e| e.into_inner()).clone();
            }
            if tls.is_none() {
                *tls = Some(super::stream::platform_tls()?);
            }
        }
        tls.clone().map(|c| (c, s.host.clone()))
    } else {
        None
    };
    let link = super::stream::StreamLink::connect(addr, secure, ALLOCATE_TIMEOUT)?;
    Ok(TurnClient::new_stream(TurnServer { addr, username: s.username.clone(), password: s.credential.clone() }, link))
}

/// Get an address on the first relay that works, using `socket`. Returns the client for it (which the
/// connection keeps using for permissions, refreshes and wrapping packets).
pub fn allocate_any(servers: &[RelayServerSpec], socket: &UdpSocket) -> Result<TurnClient, String> {
    let mut order: Vec<&RelayServerSpec> = servers.iter().collect();
    // Start where it worked last time; if that was not UDP, UDP goes last (it is known not to work from here).
    if let Some((h, p, t)) = last_good() {
        order.sort_by_key(|s| {
            if (&s.host, s.port, s.transport) == (&h, p, t) { 0 } else if t != Transport::Udp && s.transport == Transport::Udp { 2 } else { 1 }
        });
    }
    let mut last = String::from("No relay address to try");
    let mut tls = None;
    for s in order {
        let Some(addr) = resolve_v4(&s.host, s.port) else {
            last = format!("Could not find {}", s.host);
            continue;
        };
        let attempt = match s.transport {
            Transport::Udp => {
                let mut client = TurnClient::new(TurnServer { addr, username: s.username.clone(), password: s.credential.clone() });
                client.allocate(socket, ALLOCATE_TIMEOUT).map(|a| (client, a))
            }
            Transport::Tcp | Transport::Tls => connect_stream(s, addr, &mut tls).and_then(|mut client| {
                let a = client.allocate(socket, ALLOCATE_TIMEOUT)?;
                Ok((client, a))
            }),
        };
        match attempt {
            Ok((client, a)) => {
                tracing::info!("relay: got {} on {}:{} over {}", a.relayed, s.host, s.port, s.transport.label());
                *LAST_GOOD.lock().unwrap_or_else(|e| e.into_inner()) = Some((s.host.clone(), s.port, s.transport));
                return Ok(client);
            }
            Err(e) => {
                tracing::info!("relay: {}:{} over {} did not work: {e}", s.host, s.port, s.transport.label());
                last = e;
            }
        }
    }
    Err(last)
}

/// Result of "Test relay" in the settings.
#[derive(Serialize, Debug)]
pub struct TestReport {
    pub ok: bool,
    pub message: String,
}

/// Check the whole path: credentials from Cloudflare, then an address on the relay.
pub fn test(relay: &Relay) -> TestReport {
    let started = Instant::now();
    let servers = match relay.servers() {
        Ok(s) => s,
        Err(e) => return TestReport { ok: false, message: e },
    };
    let socket = match UdpSocket::bind("0.0.0.0:0") {
        Ok(s) => s,
        Err(e) => return TestReport { ok: false, message: format!("Could not open a network port ({e})") },
    };
    match allocate_any(&servers, &socket) {
        Ok(c) => {
            let a = c.allocation.clone();
            let way = last_good().map(|(_, _, t)| t.label()).unwrap_or("UDP");
            TestReport {
                ok: true,
                message: format!(
                    "The relay works over {way}: got {} in {} ms.",
                    a.map(|a| a.relayed.to_string()).unwrap_or_default(),
                    started.elapsed().as_millis()
                ),
            }
        }
        Err(e) => TestReport {
            ok: false,
            message: format!("{e}. The relay service answered, but none of its relay addresses could be reached from this network (tried UDP, TCP and TLS)."),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_new_list_shape() {
        let j = json!({ "iceServers": [
            { "urls": ["stun:stun.cloudflare.com:3478"] },
            { "urls": [
                "stun:stun.cloudflare.com:3478",
                "turn:turn.cloudflare.com:3478?transport=udp",
                "turn:turn.cloudflare.com:443?transport=udp",
                "turn:turn.cloudflare.com:3478?transport=tcp",
                "turns:turn.cloudflare.com:5349?transport=tcp",
                "turns:turn.cloudflare.com:443?transport=tcp" ],
              "username": "u1", "credential": "c1" } ] });
        let s = parse_ice_servers(&j).unwrap();
        // UDP first, then TCP, then TLS; each group in the service's own order.
        let got: Vec<_> = s.iter().map(|x| (x.port, x.transport)).collect();
        assert_eq!(got, vec![(3478, Transport::Udp), (443, Transport::Udp), (3478, Transport::Tcp), (5349, Transport::Tls), (443, Transport::Tls)]);
        assert_eq!(s[0], RelayServerSpec { host: "turn.cloudflare.com".into(), port: 3478, username: "u1".into(), credential: "c1".into(), transport: Transport::Udp });
    }

    #[test]
    fn parses_the_older_object_shape() {
        let j = json!({ "iceServers": {
            "urls": ["stun:stun.cloudflare.com:3478", "turn:turn.cloudflare.com:3478?transport=udp", "turn:turn.cloudflare.com:3478?transport=tcp"],
            "username": "XXXXX", "credential": "YYYYY" } });
        let s = parse_ice_servers(&j).unwrap();
        assert_eq!(s.len(), 2, "one UDP and one TCP address");
        assert_eq!(s[0].username, "XXXXX");
        assert_eq!((s[0].transport, s[1].transport), (Transport::Udp, Transport::Tcp));
    }

    #[test]
    fn plain_turn_url_means_udp_and_bad_answers_are_errors() {
        assert_eq!(parse_turn_url("turn:turn.example.com:3478"), Some(("turn.example.com".into(), 3478, Transport::Udp)));
        assert_eq!(parse_turn_url("turn:turn.example.com"), Some(("turn.example.com".into(), 3478, Transport::Udp)));
        assert_eq!(parse_turn_url("turn:h:80?transport=tcp"), Some(("h".into(), 80, Transport::Tcp)));
        assert_eq!(parse_turn_url("turns:h:443?transport=tcp"), Some(("h".into(), 443, Transport::Tls)));
        assert_eq!(parse_turn_url("turns:h"), Some(("h".into(), 5349, Transport::Tls)));
        assert_eq!(parse_turn_url("stun:h:3478"), None);
        assert!(parse_ice_servers(&json!({})).is_err());
        assert!(parse_ice_servers(&json!({ "iceServers": [ { "urls": "stun:x" } ] })).is_err());
        assert!(parse_ice_servers(&json!({ "iceServers": { "urls": ["stun:h:80"], "username": "a", "credential": "b" } })).is_err());
    }

    #[test]
    fn mode_is_off_until_a_relay_is_set_up() {
        let r = Relay::new();
        assert_eq!(r.mode(), RelayMode::Off);
        r.set_settings(RelaySettings { mode: RelayMode::Auto, key_id: "id".into(), token: "tok".into(), ..Default::default() });
        assert_eq!(r.mode(), RelayMode::Auto);
        r.set_settings(RelaySettings { mode: RelayMode::Always, key_id: "id".into(), token: "".into(), ..Default::default() });
        assert_eq!(r.mode(), RelayMode::Off, "a missing token means no relay");
        // Each provider needs its own fields.
        let metered = RelaySettings { mode: RelayMode::Auto, provider: RelayProvider::Metered, metered_host: "app".into(), metered_key: "k".into(), ..Default::default() };
        r.set_settings(metered.clone());
        assert_eq!(r.mode(), RelayMode::Auto);
        r.set_settings(RelaySettings { provider: RelayProvider::Custom, ..metered });
        assert_eq!(r.mode(), RelayMode::Off, "custom server fields are empty");
    }

    #[test]
    fn parses_metereds_list_shape() {
        let j = json!([
            { "urls": "stun:stun.relay.metered.ca:80" },
            { "urls": "turn:standard.relay.metered.ca:80", "username": "u", "credential": "c" },
            { "urls": "turn:standard.relay.metered.ca:80?transport=tcp", "username": "u", "credential": "c" },
            { "urls": "turn:standard.relay.metered.ca:443", "username": "u", "credential": "c" },
            { "urls": "turns:standard.relay.metered.ca:443?transport=tcp", "username": "u", "credential": "c" } ]);
        let s = parse_ice_servers(&j).unwrap();
        assert_eq!(s.iter().map(|x| (x.port, x.transport)).collect::<Vec<_>>(), vec![(80, Transport::Udp), (443, Transport::Udp), (80, Transport::Tcp), (443, Transport::Tls)]);
        assert!(s.iter().all(|x| x.host == "standard.relay.metered.ca" && x.username == "u"));
    }

    #[test]
    fn query_values_are_encoded() {
        assert_eq!(percent_encode("abc-DEF_1.2~"), "abc-DEF_1.2~");
        assert_eq!(percent_encode("a b&c=d/é"), "a%20b%26c%3Dd%2F%C3%A9");
    }

    #[test]
    fn custom_server_addresses() {
        let ok = |u: &str| custom_spec(u, "name", "pw").unwrap();
        assert_eq!(ok("turn:relay.example.com:3478").port, 3478);
        assert_eq!(ok("relay.example.com:5000").host, "relay.example.com");
        assert_eq!(ok("relay.example.com").port, 3478);
        assert_eq!(ok("  turn:relay.example.com:80?transport=udp ").port, 80);
        assert_eq!(ok("relay.example.com").username, "name");
        assert_eq!(ok("turn:h:443?transport=tcp").transport, Transport::Tcp);
        assert_eq!((ok("turns:h:5349").transport, ok("turns:h:5349").port), (Transport::Tls, 5349));
        assert_eq!(ok("relay.example.com").transport, Transport::Udp);
        assert!(custom_spec("", "a", "b").is_err());
    }

    /// UDP is blocked (nothing answers on the UDP address) but the same relay answers over TCP: the connection
    /// must still get an address, and the next one must not wait for UDP again.
    #[test]
    fn falls_back_to_tcp_when_udp_gets_no_answer_and_remembers_it() {
        let Some(tr) = super::super::turn::tests::start_test_relay() else {
            eprintln!("SKIPPED: turnserver (coturn) is not installed");
            return;
        };
        let dead_udp = {
            let s = UdpSocket::bind("127.0.0.1:0").unwrap();
            s.local_addr().unwrap().port()
        };
        let spec = |port, transport| RelayServerSpec { host: "127.0.0.1".into(), port, username: tr.user.into(), credential: tr.pass.into(), transport };
        let servers = vec![spec(dead_udp, Transport::Udp), spec(tr.addr.port(), Transport::Tcp)];
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();

        let t = Instant::now();
        let first = allocate_any(&servers, &socket).expect("TCP must work when UDP does not");
        let first_took = t.elapsed();
        assert!(first.is_stream());
        assert!(first_took >= Duration::from_millis(2000), "UDP was tried first and given time ({first_took:?})");

        let t = Instant::now();
        let second = allocate_any(&servers, &socket).expect("again");
        assert!(second.is_stream());
        assert!(t.elapsed() < Duration::from_millis(1500), "the second connection must not wait for UDP again ({:?})", t.elapsed());
        println!("first {first_took:?}, second {:?}", t.elapsed());
    }
}
