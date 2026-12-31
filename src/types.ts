export interface ChannelInfo {
  id: number;
  parent: number;
  order: number;
  name: string;
  topic: string | null;
  hasPassword: boolean;
  isDefault: boolean;
  description: string | null;
  permanent: boolean;
}

export interface ClientInfo {
  id: number;
  channel: number;
  name: string;
  inputMuted: boolean;
  outputMuted: boolean;
  away: string | null;
  recording: boolean;
  dbId: number;
  uid: string | null;
  serverGroups: number[];
  talkPower: number;
  prioritySpeaker: boolean;
  description: string;
  pingMs: number | null;
  connectedSecs: number | null;
  lossIn: number | null;
  lossOut: number | null;
  ip: string | null;
}

export interface GroupInfo {
  id: number;
  name: string;
  sortId: number;
  icon: number;
}

export interface Snapshot {
  serverName: string;
  ownId: number;
  ownChannel: number;
  channels: ChannelInfo[];
  clients: ClientInfo[];
  serverGroups: GroupInfo[];
}

export type ConnState = "disconnected" | "connecting" | "connected";

export interface ChatMessage {
  id: string;
  ts: number;
  scope: "server" | "channel" | "private" | "poke";
  fromId: number;
  fromName: string;
  peerId: number | null;
  text: string;
  own: boolean;
  /** Loaded from saved history rather than received this session. */
  hist?: boolean;
}

export type ChatTarget = { kind: "server" } | { kind: "channel" } | { kind: "client"; id: number };

export interface ConnectParams {
  address: string;
  nickname: string;
  serverPassword?: string;
  channel?: string;
  channelPassword?: string;
  identity?: string;
  registerEvents?: boolean;
}

export interface Bookmark {
  id: string;
  label: string;
  address: string;
  serverPassword: string;
  channel: string;
  identity?: string;
  /** A picture you chose for this server, shown in the server list. Only you see it. */
  icon?: string;
}

export type VoiceMode = "ptt" | "vad" | "always";
export type ThemeChoice = "dark" | "light" | "system";
import type { GlassSettings } from "./glass";

export type StyleId = "classic" | "glass" | "terminal" | "paper";
export type AccentId = "indigo" | "ember" | "rose" | "forest" | "ocean" | "violet" | "mono";
export type StatusId = "online" | "away" | "busy";

export interface Settings {
  nickname: string;
  theme: ThemeChoice;
  compact: boolean;
  voiceMode: VoiceMode;
  vadThreshold: number;
  inputGain: number;
  outputGain: number;
  inputDevice: string;
  outputDevice: string;
  pttKey: string;
  whisperKey: string;
  toggleMicKey: string;
  toggleSpeakersKey: string;
  noiseSuppression: boolean;
  autoGain: boolean;
  echoCancellation: boolean;
  /** Last choices in the share dialog. */
  shareQuality: string;
  shareAudio: boolean;
  /** Screenshare relay (a TURN server): when to use it, which service, and its login details. */
  relayMode: "off" | "auto" | "always";
  relayProvider: "cloudflare" | "metered" | "custom";
  relayKeyId: string;
  relayToken: string;
  relayMeteredHost: string;
  relayMeteredKey: string;
  relayCustomUrl: string;
  relayCustomUser: string;
  relayCustomPass: string;
  identity: string;
  registerEvents: boolean;
  accent: AccentId;
  glass: GlassSettings;
  style: StyleId;
  performance: boolean;
  uiScale: number;
  fontScale: number;
  /** Draw divider (spacer) channels at reduced opacity. */
  dimSpacers: boolean;
  sounds: boolean;
  soundVolume: number;
  status: StatusId;
  awayText: string;
  avatar: string;
  sidebarWidth: number;
  imagePreviews: boolean;
  /** Fetch pictures and voice messages from the sender as soon as they appear in the chat. */
  mediaAuto: boolean;
  notifications: boolean;
  autoReconnect: boolean;
  subscribeAll: boolean;
  // Voice overlay (always-on-top, click-through, drawn over games)
  overlayEnabled: boolean;
  overlayAnchor: "tl" | "tr" | "bl" | "br";
  overlayScale: number;
  overlayOpacity: number;
  overlayShowSilent: boolean;
  overlayIcons: boolean;
  soundPack: "classic" | "arcade" | "ts3-female" | "ts3-male";
  /** Optional local TeamSpeak 3 installation folder used to load licensed TS3 voice packs. */
  ts3Path: string;
}

export interface Devices {
  inputs: string[];
  outputs: string[];
}

export interface ShareViewerInfo { id: number; name: string; live: boolean }
export interface ShareSelf {
  title: string; audio: boolean; w: number; h: number; fps: number;
  state: "starting" | "live" | "error"; message: string | null;
  viewers: ShareViewerInfo[]; maxViewers: number;
}
export interface ShareAvailable {
  clientId: number; name: string; title: string; audio: boolean; w: number; h: number; fps: number; watching: boolean;
}
export interface ShareWatching {
  clientId: number; name: string; title: string;
  state: "connecting" | "live" | "ended" | "error"; message: string | null;
}
/** Screensharing as the backend reports it. */
export interface ShareState {
  /** False where this computer cannot share (it can still watch). */
  supported: boolean;
  sharing: ShareSelf | null;
  available: ShareAvailable[];
  watching: ShareWatching | null;
}
export interface ShareSources {
  monitors: Array<{ id: number; name: string; w: number; h: number }>;
  windows: Array<{ id: number; title: string; process: string }>;
}
export const NO_SHARE: ShareState = { supported: false, sharing: null, available: [], watching: null };

/** What the echo canceller is listening to: nothing (off), all system audio, or only Quorum's voices. */
export type EchoState = "off" | "system" | "voices";

export interface BackendEvents {
  status: { state: ConnState; message: string | null };
  snapshot: Snapshot;
  chat: ChatMessage;
  talking: { clientId: number; talking: boolean };
  error: { message: string };
  audioError: { kind: "input" | "output"; message: string };
  local: { inputMuted: boolean; outputMuted: boolean };
  recording: { active: boolean; folder: string };
  echo: { state: EchoState; message: string | null };
  share: ShareState;
  media: MediaEvent;
  voice: VoiceEvent;
  icon: { id: number; dataUrl: string | null };
  avatar: { uid: string; hash: string; dataUrl: string | null };
  history: HistoryEntry;
}

export type HistoryKind =
  | "join" | "leave" | "timeout" | "server-stop" | "switch" | "moved" | "kick-channel" | "kick-server" | "ban";

/** One line of the server history, as the server reports it. */
export interface HistoryEntry {
  id: number;
  ts: number;
  kind: HistoryKind;
  clientId: number;
  name: string;
  uid: string | null;
  from: string | null;
  to: string | null;
  by: string | null;
  reason: string | null;
  /** Ban length in seconds; 0 means permanent. */
  banSecs: number | null;
  own: boolean;
  mine: boolean;
}

export interface PokeItem {
  id: string;
  fromId: number;
  fromName: string;
  text: string;
  ts: number;
  read: boolean;
}

export interface NewChannel {
  name: string;
  parent: number;
  topic?: string;
  description?: string;
  password?: string;
  permanent: boolean;
}

export interface EditChannel {
  id: number;
  name?: string;
  topic?: string;
  description?: string;
  /** "" removes the password. Omit to leave it unchanged. */
  password?: string;
  isDefault?: boolean;
}

export interface Hotkeys {
  ptt: string;
  whisper: string;
  toggleMic: string;
  toggleSpeakers: string;
}

export interface IdentityEntry {
  name: string;
  level: number;
}

export interface FileEntry { name: string; isDir: boolean; size: number; modified?: number | null }

// ---- chat attachments and voice messages

export type MediaKind = "image" | "video" | "audio" | "voice" | "file";

/** A file that is ready to be offered to others; the chat message is made from this. */
export interface PreparedMedia {
  mid: string;
  name: string;
  size: number;
  kind: MediaKind;
  durMs: number;
  path: string;
}

export interface MediaEvent {
  mid: string;
  state: "start" | "progress" | "done" | "error";
  done?: number;
  total?: number;
  path?: string;
  message?: string;
}

export interface VoiceEvent {
  state: "level" | "limit";
  level?: number;
  ms?: number;
}
