// A believable fake server for browser preview. Not used inside the Tauri app.

import type { Api } from "./api";
import type { BackendEvents, ChannelInfo, ClientInfo, ShareState, Snapshot } from "./types";

type Handler = (payload: never) => void;

export function mockApi(): Api {
  const handlers = new Map<string, Set<Handler>>();
  const emit = <K extends keyof BackendEvents>(event: K, payload: BackendEvents[K]) =>
    handlers.get(event)?.forEach((h) => h(payload as never));

  const ch = (id: number, parent: number, order: number, name: string, extra: Partial<ChannelInfo> = {}): ChannelInfo => ({
    id, parent, order, name, topic: null, hasPassword: false, isDefault: false, description: null, permanent: true, ...extra,
  });
  let share: ShareState = {
    supported: true,
    sharing: null,
    available: [{ clientId: 3, name: "Bea", title: "Level 4 - speedrun", audio: true, w: 1920, h: 1080, fps: 30, watching: false }],
    watching: null,
  };
  const channels: ChannelInfo[] = [
    ch(1, 0, 0, "[cspacer0]━━━ HANGOUT ━━━", { permanent: true }),
    ch(2, 0, 1, "Lobby", { isDefault: true, description: "[b]Welcome to Quorum![/b] A modern TeamSpeak 3 client.", topic: "Say hi or jump into a room." }),
    ch(3, 0, 2, "Music & Chill", { topic: "Late-night synthwave & lo-fi" }),
    ch(4, 0, 3, "[cspacer1]━━━ GAMING ━━━", { permanent: true }),
    ch(5, 0, 4, "Game Night", { topic: "Friday co-op · 20:00 UTC" }),
    ch(6, 5, 0, "Team Red"),
    ch(7, 5, 1, "Team Blue"),
    ch(8, 0, 5, "Private Room", { hasPassword: true }),
    ch(9, 0, 6, "AFK"),
  ];
  const cl = (id: number, channel: number, name: string, extra: Partial<ClientInfo> = {}): ClientInfo => ({
    id, channel, name, inputMuted: false, outputMuted: false, away: null, recording: false,
    dbId: id + 100, pingMs: 20 + id * 7, connectedSecs: 3600 + id * 840, lossIn: 0, lossOut: 0, ip: id === 1 ? "203.0.113.7" : null, uid: `uid${id}AAAA==`, serverGroups: id === 2 ? [6] : id === 1 ? [6] : [7], talkPower: 50, prioritySpeaker: false, description: "", ...extra,
  });
  const clients: ClientInfo[] = [
    cl(1, 2, "Kourosh"),
    cl(2, 2, "mira", { description: "Host & speedrunner" }),
    cl(3, 6, "Bastien"),
    cl(4, 6, "kestrel", { inputMuted: true }),
    cl(5, 7, "Noor"),
    cl(6, 3, "tape_deck", { outputMuted: true, inputMuted: true }),
    cl(7, 9, "oskar", { away: "back in 20" }),
  ];

  const mockAvatars: Record<string, string> = (() => {
    const svg = (body: string) =>
      `data:image/svg+xml;utf8,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128">${body}</svg>`)}`;
    return {
      // Kourosh — midnight indigo dusk with geometric headphones silhouette
      "uid1AAAA==": svg(
        `<defs><linearGradient id="g1" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#3b82f6"/><stop offset="100%" stop-color="#1e1b4b"/></linearGradient></defs>` +
        `<rect width="128" height="128" fill="url(#g1)"/>` +
        `<circle cx="64" cy="52" r="22" fill="#f1d3b3"/>` +
        `<path d="M24 128c4-28 20-42 40-42s36 14 40 42z" fill="#0f172a"/>` +
        `<path d="M40 50c2-18 14-26 24-26s22 8 24 26c-8-7-16-9-24-9s-16 2-24 9z" fill="#1e293b"/>` +
        `<path d="M38 54a26 26 0 0 1 52 0" fill="none" stroke="#93c5fd" stroke-width="6" stroke-linecap="round"/>` +
        `<rect x="33" y="49" width="11" height="21" rx="5" fill="#60a5fa"/><rect x="84" y="49" width="11" height="21" rx="5" fill="#60a5fa"/>`
      ),
      // mira — warm coral/rose sunset portrait
      "uid2AAAA==": svg(
        `<defs><linearGradient id="g2" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#fb7185"/><stop offset="100%" stop-color="#f59e0b"/></linearGradient></defs>` +
        `<rect width="128" height="128" fill="url(#g2)"/>` +
        `<circle cx="96" cy="28" r="22" fill="#fde68a" opacity="0.5"/>` +
        `<path d="M34 52c0-20 13-32 30-32s30 12 30 32v28H34z" fill="#3b1d2a"/>` +
        `<circle cx="64" cy="52" r="21" fill="#f6d5b8"/>` +
        `<path d="M24 128c5-27 20-40 40-40s35 13 40 40z" fill="#881337"/>` +
        `<path d="M43 46c7-11 22-14 42-6-6-11-16-16-27-16-10 0-17 7-15 22z" fill="#3b1d2a"/>` +
        `<circle cx="56" cy="53" r="2.2" fill="#3b1d2a"/><circle cx="72" cy="53" r="2.2" fill="#3b1d2a"/>` +
        `<path d="M58 62c3 3 9 3 12 0" fill="none" stroke="#9f1239" stroke-width="2.5" stroke-linecap="round"/>`
      ),
      // Bastien — emerald forest & warm hoodie
      "uid3AAAA==": svg(
        `<defs><linearGradient id="g3" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#10b981"/><stop offset="100%" stop-color="#064e3b"/></linearGradient></defs>` +
        `<rect width="128" height="128" fill="url(#g3)"/>` +
        `<circle cx="64" cy="52" r="22" fill="#e6be98"/>` +
        `<path d="M42 46c4-16 14-23 24-22 10 1 19 8 20 22-6-8-14-12-22-12s-16 4-22 12z" fill="#451a03"/>` +
        `<path d="M22 128c4-30 21-44 42-44s38 14 42 44z" fill="#065f46"/>` +
        `<path d="M50 86l14 14 14-14" fill="none" stroke="#a7f3d0" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/>` +
        `<rect x="52" y="49" width="10" height="6" rx="2" fill="none" stroke="#1f2937" stroke-width="2.2"/>` +
        `<rect x="66" y="49" width="10" height="6" rx="2" fill="none" stroke="#1f2937" stroke-width="2.2"/>` +
        `<line x1="62" y1="52" x2="66" y2="52" stroke="#1f2937" stroke-width="2.2"/>`
      ),
      // kestrel — slate sky with stylized falcon/wing emblem
      "uid4AAAA==": svg(
        `<defs><linearGradient id="g4" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#38bdf8"/><stop offset="100%" stop-color="#334155"/></linearGradient></defs>` +
        `<rect width="128" height="128" fill="url(#g4)"/>` +
        `<circle cx="64" cy="64" r="38" fill="#0f172a" opacity="0.3"/>` +
        `<path d="M26 78c18-10 34-26 42-44 6 14 18 22 34 22-14 6-22 14-28 24 8 2 14 6 18 12-16-4-30 0-42 8-4-12-12-18-24-22z" fill="#f8fafc"/>` +
        `<circle cx="68" cy="52" r="3" fill="#0f172a"/>`
      ),
      // Noor — soft violet/lavender twilight portrait
      "uid5AAAA==": svg(
        `<defs><linearGradient id="g5" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#a78bfa"/><stop offset="100%" stop-color="#4c1d95"/></linearGradient></defs>` +
        `<rect width="128" height="128" fill="url(#g5)"/>` +
        `<circle cx="30" cy="30" r="3" fill="#ede9fe"/><circle cx="98" cy="24" r="2.2" fill="#ede9fe"/><circle cx="104" cy="50" r="2" fill="#ddd6fe"/>` +
        `<path d="M36 52c0-20 12-33 28-33s28 13 28 33v32H36z" fill="#1e1b4b"/>` +
        `<circle cx="64" cy="53" r="20" fill="#eab996"/>` +
        `<path d="M24 128c5-27 20-40 40-40s35 13 40 40z" fill="#5b21b6"/>` +
        `<path d="M44 47c9-8 25-9 40 0-4-11-12-17-20-17s-16 6-20 17z" fill="#1e1b4b"/>` +
        `<circle cx="57" cy="54" r="2.1" fill="#1e1b4b"/><circle cx="71" cy="54" r="2.1" fill="#1e1b4b"/>` +
        `<path d="M58 62c3 2.8 9 2.8 12 0" fill="none" stroke="#6d28d9" stroke-width="2.4" stroke-linecap="round"/>`
      ),
      // tape_deck — retro synthwave cassette illustration
      "uid6AAAA==": svg(
        `<defs><linearGradient id="g6" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#ec4899"/><stop offset="100%" stop-color="#4338ca"/></linearGradient></defs>` +
        `<rect width="128" height="128" fill="url(#g6)"/>` +
        `<rect x="18" y="34" width="92" height="60" rx="8" fill="#18181b" stroke="#f472b6" stroke-width="3"/>` +
        `<rect x="28" y="44" width="72" height="28" rx="4" fill="#27272a"/>` +
        `<circle cx="46" cy="58" r="9" fill="#f8fafc"/><circle cx="46" cy="58" r="4" fill="#18181b"/>` +
        `<circle cx="82" cy="58" r="9" fill="#f8fafc"/><circle cx="82" cy="58" r="4" fill="#18181b"/>` +
        `<rect x="57" y="54" width="14" height="8" rx="2" fill="#f472b6"/>` +
        `<path d="M34 94l6-10h48l6 10z" fill="#3f3f46"/>`
      ),
      // oskar — warm amber coffee & mountain minimal badge
      "uid7AAAA==": svg(
        `<defs><linearGradient id="g7" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#fbbf24"/><stop offset="100%" stop-color="#b45309"/></linearGradient></defs>` +
        `<rect width="128" height="128" fill="url(#g7)"/>` +
        `<circle cx="88" cy="36" r="14" fill="#fef3c7" opacity="0.8"/>` +
        `<path d="M0 98l42-40 28 28 20-18 38 30v30H0z" fill="#78350f"/>` +
        `<path d="M0 110l36-26 30 22 24-16 38 20v18H0z" fill="#451a03"/>`
      ),
    };
  })();

  let timer: number | undefined;
  let identities = ["default"];
  let msgId = 0;

  const snapshot = (): Snapshot => ({
    serverName: "Quorum Demo Server",
    ownId: 1,
    ownChannel: clients[0].channel,
    channels,
    clients: clients.map((c) => ({ ...c })),
    serverGroups: [
      { id: 6, name: "Server Admin", sortId: 1, icon: 111111 },
      { id: 7, name: "Member", sortId: 2, icon: 222222 },
      { id: 8, name: "Guest", sortId: 3, icon: 0 },
    ],
  });

  const say = (scope: "channel" | "server", fromId: number, text: string, own = false, minsAgo = 0) => {
    const from = clients.find((c) => c.id === fromId)!;
    emit("chat", {
      id: `mock${++msgId}`, ts: Date.now() - minsAgo * 60_000, scope, fromId, fromName: from.name,
      peerId: null, text, own,
    });
  };

  return {
    async connect() {
      emit("status", { state: "connecting", message: null });
      setTimeout(() => {
        emit("status", { state: "connected", message: null });
        emit("snapshot", snapshot());
        for (const [uid, dataUrl] of Object.entries(mockAvatars)) {
          emit("avatar", { uid, hash: "mock", dataUrl });
        }
        // Seed rich sample chat history so every style & feature looks great in screenshots.
        say("server", 2, "Welcome to **Quorum** — modern TeamSpeak 3 client with clean UI, voice overlay, P2P screensharing, and chat media.", false, 18);
        say("channel", 2, "Hey @Kourosh! Ready for game night? :rocket:", false, 9);
        say("channel", 1, "[quote=mira]Hey @Kourosh! Ready for game night? :rocket:[/quote]Yep, just wrapped up the new overlay fix :fire:", true, 8);
        say("channel", 3, "I'll share my screen in a minute — checking `1080p60` through the relay.\n```ts\nconst status = \"connected\";\nconsole.log(status);\n```", false, 6);
        say("channel", 5, "Also test this spoiler: ||level 4 shortcut is behind the waterfall|| :eyes:", false, 4);
        say("channel", 2, "🔥🔥🔥", false, 2);
        emit("history", { id: 1, ts: Date.now() - 12 * 60_000, kind: "join", clientId: 2, name: "mira", uid: "uid2AAAA==", from: null, to: "Lobby", by: null, reason: null, banSecs: null, own: false, mine: true });
        emit("history", { id: 2, ts: Date.now() - 10 * 60_000, kind: "switch", clientId: 3, name: "Bastien", uid: "uid3AAAA==", from: "Lobby", to: "Team Red", by: null, reason: null, banSecs: null, own: false, mine: false });
        emit("history", { id: 3, ts: Date.now() - 5 * 60_000, kind: "moved", clientId: 5, name: "Noor", uid: "uid5AAAA==", from: "Lobby", to: "Team Blue", by: "mira", reason: null, banSecs: null, own: false, mine: false });
        emit("talking", { clientId: 2, talking: true });
        setTimeout(() => emit("chat", { id: `mock${++msgId}`, ts: Date.now(), scope: "poke", fromId: 2, fromName: "mira", peerId: null, text: "wake up, game night!", own: false }), 2500);
        let flip = 1;
        timer = window.setInterval(() => {
          const speakers = [2, 3, 5];
          const id = speakers[flip++ % speakers.length];
          emit("talking", { clientId: id, talking: true });
          setTimeout(() => emit("talking", { clientId: id, talking: false }), 1600);
        }, 2800);
      }, 250);
    },
    async disconnect() {
      window.clearInterval(timer);
      emit("status", { state: "disconnected", message: null });
    },
    async sendMessage(target, text) {
      emit("chat", {
        id: `mock${++msgId}`, ts: Date.now(),
        scope: target.kind === "client" ? "private" : target.kind,
        fromId: 1, fromName: "You", peerId: target.kind === "client" ? target.id : null, text, own: true,
      });
    },
    async moveToChannel(id, _pw, clientId) {
      const who = clients.find((c) => c.id === (clientId ?? 1));
      if (who) who.channel = id;
      emit("snapshot", snapshot());
    },
    async setAway(message) { clients[0].away = message; emit("snapshot", snapshot()); },
    async setInputMuted(muted) { clients[0].inputMuted = muted; emit("snapshot", snapshot()); },
    async setOutputMuted(muted) { clients[0].outputMuted = muted; emit("snapshot", snapshot()); },
    async setVoiceSettings() {},
    async setUserVolume() {},
    async listAudioDevices() {
      return { inputs: ["Built-in Microphone", "USB Headset Mic"], outputs: ["Built-in Speakers", "USB Headset"] };
    },
    async setAudioDevices() {},
    async getInputLevel() { return [Math.max(0, Math.sin(Date.now() / 300) * 0.12 + 0.08), false]; },
    async requestClientInfo(id) {
      if (id !== 1) return;
      const t = Date.now() / 1000;
      const me = clients[0];
      me.pingMs = Math.round(38 + Math.sin(t / 7) * 14 + Math.random() * 8);
      me.lossIn = Math.max(0, Math.sin(t / 19) * 2.2 + (Math.random() < 0.1 ? 3 : 0));
      me.lossOut = Math.max(0, Math.cos(t / 23) * 1.5 + (Math.random() < 0.06 ? 4 : 0));
      emit("snapshot", snapshot());
    },
    async setNickname(name) { clients[0].name = name; emit("snapshot", snapshot()); },
    async requestIcons(ids) {
      for (const id of ids) {
        const hue = (id * 37) % 360;
        const svg = `<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16'><rect width='16' height='16' rx='4' fill='hsl(${hue} 70% 55%)'/><path d='M8 3l1.5 3.2 3.5.4-2.6 2.4.7 3.5L8 10.7 4.9 12.5l.7-3.5L3 6.6l3.5-.4z' fill='white'/></svg>`;
        setTimeout(() => emit("icon", { id, dataUrl: `data:image/svg+xml;utf8,${encodeURIComponent(svg)}` }), 400);
      }
    },
    async setAvatar() {},
    async getLogs() { return ["12:00:01 INFO  quorum: register textserver: ok", "12:00:01 INFO  quorum: register textchannel: ok", "12:00:09 INFO  quorum: chat message received: scope=channel from=mira"]; },
    async clearLogs() {},
    async setHotkeys() {},
    async poke() {},
    async kick() {},
    async ban() {},
    async createChannel(c) {
      channels.push(ch(100 + channels.length, c.parent, 9, c.name, { topic: c.topic ?? null, hasPassword: !!c.password, permanent: c.permanent }));
      emit("snapshot", snapshot());
    },
    async editChannel(e) {
      const c = channels.find((x) => x.id === e.id);
      if (c) { if (e.name) c.name = e.name; if (e.topic !== undefined) c.topic = e.topic; if (e.description !== undefined) c.description = e.description; }
      emit("snapshot", snapshot());
    },
    async deleteChannel(id) {
      const i = channels.findIndex((c) => c.id === id);
      if (i >= 0) channels.splice(i, 1);
      emit("snapshot", snapshot());
    },
    async requestChannelDescription() {},
    async groupAdd(client, group) {
      const c = clients.find((x) => x.id === client);
      if (c && !c.serverGroups.includes(group)) c.serverGroups.push(group);
      emit("snapshot", snapshot());
    },
    async groupRemove(client, group) {
      const c = clients.find((x) => x.id === client);
      if (c) c.serverGroups = c.serverGroups.filter((g) => g !== group);
      emit("snapshot", snapshot());
    },
    async setWhisper() {},
    async setProcessing(_ns, _ag, echoCancellation) {
      emit("echo", { state: echoCancellation ? "system" : "off", message: null });
    },
    async setAutoReconnect() {},
    async setSubscribeAll() {},
    async listFiles() {
      return [
        { name: "maps", isDir: true, size: 0 },
        { name: "readme.txt", isDir: false, size: 1234 },
      ];
    },
    async downloadFile(_c, p) { return p; },
    async uploadFile() {},
    async deleteFile() {},
    async setRecording(active) { emit("recording", { active, folder: "Documents/Quorum recordings" }); },
    async listIdentities() { return identities.map((name) => ({ name, level: 8 })); },
    async createIdentity(name) { identities.push(name); },
    async deleteIdentity(name) { identities = identities.filter((n) => n !== name); },
    async exportIdentity() { return "{\"mock\":true}"; },
    async importIdentity(name) { identities.push(name); },
    async upgradeIdentity(_n, level) { return level; },
    async openUrl(url) { window.open(url, "_blank", "noopener"); },
    // Screensharing in the browser preview: a fake display and window, and a fake viewer list.
    async shareSources() {
      return {
        monitors: [{ id: 1, name: "Display 1", w: 2560, h: 1440 }, { id: 2, name: "Display 2", w: 1920, h: 1080 }],
        windows: [{ id: 101, title: "Game window", process: "game.exe" }, { id: 102, title: "Browser", process: "browser.exe" }],
      };
    },
    async shareStart(kind, id) {
      share = { ...share, supported: true, sharing: { title: kind === "window" ? `Window ${id}` : `Display ${id}`, audio: true, w: 1920, h: 1080, fps: 30, state: "live", message: null, viewers: [{ id: 3, name: "Bea", live: true }], maxViewers: 4 } };
      emit("share", share);
    },
    async shareStop() { share = { ...share, sharing: null }; emit("share", share); },
    async shareWatch(clientId) {
      const sharer = share.available.find((a) => a.clientId === clientId);
      share = { ...share, watching: { clientId, name: sharer?.name ?? "Someone", title: sharer?.title ?? "", state: "connecting", message: null } };
      emit("share", share);
      window.setTimeout(() => { if (share.watching) { share = { ...share, watching: { ...share.watching, state: "live" } }; emit("share", share); } }, 800);
    },
    async shareStopWatching() { share = { ...share, watching: null }; emit("share", share); },
    async shareDismiss() { share = { ...share, watching: null }; emit("share", share); },
    async shareState() { emit("share", share); },
    async shareSetAudio() {},
    async relaySet() {},
    async mediaStage(file) {
      const kind = file.type.startsWith("image/") ? "image" : file.type.startsWith("video/") ? "video" : file.type.startsWith("audio/") ? "audio" : "file";
      const mid = Array.from({ length: 24 }, () => Math.floor(Math.random() * 16).toString(16)).join("");
      return { mid, name: file.name || "file", size: file.size, kind, durMs: 0, path: URL.createObjectURL(file) };
    },
    async mediaFetch(mid, _peer, size) {
      emit("media", { mid, state: "start", done: 0, total: size });
      setTimeout(() => emit("media", { mid, state: "error", message: "Preview mode has nobody to fetch files from." }), 600);
    },
    async mediaCancel() {},
    async mediaResolve() { return null; },
    async mediaSave() { return "C:\\Users\\you\\Downloads\\file (preview)"; },
    async voiceStart() { throw new Error("Voice messages need the desktop app."); },
    async voiceStop() { return null; },
    async ts3SoundProbe(folder) { return { path: folder, female: false, male: false }; },
    async ts3SoundRead() { return null; },
    async relayTest() { await new Promise((r) => setTimeout(r, 600)); return { ok: true, message: "The relay works: got 203.0.113.7:51234 in 240 ms. (preview)" }; },
    async on(event, cb) {
      const set = handlers.get(event) ?? new Set<Handler>();
      set.add(cb as Handler);
      handlers.set(event, set);
      return () => { set.delete(cb as Handler); };
    },
  };
}
