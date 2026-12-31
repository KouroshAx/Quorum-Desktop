mod audio;
mod echo;
mod engine;
mod logs;
mod media;
mod model;
mod share;
mod voice;

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::oneshot;

use audio::Shared;
use engine::Cmd;
use model::{FileEntry, ChatTarget, ConnectParams, EditChannel, NewChannel, Processing, VoiceSettings};

struct AppState {
    tx: UnboundedSender<Cmd>,
    shared: Arc<Shared>,
    identities_dir: PathBuf,
    /// The relay used when screensharing connections cannot go direct (Cloudflare TURN).
    relay: Arc<share::relay::Relay>,
    /// Chat attachments and voice messages (see `media.rs`).
    media: Arc<media::MediaStore>,
    /// The voice message being recorded, if any.
    voice: std::sync::Mutex<Option<voice::Recorder>>,
}

fn send(state: &State<AppState>, cmd: Cmd) -> Result<(), String> {
    state.tx.send(cmd).map_err(|_| "The audio/connection engine stopped".to_string())
}

#[tauri::command]
fn connect(state: State<AppState>, params: ConnectParams) -> Result<(), String> {
    send(&state, Cmd::Connect(params))
}

#[tauri::command]
fn disconnect(state: State<AppState>) -> Result<(), String> {
    send(&state, Cmd::Disconnect)
}

#[tauri::command]
fn send_message(state: State<AppState>, target: ChatTarget, text: String) -> Result<(), String> {
    send(&state, Cmd::SendMessage { target, text })
}

#[tauri::command]
fn move_to_channel(
    state: State<AppState>, id: u64, password: Option<String>, client: Option<u16>,
) -> Result<(), String> {
    send(&state, Cmd::MoveToChannel { id, password, client })
}

#[tauri::command]
fn set_away(state: State<AppState>, message: Option<String>) -> Result<(), String> {
    send(&state, Cmd::SetAway(message))
}

#[tauri::command]
fn set_input_muted(state: State<AppState>, muted: bool) -> Result<(), String> {
    send(&state, Cmd::SetInputMuted(muted))
}

#[tauri::command]
fn set_output_muted(state: State<AppState>, muted: bool) -> Result<(), String> {
    send(&state, Cmd::SetOutputMuted(muted))
}

#[tauri::command]
fn set_voice_settings(state: State<AppState>, settings: VoiceSettings) -> Result<(), String> {
    send(&state, Cmd::SetVoice(settings))
}

#[tauri::command]
fn set_user_volume(state: State<AppState>, id: u16, volume: f32) -> Result<(), String> {
    send(&state, Cmd::SetUserVolume { id, volume })
}

// ---------------------------------------------------------- screensharing

/// Displays and windows that can be shared right now.
#[tauri::command]
async fn share_sources() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(share::list_sources).await.map_err(|e| e.to_string())
}

#[tauri::command]
fn share_start(state: State<AppState>, kind: String, id: i64, preset: String, audio: bool) -> Result<(), String> {
    send(&state, Cmd::ShareStart { kind, id, preset, audio })
}

#[tauri::command]
fn share_stop(state: State<AppState>) -> Result<(), String> {
    send(&state, Cmd::ShareStop)
}

/// Watch someone's share. The video arrives on `video` as binary messages (see `share::manager::msg_*`).
#[tauri::command]
fn share_watch(
    state: State<AppState>, client: u16, video: tauri::ipc::Channel<tauri::ipc::InvokeResponseBody>,
) -> Result<(), String> {
    send(&state, Cmd::ShareWatch { client, video })
}

#[tauri::command]
fn share_stop_watching(state: State<AppState>) -> Result<(), String> {
    send(&state, Cmd::ShareStopWatching)
}

#[tauri::command]
fn share_dismiss(state: State<AppState>) -> Result<(), String> {
    send(&state, Cmd::ShareDismiss)
}

// ---- chat attachments and voice messages

/// Start preparing a file the user picked, dropped or pasted. It is then sent in pieces.
#[tauri::command]
fn media_stage_begin(state: State<AppState>, name: String, size: u64) -> Result<String, String> {
    state.media.stage_begin(&name, size)
}

/// One piece of the file as the raw request body; the file's id is in the `x-media-id` header.
#[tauri::command]
fn media_stage_chunk(state: State<AppState>, request: tauri::ipc::Request<'_>) -> Result<(), String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else { return Err("Expected raw bytes.".into()) };
    let id = request.headers().get("x-media-id").and_then(|v| v.to_str().ok()).ok_or("Missing file id.")?;
    state.media.stage_chunk(id, bytes)
}

#[tauri::command]
fn media_stage_finish(state: State<AppState>, id: String) -> Result<media::Prepared, String> {
    state.media.stage_finish(&id)
}

#[tauri::command]
fn media_stage_abort(state: State<AppState>, id: String) {
    state.media.stage_abort(&id);
}

/// Where a file is on this computer, if it is.
#[tauri::command]
fn media_resolve(state: State<AppState>, mid: String) -> Option<String> {
    state.media.resolve(&mid).map(|p| p.to_string_lossy().into_owned())
}

#[tauri::command]
fn media_fetch(state: State<AppState>, mid: String, peer: u16, size: u64, name: String) -> Result<(), String> {
    send(&state, Cmd::MediaFetch { mid, peer, size, name })
}

#[tauri::command]
fn media_cancel(state: State<AppState>, mid: String) -> Result<(), String> {
    send(&state, Cmd::MediaCancel(mid))
}

/// Copy a received (or sent) file to the Downloads folder. Returns where it went.
#[tauri::command]
fn media_save(app: AppHandle, state: State<AppState>, mid: String, name: String) -> Result<String, String> {
    let folder = app.path().download_dir().map_err(|e| e.to_string())?;
    state.media.save_copy(&mid, &name, &folder).map(|p| p.to_string_lossy().into_owned())
}

/// Start recording a voice message. Level and length arrive as `ts:voice` events.
#[tauri::command]
fn voice_start(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let mut g = state.voice.lock().map_err(|_| "Voice recording is unavailable.".to_string())?;
    if g.is_some() {
        return Ok(());
    }
    let path = state.media.dir().join("out").join(format!("rec-{}.ogg", fastrand::u64(..)));
    let (a, b) = (app.clone(), app.clone());
    let rec = voice::start(
        state.shared.clone(),
        path,
        move |level, ms| {
            let _ = a.emit("ts:voice", serde_json::json!({ "state": "level", "level": level, "ms": ms }));
        },
        move || {
            let _ = b.emit("ts:voice", serde_json::json!({ "state": "limit" }));
        },
    )
    .map_err(|e| e.to_string())?;
    *g = Some(rec);
    Ok(())
}

/// Stop the voice message. With `keep` the finished message is returned, ready to be sent; otherwise it is thrown away.
#[tauri::command]
fn voice_stop(state: State<AppState>, keep: bool) -> Result<Option<media::Prepared>, String> {
    let rec = state.voice.lock().map_err(|_| "Voice recording is unavailable.".to_string())?.take();
    let Some(rec) = rec else { return Ok(None) };
    if !keep {
        rec.cancel();
        return Ok(None);
    }
    let done = rec.finish().map_err(|e| e.to_string())?;
    if done.duration_ms < 600 {
        let _ = std::fs::remove_file(&done.path);
        return Err("That was too short to send.".into());
    }
    Ok(Some(state.media.register_voice(done.path, done.size, done.duration_ms)))
}

#[tauri::command]
fn share_state(state: State<AppState>) -> Result<(), String> {
    send(&state, Cmd::ShareState)
}

/// The relay settings from the interface (mode, provider and the provider's fields).
#[tauri::command]
fn relay_set(state: State<AppState>, settings: share::relay::RelaySettings) {
    state.relay.set_settings(settings);
}

/// "Test relay": fetch a login from Cloudflare and get an address on the relay.
#[tauri::command]
async fn relay_test(state: State<'_, AppState>) -> Result<share::relay::TestReport, String> {
    let relay = state.relay.clone();
    tauri::async_runtime::spawn_blocking(move || share::relay::test(&relay)).await.map_err(|e| e.to_string())
}

/// Volume and mute of the sound of a watched share.
#[tauri::command]
fn share_set_audio(state: State<AppState>, volume: f32, muted: bool) {
    Shared::set(&state.shared.stream.volume, volume.clamp(0.0, 2.0));
    state.shared.stream.muted.store(muted, Ordering::Relaxed);
}

#[derive(Serialize)]
struct Devices {
    inputs: Vec<String>,
    outputs: Vec<String>,
}

#[tauri::command]
fn list_audio_devices() -> Devices {
    let (inputs, outputs) = audio::list_devices();
    Devices { inputs, outputs }
}

#[tauri::command]
fn set_audio_devices(
    state: State<AppState>, input: Option<String>, output: Option<String>,
) -> Result<(), String> {
    send(&state, Cmd::SetDevices { input, output })
}

/// Current microphone level (0..1) and whether the gate is open. Polled by the settings screen.
#[tauri::command]
fn get_input_level(state: State<AppState>) -> (f32, bool) {
    (
        Shared::get(&state.shared.level),
        state.shared.transmitting.load(Ordering::Relaxed),
    )
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hotkeys {
    ptt: String,
    whisper: String,
    toggle_mic: String,
    toggle_speakers: String,
}

/// Register all global hotkeys. Empty strings are skipped.
#[tauri::command]
fn set_hotkeys(app: AppHandle, state: State<AppState>, keys: Hotkeys) -> Result<(), String> {
    let gs = app.global_shortcut();
    gs.unregister_all().map_err(|e| e.to_string())?;
    state.shared.ptt_active.store(false, Ordering::Relaxed);
    state.shared.whisper_active.store(false, Ordering::Relaxed);

    let mut errors = Vec::new();
    let mut register = |accel: &str, name: &str, handler: Box<dyn Fn(bool) + Send + Sync>| {
        if accel.trim().is_empty() {
            return;
        }
        let result = gs.on_shortcut(accel, move |_app, _sc, event| {
            handler(event.state == ShortcutState::Pressed)
        });
        if let Err(e) = result {
            errors.push(format!("{name} key \"{accel}\": {e}"));
        }
    };

    let shared = state.shared.clone();
    register(&keys.ptt, "Push-to-talk", Box::new(move |down| shared.ptt_active.store(down, Ordering::Relaxed)));
    let shared = state.shared.clone();
    register(&keys.whisper, "Whisper", Box::new(move |down| shared.whisper_active.store(down, Ordering::Relaxed)));
    let tx = state.tx.clone();
    register(&keys.toggle_mic, "Toggle microphone", Box::new(move |down| { if down { let _ = tx.send(Cmd::ToggleInputMute); } }));
    let tx = state.tx.clone();
    register(&keys.toggle_speakers, "Toggle speakers", Box::new(move |down| { if down { let _ = tx.send(Cmd::ToggleOutputMute); } }));

    if errors.is_empty() { Ok(()) } else { Err(format!("Could not register: {}", errors.join("; "))) }
}

// ------------------------------------------------------- admin & actions

#[tauri::command]
fn poke(state: State<AppState>, client: u16, message: String) -> Result<(), String> {
    send(&state, Cmd::Poke { client, message })
}

#[tauri::command]
fn kick(state: State<AppState>, client: u16, from_server: bool, reason: String) -> Result<(), String> {
    send(&state, Cmd::Kick { client, from_server, reason })
}

#[tauri::command]
fn ban(state: State<AppState>, client: u16, minutes: u64, reason: String) -> Result<(), String> {
    send(&state, Cmd::Ban { client, minutes, reason })
}

#[tauri::command]
fn create_channel(state: State<AppState>, channel: NewChannel) -> Result<(), String> {
    send(&state, Cmd::CreateChannel(channel))
}

#[tauri::command]
fn edit_channel(state: State<AppState>, channel: EditChannel) -> Result<(), String> {
    send(&state, Cmd::EditChannel(channel))
}

#[tauri::command]
fn delete_channel(state: State<AppState>, id: u64, force: bool) -> Result<(), String> {
    send(&state, Cmd::DeleteChannel { id, force })
}

#[tauri::command]
fn group_add(state: State<AppState>, client: u16, group: u64) -> Result<(), String> {
    send(&state, Cmd::GroupAdd { client, group })
}

#[tauri::command]
fn group_remove(state: State<AppState>, client: u16, group: u64) -> Result<(), String> {
    send(&state, Cmd::GroupRemove { client, group })
}

/// Wait for the engine's answer, but not forever: a server that never replies must not hang the UI.
async fn wait_reply<T>(rx: oneshot::Receiver<Result<T, String>>, secs: u64) -> Result<T, String> {
    match tokio::time::timeout(std::time::Duration::from_secs(secs), rx).await {
        Ok(Ok(res)) => res,
        Ok(Err(_)) => Err("The connection was lost".to_string()),
        Err(_) => Err("The server did not answer in time".to_string()),
    }
}

#[tauri::command]
async fn list_files(state: State<'_, AppState>, channel_id: u64, path: String) -> Result<Vec<FileEntry>, String> {
    let (reply, rx) = oneshot::channel();
    send(&state, Cmd::ListFiles { channel_id, path, reply })?;
    wait_reply(rx, 30).await
}

#[tauri::command]
async fn download_file(state: State<'_, AppState>, channel_id: u64, path: String) -> Result<String, String> {
    let (reply, rx) = oneshot::channel();
    send(&state, Cmd::DownloadFile { channel_id, path, reply })?;
    wait_reply(rx, 600).await
}

#[tauri::command]
async fn upload_file(
    state: State<'_, AppState>, channel_id: u64, path: String, filename: String, data_b64: String, overwrite: bool,
) -> Result<(), String> {
    let (reply, rx) = oneshot::channel();
    send(&state, Cmd::UploadFile { channel_id, path, filename, data_b64, overwrite, reply })?;
    wait_reply(rx, 600).await
}

#[tauri::command]
async fn delete_file(state: State<'_, AppState>, channel_id: u64, path: String) -> Result<(), String> {
    let (reply, rx) = oneshot::channel();
    send(&state, Cmd::DeleteFile { channel_id, path, reply })?;
    wait_reply(rx, 30).await
}

#[tauri::command]
fn set_subscribeall(state: State<AppState>, enabled: bool) -> Result<(), String> {
    send(&state, Cmd::SetSubscribeAll(enabled))
}

#[tauri::command]
fn set_autoreconnect(state: State<AppState>, enabled: bool) -> Result<(), String> {
    send(&state, Cmd::SetAutoReconnect(enabled))
}

#[tauri::command]
fn set_whisper(state: State<AppState>, channels: Vec<u64>, clients: Vec<u16>) -> Result<(), String> {
    send(&state, Cmd::SetWhisper { channels, clients })
}

#[tauri::command]
fn set_processing(state: State<AppState>, settings: Processing) -> Result<(), String> {
    send(&state, Cmd::SetProcessing(settings))
}

#[tauri::command]
fn request_channel_description(state: State<AppState>, id: u64) -> Result<(), String> {
    send(&state, Cmd::RequestDescription(id))
}

#[tauri::command]
fn request_client_info(state: State<AppState>, client: u16) -> Result<(), String> {
    send(&state, Cmd::RequestClientInfo(client))
}

#[tauri::command]
fn request_icons(state: State<AppState>, ids: Vec<u32>) -> Result<(), String> {
    send(&state, Cmd::RequestIcons(ids))
}

#[tauri::command]
fn set_nickname(state: State<AppState>, name: String) -> Result<(), String> {
    send(&state, Cmd::SetNickname(name))
}

#[tauri::command]
fn set_avatar(state: State<AppState>, data: Option<String>) -> Result<(), String> {
    send(&state, Cmd::SetAvatar(data))
}

#[tauri::command]
fn get_logs() -> Vec<String> {
    logs::lines()
}

#[tauri::command]
fn clear_logs() {
    logs::clear()
}

#[tauri::command]
fn set_recording(state: State<AppState>, active: bool) -> Result<(), String> {
    send(&state, if active { Cmd::StartRecording } else { Cmd::StopRecording })
}

// ------------------------------------------------------------ identities

fn identity_file(dir: &std::path::Path, name: &str) -> PathBuf {
    let safe: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    dir.join(format!("{safe}.json"))
}

#[derive(Serialize)]
struct IdentityEntry {
    name: String,
    level: u8,
}

#[tauri::command]
fn list_identities(state: State<AppState>) -> Vec<IdentityEntry> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&state.identities_dir) {
        for entry in rd.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Some(name) = path.file_stem().and_then(|n| n.to_str()).map(String::from) else { continue };
            let level = std::fs::read_to_string(&path)
                .ok()
                .and_then(|t| serde_json::from_str::<tsclientlib::Identity>(&t).ok())
                .map(|i| i.level())
                .unwrap_or(0);
            out.push(IdentityEntry { name, level });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

#[tauri::command]
fn create_identity(state: State<AppState>, name: String) -> Result<(), String> {
    let path = identity_file(&state.identities_dir, &name);
    if path.exists() {
        return Err("An identity with that name already exists".into());
    }
    std::fs::create_dir_all(&state.identities_dir).map_err(|e| e.to_string())?;
    let text = serde_json::to_string(&tsclientlib::Identity::create()).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_identity(state: State<AppState>, name: String) -> Result<(), String> {
    std::fs::remove_file(identity_file(&state.identities_dir, &name)).map_err(|e| e.to_string())
}

#[tauri::command]
fn export_identity(state: State<AppState>, name: String) -> Result<String, String> {
    std::fs::read_to_string(identity_file(&state.identities_dir, &name)).map_err(|e| e.to_string())
}

/// Accepts this app's export format and the base64 key string used by the official client.
#[tauri::command]
fn import_identity(state: State<AppState>, name: String, data: String) -> Result<(), String> {
    let data = data.trim();
    let identity = serde_json::from_str::<tsclientlib::Identity>(data)
        .or_else(|_| tsclientlib::Identity::new_from_str(data))
        .map_err(|_| "That is not a valid identity".to_string())?;
    let path = identity_file(&state.identities_dir, &name);
    if path.exists() {
        return Err("An identity with that name already exists".into());
    }
    std::fs::create_dir_all(&state.identities_dir).map_err(|e| e.to_string())?;
    std::fs::write(path, serde_json::to_string(&identity).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// Raising the security level is brute-force work and can take a while.
#[tauri::command]
async fn upgrade_identity(state: State<'_, AppState>, name: String, level: u8) -> Result<u8, String> {
    let path = identity_file(&state.identities_dir, &name);
    tauri::async_runtime::spawn_blocking(move || {
        let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let mut identity: tsclientlib::Identity = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        identity.upgrade_level(level);
        std::fs::write(&path, serde_json::to_string(&identity).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        Ok(identity.level())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(windows)]
fn mark_overlay_tool_window(hwnd: *mut std::ffi::c_void) {
    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
    const WS_EX_APPWINDOW: isize = 0x0004_0000;
    const WS_EX_NOACTIVATE: isize = 0x0800_0000;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_FRAMECHANGED: u32 = 0x0020;

    #[link(name = "user32")]
    extern "system" {
        #[cfg(target_pointer_width = "64")]
        fn GetWindowLongPtrW(hwnd: *mut std::ffi::c_void, index: i32) -> isize;
        #[cfg(target_pointer_width = "64")]
        fn SetWindowLongPtrW(hwnd: *mut std::ffi::c_void, index: i32, new_long: isize) -> isize;
        #[cfg(target_pointer_width = "32")]
        fn GetWindowLongW(hwnd: *mut std::ffi::c_void, index: i32) -> i32;
        #[cfg(target_pointer_width = "32")]
        fn SetWindowLongW(hwnd: *mut std::ffi::c_void, index: i32, new_long: i32) -> i32;
        fn SetWindowPos(
            hwnd: *mut std::ffi::c_void,
            insert_after: *mut std::ffi::c_void,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
    }

    if hwnd.is_null() {
        return;
    }
    unsafe {
        #[cfg(target_pointer_width = "64")]
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        #[cfg(target_pointer_width = "32")]
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as isize;

        let next = (ex | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) & !WS_EX_APPWINDOW;
        if next != ex {
            #[cfg(target_pointer_width = "64")]
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
            #[cfg(target_pointer_width = "32")]
            SetWindowLongW(hwnd, GWL_EXSTYLE, next as i32);
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

/// Hide the voice overlay window from third-party Windows docks and Alt+Tab (not only Explorer's taskbar).
#[tauri::command]
fn prepare_overlay(window: tauri::WebviewWindow) {
    if window.label() != "talkers" {
        return;
    }
    let _ = window.set_skip_taskbar(true);
    #[cfg(windows)]
    if let Ok(hwnd) = window.hwnd() {
        mark_overlay_tool_window(hwnd.0 as *mut std::ffi::c_void);
    }
}

#[derive(Serialize)]
struct Ts3SoundProbe {
    path: String,
    female: bool,
    male: bool,
}

fn is_valid_wav_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 80
        && name.ends_with(".wav")
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.')
        && !name.contains("..")
}

fn ts3_pack_candidates(root: &std::path::Path, pack: &str) -> Vec<PathBuf> {
    match pack {
        "ts3-female" => vec![
            root.join("sound").join("default"),
            root.join("sound").join("default_female"),
            root.join("default"),
            root.join("default_female"),
            root.join("ts3-female"),
            root.to_path_buf(),
        ],
        "ts3-male" => vec![
            root.join("sound").join("default_male"),
            root.join("default_male"),
            root.join("ts3-male"),
        ],
        _ => Vec::new(),
    }
}

fn resolve_ts3_pack_dir(root: &std::path::Path, pack: &str) -> Option<PathBuf> {
    for dir in ts3_pack_candidates(root, pack) {
        if dir.join("connected.wav").is_file() {
            return Some(dir);
        }
    }
    None
}

fn default_ts3_roots() -> Vec<PathBuf> {
    let mut out = Vec::new();
    #[cfg(windows)]
    {
        for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Ok(base) = std::env::var(var) {
                let p = PathBuf::from(base);
                out.push(p.join("TeamSpeak 3 Client"));
                out.push(p.join("TeamSpeak"));
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        out.push(PathBuf::from("/Applications/TeamSpeak 3 Client.app/Contents/SharedSupport"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        out.push(PathBuf::from("/opt/teamspeak3-client"));
        out.push(PathBuf::from("/usr/share/teamspeak3-client"));
    }
    out
}

/// Check whether a user-supplied (or auto-detected) TeamSpeak 3 install folder contains the Female/Male voice packs.
#[tauri::command]
fn ts3_sound_probe(folder: String) -> Ts3SoundProbe {
    let trimmed = folder.trim().trim_matches('"');
    let candidates = if trimmed.is_empty() {
        default_ts3_roots()
    } else {
        vec![PathBuf::from(trimmed)]
    };

    for root in candidates {
        let female = resolve_ts3_pack_dir(&root, "ts3-female").is_some();
        let male = resolve_ts3_pack_dir(&root, "ts3-male").is_some();
        if female || male {
            return Ts3SoundProbe {
                path: root.to_string_lossy().into_owned(),
                female,
                male,
            };
        }
    }

    Ts3SoundProbe {
        path: trimmed.to_string(),
        female: false,
        male: false,
    }
}

/// Read one WAV file from the user's own TeamSpeak 3 installation folder (no copyrighted assets are bundled in Quorum).
#[tauri::command]
fn ts3_sound_read(folder: String, pack: String, filename: String) -> Result<tauri::ipc::Response, String> {
    if !is_valid_wav_name(&filename) {
        return Err("Invalid sound filename".into());
    }
    let trimmed = folder.trim().trim_matches('"');
    if trimmed.is_empty() {
        return Err("No TeamSpeak 3 folder configured".into());
    }
    let dir = resolve_ts3_pack_dir(std::path::Path::new(trimmed), &pack)
        .ok_or_else(|| "TeamSpeak 3 sound pack not found in that folder".to_string())?;
    let file_path = dir.join(&filename);
    let bytes = std::fs::read(&file_path).map_err(|e| format!("Could not read sound file: {e}"))?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    logs::init();

    tauri::Builder::default()
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        // The voice overlay is a second window; closing the main window must end the app, not leave it behind.
        // Also keep the overlay marked WS_EX_TOOLWINDOW on Windows so third-party docks and Alt+Tab ignore it.
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let tauri::WindowEvent::Destroyed = event {
                    window.app_handle().exit(0);
                }
            } else if window.label() == "talkers" && !matches!(event, tauri::WindowEvent::Destroyed) {
                #[cfg(windows)]
                if let Ok(hwnd) = window.hwnd() {
                    mark_overlay_tool_window(hwnd.0 as *mut std::ffi::c_void);
                }
            }
        })
        .setup(|app| {
            let shared = Arc::new(Shared::default());
            let dir = app.path().app_data_dir()?;
            let identities_dir = dir.join("identities");
            std::fs::create_dir_all(&identities_dir).ok();
            // Older builds kept a single identity.json; it becomes the "default" identity.
            let legacy = dir.join("identity.json");
            let default = identities_dir.join("default.json");
            if legacy.exists() && !default.exists() {
                let _ = std::fs::copy(&legacy, &default);
            }
            let recordings = app
                .path()
                .document_dir()
                .unwrap_or_else(|_| dir.clone())
                .join("Quorum recordings");
            let relay = share::relay::Relay::new();
            let media = media::MediaStore::new(dir.join("media"));
            let tx = engine::spawn(app.handle().clone(), shared.clone(), identities_dir.clone(), recordings, relay.clone(), media.clone());
            app.manage(AppState { tx, shared, identities_dir, relay, media, voice: std::sync::Mutex::new(None) });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            share_sources,
            share_start,
            share_stop,
            share_watch,
            share_stop_watching,
            share_dismiss,
            share_state,
            media_stage_begin,
            media_stage_chunk,
            media_stage_finish,
            media_stage_abort,
            media_resolve,
            media_fetch,
            media_cancel,
            media_save,
            voice_start,
            voice_stop,
            share_set_audio,
            prepare_overlay,
            ts3_sound_probe,
            ts3_sound_read,
            relay_set,
            relay_test,
            connect,
            disconnect,
            send_message,
            move_to_channel,
            set_away,
            set_input_muted,
            set_output_muted,
            set_voice_settings,
            set_user_volume,
            list_audio_devices,
            set_audio_devices,
            get_input_level,
            set_hotkeys,
            poke,
            kick,
            ban,
            create_channel,
            edit_channel,
            delete_channel,
            group_add,
            group_remove,
            set_whisper,
            set_autoreconnect,
            set_subscribeall,
            list_files,
            download_file,
            upload_file,
            delete_file,
            set_processing,
            set_recording,
            request_client_info,
            request_icons,
            get_logs,
            set_avatar,
            set_nickname,
            clear_logs,
            request_channel_description,
            list_identities,
            create_identity,
            delete_identity,
            export_identity,
            import_identity,
            upgrade_identity,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Quorum");
}
