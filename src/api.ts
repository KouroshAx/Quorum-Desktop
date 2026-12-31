// The only file that knows whether it is running inside Tauri.
// In a plain browser (`npm run dev`) it falls back to a fake server so the UI can be
// designed and tested without Rust or a TeamSpeak server.

import type {
  BackendEvents, ChatTarget, ConnectParams, Devices, EditChannel, Hotkeys, IdentityEntry, NewChannel,
  VoiceSettingsPayload,
} from "./api-types";
import type { FileEntry, PreparedMedia, ShareSources } from "./types";
import { emitShareData } from "./shareBus";
import { mockApi } from "./mock";

export const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

type Unlisten = () => void;

export interface Api {
  connect(p: ConnectParams): Promise<void>;
  disconnect(): Promise<void>;
  sendMessage(target: ChatTarget, text: string): Promise<void>;
  moveToChannel(id: number, password?: string, clientId?: number): Promise<void>;
  setAway(message: string | null): Promise<void>;
  setInputMuted(muted: boolean): Promise<void>;
  setOutputMuted(muted: boolean): Promise<void>;
  setVoiceSettings(s: VoiceSettingsPayload): Promise<void>;
  setUserVolume(id: number, volume: number): Promise<void>;
  listAudioDevices(): Promise<Devices>;
  setAudioDevices(input: string | null, output: string | null): Promise<void>;
  getInputLevel(): Promise<[number, boolean]>;
  setHotkeys(keys: Hotkeys): Promise<void>;
  poke(client: number, message: string): Promise<void>;
  kick(client: number, fromServer: boolean, reason: string): Promise<void>;
  ban(client: number, minutes: number, reason: string): Promise<void>;
  createChannel(channel: NewChannel): Promise<void>;
  editChannel(channel: EditChannel): Promise<void>;
  deleteChannel(id: number, force: boolean): Promise<void>;
  requestChannelDescription(id: number): Promise<void>;
  groupAdd(client: number, group: number): Promise<void>;
  groupRemove(client: number, group: number): Promise<void>;
  setWhisper(channels: number[], clients: number[]): Promise<void>;
  setProcessing(noiseSuppression: boolean, autoGain: boolean, echoCancellation: boolean): Promise<void>;
  setRecording(active: boolean): Promise<void>;
  setAutoReconnect(enabled: boolean): Promise<void>;
  setSubscribeAll(enabled: boolean): Promise<void>;
  listFiles(channelId: number, path: string): Promise<FileEntry[]>;
  downloadFile(channelId: number, path: string): Promise<string>;
  uploadFile(channelId: number, path: string, filename: string, dataB64: string, overwrite: boolean): Promise<void>;
  deleteFile(channelId: number, path: string): Promise<void>;
  listIdentities(): Promise<IdentityEntry[]>;
  createIdentity(name: string): Promise<void>;
  deleteIdentity(name: string): Promise<void>;
  exportIdentity(name: string): Promise<string>;
  importIdentity(name: string, data: string): Promise<void>;
  upgradeIdentity(name: string, level: number): Promise<number>;
  requestClientInfo(client: number): Promise<void>;
  requestIcons(ids: number[]): Promise<void>;
  setAvatar(dataUrl: string | null): Promise<void>;
  setNickname(name: string): Promise<void>;
  getLogs(): Promise<string[]>;
  clearLogs(): Promise<void>;
  openUrl(url: string): Promise<void>;
  shareSources(): Promise<ShareSources>;
  shareStart(kind: "monitor" | "window", id: number, preset: string, audio: boolean): Promise<void>;
  shareStop(): Promise<void>;
  /** Video arrives through `onShareData` (see shareBus). */
  shareWatch(clientId: number): Promise<void>;
  shareStopWatching(): Promise<void>;
  shareDismiss(): Promise<void>;
  shareState(): Promise<void>;
  shareSetAudio(volume: number, muted: boolean): Promise<void>;
  relaySet(settings: Record<string, string>): Promise<void>;
  relayTest(): Promise<{ ok: boolean; message: string }>;
  /** Prepare a file to be sent in the chat. Progress is in bytes. */
  mediaStage(file: File, onProgress?: (done: number, total: number) => void): Promise<PreparedMedia>;
  /** Ask the sender for a file. Progress and the result arrive as `media` events. */
  mediaFetch(mid: string, peer: number, size: number, name: string): Promise<void>;
  mediaCancel(mid: string): Promise<void>;
  /** Where the file is on this computer, if it is. */
  mediaResolve(mid: string): Promise<string | null>;
  /** Copy the file to the Downloads folder; returns the new path. */
  mediaSave(mid: string, name: string): Promise<string>;
  voiceStart(): Promise<void>;
  /** Stop recording. With `keep`, returns the finished voice message. */
  voiceStop(keep: boolean): Promise<PreparedMedia | null>;
  ts3SoundProbe(folder: string): Promise<{ path: string; female: boolean; male: boolean }>;
  ts3SoundRead(folder: string, pack: "ts3-female" | "ts3-male", filename: string): Promise<ArrayBuffer | null>;
  on<K extends keyof BackendEvents>(event: K, cb: (payload: BackendEvents[K]) => void): Promise<Unlisten>;
}

const EVENT_NAMES: Record<keyof BackendEvents, string> = {
  status: "ts:status",
  snapshot: "ts:snapshot",
  chat: "ts:chat",
  talking: "ts:talking",
  error: "ts:error",
  audioError: "ts:audio-error",
  local: "ts:local",
  recording: "ts:recording",
  echo: "ts:echo",
  share: "ts:share",
  media: "ts:media",
  voice: "ts:voice",
  icon: "ts:icon",
  avatar: "ts:avatar",
  history: "ts:history",
};

async function tauriApi(): Promise<Api> {
  const { invoke, Channel } = await import("@tauri-apps/api/core");
  const { listen } = await import("@tauri-apps/api/event");
  const { openUrl } = await import("@tauri-apps/plugin-opener");
  return {
    connect: (params) => invoke("connect", { params }),
    disconnect: () => invoke("disconnect"),
    sendMessage: (target, text) => invoke("send_message", { target, text }),
    moveToChannel: (id, password, clientId) =>
      invoke("move_to_channel", { id, password: password ?? null, client: clientId ?? null }),
    setAway: (message) => invoke("set_away", { message }),
    setInputMuted: (muted) => invoke("set_input_muted", { muted }),
    setOutputMuted: (muted) => invoke("set_output_muted", { muted }),
    setVoiceSettings: (settings) => invoke("set_voice_settings", { settings }),
    setUserVolume: (id, volume) => invoke("set_user_volume", { id, volume }),
    listAudioDevices: () => invoke("list_audio_devices"),
    setAudioDevices: (input, output) => invoke("set_audio_devices", { input, output }),
    getInputLevel: () => invoke("get_input_level"),
    setHotkeys: (keys) => invoke("set_hotkeys", { keys }),
    poke: (client, message) => invoke("poke", { client, message }),
    kick: (client, fromServer, reason) => invoke("kick", { client, fromServer, reason }),
    ban: (client, minutes, reason) => invoke("ban", { client, minutes, reason }),
    createChannel: (channel) => invoke("create_channel", { channel }),
    editChannel: (channel) => invoke("edit_channel", { channel }),
    deleteChannel: (id, force) => invoke("delete_channel", { id, force }),
    requestChannelDescription: (id) => invoke("request_channel_description", { id }),
    groupAdd: (client, group) => invoke("group_add", { client, group }),
    groupRemove: (client, group) => invoke("group_remove", { client, group }),
    setWhisper: (channels, clients) => invoke("set_whisper", { channels, clients }),
    setProcessing: (noiseSuppression, autoGain, echoCancellation) =>
      invoke("set_processing", { settings: { noiseSuppression, autoGain, echoCancellation } }),
    setRecording: (active) => invoke("set_recording", { active }),
    setAutoReconnect: (enabled) => invoke("set_autoreconnect", { enabled }),
    setSubscribeAll: (enabled) => invoke("set_subscribeall", { enabled }),
    listFiles: (channelId, path) => invoke("list_files", { channelId, path }),
    downloadFile: (channelId, path) => invoke("download_file", { channelId, path }),
    uploadFile: (channelId, path, filename, dataB64, overwrite) => invoke("upload_file", { channelId, path, filename, dataB64, overwrite }),
    deleteFile: (channelId, path) => invoke("delete_file", { channelId, path }),
    listIdentities: () => invoke("list_identities"),
    createIdentity: (name) => invoke("create_identity", { name }),
    deleteIdentity: (name) => invoke("delete_identity", { name }),
    exportIdentity: (name) => invoke("export_identity", { name }),
    importIdentity: (name, data) => invoke("import_identity", { name, data }),
    upgradeIdentity: (name, level) => invoke("upgrade_identity", { name, level }),
    requestClientInfo: (client) => invoke("request_client_info", { client }),
    requestIcons: (ids) => invoke("request_icons", { ids }),
    setAvatar: (data) => invoke("set_avatar", { data }),
    setNickname: (name) => invoke("set_nickname", { name }),
    getLogs: () => invoke("get_logs"),
    clearLogs: () => invoke("clear_logs"),
    openUrl: (url) => openUrl(url),
    shareSources: () => invoke("share_sources"),
    shareStart: (kind, id, preset, audio) => invoke("share_start", { kind, id, preset, audio }),
    shareStop: () => invoke("share_stop"),
    shareWatch: (client) => {
      const video = new Channel<ArrayBuffer>();
      video.onmessage = (data) => emitShareData(data);
      return invoke("share_watch", { client, video });
    },
    shareStopWatching: () => invoke("share_stop_watching"),
    shareDismiss: () => invoke("share_dismiss"),
    shareState: () => invoke("share_state"),
    shareSetAudio: (volume, muted) => invoke("share_set_audio", { volume, muted }),
    relaySet: (settings) => invoke("relay_set", { settings }),
    relayTest: () => invoke("relay_test"),
    mediaStage: async (file, onProgress) => {
      const id = await invoke<string>("media_stage_begin", { name: file.name || "file", size: file.size });
      try {
        const piece = 2 * 1024 * 1024;
        for (let at = 0; at < file.size; at += piece) {
          const bytes = new Uint8Array(await file.slice(at, at + piece).arrayBuffer());
          await invoke("media_stage_chunk", bytes, { headers: { "x-media-id": id } });
          onProgress?.(Math.min(at + piece, file.size), file.size);
        }
        return await invoke<PreparedMedia>("media_stage_finish", { id });
      } catch (e) {
        await invoke("media_stage_abort", { id }).catch(() => {});
        throw e;
      }
    },
    mediaFetch: (mid, peer, size, name) => invoke("media_fetch", { mid, peer, size, name }),
    mediaCancel: (mid) => invoke("media_cancel", { mid }),
    mediaResolve: (mid) => invoke("media_resolve", { mid }),
    mediaSave: (mid, name) => invoke("media_save", { mid, name }),
    voiceStart: () => invoke("voice_start"),
    voiceStop: (keep) => invoke("voice_stop", { keep }),
    ts3SoundProbe: (folder) => invoke("ts3_sound_probe", { folder }),
    ts3SoundRead: async (folder, pack, filename) => {
      try {
        const res = await invoke<ArrayBuffer>("ts3_sound_read", { folder, pack, filename });
        return res instanceof ArrayBuffer ? res : null;
      } catch {
        return null;
      }
    },
    on: (event, cb) => listen(EVENT_NAMES[event], (e) => cb(e.payload as never)),
  };
}

let cached: Promise<Api> | null = null;
export function getApi(): Promise<Api> {
  if (!cached) cached = isTauri ? tauriApi() : Promise.resolve(mockApi());
  return cached;
}
