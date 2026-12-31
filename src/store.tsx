import { createContext, useCallback, useContext, useEffect, useMemo, useReducer, useRef, useState } from "react";
import type { ReactNode } from "react";
import { getApi, isTauri } from "./api";
import { playSound } from "./sounds";
import type { SoundName } from "./sounds";
import { awayMessageFor } from "./util";
import { applyMediaEvent } from "./mediaStore";
import { clearSamples, pushSample, sampleEverySecs } from "./netstats";
import { applyGlass, defaultGlass } from "./glass";
import { notifyUser } from "./notify";
import type { Api } from "./api";
import type {
  Bookmark, ChatMessage, ChatTarget, ConnState, ConnectParams, Devices, EchoState, EditChannel, NewChannel, PokeItem,
  Settings, ShareState, Snapshot,
  HistoryEntry,
} from "./types";
import { NO_SHARE } from "./types";

// ------------------------------------------------------------ persistence

const SETTINGS_KEY = "quorum.settings.v1";
const BOOKMARKS_KEY = "quorum.bookmarks.v1";
const VOLUMES_KEY = "quorum.volumes.v1";
const AVATARS_KEY = "quorum.avatars.v1";
const POKES_KEY = "quorum.pokes.v1";
const WALLPAPER_KEY = "quorum.wallpaper.v1";
const HISTORY_PREFIX = "quorum.history.v1.";
const HISTORY_LIMIT = 300;

export const defaultSettings: Settings = {
  nickname: "",
  theme: "dark",
  compact: false,
  voiceMode: "ptt",
  vadThreshold: 0.03,
  inputGain: 1,
  outputGain: 1,
  inputDevice: "",
  outputDevice: "",
  pttKey: "F8",
  whisperKey: "",
  toggleMicKey: "",
  toggleSpeakersKey: "",
  noiseSuppression: false,
  autoGain: false,
  echoCancellation: false,
  shareQuality: "1080p30",
  shareAudio: true,
  relayMode: "auto",
  relayProvider: "cloudflare",
  relayKeyId: "",
  relayToken: "",
  relayMeteredHost: "",
  relayMeteredKey: "",
  relayCustomUrl: "",
  relayCustomUser: "",
  relayCustomPass: "",
  identity: "default",
  registerEvents: false,
  accent: "indigo",
  glass: defaultGlass,
  style: "classic",
  performance: false,
  uiScale: 1,
  fontScale: 1,
  dimSpacers: false,
  sounds: true,
  soundVolume: 0.7,
  status: "online",
  awayText: "",
  avatar: "",
  sidebarWidth: 300,
  imagePreviews: true,
  mediaAuto: true,
  notifications: true,
  autoReconnect: true,
  subscribeAll: true,
  overlayEnabled: false,
  overlayAnchor: "tl",
  overlayScale: 1,
  overlayOpacity: 0.9,
  overlayShowSilent: true,
  overlayIcons: true,
  soundPack: "classic",
  ts3Path: "",
};

function load<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key);
    return raw ? { ...(typeof fallback === "object" && !Array.isArray(fallback) ? fallback : {}), ...JSON.parse(raw) } : fallback;
  } catch {
    return fallback;
  }
}
function loadList<T>(key: string): T[] {
  try {
    const raw = localStorage.getItem(key);
    return raw ? (JSON.parse(raw) as T[]) : [];
  } catch {
    return [];
  }
}
function save(key: string, value: unknown) {
  try { localStorage.setItem(key, JSON.stringify(value)); } catch { /* storage may be unavailable */ }
}

// ----------------------------------------------------------------- state

export interface Toast { id: number; text: string; tone: "error" | "info" }

interface State {
  conn: ConnState;
  connMessage: string | null;
  snap: Snapshot | null;
  talking: Set<number>;
  chats: ChatMessage[];
  unread: Record<string, number>;
  activeTab: string;
  toasts: Toast[];
  audioErrors: { input?: string; output?: string };
  activeBookmark: string | null;
  pmPeers: Record<number, string>;
  pokes: PokeItem[];
  pokePill: PokeItem | null;
  bellOpen: boolean;
  serverHistory: HistoryEntry[];
}

type Action =
  | { t: "status"; state: ConnState; message: string | null }
  | { t: "snapshot"; snap: Snapshot }
  | { t: "chat"; msg: ChatMessage }
  | { t: "srvHist"; entry: HistoryEntry }
  | { t: "talking"; id: number; on: boolean }
  | { t: "toast"; text: string; tone: Toast["tone"] }
  | { t: "dismissToast"; id: number }
  | { t: "audioError"; kind: "input" | "output"; message: string }
  | { t: "tab"; tab: string }
  | { t: "bookmark"; id: string | null }
  | { t: "openPm"; id: number; name: string }
  | { t: "history"; msgs: ChatMessage[] }
  | { t: "markPokesRead" }
  | { t: "clearPokes" }
  | { t: "removePoke"; id: string }
  | { t: "dismissPill" }
  | { t: "bell"; open: boolean };

let toastId = 0;

export function tabOf(m: ChatMessage): string {
  if (m.scope === "private") return `pm:${m.peerId}`;
  if (m.scope === "channel") return "channel";
  return "server";
}

function reducer(s: State, a: Action): State {
  switch (a.t) {
    case "status": {
      const toasts = a.state === "disconnected" && a.message
        ? [...s.toasts, { id: ++toastId, text: a.message, tone: "error" as const }]
        : s.toasts;
      if (a.state === "disconnected") {
        return { ...s, conn: a.state, connMessage: null, snap: null, talking: new Set(), toasts, activeBookmark: null };
      }
      // A fresh connection starts a fresh history; an automatic reconnect keeps it.
      const serverHistory = a.state === "connecting" && s.conn === "disconnected" ? [] : s.serverHistory;
      return { ...s, conn: a.state, connMessage: a.message, toasts, serverHistory };
    }
    case "srvHist": {
      const i = s.serverHistory.findIndex((h) => h.id === a.entry.id);
      // The kick/ban message arrives a moment after the entry itself and replaces it.
      const next = i >= 0 ? s.serverHistory.map((h, j) => (j === i ? a.entry : h)) : [...s.serverHistory, a.entry];
      return { ...s, serverHistory: next.slice(-1000) };
    }
    case "snapshot":
      return { ...s, snap: a.snap };
    case "chat": {
      if (a.msg.scope === "poke") {
        const item: PokeItem = { id: a.msg.id, fromId: a.msg.fromId, fromName: a.msg.fromName, text: a.msg.text, ts: a.msg.ts, read: s.bellOpen };
        return { ...s, pokes: [item, ...s.pokes].slice(0, 50), pokePill: item };
      }
      const tab = tabOf(a.msg);
      const chats = [...s.chats, a.msg].slice(-600);
      const unread = tab === s.activeTab || a.msg.own ? s.unread : { ...s.unread, [tab]: (s.unread[tab] ?? 0) + 1 };
      const toasts = s.toasts;
      const pmPeers = a.msg.scope === "private" && !a.msg.own && a.msg.peerId !== null
        ? { ...s.pmPeers, [a.msg.peerId]: a.msg.fromName }
        : s.pmPeers;
      return { ...s, chats, unread, toasts, pmPeers };
    }
    case "talking": {
      const talking = new Set(s.talking);
      if (a.on) talking.add(a.id); else talking.delete(a.id);
      return { ...s, talking };
    }
    case "toast":
      return { ...s, toasts: [...s.toasts, { id: ++toastId, text: a.text, tone: a.tone }] };
    case "dismissToast":
      return { ...s, toasts: s.toasts.filter((t) => t.id !== a.id) };
    case "audioError":
      return { ...s, audioErrors: { ...s.audioErrors, [a.kind]: a.message } };
    case "tab": {
      const unread = { ...s.unread };
      delete unread[a.tab];
      return { ...s, activeTab: a.tab, unread };
    }
    case "bookmark":
      return { ...s, activeBookmark: a.id };
    case "markPokesRead":
      return s.pokes.some((p) => !p.read) ? { ...s, pokes: s.pokes.map((p) => ({ ...p, read: true })) } : s;
    case "clearPokes":
      return { ...s, pokes: [], pokePill: null };
    case "removePoke":
      return { ...s, pokes: s.pokes.filter((p) => p.id !== a.id) };
    case "dismissPill":
      return { ...s, pokePill: null };
    case "bell":
      return { ...s, bellOpen: a.open, pokePill: a.open ? null : s.pokePill, pokes: a.open ? s.pokes.map((p) => ({ ...p, read: true })) : s.pokes };
    case "history":
      return { ...s, chats: a.msgs.map((m) => ({ ...m, hist: true })), unread: {}, pmPeers: {} };
    case "openPm": {
      const unread = { ...s.unread };
      delete unread[`pm:${a.id}`];
      return { ...s, pmPeers: { ...s.pmPeers, [a.id]: a.name }, activeTab: `pm:${a.id}`, unread };
    }
  }
}

const initial: State = {
  conn: "disconnected",
  connMessage: null,
  snap: null,
  talking: new Set(),
  chats: [],
  unread: {},
  activeTab: "channel",
  toasts: [],
  audioErrors: {},
  activeBookmark: null,
  pmPeers: {},
  pokes: [],
  pokePill: null,
  bellOpen: false,
  serverHistory: [],
};

// --------------------------------------------------------------- context

interface Ctx {
  state: State;
  settings: Settings;
  bookmarks: Bookmark[];
  devices: Devices;
  inputMuted: boolean;
  outputMuted: boolean;
  userVolume: (name: string) => number;
  avatarOf: (name: string, isOwn: boolean, uid?: string | null) => string | null;
  whisper: { channels: number[]; clients: number[] };
  recording: boolean;
  /** What the echo canceller is using as its reference right now. */
  echo: { state: EchoState; message: string | null };
  /** Screensharing: ours, the ones on offer, and the one being watched. */
  share: ShareState;
  icons: Record<number, string | null>;
  serverAddress: string;
  wallpaper: string;
  actions: {
    setWallpaper(dataUrl: string): void;
    setBell(open: boolean): void;
    previewPoke(): void;
    clearPokes(): void;
    removePoke(id: string): void;
    dismissPill(): void;
    setNickname(name: string): void;
    requestClientInfo(client: number): void;
    requestIcons(ids: number[]): void;
    poke(client: number, message: string): void;
    kick(client: number, fromServer: boolean, reason: string): void;
    ban(client: number, minutes: number, reason: string): void;
    createChannel(c: NewChannel): void;
    editChannel(c: EditChannel): void;
    deleteChannel(id: number, force: boolean): void;
    requestDescription(id: number): void;
    groupAdd(client: number, group: number): void;
    groupRemove(client: number, group: number): void;
    toggleWhisperClient(id: number): void;
    toggleWhisperChannel(id: number): void;
    clearWhisper(): void;
    setRecording(active: boolean): void;
    shareStart(kind: "monitor" | "window", id: number, preset: string, audio: boolean): void;
    shareStop(): void;
    watchShare(clientId: number): void;
    stopWatching(): void;
    dismissShare(): void;
    setShareAudio(volume: number, muted: boolean): void;
    connect(p: ConnectParams, bookmarkId?: string | null): void;
    connectBookmark(b: Bookmark): void;
    disconnect(): void;
    joinChannel(id: number, password?: string, clientId?: number): void;
    setAvatar(key: string, dataUrl: string | null): void;
    send(target: ChatTarget, text: string): void;
    toggleInputMute(): void;
    toggleOutputMute(): void;
    updateSettings(patch: Partial<Settings>): void;
    saveBookmark(b: Bookmark): void;
    deleteBookmark(id: string): void;
    setUserVolume(id: number, name: string, volume: number): void;
    setTab(tab: string): void;
    toast(text: string, tone?: "error" | "info"): void;
    openPm(id: number, name: string): void;
    dismissToast(id: number): void;
    refreshDevices(): void;
    openUrl(url: string): void;
    api(): Promise<Api>;
  };
}

const AppContext = createContext<Ctx | null>(null);

export function useApp(): Ctx {
  const c = useContext(AppContext);
  if (!c) throw new Error("useApp outside provider");
  return c;
}

export function AppProvider({ children }: { children: ReactNode }) {
  const [state, dispatch] = useReducer(reducer, initial, (i): State => ({ ...i, pokes: loadList<PokeItem>(POKES_KEY) }));
  const [settings, setSettings] = useState<Settings>(() => load(SETTINGS_KEY, defaultSettings));
  const [bookmarks, setBookmarks] = useState<Bookmark[]>(() => loadList<Bookmark>(BOOKMARKS_KEY));
  const [volumes, setVolumes] = useState<Record<string, number>>(() => load(VOLUMES_KEY, {}));
  const [avatars, setAvatars] = useState<Record<string, string>>(() => load(AVATARS_KEY, {}));
  const [whisper, setWhisper] = useState<{ channels: number[]; clients: number[] }>({ channels: [], clients: [] });
  const [recording, setRecordingState] = useState(false);
  const [echo, setEcho] = useState<{ state: EchoState; message: string | null }>({ state: "off", message: null });
  const [share, setShare] = useState<ShareState>(NO_SHARE);
  const [icons, setIcons] = useState<Record<number, string | null>>({});
  const [serverAddress, setServerAddress] = useState("");
  const [wallpaper, setWallpaperState] = useState<string>(() => { try { return localStorage.getItem(WALLPAPER_KEY) ?? ""; } catch { return ""; } });
  const [serverAvatars, setServerAvatars] = useState<Record<string, string>>({});
  const [devices, setDevices] = useState<Devices>({ inputs: [], outputs: [] });
  const [inputMuted, setInputMutedState] = useState(false);
  const [outputMuted, setOutputMutedState] = useState(false);
  const inputMutedRef = useRef(false);
  const outputMutedRef = useRef(false);
  const mutedBeforeDeafenRef = useRef(false);
  const apiRef = useRef<Api | null>(null);
  const volumesRef = useRef(volumes);
  volumesRef.current = volumes;
  const snapRef = useRef<Snapshot | null>(null);
  snapRef.current = state.snap;
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const prevSnapRef = useRef<Snapshot | null>(null);
  const pendingSnap = useRef<Snapshot | null>(null);
  const snapTimer = useRef<number | null>(null);
  const addressRef = useRef<string>("");
  const connRef = useRef<ConnState>("disconnected");
  connRef.current = state.conn;

  const quietUntil = useRef(0);
  const connectQuietUntil = useRef(0);
  const seenHistory = useRef<Set<number>>(new Set());

  const sfx = useCallback((name: SoundName) => {
    if (outputMutedRef.current && name !== "deafen" && name !== "undeafen") return;
    const st = settingsRef.current;
    if (st.sounds) playSound(name, st.soundVolume, st.soundPack, st.ts3Path);
  }, []);

  const withApi = useCallback(async (fn: (api: Api) => Promise<unknown>) => {
    try {
      const api = apiRef.current ?? (apiRef.current = await getApi());
      await fn(api);
    } catch (e) {
      dispatch({ t: "toast", text: String(e), tone: "error" });
    }
  }, []);

  // Subscribe to backend events once.
  useEffect(() => {
    let cancelled = false;
    const unlisten: Array<() => void> = [];
    (async () => {
      const api = await getApi();
      apiRef.current = api;
      const subs = await Promise.all([
        api.on("status", (p) => {
          if (p.state !== connRef.current) {
            if (p.state === "connected") {
              sfx("connect");
              // Suppress initial channel/member snapshot bursts so "Connected" isn't cut off by "User joined your channel".
              const until = Date.now() + 3000;
              connectQuietUntil.current = until;
              quietUntil.current = Math.max(quietUntil.current, until);
            }
            if (p.state === "disconnected" && connRef.current !== "disconnected" && Date.now() >= quietUntil.current) sfx("disconnect");
          }
          if (p.state === "disconnected" || p.state === "connecting") prevSnapRef.current = null;
          dispatch({ t: "status", state: p.state, message: p.message });
        }),
        api.on("snapshot", (snap) => {
          const prev = prevSnapRef.current;
          if (prev) {
            // A kick or ban has its own sound; don't also play the ordinary leave/switch one.
            const quiet = Date.now() < quietUntil.current;
            const prevById = new Map(prev.clients.map((c) => [c.id, c]));
            const mine = snap.ownChannel;
            if (prev.ownChannel !== mine) {
              if (!quiet) sfx("switch");
            } else {
              for (const c of snap.clients) {
                if (c.id === snap.ownId) continue;
                const before = prevById.get(c.id);
                if (c.channel === mine && (!before || before.channel !== mine)) { if (!quiet) sfx("join"); break; }
              }
              for (const c of prev.clients) {
                if (c.id === prev.ownId) continue;
                const after = snap.clients.find((x) => x.id === c.id);
                if (c.channel === mine && (!after || after.channel !== mine)) { if (!quiet) sfx("leave"); break; }
              }
            }
          }
          prevSnapRef.current = snap;
          if (settingsRef.current.performance) {
            // Performance mode: fold bursts of channel-list updates into one redraw.
            pendingSnap.current = snap;
            if (snapTimer.current === null) {
              snapTimer.current = window.setTimeout(() => {
                snapTimer.current = null;
                if (pendingSnap.current) dispatch({ t: "snapshot", snap: pendingSnap.current });
                pendingSnap.current = null;
              }, 300);
            }
          } else {
            dispatch({ t: "snapshot", snap });
          }
        }),
        api.on("chat", (msg) => {
          if (!msg.own) sfx(msg.scope === "poke" ? "poke" : msg.scope === "private" ? "pm" : "message");
          if (!msg.own && (msg.scope === "poke" || msg.scope === "private") && settingsRef.current.notifications) {
            const title = msg.scope === "poke" ? `Poke from ${msg.fromName}` : msg.fromName;
            void notifyUser(title, msg.text.slice(0, 200));
          }
          dispatch({ t: "chat", msg });
        }),
        api.on("history", (e) => {
          const seen = seenHistory.current;
          if (!seen.has(e.id)) {
            if (seen.size > 5000) seen.clear();
            seen.add(e.id);
            const ownChanName = prevSnapRef.current?.channels.find((c) => c.id === prevSnapRef.current?.ownChannel)?.name ?? null;
            const enteredMine = !!ownChanName && e.to === ownChanName && e.from !== ownChanName;
            const sound: SoundName | null = e.own
              ? e.kind === "ban" ? "ban"
                : e.kind === "kick-server" ? "kick"
                : e.kind === "kick-channel" ? "kickChannel"
                : e.kind === "timeout" ? "connectionLost"
                : e.kind === "moved" ? "moved"
                : e.kind === "switch" ? "switch"
                : null
              : e.mine
                ? e.kind === "ban" ? "userBanned"
                  : e.kind === "kick-server" ? "userKickedServer"
                  : e.kind === "kick-channel" ? (enteredMine ? "userKickedIn" : "userKickedOut")
                  : e.kind === "timeout" ? "timeout"
                  : e.kind === "leave" ? "userDisconnected"
                  : e.kind === "join" ? "userConnected"
                  : e.kind === "moved" ? (enteredMine ? "userMovedIn" : "userMovedOut")
                  : e.kind === "switch" ? (enteredMine ? "join" : "leave")
                  : null
                : null;
            if (sound) {
              const suppressOnConnect = Date.now() < connectQuietUntil.current && (
                sound === "join" || sound === "leave" || sound === "switch"
                || sound === "userConnected" || sound === "userDisconnected"
                || sound === "userMovedIn" || sound === "userMovedOut"
              );
              if (!suppressOnConnect) {
                sfx(sound);
                quietUntil.current = Math.max(quietUntil.current, Date.now() + 800);
              }
            }
            if (e.own && (e.kind === "kick-server" || e.kind === "ban")) {
              dispatch({ t: "toast", text: `You were ${e.kind === "ban" ? "banned" : "kicked"} by ${e.by ?? "the server"}`, tone: "error" });
            }
          }
          dispatch({ t: "srvHist", entry: e });
        }),
        api.on("talking", (p) => dispatch({ t: "talking", id: p.clientId, on: p.talking })),
        api.on("error", (p) => dispatch({ t: "toast", text: p.message, tone: "error" })),
        api.on("audioError", (p) => dispatch({ t: "audioError", kind: p.kind, message: p.message })),
        api.on("local", (p) => {
          const inChanged = p.inputMuted !== inputMutedRef.current;
          const outChanged = p.outputMuted !== outputMutedRef.current;
          inputMutedRef.current = p.inputMuted;
          outputMutedRef.current = p.outputMuted;
          if (outChanged && !p.outputMuted) mutedBeforeDeafenRef.current = false;
          setInputMutedState(p.inputMuted);
          setOutputMutedState(p.outputMuted);
          if (outChanged) sfx(p.outputMuted ? "deafen" : "undeafen");
          else if (inChanged) sfx(p.inputMuted ? "mute" : "unmute");
        }),
        api.on("icon", (p) => setIcons((m) => ({ ...m, [p.id]: p.dataUrl }))),
        api.on("avatar", (p) => setServerAvatars((m) => {
          const next = { ...m };
          if (p.dataUrl) next[p.uid] = p.dataUrl; else delete next[p.uid];
          return next;
        })),
        api.on("echo", (p) => setEcho(p)),
        api.on("share", (p) => setShare(p)),
        api.on("media", (p) => applyMediaEvent(p)),
        api.on("recording", (p) => {
          setRecordingState(p.active);
          dispatch({ t: "toast", text: p.active ? `Recording to ${p.folder}` : `Recording saved in ${p.folder}`, tone: "info" });
        }),
      ]);
      if (cancelled) subs.forEach((u) => u()); else unlisten.push(...subs);
      api.shareState().catch(() => {});
    })();
    return () => { cancelled = true; unlisten.forEach((u) => u()); };
  }, [sfx]);

  // Apply theme + density, and persist settings.
  useEffect(() => {
    save(SETTINGS_KEY, settings);
    const root = document.documentElement;
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const apply = () => {
      const base = settings.theme === "system" ? mq.matches : settings.theme === "dark";
      // Terminal and Paper bring their own light or dark palette.
      const dark = settings.style === "terminal" ? true : settings.style === "paper" ? false : base;
      root.dataset.theme = dark ? "dark" : "light";
    };
    apply();
    root.dataset.density = settings.compact ? "compact" : "comfortable";
    root.dataset.accent = settings.accent;
    applyGlass(root, { ...defaultGlass, ...settings.glass }, wallpaper);
    root.dataset.style = settings.style;
    root.dataset.perf = settings.performance ? "on" : "off";
    root.style.setProperty("--fs", String(settings.fontScale));
    root.dataset.dimSpacers = settings.dimSpacers ? "on" : "off";
    root.style.setProperty("--side-w", `${settings.sidebarWidth}px`);
    mq.addEventListener("change", apply);
    return () => mq.removeEventListener("change", apply);
  }, [settings, wallpaper]);

  // Interface scale: native webview zoom inside the app, CSS zoom in a plain browser.
  useEffect(() => {
    const z = settings.uiScale;
    (async () => {
      if (isTauri) {
        const { getCurrentWebview } = await import("@tauri-apps/api/webview");
        await getCurrentWebview().setZoom(z);
      } else {
        document.documentElement.style.setProperty("zoom", String(z));
      }
    })().catch(() => document.documentElement.style.setProperty("zoom", String(z)));
  }, [settings.uiScale]);

  // Ctrl/Cmd + plus, minus and 0 change the interface scale.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
      const cur = settingsRef.current.uiScale;
      let next: number | null = null;
      if (e.key === "=" || e.key === "+") next = Math.min(1.75, cur + 0.1);
      else if (e.key === "-" || e.key === "_") next = Math.max(0.75, cur - 0.1);
      else if (e.key === "0") next = 1;
      if (next === null) return;
      e.preventDefault();
      setSettings((s) => ({ ...s, uiScale: Math.round(next! * 100) / 100 }));
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Push audio-related settings to the backend whenever they change.
  useEffect(() => {
    withApi((api) => api.setVoiceSettings({
      mode: settings.voiceMode,
      vadThreshold: settings.vadThreshold,
      inputGain: settings.inputGain,
      outputGain: settings.outputGain,
    }));
  }, [settings.voiceMode, settings.vadThreshold, settings.inputGain, settings.outputGain, withApi]);

  useEffect(() => {
    withApi((api) => api.setAudioDevices(settings.inputDevice || null, settings.outputDevice || null));
  }, [settings.inputDevice, settings.outputDevice, withApi]);

  useEffect(() => {
    withApi((api) => api.setHotkeys({
      ptt: settings.pttKey,
      whisper: settings.whisperKey,
      toggleMic: settings.toggleMicKey,
      toggleSpeakers: settings.toggleSpeakersKey,
    }));
  }, [settings.pttKey, settings.whisperKey, settings.toggleMicKey, settings.toggleSpeakersKey, withApi]);

  useEffect(() => {
    withApi((api) => api.setProcessing(settings.noiseSuppression, settings.autoGain, settings.echoCancellation));
  }, [settings.noiseSuppression, settings.autoGain, settings.echoCancellation, withApi]);

  // The screenshare relay settings are kept in the backend, which asks Cloudflare for logins when needed.
  useEffect(() => {
    withApi((api) => api.relaySet({
      mode: settings.relayMode, provider: settings.relayProvider, keyId: settings.relayKeyId, token: settings.relayToken,
      meteredHost: settings.relayMeteredHost, meteredKey: settings.relayMeteredKey,
      customUrl: settings.relayCustomUrl, customUser: settings.relayCustomUser, customPass: settings.relayCustomPass,
    }));
  }, [settings.relayMode, settings.relayProvider, settings.relayKeyId, settings.relayToken, settings.relayMeteredHost, settings.relayMeteredKey,
    settings.relayCustomUrl, settings.relayCustomUser, settings.relayCustomPass, withApi]);

  useEffect(() => {
    withApi((api) => api.setAutoReconnect(settings.autoReconnect));
  }, [settings.autoReconnect, withApi]);

  useEffect(() => {
    withApi((api) => api.setSubscribeAll(settings.subscribeAll));
  }, [settings.subscribeAll, withApi]);

  useEffect(() => {
    withApi((api) => api.setWhisper(whisper.channels, whisper.clients));
  }, [whisper, withApi]);

  // Keep poke notifications between sessions.
  useEffect(() => { save(POKES_KEY, state.pokes); }, [state.pokes]);

  // Your picture is also your picture on the server: upload it whenever it changes, and after joining.
  useEffect(() => {
    if (state.conn !== "connected" || !settings.avatar) return;
    withApi((api) => api.setAvatar(settings.avatar));
  }, [state.conn, settings.avatar, withApi]);

  // Removing your picture here removes it on the server too. Connecting without one changes nothing,
  // so a picture you set from another client is never wiped.
  const prevAvatar = useRef(settings.avatar);
  useEffect(() => {
    const before = prevAvatar.current;
    prevAvatar.current = settings.avatar;
    if (before && !settings.avatar && connRef.current === "connected") withApi((api) => api.setAvatar(null));
  }, [settings.avatar, withApi]);

  // Sample our own connection quality for the status bar. Every request costs reliable commands in both
  // directions, so this is slow (20 s) unless the graph panel is open (3 s); see netstats.ts.
  useEffect(() => {
    if (state.conn !== "connected") {
      if (state.conn === "disconnected") clearSamples();
      return;
    }
    const tick = () => {
      const snap = snapRef.current;
      if (!snap) return;
      withApi((api) => api.requestClientInfo(snap.ownId));
      const me = snap.clients.find((c) => c.id === snap.ownId);
      if (me) pushSample({ t: Date.now(), ping: me.pingMs, lossIn: me.lossIn, lossOut: me.lossOut }, me.ip);
    };
    tick();
    let since = 0;
    const id = window.setInterval(() => {
      since += 1;
      if (since >= sampleEverySecs()) { since = 0; tick(); }
    }, 1000);
    return () => window.clearInterval(id);
  }, [state.conn, withApi]);

  // Whisper targets are ids on one server, so drop them when the session ends.
  useEffect(() => {
    if (state.conn === "disconnected") {
      setWhisper({ channels: [], clients: [] });
      setRecordingState(false);
      setShare((s) => ({ ...s, sharing: null, available: [], watching: null }));
      setIcons({});
      setServerAvatars({});
    }
  }, [state.conn]);

  // Away / busy status is sent as the away message, and re-sent after every (re)connect.
  const prevStatusRef = useRef(settings.status);
  useEffect(() => {
    const prev = prevStatusRef.current;
    prevStatusRef.current = settings.status;
    if (state.conn !== "connected") return;
    if (prev !== settings.status) {
      if (settings.status === "away") sfx("away");
      else if (prev === "away") sfx("back");
    }
    withApi((api) => api.setAway(awayMessageFor(settings.status, settings.awayText)));
  }, [state.conn, settings.status, settings.awayText, withApi, sfx]);

  // Chat history: server and channel messages are kept per server address.
  useEffect(() => {
    if (state.conn !== "connected" || !addressRef.current) return;
    const key = HISTORY_PREFIX + addressRef.current;
    const id = window.setTimeout(() => {
      const keep = state.chats.filter((m) => m.scope === "server" || m.scope === "channel")
        .slice(-HISTORY_LIMIT).map((m) => ({ ...m, hist: undefined }));
      save(key, keep);
    }, 600);
    return () => window.clearTimeout(id);
  }, [state.chats, state.conn]);

  // Tell the user about unread messages while the window is in the background.
  useEffect(() => {
    const n = Object.values(state.unread).reduce((a, b) => a + b, 0) + state.pokes.filter((p) => !p.read).length;
    document.title = n > 0 ? `(${n}) Quorum` : "Quorum";
  }, [state.unread, state.pokes]);

  const refreshDevices = useCallback(() => {
    withApi(async (api) => setDevices(await api.listAudioDevices()));
  }, [withApi]);
  useEffect(() => { refreshDevices(); }, [refreshDevices]);

  // Re-apply remembered per-user volumes when people appear.
  const appliedRef = useRef<Map<number, string>>(new Map());
  useEffect(() => {
    if (!state.snap) { appliedRef.current.clear(); return; }
    for (const c of state.snap.clients) {
      if (c.id === state.snap.ownId) continue;
      if (appliedRef.current.get(c.id) === c.name) continue;
      appliedRef.current.set(c.id, c.name);
      const v = volumesRef.current[c.name];
      if (v !== undefined && v !== 1) withApi((api) => api.setUserVolume(c.id, v));
    }
  }, [state.snap, withApi]);

  const actions = useMemo<Ctx["actions"]>(() => ({
    connect(p, bookmarkId = null) {
      dispatch({ t: "bookmark", id: bookmarkId });
      dispatch({ t: "tab", tab: "channel" });
      addressRef.current = p.address.trim().toLowerCase();
      setServerAddress(p.address.trim());
      dispatch({ t: "history", msgs: loadList<ChatMessage>(HISTORY_PREFIX + addressRef.current) });
      withApi((api) => api.connect({ ...p, nickname: p.nickname || settings.nickname, identity: p.identity || settings.identity || "default", registerEvents: false }));
    },
    connectBookmark(b) {
      actions.connect(
        { address: b.address, nickname: settings.nickname, serverPassword: b.serverPassword, channel: b.channel, identity: b.identity },
        b.id,
      );
    },
    disconnect() { withApi((api) => api.disconnect()); },
    joinChannel(id, password, clientId) { withApi((api) => api.moveToChannel(id, password, clientId)); },
    setAvatar(name, dataUrl) {
      setAvatars((a) => {
        const next = { ...a };
        if (dataUrl) next[name] = dataUrl; else delete next[name];
        save(AVATARS_KEY, next);
        return next;
      });
    },
    send(target, text) { withApi((api) => api.sendMessage(target, text)); },
    toggleInputMute() {
      const next = !inputMutedRef.current;
      inputMutedRef.current = next;
      setInputMutedState(next);
      if (!next && outputMutedRef.current) {
        outputMutedRef.current = false;
        mutedBeforeDeafenRef.current = false;
        setOutputMutedState(false);
        sfx("undeafen");
      } else {
        sfx(next ? "mute" : "unmute");
      }
      withApi((api) => api.setInputMuted(next));
    },
    toggleOutputMute() {
      const next = !outputMutedRef.current;
      if (next) {
        mutedBeforeDeafenRef.current = inputMutedRef.current;
        outputMutedRef.current = true;
        inputMutedRef.current = true;
        setOutputMutedState(true);
        setInputMutedState(true);
        sfx("deafen");
      } else {
        const restoreMic = mutedBeforeDeafenRef.current;
        mutedBeforeDeafenRef.current = false;
        outputMutedRef.current = false;
        inputMutedRef.current = restoreMic;
        setOutputMutedState(false);
        setInputMutedState(restoreMic);
        sfx("undeafen");
      }
      withApi((api) => api.setOutputMuted(next));
    },
    updateSettings(patch) { setSettings((s) => ({ ...s, ...patch })); },
    saveBookmark(b) {
      setBookmarks((list) => {
        const next = list.some((x) => x.id === b.id) ? list.map((x) => (x.id === b.id ? b : x)) : [...list, b];
        save(BOOKMARKS_KEY, next);
        return next;
      });
    },
    deleteBookmark(id) {
      setBookmarks((list) => { const next = list.filter((x) => x.id !== id); save(BOOKMARKS_KEY, next); return next; });
    },
    setUserVolume(id, name, volume) {
      setVolumes((v) => { const next = { ...v, [name]: volume }; save(VOLUMES_KEY, next); return next; });
      withApi((api) => api.setUserVolume(id, volume));
    },
    setWallpaper(dataUrl) {
      setWallpaperState(dataUrl);
      try { if (dataUrl) localStorage.setItem(WALLPAPER_KEY, dataUrl); else localStorage.removeItem(WALLPAPER_KEY); } catch { /* too large for storage */ }
    },
    setBell(open) { dispatch({ t: "bell", open }); },
    previewPoke() {
      dispatch({ t: "bell", open: false });
      sfx("poke");
      dispatch({ t: "chat", msg: { id: `preview-${Date.now()}`, ts: Date.now(), scope: "poke", fromId: 0, fromName: "Preview", peerId: null, text: "This is what a poke looks like", own: false } });
    },
    clearPokes() { dispatch({ t: "clearPokes" }); },
    removePoke(id) { dispatch({ t: "removePoke", id }); },
    dismissPill() { dispatch({ t: "dismissPill" }); },
    setNickname(name) {
      withApi((api) => api.setNickname(name));
      setSettings((s) => ({ ...s, nickname: name.trim() || s.nickname }));
    },
    requestClientInfo(client) { withApi((api) => api.requestClientInfo(client)); },
    requestIcons(ids) { withApi((api) => api.requestIcons(ids)); },
    poke(client, message) { withApi((api) => api.poke(client, message)); },
    kick(client, fromServer, reason) { withApi((api) => api.kick(client, fromServer, reason)); },
    ban(client, minutes, reason) { withApi((api) => api.ban(client, minutes, reason)); },
    createChannel(c) { withApi((api) => api.createChannel(c)); },
    editChannel(c) { withApi((api) => api.editChannel(c)); },
    deleteChannel(id, force) { withApi((api) => api.deleteChannel(id, force)); },
    requestDescription(id) { withApi((api) => api.requestChannelDescription(id)); },
    groupAdd(client, group) { withApi((api) => api.groupAdd(client, group)); },
    groupRemove(client, group) { withApi((api) => api.groupRemove(client, group)); },
    toggleWhisperClient(id) {
      setWhisper((w) => ({ ...w, clients: w.clients.includes(id) ? w.clients.filter((x) => x !== id) : [...w.clients, id] }));
    },
    toggleWhisperChannel(id) {
      setWhisper((w) => ({ ...w, channels: w.channels.includes(id) ? w.channels.filter((x) => x !== id) : [...w.channels, id] }));
    },
    clearWhisper() { setWhisper({ channels: [], clients: [] }); },
    setRecording(active) { withApi((api) => api.setRecording(active)); },
    shareStart(kind, id, preset, audio) { withApi((api) => api.shareStart(kind, id, preset, audio)); },
    shareStop() { withApi((api) => api.shareStop()); },
    watchShare(clientId) { withApi((api) => api.shareWatch(clientId)); },
    stopWatching() { withApi((api) => api.shareStopWatching()); },
    dismissShare() { withApi((api) => api.shareDismiss()); },
    setShareAudio(volume, muted) { withApi((api) => api.shareSetAudio(volume, muted)); },
    setTab(tab) { dispatch({ t: "tab", tab }); },
    toast(text, tone = "error") { dispatch({ t: "toast", text, tone }); },
    openPm(id, name) { dispatch({ t: "openPm", id, name }); },
    dismissToast(id) { dispatch({ t: "dismissToast", id }); },
    refreshDevices,
    openUrl(url) { withApi((api) => api.openUrl(url)); },
    api: () => getApi(),
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }), [withApi, settings.nickname, refreshDevices, sfx]);

  const userVolume = useCallback((name: string) => volumes[name] ?? 1, [volumes]);
  const avatarOf = useCallback(
    (name: string, isOwn: boolean, uid?: string | null) => {
      // Your own picture wins, then a picture you chose for this person, then what the server has.
      if (isOwn) {
        const snap = snapRef.current;
        const ownUid = snap?.clients.find((c) => c.id === snap.ownId)?.uid;
        return settings.avatar || (uid ? serverAvatars[uid] : undefined) || (ownUid ? serverAvatars[ownUid] : undefined) || null;
      }
      return (uid ? avatars[uid] : undefined) ?? avatars[name] ?? (uid ? serverAvatars[uid] : undefined) ?? null;
    },
    [avatars, settings.avatar, serverAvatars],
  );

  const value = useMemo<Ctx>(
    () => ({ state, settings, bookmarks, devices, inputMuted, outputMuted, userVolume, avatarOf, whisper, recording, echo, share, icons, serverAddress, wallpaper, actions }),
    [state, settings, bookmarks, devices, inputMuted, outputMuted, userVolume, avatarOf, whisper, recording, echo, share, icons, serverAddress, wallpaper, actions],
  );
  return <AppContext.Provider value={value}>{children}</AppContext.Provider>;
}
