//! Chat attachments and voice messages. A message in the chat carries only a small description (name, size,
//! kind and a random id); the file itself stays on the sender's computer and is fetched directly by whoever
//! wants it, over the same connection and relay as screensharing. The TeamSpeak server therefore never
//! stores or sees the file, and a file can only be fetched while its sender is online in Quorum.
//!
//! * `MediaStore`: the folders and the list of files this session can offer. Shared with the commands that
//!   stage a file chunk by chunk.
//! * `MediaManager`: the signaling (plugin command `quorum.media.v1`) and the transfers. Lives in the engine.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::mpsc::UnboundedSender;

use crate::share::manager::SignalTarget;
use crate::share::net::{NetConfig, PeerMsg, ReceiverHandle, SenderHandle};
use crate::share::signal::{encode_sdp, Assembler};
use crate::share::transfer::{self, TransferSink};

/// Name of the plugin command. Versioned like the screenshare one.
pub const PLUGIN_NAME: &str = "quorum.media.v1";
/// Largest file that can be sent.
pub const MAX_FILE: u64 = 512 * 1024 * 1024;
const MAX_UPLOADS: usize = 6;
const MAX_DOWNLOADS: usize = 6;
/// How long to wait for the sender to answer a request before assuming they are gone.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
/// Files older than this are removed from the cache at start-up.
const KEEP_DAYS: u64 = 30;

// ===================================================================== store

#[derive(Debug, Clone, Serialize)]
pub struct Outgoing {
    #[serde(skip)]
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub kind: String,
}

/// What the interface needs to write the chat message for a file that was just prepared.
#[derive(Debug, Clone, Serialize)]
pub struct Prepared {
    pub mid: String,
    pub name: String,
    pub size: u64,
    pub kind: String,
    #[serde(rename = "durMs")]
    pub dur_ms: u64,
    pub path: String,
}

struct Staging {
    file: std::fs::File,
    path: PathBuf,
    name: String,
    size: u64,
    written: u64,
}

pub struct MediaStore {
    dir: PathBuf,
    outgoing: Mutex<HashMap<String, Outgoing>>,
    staging: Mutex<HashMap<String, Staging>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn random_id() -> String {
    format!("{:016x}{:08x}", fastrand::u64(..), fastrand::u32(..))
}

/// A file name that is safe to show and to use on disk: no folders, no control characters, not too long.
pub fn clean_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let cleaned: String = base.chars().filter(|c| !c.is_control() && !matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*')).collect();
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    let cleaned: String = cleaned.chars().take(80).collect();
    if cleaned.is_empty() { "file".to_string() } else { cleaned }
}

fn extension(name: &str) -> String {
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("");
    let ext: String = ext.chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect::<String>().to_ascii_lowercase();
    if ext.is_empty() { "bin".to_string() } else { ext }
}

/// image, video, audio or file, by the file's extension.
pub fn kind_of(name: &str) -> &'static str {
    match extension(name).as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "avif" | "svg" | "ico" | "apng" => "image",
        "mp4" | "webm" | "mov" | "m4v" | "mkv" | "ogv" | "avi" => "video",
        "mp3" | "wav" | "ogg" | "oga" | "opus" | "m4a" | "flac" | "aac" => "audio",
        _ => "file",
    }
}

impl MediaStore {
    pub fn new(dir: PathBuf) -> Arc<Self> {
        let _ = std::fs::create_dir_all(dir.join("in"));
        let _ = std::fs::create_dir_all(dir.join("out"));
        let me = Arc::new(Self { dir, outgoing: Mutex::new(HashMap::new()), staging: Mutex::new(HashMap::new()) });
        me.prune();
        me
    }

    /// Remove old files, and anything left half-written by an earlier run.
    fn prune(&self) {
        let limit = Duration::from_secs(KEEP_DAYS * 24 * 3600);
        for sub in ["in", "out"] {
            let Ok(rd) = std::fs::read_dir(self.dir.join(sub)) else { continue };
            for e in rd.flatten() {
                let path = e.path();
                let partial = path.extension().map(|x| x == "part").unwrap_or(false);
                let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).map(|age| age > limit).unwrap_or(false);
                if partial || old {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Start receiving a file from the interface, which sends it in pieces.
    pub fn stage_begin(&self, name: &str, size: u64) -> Result<String, String> {
        if size > MAX_FILE {
            return Err(format!("That file is too large to send (the limit is {} MB).", MAX_FILE / 1024 / 1024));
        }
        let id = random_id();
        let path = self.dir.join("out").join(format!("{id}.part"));
        let file = std::fs::File::create(&path).map_err(|e| format!("Could not prepare the file: {e}"))?;
        lock(&self.staging).insert(id.clone(), Staging { file, path, name: clean_name(name), size, written: 0 });
        Ok(id)
    }

    pub fn stage_chunk(&self, id: &str, bytes: &[u8]) -> Result<(), String> {
        let mut g = lock(&self.staging);
        let Some(s) = g.get_mut(id) else { return Err("That upload is not in progress.".into()) };
        if s.written + bytes.len() as u64 > s.size {
            let s = g.remove(id).unwrap();
            let _ = std::fs::remove_file(&s.path);
            return Err("More data arrived than the file's size.".into());
        }
        if let Err(e) = s.file.write_all(bytes) {
            let s = g.remove(id).unwrap();
            let _ = std::fs::remove_file(&s.path);
            return Err(format!("Could not save the file: {e}"));
        }
        s.written += bytes.len() as u64;
        Ok(())
    }

    pub fn stage_abort(&self, id: &str) {
        if let Some(s) = lock(&self.staging).remove(id) {
            drop(s.file);
            let _ = std::fs::remove_file(s.path);
        }
    }

    /// The file is complete: make it available to others and describe it for the chat message.
    pub fn stage_finish(&self, id: &str) -> Result<Prepared, String> {
        let Some(mut s) = lock(&self.staging).remove(id) else { return Err("That upload is not in progress.".into()) };
        let _ = s.file.flush();
        if s.written != s.size {
            drop(s.file);
            let _ = std::fs::remove_file(&s.path);
            return Err("The file was not fully read.".into());
        }
        drop(s.file);
        let kind = kind_of(&s.name);
        let final_path = self.dir.join("out").join(format!("{id}.{}", extension(&s.name)));
        std::fs::rename(&s.path, &final_path).map_err(|e| format!("Could not prepare the file: {e}"))?;
        Ok(self.register(id, final_path, s.name, s.size, kind, 0))
    }

    /// A finished voice message (a file the recorder made in the `out` folder).
    pub fn register_voice(&self, path: PathBuf, size: u64, dur_ms: u64) -> Prepared {
        let mid = random_id();
        // Named by its id like every other file, so it can be found again after a restart.
        let final_path = self.dir.join("out").join(format!("{mid}.ogg"));
        let path = if std::fs::rename(&path, &final_path).is_ok() { final_path } else { path };
        self.register(&mid, path, "Voice message.ogg".to_string(), size, "voice", dur_ms)
    }

    fn register(&self, mid: &str, path: PathBuf, name: String, size: u64, kind: &str, dur_ms: u64) -> Prepared {
        lock(&self.outgoing).insert(mid.to_string(), Outgoing { path: path.clone(), name: name.clone(), size, kind: kind.to_string() });
        Prepared { mid: mid.to_string(), name, size, kind: kind.to_string(), dur_ms, path: path.to_string_lossy().into_owned() }
    }

    pub fn offered(&self, mid: &str) -> Option<Outgoing> {
        lock(&self.outgoing).get(mid).cloned()
    }

    /// Where a file is on this computer, whether we sent it or received it.
    pub fn resolve(&self, mid: &str) -> Option<PathBuf> {
        if mid.is_empty() || !mid.chars().all(|c| c.is_ascii_alphanumeric()) {
            return None;
        }
        if let Some(o) = self.offered(mid) {
            if o.path.exists() {
                return Some(o.path);
            }
        }
        // Received files are in `in`, files we sent (also from earlier sessions) in `out`.
        for sub in ["in", "out"] {
            let Ok(rd) = std::fs::read_dir(self.dir.join(sub)) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                if stem == mid && p.extension().map(|x| x != "part").unwrap_or(false) {
                    return Some(p);
                }
            }
        }
        None
    }

    fn incoming_paths(&self, mid: &str, name: &str) -> (PathBuf, PathBuf) {
        let ext = extension(name);
        (self.dir.join("in").join(format!("{mid}.part")), self.dir.join("in").join(format!("{mid}.{ext}")))
    }

    /// Copy a file to `folder` under its real name, never overwriting something there.
    pub fn save_copy(&self, mid: &str, name: &str, folder: &Path) -> Result<PathBuf, String> {
        let src = self.resolve(mid).ok_or("That file is not on this computer yet.")?;
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        let name = clean_name(name);
        let stem = Path::new(&name).file_stem().and_then(|s| s.to_str()).unwrap_or("file").to_string();
        let ext = Path::new(&name).extension().and_then(|s| s.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
        let mut dest = folder.join(&name);
        let mut n = 1;
        while dest.exists() {
            n += 1;
            dest = folder.join(format!("{stem} ({n}){ext}"));
        }
        std::fs::copy(&src, &dest).map_err(|e| format!("Could not save the file: {e}"))?;
        Ok(dest)
    }
}

// ================================================================== signaling

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "t", rename_all = "lowercase")]
enum Msg {
    /// Receiver to sender: "send me this file."
    Req { rid: String, mid: String },
    /// Sender to receiver: "I cannot" (`gone`, `busy` or `failed`, the last with the reason in `detail`).
    No {
        rid: String,
        why: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        detail: String,
    },
    Offer { rid: String, n: u32, of: u32, d: String },
    Answer { rid: String, n: u32, of: u32, d: String },
    /// Receiver to sender: "never mind."
    Cancel { rid: String },
}

pub enum MediaOut {
    Signal { target: SignalTarget, data: String },
    /// Progress for the interface (`ts:media`).
    Event(serde_json::Value),
    /// Run this on the manager (results of worker threads).
    Run(Box<dyn FnOnce(&mut MediaManager) + Send>),
}

struct Upload {
    handle: Option<SenderHandle>,
    assembler: Assembler,
    peer: u16,
    started: Instant,
}

#[derive(PartialEq)]
enum Phase {
    Waiting,
    Connecting,
}

struct Download {
    rid: String,
    peer: u16,
    name: String,
    total: u64,
    phase: Phase,
    assembler: Assembler,
    handle: Option<ReceiverHandle>,
    started: Instant,
}

pub struct MediaManager {
    out: UnboundedSender<MediaOut>,
    net: Arc<NetConfig>,
    store: Arc<MediaStore>,
    /// Keyed by request id.
    uploads: HashMap<String, Upload>,
    /// Keyed by file id.
    downloads: HashMap<String, Download>,
    own_id: u16,
}

struct DownloadSink {
    out: UnboundedSender<MediaOut>,
    mid: String,
    total: u64,
}

impl TransferSink for DownloadSink {
    fn progress(&mut self, done: u64) {
        let _ = self.out.send(MediaOut::Event(json!({ "mid": self.mid, "state": "progress", "done": done, "total": self.total })));
    }

    fn finished(&mut self, result: Result<(), String>) {
        let mid = self.mid.clone();
        let _ = self.out.send(MediaOut::Run(Box::new(move |m: &mut MediaManager| m.download_finished(&mid, result))));
    }
}

impl MediaManager {
    pub fn new(out: UnboundedSender<MediaOut>, net: NetConfig, store: Arc<MediaStore>) -> Self {
        Self { out, net: Arc::new(net), store, uploads: HashMap::new(), downloads: HashMap::new(), own_id: 0 }
    }

    pub fn set_own_id(&mut self, id: u16) {
        self.own_id = id;
    }

    #[cfg(test)]
    pub fn store(&self) -> &Arc<MediaStore> {
        &self.store
    }

    fn signal(&self, target: SignalTarget, msg: &Msg) {
        let _ = self.out.send(MediaOut::Signal { target, data: serde_json::to_string(msg).unwrap_or_default() });
    }

    fn event(&self, v: serde_json::Value) {
        let _ = self.out.send(MediaOut::Event(v));
    }

    fn send_pieces(&self, peer: u16, rid: &str, sdp: &str, answer: bool) {
        let chunks = encode_sdp(sdp);
        let of = chunks.len() as u32;
        for (i, d) in chunks.into_iter().enumerate() {
            let (rid, n) = (rid.to_string(), i as u32);
            let msg = if answer { Msg::Answer { rid, n, of, d } } else { Msg::Offer { rid, n, of, d } };
            self.signal(SignalTarget::Client(peer), &msg);
        }
    }

    // ------------------------------------------------------------ receiving

    /// Ask `peer` for a file. Progress arrives as `ts:media` events.
    pub fn fetch(&mut self, mid: &str, peer: u16, size: u64, name: &str) -> Result<(), String> {
        if let Some(path) = self.store.resolve(mid) {
            self.event(json!({ "mid": mid, "state": "done", "done": size, "total": size, "path": path.to_string_lossy() }));
            return Ok(());
        }
        if self.downloads.contains_key(mid) {
            return Ok(());
        }
        if size > MAX_FILE {
            return Err("That file is larger than the limit.".into());
        }
        if self.downloads.len() >= MAX_DOWNLOADS {
            return Err("Too many downloads at once. Try again in a moment.".into());
        }
        let rid = random_id();
        self.downloads.insert(
            mid.to_string(),
            Download { rid: rid.clone(), peer, name: clean_name(name), total: size, phase: Phase::Waiting, assembler: Assembler::default(), handle: None, started: Instant::now() },
        );
        self.signal(SignalTarget::Client(peer), &Msg::Req { rid, mid: mid.to_string() });
        self.event(json!({ "mid": mid, "state": "start", "done": 0, "total": size }));
        Ok(())
    }

    pub fn cancel(&mut self, mid: &str) {
        if let Some(mut d) = self.downloads.remove(mid) {
            self.signal(SignalTarget::Client(d.peer), &Msg::Cancel { rid: d.rid.clone() });
            if let Some(h) = d.handle.as_mut() {
                h.close();
            }
            let (part, _) = self.store.incoming_paths(mid, &d.name);
            let _ = std::fs::remove_file(part);
            self.event(json!({ "mid": mid, "state": "error", "message": "Cancelled." }));
        }
    }

    fn fail_download(&mut self, mid: &str, why: &str) {
        if let Some(mut d) = self.downloads.remove(mid) {
            if let Some(h) = d.handle.as_mut() {
                h.close();
            }
            let (part, _) = self.store.incoming_paths(mid, &d.name);
            let _ = std::fs::remove_file(part);
            self.event(json!({ "mid": mid, "state": "error", "message": why }));
        }
    }

    fn download_finished(&mut self, mid: &str, result: Result<(), String>) {
        let Some(mut d) = self.downloads.remove(mid) else { return };
        if let Some(h) = d.handle.as_mut() {
            h.close();
        }
        let (part, dest) = self.store.incoming_paths(mid, &d.name);
        match result {
            Ok(()) => match std::fs::rename(&part, &dest) {
                Ok(()) => self.event(json!({ "mid": mid, "state": "done", "done": d.total, "total": d.total, "path": dest.to_string_lossy() })),
                Err(e) => self.event(json!({ "mid": mid, "state": "error", "message": format!("Could not save the file: {e}") })),
            },
            Err(why) => {
                let _ = std::fs::remove_file(&part);
                self.event(json!({ "mid": mid, "state": "error", "message": sentence(&why) }));
            }
        }
    }

    fn on_offer_piece(&mut self, from: u16, rid: &str, n: u32, of: u32, d: String) {
        let Some((mid, dl)) = self.downloads.iter_mut().find(|(_, dl)| dl.rid == rid && dl.peer == from).map(|(k, v)| (k.clone(), v)) else { return };
        if dl.phase != Phase::Waiting {
            return;
        }
        let Some(done) = dl.assembler.push(n, of, d) else { return };
        let (total, name) = (dl.total, dl.name.clone());
        match done {
            Err(e) => self.fail_download(&mid, &format!("The sender's connection details were not usable ({e}).")),
            Ok(sdp) => {
                dl.phase = Phase::Connecting;
                let (part, _) = self.store.incoming_paths(&mid, &name);
                let net = self.net.clone();
                let out = self.out.clone();
                let rid = rid.to_string();
                let sink = DownloadSink { out: self.out.clone(), mid: mid.clone(), total };
                std::thread::Builder::new()
                    .name("media-answer".into())
                    .spawn(move || {
                        let made = transfer::create_receiver(&net, &sdp, part, total, Box::new(sink));
                        let _ = out.send(MediaOut::Run(Box::new(move |m: &mut MediaManager| match made {
                            Ok((handle, answer)) => {
                                if let Some(d) = m.downloads.get_mut(&mid) {
                                    d.handle = Some(handle);
                                    m.send_pieces(from, &rid, &answer, true);
                                } else {
                                    let mut handle = handle;
                                    handle.close();
                                }
                            }
                            Err(e) => m.fail_download(&mid, &format!("Could not set up the connection: {e}")),
                        })));
                    })
                    .ok();
            }
        }
    }

    // -------------------------------------------------------------- sending

    fn on_request(&mut self, from: u16, rid: String, mid: String) {
        if from == self.own_id || self.uploads.contains_key(&rid) {
            return;
        }
        let Some(o) = self.store.offered(&mid).filter(|o| o.path.exists()) else {
            self.signal(SignalTarget::Client(from), &Msg::No { rid, why: "gone".into(), detail: String::new() });
            return;
        };
        if self.uploads.len() >= MAX_UPLOADS {
            self.signal(SignalTarget::Client(from), &Msg::No { rid, why: "busy".into(), detail: String::new() });
            return;
        }
        self.uploads.insert(rid.clone(), Upload { handle: None, assembler: Assembler::default(), peer: from, started: Instant::now() });
        let net = self.net.clone();
        let out = self.out.clone();
        std::thread::Builder::new()
            .name("media-offer".into())
            .spawn(move || {
                let made = transfer::create_sender(&net, o.path, o.size);
                let _ = out.send(MediaOut::Run(Box::new(move |m: &mut MediaManager| match made {
                    Ok((handle, offer)) => {
                        if let Some(u) = m.uploads.get_mut(&rid) {
                            u.handle = Some(handle);
                            m.send_pieces(from, &rid, &offer, false);
                        } else {
                            let mut handle = handle;
                            handle.close();
                        }
                    }
                    Err(e) => {
                        tracing::warn!("media: could not offer a file: {e}");
                        m.uploads.remove(&rid);
                        let detail: String = e.to_string().chars().take(160).collect();
                        m.signal(SignalTarget::Client(from), &Msg::No { rid, why: "failed".into(), detail });
                    }
                })));
            })
            .ok();
    }

    fn on_answer_piece(&mut self, from: u16, rid: &str, n: u32, of: u32, d: String) {
        let Some(u) = self.uploads.get_mut(rid) else { return };
        if u.peer != from {
            return;
        }
        match u.assembler.push(n, of, d) {
            Some(Ok(sdp)) => {
                if let Some(h) = u.handle.as_ref() {
                    let _ = h.tx.try_send(PeerMsg::Answer(sdp));
                }
            }
            Some(Err(e)) => {
                tracing::warn!("media: unusable answer: {e}");
                if let Some(mut u) = self.uploads.remove(rid) {
                    if let Some(h) = u.handle.as_mut() {
                        h.close();
                    }
                }
            }
            None => {}
        }
    }

    // ------------------------------------------------------------- plumbing

    pub fn handle_signal(&mut self, from: u16, data: &str) {
        if from == self.own_id {
            return;
        }
        let Ok(msg) = serde_json::from_str::<Msg>(data) else { return };
        match msg {
            Msg::Req { rid, mid } => self.on_request(from, rid, mid),
            Msg::Offer { rid, n, of, d } => self.on_offer_piece(from, &rid, n, of, d),
            Msg::Answer { rid, n, of, d } => self.on_answer_piece(from, &rid, n, of, d),
            Msg::No { rid, why, detail } => {
                let found = self.downloads.iter().find(|(_, d)| d.rid == rid && d.peer == from).map(|(k, _)| k.clone());
                if let Some(mid) = found {
                    let text = match why.as_str() {
                        "gone" => "The sender no longer has this file. Ask them to send it again.".to_string(),
                        "busy" => "The sender is busy with other transfers. Try again in a moment.".to_string(),
                        _ if detail.is_empty() => "The sender could not start the transfer.".to_string(),
                        _ => format!("The sender could not start the transfer: {}", sentence(&detail)),
                    };
                    self.fail_download(&mid, &text);
                }
            }
            Msg::Cancel { rid } => {
                if self.uploads.get(&rid).map(|u| u.peer == from).unwrap_or(false) {
                    if let Some(mut u) = self.uploads.remove(&rid) {
                        if let Some(h) = u.handle.as_mut() {
                            h.close();
                        }
                    }
                }
            }
        }
    }

    /// Once a second.
    pub fn tick(&mut self) {
        let timed_out: Vec<String> = self
            .downloads
            .iter()
            .filter(|(_, d)| d.phase == Phase::Waiting && d.started.elapsed() > REQUEST_TIMEOUT)
            .map(|(k, _)| k.clone())
            .collect();
        for mid in timed_out {
            self.fail_download(&mid, "The sender did not answer. They may be offline or have closed Quorum.");
        }
        let finished: Vec<String> = self
            .uploads
            .iter()
            .filter(|(_, u)| u.handle.as_ref().map(|h| h.shared.dead.load(std::sync::atomic::Ordering::Relaxed)).unwrap_or(u.started.elapsed() > Duration::from_secs(60)))
            .map(|(k, _)| k.clone())
            .collect();
        for rid in finished {
            if let Some(mut u) = self.uploads.remove(&rid) {
                if let Some(h) = u.handle.as_mut() {
                    h.close();
                }
            }
        }
    }

    /// The connection to the server ended: nothing can be fetched or served any more.
    pub fn shutdown(&mut self) {
        for (_, mut u) in self.uploads.drain() {
            if let Some(h) = u.handle.as_mut() {
                h.close();
            }
        }
        let mids: Vec<String> = self.downloads.keys().cloned().collect();
        for mid in mids {
            self.fail_download(&mid, "The connection to the server ended.");
        }
    }
}

/// "the connection was lost" -> "The connection was lost."
fn sentence(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => format!("{}{}{}", f.to_uppercase(), c.as_str(), if s.ends_with('.') { "" } else { "." }),
        None => "The transfer failed.".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("quorum-media-test-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    struct Side {
        m: MediaManager,
        rx: UnboundedReceiver<MediaOut>,
        events: Vec<serde_json::Value>,
    }

    fn side(name: &str, id: u16) -> Side {
        let (tx, rx) = unbounded_channel();
        let store = MediaStore::new(temp(name));
        let mut m = MediaManager::new(tx, NetConfig { stun: vec![], include_loopback: true, relay: None }, store);
        m.set_own_id(id);
        Side { m, rx, events: Vec::new() }
    }

    /// Carry messages between the two managers the way the TeamSpeak server and the engine would.
    fn pump(a: &mut Side, b: &mut Side, ida: u16, idb: u16) {
        loop {
            let mut moved = false;
            while let Ok(o) = a.rx.try_recv() {
                moved = true;
                match o {
                    MediaOut::Signal { data, .. } => b.m.handle_signal(ida, &data),
                    MediaOut::Event(v) => a.events.push(v),
                    MediaOut::Run(f) => f(&mut a.m),
                }
            }
            while let Ok(o) = b.rx.try_recv() {
                moved = true;
                match o {
                    MediaOut::Signal { data, .. } => a.m.handle_signal(idb, &data),
                    MediaOut::Event(v) => b.events.push(v),
                    MediaOut::Run(f) => f(&mut b.m),
                }
            }
            if !moved {
                break;
            }
        }
    }

    fn stage(store: &MediaStore, name: &str, data: &[u8]) -> Prepared {
        let id = store.stage_begin(name, data.len() as u64).unwrap();
        for c in data.chunks(100_000) {
            store.stage_chunk(&id, c).unwrap();
        }
        store.stage_finish(&id).unwrap()
    }

    #[test]
    fn names_and_kinds() {
        assert_eq!(clean_name("C:\\Users\\me\\pic.png"), "pic.png");
        assert_eq!(clean_name("../../etc/passwd"), "passwd");
        assert_eq!(clean_name("a<b>:c?.txt"), "abc.txt");
        assert_eq!(clean_name("..."), "file");
        assert_eq!(kind_of("Photo.JPG"), "image");
        assert_eq!(kind_of("clip.mp4"), "video");
        assert_eq!(kind_of("song.flac"), "audio");
        assert_eq!(kind_of("archive.zip"), "file");
        assert_eq!(kind_of("noextension"), "file");
        assert_eq!(extension("weird.ex e!"), "exe");
    }

    #[test]
    fn staging_checks_sizes_and_cleans_up() {
        let s = MediaStore::new(temp("stage"));
        let id = s.stage_begin("a.bin", 10).unwrap();
        s.stage_chunk(&id, &[0; 6]).unwrap();
        assert!(s.stage_chunk(&id, &[0; 6]).is_err(), "more than the announced size");
        assert!(s.stage_finish(&id).is_err(), "the upload was dropped by the error");
        let id = s.stage_begin("a.bin", 10).unwrap();
        s.stage_chunk(&id, &[0; 6]).unwrap();
        assert!(s.stage_finish(&id).is_err(), "incomplete");
        assert!(s.stage_begin("big.bin", MAX_FILE + 1).is_err());
        let leftovers = std::fs::read_dir(s.dir().join("out")).unwrap().count();
        assert_eq!(leftovers, 0, "failed uploads must leave nothing behind");
        let p = stage(&s, "photo.png", b"12345");
        assert_eq!(p.kind, "image");
        assert!(s.resolve(&p.mid).is_some());
        assert!(s.resolve("../x").is_none());
    }

    #[test]
    fn a_file_is_fetched_end_to_end_through_the_signaling() {
        let mut a = side("sender", 1);
        let mut b = side("receiver", 2);
        let data: Vec<u8> = (0..1_500_000u32).map(|i| (i % 251) as u8).collect();
        let p = stage(a.m.store(), "holiday.png", &data);

        b.m.fetch(&p.mid, 1, p.size, &p.name).unwrap();
        let start = Instant::now();
        let done = loop {
            pump(&mut a, &mut b, 1, 2);
            a.m.tick();
            b.m.tick();
            if let Some(e) = b.events.iter().find(|e| e["state"] == "done" || e["state"] == "error") {
                break e.clone();
            }
            assert!(start.elapsed() < Duration::from_secs(30), "no result after 30 s: {:?}", b.events);
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(done["state"], "done", "{done}");
        let path = PathBuf::from(done["path"].as_str().unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), data);
        assert!(path.starts_with(b.m.store().dir().join("in")), "received files go to the cache");
        assert_eq!(b.m.store().resolve(&p.mid).as_deref(), Some(path.as_path()));
        assert!(b.events.iter().any(|e| e["state"] == "start"));

        // Asking again is answered from disk, with no new connection.
        let before = b.events.len();
        b.m.fetch(&p.mid, 1, p.size, &p.name).unwrap();
        pump(&mut a, &mut b, 1, 2);
        assert!(b.events[before..].iter().any(|e| e["state"] == "done"));

        // The sender's side cleans up after the transfer.
        let t = Instant::now();
        while !a.m.uploads.is_empty() && t.elapsed() < Duration::from_secs(10) {
            a.m.tick();
            pump(&mut a, &mut b, 1, 2);
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(a.m.uploads.is_empty(), "the finished upload must be removed");
    }

    #[test]
    fn a_file_the_sender_does_not_have_is_reported() {
        let mut a = side("sender2", 1);
        let mut b = side("receiver2", 2);
        b.m.fetch("0123456789abcdef0123456789abcdef", 1, 10, "x.png").unwrap();
        pump(&mut a, &mut b, 1, 2);
        let e = b.events.iter().find(|e| e["state"] == "error").expect("an error must be reported");
        println!("shown to the user: {}", e["message"]);
        assert!(e["message"].as_str().unwrap().contains("no longer has"));
        assert!(b.m.downloads.is_empty());
    }

    #[test]
    fn the_reason_a_sender_could_not_start_reaches_the_receiver() {
        let mut b = side("receiver4", 2);
        b.m.fetch("0123456789abcdef0123456789abcdef", 1, 10, "x.png").unwrap();
        let rid = b.m.downloads.values().next().unwrap().rid.clone();
        let no = serde_json::to_string(&Msg::No { rid: rid.clone(), why: "failed".into(), detail: "the relay is not available (no credentials)".into() }).unwrap();
        b.m.handle_signal(1, &no);
        while let Ok(o) = b.rx.try_recv() {
            if let MediaOut::Event(v) = o {
                b.events.push(v);
            }
        }
        let e = b.events.iter().find(|e| e["state"] == "error").expect("an error must be reported");
        assert!(e["message"].as_str().unwrap().contains("The relay is not available (no credentials)."), "{e}");
        // An older sender's `No` has no detail and still works.
        let old: Msg = serde_json::from_str(&format!(r#"{{"t":"no","rid":"{rid}","why":"failed"}}"#)).unwrap();
        assert!(matches!(old, Msg::No { ref detail, .. } if detail.is_empty()));
    }

    #[test]
    fn a_silent_sender_times_out() {
        let mut b = side("receiver3", 2);
        b.m.fetch("0123456789abcdef0123456789abcdef", 1, 10, "x.png").unwrap();
        b.m.downloads.values_mut().for_each(|d| d.started = Instant::now() - Duration::from_secs(60));
        b.m.tick();
        while let Ok(o) = b.rx.try_recv() {
            if let MediaOut::Event(v) = o {
                b.events.push(v);
            }
        }
        assert!(b.events.iter().any(|e| e["state"] == "error" && e["message"].as_str().unwrap().contains("did not answer")));
    }
}
