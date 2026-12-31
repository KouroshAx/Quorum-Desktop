//! The connection engine. One OS thread owns the TeamSpeak connection and the audio streams
//! (neither is `Send`), and talks to the rest of the app through a command channel and
//! Tauri events.
//!
//! About server licenses: the TS3 handshake derives the server's ephemeral key from the
//! license chain, rooted in TeamSpeak's public root key. There is no separate "verify" step
//! to switch off. The default license that unlicensed self-hosted servers present goes
//! through the same derivation and works with the stock root key, so nothing license related
//! is implemented or exposed here.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures::StreamExt;
use serde_json::json;
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, oneshot};
use tsclientlib::events::Event;
use tsclientlib::messages::c2s;
use tsclientlib::prelude::*;
use tsclientlib::messages::s2c::InMessage;
use tsclientlib::{
    ChannelId, ClientId, Connection, DisconnectOptions, FileDownloadResult, FileUploadResult, FiletransferHandle,
    Identity, MessageTarget, Reason, ServerGroupId, StreamItem, TextMessageTargetMode,
};
use tsproto_packets::packets::{AudioData, InAudioBuf, OutCommand, OutPacket};

use crate::audio::{self, Playback, Shared};
use crate::echo;
use crate::share::manager::{Quality, ShareManager, ShareOut, SignalTarget, SourceRequest, SourceSpec, ViewerOutput};
use crate::share::net::NetConfig;
use crate::share::relay::Relay;
use crate::media::{self, MediaManager, MediaOut, MediaStore};
use crate::share::signal::PLUGIN_NAME;
use crate::model::{
    snapshot, ChatMessage, ChatTarget, ConnectParams, EditChannel, NewChannel, Processing,
    VoiceSettings,
};
use crate::model::{FileEntry, HistoryEntry};
use tsclientlib::events::PropertyId;
use tsclientlib::events::PropertyValue;

pub type Reply<T> = oneshot::Sender<Result<T, String>>;

/// Biggest file the file browser will move in one go. Files travel in memory, so this stays modest.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// An avatar upload the server has not accepted yet: handle, when it started, which file name was tried
/// (0 = the short `/avatar` that official clients use, 1 = the long `/avatar_<id>`), and what to upload.
struct AvatarUp {
    handle: FiletransferHandle,
    started: Instant,
    attempt: u8,
    bytes: Vec<u8>,
    md5: String,
}

struct FileListWait {
    entries: Vec<FileEntry>,
    reply: Reply<Vec<FileEntry>>,
}

/// `"maps/"` and `"/maps"` both become `"/maps"`; the root is `"/"`.
fn norm_path(p: &str) -> String {
    let t = p.trim().trim_end_matches('/');
    if t.is_empty() {
        "/".to_string()
    } else if t.starts_with('/') {
        t.to_string()
    } else {
        format!("/{t}")
    }
}

pub enum Cmd {
    Connect(ConnectParams),
    Disconnect,
    SetAutoReconnect(bool),
    SetSubscribeAll(bool),
    /// Start sharing a display (`kind` "monitor", id = its number) or a window (`kind` "window", id = handle).
    ShareStart { kind: String, id: i64, preset: String, audio: bool },
    ShareStop,
    ShareWatch { client: u16, video: tauri::ipc::Channel<tauri::ipc::InvokeResponseBody> },
    ShareStopWatching,
    /// Dismiss a finished or failed share/watch from the interface.
    ShareDismiss,
    /// Send the current share state to the interface.
    ShareState,
    /// Fetch a chat attachment from the person who sent it.
    MediaFetch { mid: String, peer: u16, size: u64, name: String },
    MediaCancel(String),
    ListFiles { channel_id: u64, path: String, reply: Reply<Vec<FileEntry>> },
    DownloadFile { channel_id: u64, path: String, reply: Reply<String> },
    UploadFile { channel_id: u64, path: String, filename: String, data_b64: String, overwrite: bool, reply: Reply<()> },
    DeleteFile { channel_id: u64, path: String, reply: Reply<()> },
    SendMessage { target: ChatTarget, text: String },
    MoveToChannel { id: u64, password: Option<String>, client: Option<u16> },
    SetAway(Option<String>),
    SetInputMuted(bool),
    SetOutputMuted(bool),
    SetVoice(VoiceSettings),
    SetUserVolume { id: u16, volume: f32 },
    SetDevices { input: Option<String>, output: Option<String> },
    Poke { client: u16, message: String },
    Kick { client: u16, from_server: bool, reason: String },
    Ban { client: u16, minutes: u64, reason: String },
    CreateChannel(NewChannel),
    EditChannel(EditChannel),
    DeleteChannel { id: u64, force: bool },
    GroupAdd { client: u16, group: u64 },
    GroupRemove { client: u16, group: u64 },
    SetWhisper { channels: Vec<u64>, clients: Vec<u16> },
    ToggleInputMute,
    ToggleOutputMute,
    SetProcessing(Processing),
    StartRecording,
    StopRecording,
    RequestDescription(u64),
    RequestClientInfo(u16),
    RequestIcons(Vec<u32>),
    SetNickname(String),
    /// A data URL with the new avatar, or None to remove it.
    SetAvatar(Option<String>),
}

pub fn spawn(
    app: AppHandle, shared: Arc<Shared>, identities_dir: PathBuf, recordings_dir: PathBuf, relay: Arc<Relay>,
    media_store: Arc<MediaStore>,
) -> mpsc::UnboundedSender<Cmd> {
    let (tx, rx) = mpsc::unbounded_channel();
    std::thread::Builder::new()
        .name("ts-engine".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio runtime");
            rt.block_on(run(app, shared, identities_dir, recordings_dir, relay, media_store, rx));
        })
        .expect("engine thread");
    tx
}

struct Engine {
    app: AppHandle,
    shared: Arc<Shared>,
    identities_dir: PathBuf,
    recordings_dir: PathBuf,
    identity_name: String,
    pending: HashMap<tsclientlib::MessageHandle, String>,
    recording: bool,
    register_events: bool,
    session: u64,
    icons: HashMap<u32, String>,
    icons_requested: HashSet<u32>,
    downloads: HashMap<FiletransferHandle, u32>,
    icon_tx: mpsc::UnboundedSender<(u32, Result<Vec<u8>, String>)>,
    // Avatars: other people's pictures are files on the server named after their unique id.
    avatar_tx: mpsc::UnboundedSender<(String, String, Result<Vec<u8>, String>)>,
    avatar_downloads: HashMap<FiletransferHandle, (String, String)>,
    avatar_queue: VecDeque<AvatarJob>,
    avatar_pending: HashSet<(String, String)>,
    avatar_cache: HashMap<String, String>,
    avatar_failures: u32,
    avatar_disabled: bool,
    last_avatar_request: Instant,
    uploads: HashMap<FiletransferHandle, (Vec<u8>, String)>,
    avatar_up: Option<AvatarUp>,
    upload_tx: mpsc::UnboundedSender<(String, Result<(), String>)>,
    con: Option<Connection>,
    /// True once the first book events of the current connection arrived.
    joined: bool,
    /// Remembers whether the mic was already manually muted before deafening so undeafening restores it.
    muted_before_deafen: bool,
    audio_tx: mpsc::Sender<OutPacket>,
    capture: Option<cpal::Stream>,
    playback: Option<cpal::Stream>,
    /// Records what the output device plays, as the reference for echo cancellation (when switched on).
    echo_stream: Option<cpal::Stream>,
    handler: Playback,
    input_device: Option<String>,
    output_device: Option<String>,
    user_volumes: HashMap<ClientId, f32>,
    last_voice: HashMap<ClientId, Instant>,
    talking: HashSet<ClientId>,
    own_talking: bool,
    msg_counter: u64,
    // Auto-reconnect. `last_connect` is what the user last asked for; retries only happen after a
    // session was actually joined once (`ever_connected`), so a wrong address or password is not retried.
    last_connect: Option<ConnectParams>,
    manual_disconnect: bool,
    auto_reconnect: bool,
    /// Subscribe to every channel on join (shows everyone in the tree; the server may also send their voice).
    subscribe_all: bool,
    ever_connected: bool,
    retries: u32,
    next_retry: Option<Instant>,
    last_channel: Option<u64>,
    rejoin_target: Option<u64>,
    rejoin_deadline: Instant,
    // File browser: requests that wait for the server (or a transfer) before they can answer the UI.
    file_lists: HashMap<(u64, String), FileListWait>,
    file_list_handles: HashMap<tsclientlib::MessageHandle, (u64, String)>,
    file_replies: HashMap<tsclientlib::MessageHandle, Reply<()>>,
    file_downloads: HashMap<FiletransferHandle, Reply<String>>,
    file_download_names: HashMap<FiletransferHandle, String>,
    file_uploads: HashMap<FiletransferHandle, (Vec<u8>, Reply<()>)>,
    downloads_dir: PathBuf,
    // Server history (joins, leaves, channel switches, kicks, bans) and the guards around it.
    history: VecDeque<HistoryEntry>,
    history_next: u64,
    joined_at: Instant,
    kicked_out: bool,
    // Stall watchdog: when this thread is busy, the connection's acks and resends wait too.
    last_tick: Instant,
    // Screensharing.
    share: ShareManager,
    media: MediaManager,
    /// Signaling messages waiting to go out: (plugin command name, who, text).
    share_queue: VecDeque<(&'static str, SignalTarget, String)>,
    share_members: HashSet<u16>,
    share_channel: Option<ChannelId>,
    share_ticks: u32,
}

const MAX_RETRIES: u32 = 40;

/// The OS Downloads folder (falls back to the recordings folder if it can't be found).
fn downloads_folder(fallback: &std::path::Path) -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from);
    match home.map(|h| h.join("Downloads")) {
        Some(d) if d.is_dir() => d,
        _ => fallback.to_path_buf(),
    }
}

/// Write a downloaded file without overwriting anything: `name (1).ext` if `name.ext` exists.
fn save_download(dir: &std::path::Path, name: &str, data: &[u8]) -> Result<String, String> {
    let clean: String = name
        .chars()
        .map(|c| if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    let clean = if clean.trim().is_empty() { "download".to_string() } else { clean };
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let (stem, ext) = match clean.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (clean.clone(), String::new()),
    };
    let mut target = dir.join(&clean);
    let mut n = 1;
    while target.exists() {
        target = dir.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    std::fs::write(&target, data).map_err(|e| e.to_string())?;
    Ok(target.to_string_lossy().into_owned())
}

/// Turns a batch of book events into history lines. `early` is true for the first moments of a
/// session, when the server is still listing everyone who was already there.
fn history_from_events(
    events: &[Event], state: &tsclientlib::data::Connection, own_id: ClientId, early: bool,
) -> Vec<HistoryEntry> {
    let chan_name = |id: ChannelId| state.channels.get(&id).map(|c| c.name.clone());
    let own_chan = state.clients.get(&own_id).map(|c| c.channel);
    let mut out = Vec::new();
    let blank = |kind: &str, cid: ClientId, name: String, uid: Option<String>| HistoryEntry {
        id: 0, ts: 0, kind: kind.to_string(), client_id: cid.0, name, uid, from: None, to: None, by: None,
        reason: None, ban_secs: None, own: cid == own_id, mine: false,
    };
    for ev in events {
        match ev {
            Event::PropertyAdded { id: PropertyId::Client(cid), invoker, extra } => {
                if early || matches!(extra.reason, Some(Reason::Subscription)) {
                    continue;
                }
                let Some(c) = state.clients.get(cid) else { continue };
                let mut e = blank("join", *cid, c.name.clone(), c.uid.as_ref().map(|u| u.to_string()));
                e.to = chan_name(c.channel);
                e.by = invoker.as_ref().map(|i| i.name.clone());
                e.mine = e.own || Some(c.channel) == own_chan;
                out.push(e);
            }
            Event::PropertyChanged { id: PropertyId::ClientChannel(cid), old: PropertyValue::ChannelId(old), invoker, extra } => {
                if matches!(extra.reason, Some(Reason::Subscription)) {
                    continue;
                }
                let Some(c) = state.clients.get(cid) else { continue };
                let kind = match extra.reason {
                    Some(Reason::KickChannel) => "kick-channel",
                    _ if invoker.as_ref().is_some_and(|i| i.id != *cid) => "moved",
                    _ => "switch",
                };
                let mut e = blank(kind, *cid, c.name.clone(), c.uid.as_ref().map(|u| u.to_string()));
                e.from = chan_name(*old);
                e.to = chan_name(c.channel);
                e.by = invoker.as_ref().filter(|i| i.id != *cid).map(|i| i.name.clone());
                e.mine = e.own || Some(*old) == own_chan || Some(c.channel) == own_chan;
                out.push(e);
            }
            Event::PropertyRemoved { id: PropertyId::Client(cid), old: PropertyValue::Client(c), invoker, extra } => {
                // Unsubscribing from a channel removes its clients from view; that is not them leaving.
                if matches!(extra.reason, Some(Reason::Subscription)) {
                    continue;
                }
                let kind = match extra.reason {
                    Some(Reason::KickServer) => "kick-server",
                    Some(Reason::KickServerBan) => "ban",
                    Some(Reason::KickChannel) => "kick-channel",
                    Some(Reason::LostConnection) => "timeout",
                    Some(Reason::Serverstop) | Some(Reason::ClientdisconnectServerShutdown) => "server-stop",
                    _ => "leave",
                };
                let mut e = blank(kind, *cid, c.name.clone(), c.uid.as_ref().map(|u| u.to_string()));
                e.from = chan_name(c.channel);
                e.by = invoker.as_ref().filter(|i| i.id != *cid).map(|i| i.name.clone());
                e.mine = e.own || Some(c.channel) == own_chan;
                out.push(e);
            }
            _ => {}
        }
    }
    out
}

fn backoff(n: u32) -> Duration {
    let s = match n { 0 => 1, 1 => 2, 2 => 5, 3 => 10, 4 => 15, _ => 30 };
    Duration::from_secs(s)
}

struct AvatarJob {
    uid: String,
    hash: String,
    file: String,
}

async fn run(
    app: AppHandle, shared: Arc<Shared>, identities_dir: PathBuf, recordings_dir: PathBuf, relay: Arc<Relay>,
    media_store: Arc<MediaStore>, mut rx: mpsc::UnboundedReceiver<Cmd>,
) {
    let (audio_tx, mut audio_rx) = mpsc::channel::<OutPacket>(64);
    let (icon_tx, mut icon_rx) = mpsc::unbounded_channel::<(u32, Result<Vec<u8>, String>)>();
    let (avatar_tx, mut avatar_rx) = mpsc::unbounded_channel::<(String, String, Result<Vec<u8>, String>)>();
    let (upload_tx, mut upload_rx) = mpsc::unbounded_channel::<(String, Result<(), String>)>();
    let (share_tx, mut share_rx) = mpsc::unbounded_channel::<ShareOut>();
    let (media_tx, mut media_rx) = mpsc::unbounded_channel::<MediaOut>();
    let downloads_dir = downloads_folder(&recordings_dir);
    let mut eng = Engine {
        app,
        shared,
        identities_dir,
        recordings_dir,
        identity_name: "default".into(),
        pending: HashMap::new(),
        recording: false,
        register_events: true,
        session: SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0),
        icons: HashMap::new(),
        icons_requested: HashSet::new(),
        downloads: HashMap::new(),
        icon_tx,
        avatar_tx,
        avatar_downloads: HashMap::new(),
        avatar_queue: VecDeque::new(),
        avatar_pending: HashSet::new(),
        avatar_cache: HashMap::new(),
        avatar_failures: 0,
        avatar_disabled: false,
        last_avatar_request: Instant::now(),
        uploads: HashMap::new(),
        avatar_up: None,
        upload_tx,
        con: None,
        joined: false,
        muted_before_deafen: false,
        audio_tx,
        capture: None,
        playback: None,
        echo_stream: None,
        handler: audio::new_playback(),
        input_device: None,
        output_device: None,
        user_volumes: HashMap::new(),
        last_voice: HashMap::new(),
        talking: HashSet::new(),
        own_talking: false,
        msg_counter: 0,
        last_connect: None,
        manual_disconnect: true,
        auto_reconnect: true,
        subscribe_all: true,
        ever_connected: false,
        retries: 0,
        next_retry: None,
        last_channel: None,
        rejoin_target: None,
        rejoin_deadline: Instant::now(),
        file_lists: HashMap::new(),
        file_list_handles: HashMap::new(),
        file_replies: HashMap::new(),
        file_downloads: HashMap::new(),
        file_download_names: HashMap::new(),
        file_uploads: HashMap::new(),
        downloads_dir,
        history: VecDeque::new(),
        history_next: 1,
        joined_at: Instant::now(),
        kicked_out: false,
        last_tick: Instant::now(),
        media: MediaManager::new(media_tx, NetConfig { relay: Some(relay.clone()), ..NetConfig::default() }, media_store),
        share: ShareManager::new(share_tx, NetConfig { relay: Some(relay), ..NetConfig::default() }, crate::share::platform_source()),
        share_queue: VecDeque::new(),
        share_members: HashSet::new(),
        share_channel: None,
        share_ticks: 0,
    };
    eng.reopen_audio();

    let mut tick = tokio::time::interval(Duration::from_millis(100));
    loop {
        tokio::select! {
            cmd = rx.recv() => match cmd {
                Some(c) => eng.on_cmd(c).await,
                None => break,
            },
            Some(pkt) = audio_rx.recv() => {
                // Only forward microphone audio while we are actually in a server.
                if eng.joined {
                    if let Some(con) = eng.con.as_mut() {
                        let _ = con.send_audio(pkt);
                    }
                }
            }
            ev = next_event(&mut eng.con), if eng.con.is_some() => eng.on_event(ev),
            Some((id, res)) = icon_rx.recv() => eng.on_icon(id, res),
            Some((uid, hash, res)) = avatar_rx.recv() => eng.on_avatar_fetched(uid, hash, res),
            Some((md5, res)) = upload_rx.recv() => eng.on_upload_done(md5, res),
            Some(out) = share_rx.recv() => eng.on_share_out(out),
            Some(out) = media_rx.recv() => eng.on_media_out(out),
            _ = tick.tick() => {
                // The tick is meant to fire every 100 ms. A long gap means this thread was blocked (or the
                // computer slept), which delays acknowledgements and shows up as retransmits and packet loss.
                let gap = eng.last_tick.elapsed();
                eng.last_tick = Instant::now();
                if gap > Duration::from_millis(350) {
                    tracing::warn!("quorum: engine loop stalled for {} ms (expected 100)", gap.as_millis());
                }
                eng.on_tick();
                if let Some(p) = eng.take_due_retry() {
                    eng.connect(p).await;
                }
            }
        }
    }
}

async fn next_event(
    con: &mut Option<Connection>,
) -> Option<Result<StreamItem, tsclientlib::Error>> {
    match con {
        Some(c) => c.events().next().await,
        None => std::future::pending().await,
    }
}

impl Engine {
    // ------------------------------------------------------------ helpers

    fn emit<S: serde::Serialize + Clone>(&self, name: &str, payload: S) {
        let _ = self.app.emit(name, payload);
    }

    fn status(&self, state: &str, message: Option<String>) {
        self.emit("ts:status", json!({ "state": state, "message": message }));
    }

    fn next_msg_id(&mut self) -> String {
        self.msg_counter += 1;
        // Unique across sessions, so saved history can never collide with new messages.
        format!("{}-{}", self.session, self.msg_counter)
    }

    fn now_ms() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
    }

    fn identity_path(&self, name: &str) -> PathBuf {
        let safe: String = name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
        self.identities_dir.join(format!("{safe}.json"))
    }

    fn load_identity(&self, name: &str) -> Identity {
        if let Ok(text) = std::fs::read_to_string(self.identity_path(name)) {
            if let Ok(id) = serde_json::from_str::<Identity>(&text) {
                return id;
            }
        }
        let id = Identity::create();
        self.write_identity(name, &id);
        id
    }

    fn write_identity(&self, name: &str, id: &Identity) {
        let _ = std::fs::create_dir_all(&self.identities_dir);
        if let Ok(text) = serde_json::to_string(id) {
            let _ = std::fs::write(self.identity_path(name), text);
        }
    }

    /// The identity may have gained security level while connecting; keep that work.
    fn save_identity_from_connection(&self) {
        if let Some(con) = &self.con {
            if let Some(id) = con.get_options().get_identity() {
                self.write_identity(&self.identity_name, id);
            }
        }
    }

    /// Send a command and remember what it was, so a server refusal can be shown with context.
    fn send_admin(
        &mut self, label: &str,
        make: impl FnOnce(&tsclientlib::data::Connection) -> Option<OutCommand>,
    ) {
        let Some(con) = self.con.as_mut() else { return };
        let cmd = match con.get_state() {
            Ok(st) => match make(st) {
                Some(c) => c,
                None => return,
            },
            Err(_) => return,
        };
        match cmd.send_with_result(con) {
            Ok(handle) => {
                self.pending.insert(handle, label.to_string());
            }
            Err(e) => self.emit("ts:error", json!({ "message": format!("{label}: {e}") })),
        }
    }

    /// Servers only deliver server and channel chat to clients that ask for it, and
    /// tsclientlib does not ask on its own. Without this we can send but never receive.
    fn register_text_events(&mut self) {
        for event in ["textserver", "textchannel", "textprivate"] {
            let Some(con) = self.con.as_mut() else { return };
            let cmd = c2s::OutServerNotifyRegisterPart { event_type: Cow::Borrowed(event), id: None }.to_packet();
            match cmd.send_with_result(con) {
                Ok(handle) => {
                    // A leading "~" means "log failures, don't bother the user".
                    self.pending.insert(handle, format!("~register {event}"));
                }
                Err(e) => tracing::warn!("could not register for {event}: {e}"),
            }
        }
    }

    fn emit_local(&self) {
        self.emit(
            "ts:local",
            json!({
                "inputMuted": self.shared.input_muted.load(Ordering::Relaxed),
                "outputMuted": self.shared.output_muted.load(Ordering::Relaxed),
            }),
        );
    }

    /// Open or close the echo reference to match the setting and the current output device.
    /// Tells the UI what is being cancelled: everything the speakers play, only the voices, or nothing.
    fn sync_echo(&mut self) {
        self.echo_stream = None;
        if !self.shared.echo_cancellation.load(Ordering::Relaxed) {
            self.shared.echo.set_source(echo::SRC_NONE, 48_000, 1);
            self.emit("ts:echo", json!({ "state": "off", "message": null }));
            return;
        }
        match audio::open_echo_reference(self.output_device.as_deref(), self.shared.echo.clone()) {
            Ok(stream) => {
                self.echo_stream = Some(stream);
                tracing::info!("echo cancellation: using system audio as the reference");
                self.emit("ts:echo", json!({ "state": "system", "message": null }));
            }
            Err(e) => {
                tracing::warn!("echo cancellation: system audio is not available ({e}); using Quorum's voices only");
                self.shared.echo.set_source(echo::SRC_VOICES, 48_000, 1);
                self.emit("ts:echo", json!({ "state": "voices", "message": e.to_string() }));
            }
        }
    }

    fn reopen_audio(&mut self) {
        self.capture = None;
        self.playback = None;
        self.echo_stream = None;
        match audio::open_capture(self.input_device.as_deref(), self.shared.clone(), self.audio_tx.clone())
        {
            Ok(s) => self.capture = Some(s),
            Err(e) => self.emit("ts:audio-error", json!({ "kind": "input", "message": e.to_string() })),
        }
        match audio::open_playback(self.output_device.as_deref(), self.shared.clone(), self.handler.clone())
        {
            Ok(s) => self.playback = Some(s),
            Err(e) => self.emit("ts:audio-error", json!({ "kind": "output", "message": e.to_string() })),
        }
        self.sync_echo();
    }

    fn reset_session_state(&mut self) {
        self.joined = false;
        self.share.shutdown();
        self.media.shutdown();
        self.shared.stream.clear();
        self.share_queue.clear();
        self.share_members.clear();
        self.share_channel = None;
        self.talking.clear();
        self.last_voice.clear();
        self.own_talking = false;
        self.icons.clear();
        self.icons_requested.clear();
        self.downloads.clear();
        self.avatar_downloads.clear();
        self.avatar_queue.clear();
        self.avatar_pending.clear();
        self.avatar_cache.clear();
        self.avatar_failures = 0;
        self.avatar_disabled = false;
        self.uploads.clear();
        self.avatar_up = None;
        // Dropping the reply channels tells any waiting file-browser call that the connection is gone.
        self.file_lists.clear();
        self.file_list_handles.clear();
        self.file_replies.clear();
        self.file_downloads.clear();
        self.file_download_names.clear();
        self.file_uploads.clear();
        if let Ok(mut h) = self.handler.lock() {
            h.reset();
        }
    }

    // ----------------------------------------------------------- commands

    async fn on_cmd(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Connect(p) => {
                self.last_connect = Some(p.clone());
                self.manual_disconnect = false;
                self.ever_connected = false;
                self.retries = 0;
                self.next_retry = None;
                self.last_channel = None;
                self.rejoin_target = None;
                self.kicked_out = false;
                self.history.clear();
                self.connect(p).await
            }
            Cmd::Disconnect => {
                self.manual_disconnect = true;
                self.retries = 0;
                self.next_retry = None;
                self.rejoin_target = None;
                self.disconnect().await
            }
            Cmd::ListFiles { channel_id, path, reply } => self.list_files(channel_id, path, reply),
            Cmd::DownloadFile { channel_id, path, reply } => self.download_channel_file(channel_id, path, reply),
            Cmd::UploadFile { channel_id, path, filename, data_b64, overwrite, reply } => {
                self.upload_channel_file(channel_id, path, filename, data_b64, overwrite, reply)
            }
            Cmd::DeleteFile { channel_id, path, reply } => self.delete_channel_file(channel_id, path, reply),
            Cmd::SetSubscribeAll(on) => {
                let changed = self.subscribe_all != on;
                self.subscribe_all = on;
                // Already joined: apply it now. (Before joining, the flag is read at join time.)
                if changed && self.joined {
                    if let Some(con) = self.con.as_mut() {
                        if let Ok(state) = con.get_state() {
                            let _ = state.server.set_subscribed(on).send(con);
                        }
                    }
                }
            }
            Cmd::ShareStart { kind, id, preset, audio } => {
                let source = match kind.as_str() {
                    "window" => SourceSpec::Window(id as isize),
                    _ => SourceSpec::Monitor(id.max(1) as usize),
                };
                let req = SourceRequest { source, quality: Quality::preset(&preset), audio };
                if let Err(e) = self.share.start_share(req) {
                    self.emit("ts:error", json!({ "message": e }));
                }
            }
            Cmd::ShareStop => self.share.stop_share(),
            Cmd::ShareStopWatching => {
                self.share.stop_watching();
                self.shared.stream.clear();
            }
            Cmd::ShareDismiss => self.share.dismiss(),
            Cmd::MediaFetch { mid, peer, size, name } => {
                if let Err(e) = self.media.fetch(&mid, peer, size, &name) {
                    self.emit("ts:media", json!({ "mid": mid, "state": "error", "message": e }));
                }
            }
            Cmd::MediaCancel(mid) => self.media.cancel(&mid),
            Cmd::ShareState => self.emit_share(),
            Cmd::ShareWatch { client, video } => {
                let shared = self.shared.clone();
                shared.stream.clear();
                let output = ViewerOutput {
                    video: Arc::new(move |m| {
                        let _ = video.send(tauri::ipc::InvokeResponseBody::Raw(m));
                    }),
                    audio: Arc::new(move |pcm| shared.stream.push(pcm)),
                };
                if let Err(e) = self.share.watch(client, output) {
                    self.emit("ts:error", json!({ "message": e }));
                }
            }
            Cmd::SetAutoReconnect(on) => {
                self.auto_reconnect = on;
                if !on && self.next_retry.is_some() {
                    // A retry was waiting; the user just switched the feature off, so stop here.
                    self.next_retry = None;
                    self.retries = 0;
                    self.rejoin_target = None;
                    self.status("disconnected", None);
                }
            }
            Cmd::SendMessage { target, text } => self.send_message(target, text),
            Cmd::MoveToChannel { id, password, client } => {
                let Some(con) = self.con.as_mut() else { return };
                let Ok(state) = con.get_state() else { return };
                let who = client.map(ClientId).unwrap_or(state.own_client);
                let Some(target) = state.clients.get(&who) else { return };
                let mut part = target.client_move(ChannelId(id));
                if let Some(pw) = password.as_deref().filter(|p| !p.is_empty()) {
                    part = part.set_password(pw);
                }
                if let Err(e) = part.send(con) {
                    self.emit("ts:error", json!({ "message": format!("Could not move: {e}") }));
                }
            }
            Cmd::SetAway(msg) => {
                let Some(con) = self.con.as_mut() else { return };
                let Ok(state) = con.get_state() else { return };
                let part = state.client_update().set_away(msg.as_deref());
                let _ = part.send(con);
            }
            Cmd::SetInputMuted(m) => self.set_input_muted(m),
            Cmd::SetOutputMuted(m) => self.set_output_muted(m),
            Cmd::SetVoice(v) => {
                let mode = match v.mode.as_str() {
                    "vad" => audio::MODE_VAD,
                    "always" => audio::MODE_ALWAYS,
                    _ => audio::MODE_PTT,
                };
                self.shared.mode.store(mode, Ordering::Relaxed);
                Shared::set(&self.shared.vad_threshold, v.vad_threshold.clamp(0.0, 1.0));
                Shared::set(&self.shared.input_gain, v.input_gain.clamp(0.0, 4.0));
                Shared::set(&self.shared.output_gain, v.output_gain.clamp(0.0, 4.0));
            }
            Cmd::SetUserVolume { id, volume } => {
                let cid = ClientId(id);
                let volume = volume.clamp(0.0, 3.0);
                self.user_volumes.insert(cid, volume);
                if let Ok(mut h) = self.handler.lock() {
                    if let Some(q) = h.get_mut_queues().get_mut(&cid) {
                        q.volume = volume;
                    }
                }
            }
            Cmd::Poke { client, message } => {
                self.send_admin("Poke failed", |st| {
                    st.clients.get(&ClientId(client)).map(|c| c.poke(&message))
                });
            }
            Cmd::Kick { client, from_server, reason } => {
                let label = if from_server { "Kick from server failed" } else { "Kick from channel failed" };
                self.send_admin(label, |st| {
                    let c = st.clients.get(&ClientId(client))?;
                    let why = if from_server { Reason::KickServer } else { Reason::KickChannel };
                    let mut part = c.kick(why);
                    if !reason.trim().is_empty() {
                        part = part.set_reason_message(reason.trim());
                    }
                    Some(part.to_packet())
                });
            }
            Cmd::Ban { client, minutes, reason } => {
                self.send_admin("Ban failed", |_| {
                    Some(
                        c2s::OutBanClientPart {
                            client_id: ClientId(client),
                            time: if minutes == 0 { None } else { Some(time::Duration::seconds((minutes * 60) as i64)) },
                            ban_reason: if reason.trim().is_empty() { None } else { Some(Cow::Owned(reason.trim().to_string())) },
                        }
                        .to_packet(),
                    )
                });
            }
            Cmd::CreateChannel(n) => {
                self.send_admin("Could not create channel", |_| {
                    let opt = |s: &Option<String>| s.as_ref().filter(|v| !v.is_empty()).map(|v| Cow::Owned(v.clone()));
                    let password = n.password.as_ref().filter(|p| !p.is_empty());
                    Some(
                        c2s::OutChannelCreatePart {
                            parent_id: if n.parent == 0 { None } else { Some(ChannelId(n.parent)) },
                            name: Cow::Owned(n.name.clone()),
                            topic: opt(&n.topic),
                            description: opt(&n.description),
                            password: password.map(|p| Cow::Owned(tsproto_types::crypto::encode_password(p.as_bytes()))),
                            codec: None,
                            codec_quality: None,
                            max_clients: None,
                            max_family_clients: None,
                            order: None,
                            has_password: password.map(|_| true),
                            is_unencrypted: None,
                            delete_delay: None,
                            is_max_clients_unlimited: None,
                            is_max_family_clients_unlimited: None,
                            inherits_max_family_clients: None,
                            phonetic_name: None,
                            is_permanent: Some(n.permanent),
                            is_semi_permanent: Some(false),
                            is_default: None,
                        }
                        .to_packet(),
                    )
                });
            }
            Cmd::EditChannel(e) => {
                self.send_admin("Could not edit channel", |st| {
                    let ch = st.channels.get(&ChannelId(e.id))?;
                    let mut part = ch.edit();
                    if let Some(v) = e.name.as_deref() { part = part.set_name(v); }
                    if let Some(v) = e.topic.as_deref() { part = part.set_topic(v); }
                    if let Some(v) = e.description.as_deref() { part = part.set_description(v); }
                    if let Some(v) = e.is_default { part = part.set_is_default(v); }
                    if let Some(pw) = e.password.as_deref() {
                        part = part.set_password(if pw.is_empty() { None } else { Some(pw) });
                    }
                    Some(part.to_packet())
                });
            }
            Cmd::DeleteChannel { id, force } => {
                self.send_admin("Could not delete channel", |_| {
                    Some(c2s::OutChannelDeletePart { channel_id: ChannelId(id), force }.to_packet())
                });
            }
            Cmd::GroupAdd { client, group } => {
                self.send_admin("Could not add group", |st| {
                    st.clients.get(&ClientId(client)).map(|c| c.add_server_group(ServerGroupId(group)))
                });
            }
            Cmd::GroupRemove { client, group } => {
                self.send_admin("Could not remove group", |st| {
                    st.clients.get(&ClientId(client)).map(|c| c.remove_server_group(ServerGroupId(group)))
                });
            }
            Cmd::SetWhisper { channels, clients } => {
                if let Ok(mut t) = self.shared.whisper_targets.lock() {
                    *t = (channels, clients);
                }
            }
            Cmd::ToggleInputMute => {
                let now = !self.shared.input_muted.load(Ordering::Relaxed);
                self.set_input_muted(now);
            }
            Cmd::ToggleOutputMute => {
                let now = !self.shared.output_muted.load(Ordering::Relaxed);
                self.set_output_muted(now);
            }
            Cmd::SetProcessing(p) => {
                self.shared.noise_suppression.store(p.noise_suppression, Ordering::Relaxed);
                self.shared.auto_gain.store(p.auto_gain, Ordering::Relaxed);
                let echo_changed = self.shared.echo_cancellation.swap(p.echo_cancellation, Ordering::Relaxed)
                    != p.echo_cancellation;
                if echo_changed {
                    self.sync_echo();
                }
            }
            Cmd::RequestDescription(id) => {
                self.send_admin("Could not load channel description", |st| {
                    st.channels.get(&ChannelId(id)).map(|c| c.description().to_packet())
                });
            }
            Cmd::RequestClientInfo(id) => {
                self.send_admin("~connection info", |st| {
                    st.clients.get(&ClientId(id)).map(|c| c.connection_info().to_packet())
                });
            }
            Cmd::RequestIcons(ids) => self.request_icons(ids),
            Cmd::SetNickname(name) => {
                let name = name.trim().to_string();
                if name.is_empty() {
                    return;
                }
                self.send_admin("Could not change nickname", |st| Some(st.client_update().set_name(&name).to_packet()));
            }
            Cmd::SetAvatar(data) => self.set_avatar(data),
            Cmd::StartRecording => self.start_recording(),
            Cmd::StopRecording => self.stop_recording(),
            Cmd::SetDevices { input, output } => {
                self.input_device = input;
                self.output_device = output;
                self.reopen_audio();
            }
        }
    }

    async fn connect(&mut self, p: ConnectParams) {
        if self.con.is_some() {
            self.disconnect().await;
        }
        self.reset_session_state();
        self.status("connecting", None);

        self.register_events = p.register_events.unwrap_or(true);
        self.identity_name = p.identity.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| "default".into());
        let nickname = if p.nickname.trim().is_empty() { "Quorum user".to_string() } else { p.nickname };
        let mut opts = Connection::build(p.address)
            .name(nickname)
            .identity(self.load_identity(&self.identity_name.clone()))
            .input_muted(self.shared.input_muted.load(Ordering::Relaxed))
            .output_muted(self.shared.output_muted.load(Ordering::Relaxed));
        if let Some(pw) = p.server_password.filter(|s| !s.is_empty()) {
            opts = opts.password(pw);
        }
        if let Some(ch) = p.channel.filter(|s| !s.is_empty()) {
            opts = opts.channel(ch);
            if let Some(cp) = p.channel_password.filter(|s| !s.is_empty()) {
                opts = opts.channel_password(cp);
            }
        }
        match opts.connect() {
            Ok(con) => self.con = Some(con),
            Err(e) => self.connection_lost(Some(e.to_string())),
        }
    }

    async fn disconnect(&mut self) {
        if let Some(mut con) = self.con.take() {
            if con.disconnect(DisconnectOptions::new()).is_ok() {
                // Let the library finish the goodbye handshake, but never hang on it.
                let _ = tokio::time::timeout(
                    Duration::from_secs(2),
                    con.events().for_each(|_| async {}),
                )
                .await;
            }
        }
        self.reset_session_state();
        self.status("disconnected", None);
    }

    fn set_input_muted(&mut self, muted: bool) {
        self.shared.input_muted.store(muted, Ordering::Relaxed);
        // Unmuting the mic while deafened also undeafens, matching Discord.
        if !muted && self.shared.output_muted.load(Ordering::Relaxed) {
            self.shared.output_muted.store(false, Ordering::Relaxed);
            self.muted_before_deafen = false;
        }
        self.push_mute_state();
        self.emit_local();
    }

    fn set_output_muted(&mut self, deaf: bool) {
        let was_deaf = self.shared.output_muted.swap(deaf, Ordering::Relaxed);
        if deaf && !was_deaf {
            self.muted_before_deafen = self.shared.input_muted.load(Ordering::Relaxed);
            self.shared.input_muted.store(true, Ordering::Relaxed);
        } else if !deaf && was_deaf {
            self.shared.input_muted.store(self.muted_before_deafen, Ordering::Relaxed);
            self.muted_before_deafen = false;
        } else if deaf {
            self.shared.input_muted.store(true, Ordering::Relaxed);
        }
        self.push_mute_state();
        self.emit_local();
    }

    fn push_mute_state(&mut self) {
        let input = self.shared.input_muted.load(Ordering::Relaxed);
        let output = self.shared.output_muted.load(Ordering::Relaxed);
        let Some(con) = self.con.as_mut() else { return };
        let Ok(state) = con.get_state() else { return };
        let part = state.client_update().set_input_muted(input).set_output_muted(output);
        let _ = part.send(con);
    }

    fn send_message(&mut self, target: ChatTarget, text: String) {
        let text = text.trim().to_string();
        if text.is_empty() {
            return;
        }
        let id = self.next_msg_id();
        let Some(con) = self.con.as_mut() else { return };
        let Ok(state) = con.get_state() else { return };
        let own_id = state.own_client;
        let own_name = state.clients.get(&own_id).map(|c| c.name.clone()).unwrap_or_default();

        let (ts_target, scope, peer) = match target {
            ChatTarget::Server => (MessageTarget::Server, "server", None),
            ChatTarget::Channel => (MessageTarget::Channel, "channel", None),
            ChatTarget::Client { id } => (MessageTarget::Client(ClientId(id)), "private", Some(id)),
        };
        let cmd = state.send_message(ts_target, &text);
        if let Err(e) = cmd.send(con) {
            self.emit("ts:error", json!({ "message": format!("Message not sent: {e}") }));
            return;
        }
        // The server does not echo our own messages back, so show them locally.
        self.emit(
            "ts:chat",
            ChatMessage {
                id,
                ts: Self::now_ms(),
                scope,
                from_id: own_id.0,
                from_name: own_name,
                peer_id: peer,
                text,
                own: true,
            },
        );
    }

    // ------------------------------------------------ channel file browser

    fn list_files(&mut self, channel_id: u64, path: String, reply: Reply<Vec<FileEntry>>) {
        let Some(con) = self.con.as_mut() else {
            let _ = reply.send(Err("Not connected".into()));
            return;
        };
        let path = norm_path(&path);
        let key = (channel_id, path.clone());
        let cmd = c2s::OutFileListRequestPart {
            channel_id: ChannelId(channel_id),
            channel_password: Cow::Borrowed(""),
            path: Cow::Borrowed(path.as_str()),
        }
        .to_packet();
        match cmd.send_with_result(con) {
            Ok(handle) => {
                self.file_list_handles.insert(handle, key.clone());
                self.file_lists.insert(key, FileListWait { entries: Vec::new(), reply });
            }
            Err(e) => {
                let _ = reply.send(Err(e.to_string()));
            }
        }
    }

    fn delete_channel_file(&mut self, channel_id: u64, path: String, reply: Reply<()>) {
        let Some(con) = self.con.as_mut() else {
            let _ = reply.send(Err("Not connected".into()));
            return;
        };
        let path = norm_path(&path);
        let cmd = c2s::OutDeleteFilePart {
            channel_id: ChannelId(channel_id),
            channel_password: Cow::Borrowed(""),
            name: Cow::Borrowed(path.as_str()),
        }
        .to_packet();
        match cmd.send_with_result(con) {
            Ok(handle) => {
                self.file_replies.insert(handle, reply);
            }
            Err(e) => {
                let _ = reply.send(Err(e.to_string()));
            }
        }
    }

    fn download_channel_file(&mut self, channel_id: u64, path: String, reply: Reply<String>) {
        let Some(con) = self.con.as_mut() else {
            let _ = reply.send(Err("Not connected".into()));
            return;
        };
        let path = norm_path(&path);
        // Same call the avatar and icon downloads use; the 0.0.0.0 address fix lives in vendor/tsclientlib.
        match con.download_file(ChannelId(channel_id), &path, None, None) {
            Ok(handle) => {
                let name = path.rsplit('/').next().unwrap_or("download").to_string();
                self.file_download_names.insert(handle, name);
                self.file_downloads.insert(handle, reply);
            }
            Err(e) => {
                let _ = reply.send(Err(e.to_string()));
            }
        }
    }

    fn upload_channel_file(
        &mut self, channel_id: u64, path: String, filename: String, data_b64: String, overwrite: bool,
        reply: Reply<()>,
    ) {
        use base64::Engine as _;
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data_b64.trim()) else {
            let _ = reply.send(Err("That file could not be read".into()));
            return;
        };
        if bytes.len() as u64 > MAX_FILE_BYTES {
            let _ = reply.send(Err("File is larger than 64 MB".into()));
            return;
        }
        let clean: String = filename.chars().filter(|c| !matches!(c, '/' | '\\')).collect();
        if clean.is_empty() {
            let _ = reply.send(Err("That file has no name".into()));
            return;
        }
        let dir = norm_path(&path);
        let full = if dir == "/" { format!("/{clean}") } else { format!("{dir}/{clean}") };
        let Some(con) = self.con.as_mut() else {
            let _ = reply.send(Err("Not connected".into()));
            return;
        };
        match con.upload_file(ChannelId(channel_id), &full, None, bytes.len() as u64, overwrite, false) {
            Ok(handle) => {
                self.file_uploads.insert(handle, (bytes, reply));
            }
            Err(e) => {
                let _ = reply.send(Err(e.to_string()));
            }
        }
    }

    /// Role icons are small image files stored on the server, in channel 0, as `/icon_<id>`.
    fn request_icons(&mut self, ids: Vec<u32>) {
        for id in ids {
            // Ids up to 1000 are built-in icons that are not files on the server.
            if id <= 1000 {
                continue;
            }
            if let Some(url) = self.icons.get(&id) {
                self.emit("ts:icon", json!({ "id": id, "dataUrl": url }));
                continue;
            }
            if !self.icons_requested.insert(id) {
                continue;
            }
            let Some(con) = self.con.as_mut() else { return };
            match con.download_file(ChannelId(0), &format!("/icon_{id}"), None, None) {
                Ok(handle) => {
                    self.downloads.insert(handle, id);
                }
                Err(e) => {
                    tracing::warn!("quorum: could not request icon {id}: {e}");
                    self.icons_requested.remove(&id);
                }
            }
        }
    }

    fn on_icon(&mut self, id: u32, res: Result<Vec<u8>, String>) {
        use base64::Engine as _;
        match res {
            Ok(bytes) if !bytes.is_empty() => {
                let mime = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
                    "image/png"
                } else if bytes.starts_with(b"GIF8") {
                    "image/gif"
                } else if bytes.starts_with(&[0xFF, 0xD8]) {
                    "image/jpeg"
                } else {
                    "image/png"
                };
                let url = format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes));
                self.icons.insert(id, url.clone());
                self.emit("ts:icon", json!({ "id": id, "dataUrl": url }));
            }
            other => {
                let why = other.err().unwrap_or_else(|| "empty file".into());
                tracing::info!("quorum: icon {id} not available: {why}");
                self.emit("ts:icon", json!({ "id": id, "dataUrl": serde_json::Value::Null }));
            }
        }
    }

    // ------------------------------------------------------------- avatars

    /// Queue a download for each avatar we do not have yet, and forget avatars that were removed.
    fn queue_avatars(&mut self, jobs: Vec<AvatarJob>, gone: Vec<String>) {
        for uid in gone {
            if self.avatar_cache.remove(&uid).is_some() {
                self.emit("ts:avatar", json!({ "uid": uid, "hash": "", "dataUrl": serde_json::Value::Null }));
            }
        }
        for job in jobs {
            let key = (job.uid.clone(), job.hash.clone());
            if self.avatar_pending.contains(&key) {
                continue;
            }
            self.avatar_pending.insert(key);
            self.avatar_queue.push_back(job);
        }
        self.pump_avatars();
    }

    /// At most four avatar downloads at once, so joining a busy server stays smooth.
    fn pump_avatars(&mut self) {
        if self.avatar_disabled {
            self.avatar_queue.clear();
            return;
        }
        // Each request is a command to the server, and servers throttle clients that send too many.
        // So: at most two at a time, and no more than one every 700 ms.
        while self.avatar_downloads.len() < 2 && self.last_avatar_request.elapsed() >= Duration::from_millis(700) {
            let Some(job) = self.avatar_queue.pop_front() else { break };
            self.last_avatar_request = Instant::now();
            let Some(con) = self.con.as_mut() else { return };
            match con.download_file(ChannelId(0), &format!("/avatar_{}", job.file), None, None) {
                Ok(handle) => {
                    self.avatar_downloads.insert(handle, (job.uid, job.hash));
                }
                Err(e) => {
                    tracing::info!("quorum: could not request an avatar: {e}");
                    self.avatar_failed();
                }
            }
        }
    }

    /// After a few failures in a row, stop trying for the rest of this session.
    fn avatar_failed(&mut self) {
        self.avatar_failures += 1;
        if self.avatar_failures >= 4 && !self.avatar_disabled {
            self.avatar_disabled = true;
            self.avatar_queue.clear();
            tracing::warn!("quorum: avatar downloads keep failing, giving up until you reconnect");
        }
    }

    fn on_avatar_fetched(&mut self, uid: String, hash: String, res: Result<Vec<u8>, String>) {
        use base64::Engine as _;
        match res {
            Ok(bytes) if !bytes.is_empty() => {
                let mime = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
                    "image/png"
                } else if bytes.starts_with(b"GIF8") {
                    "image/gif"
                } else if bytes.starts_with(&[0xFF, 0xD8]) {
                    "image/jpeg"
                } else if bytes.starts_with(b"RIFF") {
                    "image/webp"
                } else {
                    "image/png"
                };
                let url = format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes));
                self.avatar_cache.insert(uid.clone(), url.clone());
                self.emit("ts:avatar", json!({ "uid": uid, "hash": hash, "dataUrl": url }));
            }
            other => {
                tracing::info!("quorum: avatar not available: {}", other.err().unwrap_or_else(|| "empty file".into()));
            }
        }
        // The key stays in `pending` so the same avatar is not fetched twice.
        self.avatar_failures = 0;
    }

    /// Register our own picture on the server, the way the official client does: upload the file
    /// as `/avatar_<our id>` and then publish its MD5 as the avatar flag, so everyone can find it.
    fn set_avatar(&mut self, data: Option<String>) {
        use base64::Engine as _;
        let Some(data) = data else {
            self.send_admin("Could not remove your avatar", |st| {
                Some(st.client_update().set_avatar_hash("").to_packet())
            });
            return;
        };
        let Some(b64) = data.split_once(',').map(|(_, b)| b) else { return };
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64.trim()) else {
            self.emit("ts:error", json!({ "message": "That picture could not be read" }));
            return;
        };
        let md5 = format!("{:x}", md5::compute(&bytes));

        let Some(con) = self.con.as_mut() else { return };
        let Ok(state) = con.get_state() else { return };
        let Some(me) = state.clients.get(&state.own_client) else { return };
        if me.avatar_hash == md5 {
            return; // The server already has exactly this picture.
        }
        self.start_avatar_upload(bytes, md5, 0);
    }

    /// Official TeamSpeak clients upload the picture as plain `/avatar` and the server files it under the user's
    /// identity itself; the long `/avatar_<id>` name is only what other clients download it by. Quorum used to send
    /// the long name, which servers do not accept for uploads, so the short name goes first and the long one is
    /// the fallback.
    fn start_avatar_upload(&mut self, bytes: Vec<u8>, md5: String, attempt: u8) {
        let Some(con) = self.con.as_mut() else { return };
        let long_name = {
            let Ok(state) = con.get_state() else { return };
            let Some(me) = state.clients.get(&state.own_client) else { return };
            let Some(uid) = me.uid.as_ref() else { return };
            format!("/avatar_{}", uid.as_avatar())
        };
        let path = if attempt == 0 { "/avatar".to_string() } else { long_name };
        match con.upload_file(ChannelId(0), &path, None, bytes.len() as u64, true, false) {
            Ok(handle) => {
                tracing::info!("quorum: uploading avatar as {path} ({} bytes, attempt {})", bytes.len(), attempt + 1);
                self.uploads.insert(handle, (bytes.clone(), md5.clone()));
                self.avatar_up = Some(AvatarUp { handle, started: Instant::now(), attempt, bytes, md5 });
            }
            Err(e) if attempt == 0 => {
                tracing::warn!("quorum: avatar upload as /avatar failed to start ({e}), trying the long name");
                self.start_avatar_upload(bytes, md5, 1);
            }
            Err(e) => self.emit("ts:error", json!({ "message": format!("Could not upload your avatar: {e}") })),
        }
    }

    /// The server refused the upload, or never answered. Try the other file name once, then say so.
    fn avatar_upload_failed(&mut self, handle: Option<FiletransferHandle>, why: String) {
        if let Some(h) = handle {
            self.uploads.remove(&h);
        }
        match self.avatar_up.take() {
            Some(up) if handle.is_none_or(|h| h == up.handle) => {
                self.uploads.remove(&up.handle);
                if up.attempt == 0 {
                    tracing::warn!("quorum: avatar upload as /avatar failed ({why}), trying the long name");
                    self.start_avatar_upload(up.bytes, up.md5, 1);
                } else {
                    self.emit("ts:error", json!({ "message": format!("Could not upload your avatar: {why}") }));
                }
            }
            other => {
                self.avatar_up = other;
                if handle.is_some() {
                    self.emit("ts:error", json!({ "message": format!("Could not upload your avatar: {why}") }));
                }
            }
        }
    }

    fn on_upload_done(&mut self, md5: String, res: Result<(), String>) {
        match res {
            Ok(()) => {
                tracing::info!("quorum: avatar uploaded, publishing hash {md5}");
                self.send_admin("Could not publish your avatar", |st| {
                    Some(st.client_update().set_avatar_hash(&md5).to_packet())
                });
            }
            Err(e) => self.emit("ts:error", json!({ "message": format!("Could not upload your avatar: {e}") })),
        }
    }

    fn start_recording(&mut self) {
        if self.recording {
            return;
        }
        let _ = std::fs::create_dir_all(&self.recordings_dir);
        let stamp = Self::now_ms() / 1000;
        let heard_path = self.recordings_dir.join(format!("quorum-{stamp}-heard.wav"));
        let mic_path = self.recordings_dir.join(format!("quorum-{stamp}-mic.wav"));
        let heard = audio::start_wav_writer(heard_path, 2);
        let mic = audio::start_wav_writer(mic_path, 1);
        match (heard, mic) {
            (Ok(h), Ok(m)) => {
                if let Ok(mut g) = self.shared.rec_heard.lock() { *g = Some(h); }
                if let Ok(mut g) = self.shared.rec_mic.lock() { *g = Some(m); }
                self.recording = true;
                self.set_recording_flag(true);
                self.emit(
                    "ts:recording",
                    json!({ "active": true, "folder": self.recordings_dir.display().to_string() }),
                );
            }
            (h, m) => {
                let err = h.err().or(m.err()).map(|e| e.to_string()).unwrap_or_default();
                self.emit("ts:error", json!({ "message": format!("Could not start recording: {err}") }));
            }
        }
    }

    fn stop_recording(&mut self) {
        if !self.recording {
            return;
        }
        if let Ok(mut g) = self.shared.rec_heard.lock() { *g = None; }
        if let Ok(mut g) = self.shared.rec_mic.lock() { *g = None; }
        self.recording = false;
        self.set_recording_flag(false);
        self.emit(
            "ts:recording",
            json!({ "active": false, "folder": self.recordings_dir.display().to_string() }),
        );
    }

    /// Other people see the recording icon next to our name, as they should.
    fn set_recording_flag(&mut self, on: bool) {
        let Some(con) = self.con.as_mut() else { return };
        let Ok(state) = con.get_state() else { return };
        let part = state.client_update().set_is_recording(on);
        let _ = part.send(con);
    }

    // ------------------------------------------------------------- events

    fn on_event(&mut self, ev: Option<Result<StreamItem, tsclientlib::Error>>) {
        match ev {
            None => self.connection_lost(None),
            Some(Err(e)) => self.connection_lost(Some(e.to_string())),
            Some(Ok(item)) => match item {
                StreamItem::BookEvents(events) => {
                    let started = Instant::now();
                    self.on_book(events);
                    let took = started.elapsed();
                    if took > Duration::from_millis(40) {
                        tracing::warn!("quorum: handling server update took {} ms", took.as_millis());
                    }
                }
                // Anything else worth knowing about goes to the log (voice packets are far too frequent).
                StreamItem::DisconnectedTemporarily(_) => {
                    tracing::warn!("quorum: connection lost temporarily");
                    self.status("connecting", Some("Connection lost, reconnecting…".into()))
                }
                StreamItem::Audio(pkt) => self.on_audio(pkt),
                StreamItem::IdentityLevelIncreasing(level) => self.status(
                    "connecting",
                    Some(format!("Raising identity security level to {level}…")),
                ),
                StreamItem::IdentityLevelIncreased => self.save_identity_from_connection(),
                StreamItem::FileDownload(handle, FileDownloadResult { size, mut stream })
                    if self.file_downloads.contains_key(&handle) =>
                {
                    let reply = self.file_downloads.remove(&handle).unwrap();
                    let name = self.file_download_names.remove(&handle).unwrap_or_else(|| "download".into());
                    let dir = self.downloads_dir.clone();
                    tokio::spawn(async move {
                        use tokio::io::AsyncReadExt;
                        let res: Result<String, String> = async {
                            if size > MAX_FILE_BYTES {
                                return Err("File is larger than 64 MB".to_string());
                            }
                            let mut buf = vec![0u8; size as usize];
                            stream.read_exact(&mut buf).await.map_err(|e| e.to_string())?;
                            tokio::task::spawn_blocking(move || save_download(&dir, &name, &buf))
                                .await
                                .map_err(|e| e.to_string())?
                        }
                        .await;
                        let _ = reply.send(res);
                    });
                }
                StreamItem::FileDownload(handle, FileDownloadResult { size, mut stream }) => {
                    // The same download path serves role icons and avatars.
                    let icon = self.downloads.remove(&handle);
                    let avatar = self.avatar_downloads.remove(&handle);
                    if icon.is_some() || avatar.is_some() {
                        let icon_tx = self.icon_tx.clone();
                        let avatar_tx = self.avatar_tx.clone();
                        tokio::spawn(async move {
                            use tokio::io::AsyncReadExt;
                            let limit = if avatar.is_some() { 2 * 1024 * 1024 } else { 512 * 1024 };
                            let res = if size > limit {
                                Err("file too large".to_string())
                            } else {
                                let mut buf = vec![0u8; size as usize];
                                stream.read_exact(&mut buf).await.map(|_| buf).map_err(|e| e.to_string())
                            };
                            if let Some(id) = icon {
                                let _ = icon_tx.send((id, res));
                            } else if let Some((uid, hash)) = avatar {
                                let _ = avatar_tx.send((uid, hash, res));
                            }
                        });
                    }
                }
                StreamItem::FileUpload(handle, FileUploadResult { mut stream, .. })
                    if self.file_uploads.contains_key(&handle) =>
                {
                    let (bytes, reply) = self.file_uploads.remove(&handle).unwrap();
                    tokio::spawn(async move {
                        use tokio::io::AsyncWriteExt;
                        let res = async {
                            stream.write_all(&bytes).await?;
                            stream.shutdown().await
                        }
                        .await
                        .map_err(|e| e.to_string());
                        let _ = reply.send(res);
                    });
                }
                StreamItem::FileUpload(handle, FileUploadResult { mut stream, .. }) => {
                    if let Some((bytes, md5)) = self.uploads.remove(&handle) {
                        // The server accepted the request: nothing left to wait for.
                        self.avatar_up = None;
                        let tx = self.upload_tx.clone();
                        tokio::spawn(async move {
                            use tokio::io::AsyncWriteExt;
                            let res = async {
                                stream.write_all(&bytes).await?;
                                stream.shutdown().await
                            }
                            .await
                            .map_err(|e| e.to_string());
                            let _ = tx.send((md5, res));
                        });
                    }
                }
                StreamItem::FiletransferFailed(handle, e) => {
                    if let Some(reply) = self.file_downloads.remove(&handle) {
                        self.file_download_names.remove(&handle);
                        let _ = reply.send(Err(format!("Download failed: {e}")));
                    } else if let Some((_, reply)) = self.file_uploads.remove(&handle) {
                        let _ = reply.send(Err(format!("Upload failed: {e}")));
                    } else if let Some(id) = self.downloads.remove(&handle) {
                        tracing::info!("quorum: icon {id} download failed: {e}");
                        self.emit("ts:icon", json!({ "id": id, "dataUrl": serde_json::Value::Null }));
                    } else if let Some((uid, hash)) = self.avatar_downloads.remove(&handle) {
                        // The key stays in `avatar_pending`: a failed avatar is not asked for again this session.
                        tracing::info!("quorum: avatar download failed: {e}");
                        let _ = (uid, hash);
                        self.avatar_failed();
                    } else if self.uploads.contains_key(&handle) {
                        self.avatar_upload_failed(Some(handle), e.to_string());
                    }
                }
                StreamItem::MessageEvent(msg) => self.on_raw_message(msg),
                StreamItem::MessageResult(handle, result) => {
                    if let Some(key) = self.file_list_handles.remove(&handle) {
                        // Entries arrive as notifications before this result. An empty folder is
                        // reported by the server as an "empty result set" error, which is not a failure.
                        if let Some(w) = self.file_lists.remove(&key) {
                            let _ = match result {
                                Ok(()) => w.reply.send(Ok(w.entries)),
                                Err(e) => {
                                    let text = e.to_string();
                                    if text.to_lowercase().contains("empty result") {
                                        w.reply.send(Ok(Vec::new()))
                                    } else {
                                        w.reply.send(Err(text))
                                    }
                                }
                            };
                        }
                    } else if let Some(reply) = self.file_replies.remove(&handle) {
                        let _ = reply.send(result.map_err(|e| e.to_string()));
                    } else if let Some(label) = self.pending.remove(&handle) {
                        if let Err(e) = result {
                            if label.starts_with('~') {
                                tracing::warn!("{label} failed: {e}");
                            } else {
                                self.emit("ts:error", json!({ "message": format!("{label}: {e}") }));
                            }
                        } else if label.starts_with('~') {
                            tracing::info!("{label}: ok");
                        }
                    }
                }
                _ => {}
            },
        }
    }

    fn connection_lost(&mut self, error: Option<String>) {
        self.con = None;
        self.reset_session_state();
        let retry = !self.manual_disconnect
            && !self.kicked_out
            && self.auto_reconnect
            && self.last_connect.is_some()
            && self.ever_connected
            && self.retries < MAX_RETRIES;
        if retry {
            let delay = backoff(self.retries);
            self.retries += 1;
            self.next_retry = Some(Instant::now() + delay);
            if self.rejoin_target.is_none() {
                self.rejoin_target = self.last_channel;
            }
            tracing::info!("quorum: connection lost ({error:?}); retry {} in {}s", self.retries, delay.as_secs());
            // Stay in "connecting" so the interface keeps the session's state instead of clearing it.
            self.status("connecting", Some(format!("Reconnecting in {}s…", delay.as_secs())));
        } else {
            self.retries = 0;
            self.next_retry = None;
            self.rejoin_target = None;
            self.status("disconnected", error);
        }
    }

    /// Returns the connection to retry once the back-off delay has passed.
    fn take_due_retry(&mut self) -> Option<ConnectParams> {
        let due = self.next_retry?;
        if Instant::now() < due {
            return None;
        }
        self.next_retry = None;
        if self.manual_disconnect || !self.auto_reconnect {
            return None;
        }
        self.last_connect.clone()
    }

    fn on_book(&mut self, events: Vec<Event>) {
        let Some(con) = self.con.as_mut() else { return };

        if !self.joined {
            self.joined = true;
            self.joined_at = Instant::now();
            // Subscribe to every channel so the whole tree shows who is where (setting `subscribeAll`).
            if self.subscribe_all {
                if let Ok(state) = con.get_state() {
                    let _ = state.server.set_subscribed(true).send(con);
                }
            }
            self.save_identity_from_connection();
            if self.register_events {
                self.register_text_events();
            } else {
                tracing::info!("quorum: event registration is switched off");
            }
            self.status("connected", None);
            self.push_mute_state();

            self.ever_connected = true;
            self.retries = 0;
            self.next_retry = None;
            // After a reconnect, go back to the channel we were in (the server may have forgotten it).
            if let Some(target) = self.rejoin_target {
                self.rejoin_deadline = Instant::now() + Duration::from_secs(8);
                if let Some(con) = self.con.as_mut() {
                    if let Ok(state) = con.get_state() {
                        let own = state.own_client;
                        if let Some(me) = state.clients.get(&own) {
                            if me.channel.0 != target {
                                let part = me.client_move(ChannelId(target));
                                let _ = part.send(con);
                            }
                        }
                    }
                }
            }
        }

        let Some(con) = self.con.as_ref() else { return };
        let Ok(state) = con.get_state() else { return };
        let own_id = state.own_client;
        let own_ch = state.clients.get(&own_id).map(|c| c.channel.0);
        if let Some(ch) = own_ch {
            match self.rejoin_target {
                Some(t) if ch == t => {
                    self.rejoin_target = None;
                    self.last_channel = Some(ch);
                }
                // Still waiting for the move back to finish; don't remember the default channel.
                Some(_) if Instant::now() < self.rejoin_deadline => {}
                _ => {
                    self.rejoin_target = None;
                    self.last_channel = Some(ch);
                }
            }
        }

        // One line per batch, so the Diagnostics tab shows what the server is actually sending.
        let mut kinds: Vec<(String, usize)> = Vec::new();
        for ev in &events {
            let dbg = format!("{ev:?}");
            let name: String = dbg.chars().take_while(|c| c.is_alphanumeric()).collect();
            match kinds.iter_mut().find(|(n, _)| *n == name) {
                Some((_, c)) => *c += 1,
                None => kinds.push((name, 1)),
            }
        }
        let summary: Vec<String> = kinds.iter().map(|(n, c)| format!("{n}x{c}")).collect();
        tracing::info!("quorum: server update: {}", summary.join(", "));

        let mut chats = Vec::new();
        for ev in &events {
            if let Event::Message { target, invoker, message } = ev {
                tracing::info!(
                    "quorum: message event: target={target:?} from={} (id {}) own_id={}",
                    invoker.name, invoker.id.0, own_id.0
                );
                // Our own messages are shown when we send them; a message to ourselves is the self-test.
                let to_self = matches!(target, MessageTarget::Client(id) if *id == own_id);
                if invoker.id == own_id && !to_self {
                    continue;
                }
                let (scope, peer) = match target {
                    MessageTarget::Server => ("server", None),
                    MessageTarget::Channel => ("channel", None),
                    MessageTarget::Client(_) => ("private", Some(invoker.id.0)),
                    MessageTarget::Poke(_) => ("poke", None),
                };
                tracing::info!("chat message received: scope={scope} from={}", invoker.name);
                chats.push((scope, invoker.id.0, invoker.name.clone(), peer, message.clone()));
            }
        }
        let early = self.joined_at.elapsed() < Duration::from_millis(2500);
        let hist = history_from_events(&events, state, own_id, early);
        let snap = snapshot(state);
        let mut avatar_jobs = Vec::new();
        let mut avatar_gone = Vec::new();
        for c in state.clients.values() {
            let Some(uid) = c.uid.as_ref() else { continue };
            let key = uid.to_string();
            if c.avatar_hash.is_empty() {
                avatar_gone.push(key);
            } else if !self.avatar_pending.contains(&(key.clone(), c.avatar_hash.clone())) {
                avatar_jobs.push(AvatarJob { uid: key, hash: c.avatar_hash.clone(), file: uid.as_avatar() });
            }
        }

        for (scope, from_id, from_name, peer_id, text) in chats {
            let id = self.next_msg_id();
            self.emit(
                "ts:chat",
                ChatMessage { id, ts: Self::now_ms(), scope, from_id, from_name, peer_id, text, own: false },
            );
        }
        for h in hist {
            if h.own && matches!(h.kind.as_str(), "kick-server" | "ban") {
                // The library does not reconnect after a kick or ban, and neither should we.
                self.kicked_out = true;
            }
            self.push_history(h);
        }
        self.emit("ts:snapshot", snap);
        self.queue_avatars(avatar_jobs, avatar_gone);
    }

    fn push_history(&mut self, mut e: HistoryEntry) {
        e.id = self.history_next;
        self.history_next += 1;
        e.ts = Self::now_ms() as u64;
        if self.history.len() >= 500 {
            self.history.pop_front();
        }
        self.history.push_back(e.clone());
        self.emit("ts:history", e);
    }

    /// Messages the library did not turn into book events. Text messages normally arrive as book
    /// events, but if one ever shows up here we still deliver it, and everything else is logged.
    fn on_raw_message(&mut self, msg: InMessage) {
        if let InMessage::PluginCommand(m) = &msg {
            for part in m.iter() {
                let is_media = part.name == media::PLUGIN_NAME;
                if part.name != PLUGIN_NAME && !is_media {
                    continue;
                }
                let Some(id) = part.invoker_id else { continue };
                if is_media {
                    self.media.handle_signal(id.0, &part.data);
                    continue;
                }
                let (name, in_channel) = match self.con.as_ref().and_then(|c| c.get_state().ok()) {
                    Some(state) => {
                        let own_ch = state.clients.get(&state.own_client).map(|c| c.channel);
                        let who = state.clients.get(&id);
                        (
                            who.map(|c| c.name.clone()).or_else(|| part.invoker_name.clone()).unwrap_or_default(),
                            who.map(|c| Some(c.channel) == own_ch).unwrap_or(false),
                        )
                    }
                    None => continue,
                };
                self.share.handle_signal(id.0, &name, in_channel, &part.data);
            }
            return;
        }
        let own_id = self.con.as_ref().and_then(|c| c.get_state().ok()).map(|s| s.own_client);
        if let InMessage::TextMessage(m) = &msg {
            for t in m.iter() {
                if Some(t.invoker_id) == own_id {
                    continue;
                }
                let (scope, peer) = match t.target {
                    TextMessageTargetMode::Server => ("server", None),
                    TextMessageTargetMode::Channel => ("channel", None),
                    _ => ("private", Some(t.invoker_id.0)),
                };
                tracing::info!("quorum: text message via raw path: scope={scope} from={}", t.invoker_name);
                let id = self.next_msg_id();
                self.emit(
                    "ts:chat",
                    ChatMessage {
                        id,
                        ts: Self::now_ms(),
                        scope,
                        from_id: t.invoker_id.0,
                        from_name: t.invoker_name.to_string(),
                        peer_id: peer,
                        text: t.message.to_string(),
                        own: false,
                    },
                );
            }
            return;
        }
        // The kick/ban message and ban length only exist in the raw "client left" message.
        if let InMessage::ClientLeftView(m) = &msg {
            for p in m.iter() {
                let text = p.reason_message.clone().filter(|s| !s.trim().is_empty());
                let secs = p.ban_time.map(|d| d.whole_seconds().max(0) as u64);
                if text.is_none() && secs.is_none() {
                    continue;
                }
                let cid = p.client_id.0;
                let updated = self
                    .history
                    .iter_mut()
                    .rev()
                    .find(|e| {
                        e.client_id == cid
                            && matches!(
                                e.kind.as_str(),
                                "leave" | "timeout" | "server-stop" | "kick-channel" | "kick-server" | "ban"
                            )
                    })
                    .map(|e| {
                        if text.is_some() {
                            e.reason = text.clone();
                        }
                        if secs.is_some() {
                            e.ban_secs = secs;
                        }
                        e.clone()
                    });
                if let Some(u) = updated {
                    self.emit("ts:history", u);
                }
            }
            return;
        }
        if let InMessage::FileList(m) = &msg {
            for f in m.iter() {
                let key = (f.channel_id.0, norm_path(&f.path));
                if let Some(w) = self.file_lists.get_mut(&key) {
                    let ts = f.date_time.unix_timestamp();
                    w.entries.push(FileEntry {
                        name: f.name.clone(),
                        is_dir: !f.is_file,
                        size: f.size,
                        modified: if ts > 0 { Some(ts) } else { None },
                    });
                }
            }
            return;
        }
        if let InMessage::FileListFinished(m) = &msg {
            for f in m.iter() {
                let key = (f.channel_id.0, norm_path(&f.path));
                if let Some(w) = self.file_lists.remove(&key) {
                    self.file_list_handles.retain(|_, k| *k != key);
                    let _ = w.reply.send(Ok(w.entries));
                }
            }
            return;
        }
        let text = format!("{msg:?}");
        tracing::info!("quorum: unhandled server message: {}", text.chars().take(160).collect::<String>());
    }

    fn on_audio(&mut self, pkt: InAudioBuf) {
        let (from, empty) = match pkt.data().data() {
            AudioData::S2C { from, data, .. } => (ClientId(*from), data.is_empty()),
            AudioData::S2CWhisper { from, data, .. } => (ClientId(*from), data.is_empty()),
            _ => return,
        };

        if empty {
            self.last_voice.remove(&from);
            if self.talking.remove(&from) {
                self.emit("ts:talking", json!({ "clientId": from.0, "talking": false }));
            }
        } else {
            self.last_voice.insert(from, Instant::now());
            if self.talking.insert(from) {
                self.emit("ts:talking", json!({ "clientId": from.0, "talking": true }));
            }
        }

        if self.shared.output_muted.load(Ordering::Relaxed) {
            return;
        }
        let volume = self.user_volumes.get(&from).copied().unwrap_or(1.0);
        if let Ok(mut h) = self.handler.lock() {
            if h.handle_packet(from, pkt).is_ok() {
                if let Some(q) = h.get_mut_queues().get_mut(&from) {
                    q.volume = volume;
                }
            }
        }
    }

    fn emit_share(&self) {
        self.emit("ts:share", self.share.snapshot());
    }

    fn on_share_out(&mut self, out: ShareOut) {
        match out {
            ShareOut::Signal { target, data } => self.share_queue.push_back((PLUGIN_NAME, target, data)),
            ShareOut::Changed => self.emit_share(),
            ShareOut::Run(f) => f(&mut self.share),
        }
    }

    fn on_media_out(&mut self, out: MediaOut) {
        match out {
            MediaOut::Signal { target, data } => self.share_queue.push_back((media::PLUGIN_NAME, target, data)),
            MediaOut::Event(v) => self.emit("ts:media", v),
            MediaOut::Run(f) => f(&mut self.media),
        }
    }

    fn send_plugin_command(&mut self, name: &'static str, target: SignalTarget, data: String) {
        if !self.joined {
            return;
        }
        let Some(con) = self.con.as_mut() else { return };
        let (mode, client) = match target {
            SignalTarget::Channel => (tsclientlib::PluginTargetMode::CurrentChannel, None),
            SignalTarget::Client(id) => (tsclientlib::PluginTargetMode::Client, Some(ClientId(id))),
        };
        let cmd = c2s::OutPluginCommandRequestPart {
            name: Cow::Borrowed(name),
            data: Cow::Owned(data),
            target: mode,
            target_client_id: client,
        }
        .to_packet();
        match cmd.send_with_result(con) {
            Ok(handle) => {
                // Failures are only logged: the sharing state recovers by itself.
                self.pending.insert(handle, "~share signal".to_string());
            }
            Err(e) => tracing::warn!("screenshare: could not send a message: {e}"),
        }
    }

    /// Once a second: who is in our channel, and let the share manager react.
    fn share_tick(&mut self) {
        let Some(con) = self.con.as_ref() else { return };
        let Ok(state) = con.get_state() else { return };
        let own = state.own_client;
        let own_channel = state.clients.get(&own).map(|c| c.channel);
        let mut members: HashSet<u16> = HashSet::new();
        let mut names: HashMap<u16, String> = HashMap::new();
        for (id, c) in state.clients.iter() {
            names.insert(id.0, c.name.clone());
            if Some(c.channel) == own_channel {
                members.insert(id.0);
            }
        }
        self.share.set_own_id(own.0);
        if own_channel != self.share_channel {
            self.share_channel = own_channel;
            self.share_members.clear();
            self.share.own_channel_changed();
        }
        let arrived: Vec<u16> = members.difference(&self.share_members).copied().collect();
        self.share_members = members.clone();
        for id in arrived {
            self.share.client_entered_channel(id);
        }
        self.share.tick(&members, &names);
        self.media.set_own_id(own.0);
        self.media.tick();
    }

    fn on_tick(&mut self) {
        // Screensharing: hand out queued signaling messages a few at a time (the server limits how fast
        // a client may send commands), and look after the share once a second.
        for _ in 0..2 {
            let Some((name, target, data)) = self.share_queue.pop_front() else { break };
            self.send_plugin_command(name, target, data);
        }
        self.share_ticks += 1;
        if self.share_ticks >= 10 {
            self.share_ticks = 0;
            self.share_tick();
        }
        // An avatar upload the server never answers must not fail silently.
        if self.avatar_up.as_ref().is_some_and(|u| u.started.elapsed() > Duration::from_secs(if u.attempt == 0 { 8 } else { 15 })) {
            self.avatar_upload_failed(None, "the server did not answer (is its file transfer port, TCP 30033, open?)".to_string());
        }
        if !self.avatar_queue.is_empty() {
            self.pump_avatars();
        }
        // Speaking indicators fall back to "silent" when packets stop arriving.
        let expired: Vec<ClientId> = self
            .last_voice
            .iter()
            .filter(|(_, t)| t.elapsed() > Duration::from_millis(350))
            .map(|(id, _)| *id)
            .collect();
        for id in expired {
            self.last_voice.remove(&id);
            if self.talking.remove(&id) {
                self.emit("ts:talking", json!({ "clientId": id.0, "talking": false }));
            }
        }

        // Our own indicator follows the capture gate.
        if self.joined {
            if let Some(con) = &self.con {
                if let Ok(state) = con.get_state() {
                    let transmitting = self.shared.transmitting.load(Ordering::Relaxed);
                    if transmitting != self.own_talking {
                        self.own_talking = transmitting;
                        self.emit(
                            "ts:talking",
                            json!({ "clientId": state.own_client.0, "talking": transmitting }),
                        );
                    }
                }
            }
        }
    }
}
