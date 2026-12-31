// UI sounds: synthesized packs (Classic, Arcade) plus optional local TeamSpeak 3 voice packs
// loaded directly from the user's own TeamSpeak 3 installation folder (no copyrighted assets bundled).

import { getApi } from "./api";

export type SoundName =
  | "join" | "leave" | "userConnected" | "userDisconnected"
  | "userMovedIn" | "userMovedOut" | "userKickedIn" | "userKickedOut" | "userKickedServer" | "userBanned"
  | "message" | "pm" | "poke" | "mute" | "unmute" | "deafen" | "undeafen"
  | "away" | "back" | "connect" | "disconnect" | "connectionLost" | "switch" | "moved" | "kick" | "kickChannel" | "ban" | "timeout";

export type SoundPack = "classic" | "arcade" | "ts3-female" | "ts3-male";
export type Ts3SoundPack = "ts3-female" | "ts3-male";

export function isTs3Pack(pack: SoundPack): pack is Ts3SoundPack {
  return pack === "ts3-female" || pack === "ts3-male";
}

export const SOUND_PACKS: Array<{ id: SoundPack; label: string; hint: string }> = [
  { id: "classic", label: "Classic", hint: "Soft, rounded tones" },
  { id: "arcade", label: "Arcade", hint: "Chiptune blips and noise hits" },
  { id: "ts3-female", label: "TeamSpeak Female", hint: "Uses your local TS3 installation" },
  { id: "ts3-male", label: "TeamSpeak Male", hint: "Uses your local TS3 installation" },
];

/** One note or noise burst. `t` is the start offset and `d` the length, both in seconds. */
interface Voice {
  f?: number;                // frequency in Hz (omit for noise)
  to?: number;               // slide to this frequency over the note
  t: number;
  d: number;
  v?: number;                // loudness relative to the pack (default 1)
  w?: OscillatorType;
  noise?: boolean;
  hp?: number;               // noise high-pass cutoff in Hz
  lp?: number;               // noise low-pass cutoff in Hz
  a?: number;                // attack time in seconds (default 0.012); longer is softer
}

const CLASSIC_JOIN: Voice[] = [{ f: 587, t: 0, d: 0.11 }, { f: 880, t: 0.09, d: 0.16 }];
const CLASSIC_LEAVE: Voice[] = [{ f: 659, t: 0, d: 0.11 }, { f: 440, t: 0.09, d: 0.16 }];
const CLASSIC_MUTE: Voice[] = [{ f: 392, t: 0, d: 0.1 }, { f: 294, t: 0.08, d: 0.12 }];
const CLASSIC_UNMUTE: Voice[] = [{ f: 294, t: 0, d: 0.1 }, { f: 392, t: 0.08, d: 0.12 }];
const CLASSIC_DISCONNECT: Voice[] = [{ f: 784, t: 0, d: 0.12 }, { f: 587, t: 0.1, d: 0.12 }, { f: 440, t: 0.2, d: 0.22 }];
const CLASSIC_SWITCH: Voice[] = [{ f: 523, t: 0, d: 0.07 }, { f: 698, t: 0.06, d: 0.1 }];
const CLASSIC_KICK: Voice[] = [
  { f: 330, to: 110, t: 0, d: 0.22, w: "sawtooth", v: 0.5 },
  { f: 660, to: 220, t: 0, d: 0.22, w: "triangle" },
];
const CLASSIC_BAN: Voice[] = [
  { f: 220, to: 70, t: 0, d: 0.22, w: "sawtooth", v: 0.55 },
  { f: 440, to: 140, t: 0, d: 0.22, w: "triangle" },
  { f: 196, to: 55, t: 0.22, d: 0.45, w: "sawtooth", v: 0.55 },
  { f: 98, to: 45, t: 0.22, d: 0.45 },
];

const CLASSIC: Partial<Record<SoundName, Voice[]>> = {
  join: CLASSIC_JOIN,
  userConnected: CLASSIC_JOIN,
  userMovedIn: CLASSIC_JOIN,
  userKickedIn: CLASSIC_JOIN,
  leave: CLASSIC_LEAVE,
  userDisconnected: CLASSIC_LEAVE,
  userMovedOut: CLASSIC_LEAVE,
  userKickedOut: CLASSIC_KICK,
  userKickedServer: CLASSIC_KICK,
  userBanned: CLASSIC_BAN,
  message: [{ f: 784, t: 0, d: 0.09, w: "triangle" }],
  // Private message: two soft, rounded sine notes with a gentle attack.
  pm: [{ f: 659, t: 0, d: 0.24, a: 0.03 }, { f: 880, t: 0.13, d: 0.34, a: 0.035, v: 0.85 }],
  // Poke: unmistakable urgent double-ping chime ("da-DING, da-DING!") with bright overtones that cuts through voice chat.
  poke: [
    { f: 880, t: 0, d: 0.13, w: "triangle", a: 0.002, v: 0.95 },
    { f: 1760, t: 0, d: 0.11, a: 0.002, v: 0.45 },
    { f: 1319, t: 0.085, d: 0.17, w: "triangle", a: 0.002, v: 1.0 },
    { f: 2637, t: 0.085, d: 0.13, a: 0.002, v: 0.36 },
    { f: 880, t: 0.24, d: 0.13, w: "triangle", a: 0.002, v: 0.95 },
    { f: 1760, t: 0.24, d: 0.11, a: 0.002, v: 0.45 },
    { f: 1319, t: 0.325, d: 0.22, w: "triangle", a: 0.002, v: 1.0 },
    { f: 1760, t: 0.325, d: 0.48, a: 0.002, v: 0.85 },
    { f: 2637, t: 0.325, d: 0.34, a: 0.002, v: 0.38 },
  ],
  mute: CLASSIC_MUTE,
  unmute: CLASSIC_UNMUTE,
  deafen: CLASSIC_MUTE,
  undeafen: CLASSIC_UNMUTE,
  connect: [{ f: 523, t: 0, d: 0.12 }, { f: 659, t: 0.1, d: 0.12 }, { f: 784, t: 0.2, d: 0.2 }],
  disconnect: CLASSIC_DISCONNECT,
  connectionLost: CLASSIC_DISCONNECT,
  switch: CLASSIC_SWITCH,
  moved: CLASSIC_SWITCH,
  kick: CLASSIC_KICK,
  kickChannel: CLASSIC_KICK,
  ban: CLASSIC_BAN,
  // Someone's connection died: a drooping buzz with static crackles.
  timeout: [
    { f: 360, to: 70, t: 0, d: 0.55, w: "sawtooth", v: 0.28, a: 0.03 },
    { f: 355, to: 66, t: 0, d: 0.55, w: "square", v: 0.12, a: 0.03 },
    { noise: true, hp: 2500, t: 0.12, d: 0.035, v: 0.55, a: 0.002 },
    { noise: true, hp: 2500, t: 0.26, d: 0.035, v: 0.5, a: 0.002 },
    { noise: true, hp: 2500, t: 0.4, d: 0.04, v: 0.45, a: 0.002 },
    { f: 90, t: 0.5, d: 0.2, v: 0.5, a: 0.01 },
  ],
};

// Square waves carry far more energy than sines, so this pack uses smaller per-voice levels.
const Q = 0.45;
const ARCADE_JOIN: Voice[] = [523, 659, 784, 1047].map((f, i) => ({ f, t: i * 0.05, d: 0.07, w: "square" as const, v: Q }));
const ARCADE_LEAVE: Voice[] = [784, 659, 523, 392].map((f, i) => ({ f, t: i * 0.05, d: 0.07, w: "square" as const, v: Q }));
const ARCADE_MUTE: Voice[] = [{ f: 880, to: 330, t: 0, d: 0.13, w: "square", v: Q }];
const ARCADE_UNMUTE: Voice[] = [{ f: 330, to: 880, t: 0, d: 0.13, w: "square", v: Q }];
const ARCADE_DISCONNECT: Voice[] = [
  ...[784, 659, 523, 392, 262].map((f, i) => ({ f, t: i * 0.07, d: 0.09, w: "square" as const, v: Q })),
  { noise: true, hp: 1800, t: 0.3, d: 0.18, v: 0.35 },
];
const ARCADE_SWITCH: Voice[] = [{ f: 988, t: 0, d: 0.04, w: "square", v: Q }, { f: 1319, t: 0.05, d: 0.07, w: "square", v: Q }];
const ARCADE_KICK: Voice[] = [
  { noise: true, hp: 1200, t: 0, d: 0.12, v: 0.7 },
  { f: 440, to: 110, t: 0, d: 0.24, w: "square", v: Q },
];
const ARCADE_BAN: Voice[] = [
  { noise: true, hp: 600, t: 0, d: 0.3, v: 0.8 },
  { f: 330, to: 60, t: 0, d: 0.3, w: "square", v: Q },
  { f: 220, to: 45, t: 0.3, d: 0.5, w: "square", v: Q },
  { noise: true, hp: 400, t: 0.3, d: 0.25, v: 0.6 },
];

const ARCADE: Partial<Record<SoundName, Voice[]>> = {
  join: ARCADE_JOIN,
  userConnected: ARCADE_JOIN,
  userMovedIn: ARCADE_JOIN,
  userKickedIn: ARCADE_JOIN,
  leave: ARCADE_LEAVE,
  userDisconnected: ARCADE_LEAVE,
  userMovedOut: ARCADE_LEAVE,
  userKickedOut: ARCADE_KICK,
  userKickedServer: ARCADE_KICK,
  userBanned: ARCADE_BAN,
  message: [{ f: 1568, t: 0, d: 0.05, w: "square", v: Q }],
  pm: [{ f: 1319, t: 0, d: 0.05, w: "square", v: Q }, { f: 1760, t: 0.07, d: 0.09, w: "square", v: Q }],
  poke: [
    { f: 880, t: 0, d: 0.06, w: "square", v: Q * 1.15 },
    { f: 1319, t: 0.07, d: 0.08, w: "square", v: Q * 1.15 },
    { f: 880, t: 0.21, d: 0.06, w: "square", v: Q * 1.15 },
    { f: 1319, t: 0.28, d: 0.07, w: "square", v: Q * 1.15 },
    { f: 1760, t: 0.36, d: 0.14, w: "square", v: Q * 1.15 },
  ],
  mute: ARCADE_MUTE,
  unmute: ARCADE_UNMUTE,
  deafen: ARCADE_MUTE,
  undeafen: ARCADE_UNMUTE,
  connect: [523, 659, 784, 1047, 1319].map((f, i) => ({ f, t: i * 0.06, d: 0.09, w: "square" as const, v: Q })),
  disconnect: ARCADE_DISCONNECT,
  connectionLost: ARCADE_DISCONNECT,
  switch: ARCADE_SWITCH,
  moved: ARCADE_SWITCH,
  kick: ARCADE_KICK,
  kickChannel: ARCADE_KICK,
  timeout: [
    ...[880, 740, 600, 440, 300, 180].map((f, i) => ({ f, t: i * 0.06, d: 0.05, w: "square" as const, v: Q })),
    { noise: true, hp: 1500, t: 0.1, d: 0.35, v: 0.4 },
  ],
  ban: ARCADE_BAN,
};

function ts3Map(hasChatInbound: boolean): Partial<Record<SoundName, string>> {
  const m: Partial<Record<SoundName, string>> = {
    connect: "connected.wav",
    disconnect: "disconnected.wav",
    connectionLost: "connection_lost.wav",
    switch: "channel_switched.wav",
    moved: "you_were_moved.wav",
    join: "neutral_switched_tocurrentchannel.wav",
    leave: "neutral_switched_awayfromcurrentchannel.wav",
    userConnected: "neutral_connection_connected_currentchannel.wav",
    userDisconnected: "neutral_connection_disconnected_currentchannel.wav",
    userMovedIn: "neutral_moved_tocurrentchannel.wav",
    userMovedOut: "neutral_moved_awayfromcurrentchannel.wav",
    userKickedIn: "neutral_kicked_channel_tocurrentchannel.wav",
    userKickedOut: "neutral_kicked_channel_awayfromcurrentchannel.wav",
    userKickedServer: "neutral_kicked_server_currentchannel.wav",
    userBanned: "neutral_banned_server_currentchannel.wav",
    timeout: "neutral_connection_connectionlost_currentchannel.wav",
    poke: "you_were_poked.wav",
    mute: "mic_muted.wav",
    unmute: "mic_activated.wav",
    deafen: "sound_muted.wav",
    undeafen: "sound_resumed.wav",
    away: "away_activated.wav",
    back: "away_deactivated.wav",
    kick: "you_kicked_server.wav",
    kickChannel: "you_kicked_channel.wav",
    ban: "you_were_banned.wav",
  };
  if (hasChatInbound) {
    m.message = "chat_message_inbound.wav";
    m.pm = "chat_message_inbound.wav";
  }
  return m;
}

const WAV_PACKS: Partial<Record<Ts3SoundPack, Partial<Record<SoundName, string>>>> = {
  "ts3-female": ts3Map(true),
  "ts3-male": ts3Map(false),
};

const SYNTH_PACKS: Partial<Record<SoundPack, Partial<Record<SoundName, Voice[]>>>> = {
  classic: CLASSIC,
  arcade: ARCADE,
};

/** Overall loudness before the slider. Roughly 2.3x what the sounds used to be, so they stay audible over a game. */
const BASE_LEVEL = 0.42;

let ctx: AudioContext | null = null;
let out: AudioNode | null = null;
let noiseBuf: AudioBuffer | null = null;
const decoded = new Map<string, Promise<AudioBuffer | null>>();
let activeClip: AudioBufferSourceNode | null = null;

/** A fast limiter in front of the speakers: louder sounds, but overlapping notes can't clip. */
function output(c: AudioContext): AudioNode {
  if (out) return out;
  const comp = c.createDynamicsCompressor();
  comp.threshold.value = -12;
  comp.knee.value = 4;
  comp.ratio.value = 14;
  comp.attack.value = 0.002;
  comp.release.value = 0.12;
  comp.connect(c.destination);
  out = comp;
  return out;
}

function noiseBuffer(c: AudioContext): AudioBuffer {
  if (noiseBuf) return noiseBuf;
  const len = Math.floor(c.sampleRate * 0.6);
  const buf = c.createBuffer(1, len, c.sampleRate);
  const data = buf.getChannelData(0);
  for (let i = 0; i < len; i++) data[i] = Math.random() * 2 - 1;
  noiseBuf = buf;
  return buf;
}

export function clearSoundCache() {
  decoded.clear();
}

function loadBuffer(c: AudioContext, ts3Path: string, pack: Ts3SoundPack, filename: string): Promise<AudioBuffer | null> {
  const key = `${ts3Path}|${pack}|${filename}`;
  let p = decoded.get(key);
  if (!p) {
    p = getApi()
      .then((api) => api.ts3SoundRead(ts3Path, pack, filename))
      .then((raw) => (raw ? c.decodeAudioData(raw) : null))
      .catch(() => null);
    decoded.set(key, p);
  }
  return p;
}

function play(c: AudioContext, v: Voice, level: number) {
  const dest = output(c);
  const gain = c.createGain();
  const t0 = c.currentTime + v.t;
  const peak = Math.max(level * (v.v ?? 1), 0.0002);
  gain.gain.setValueAtTime(0.0001, t0);
  gain.gain.exponentialRampToValueAtTime(peak, t0 + (v.a ?? 0.012));
  gain.gain.exponentialRampToValueAtTime(0.0001, t0 + v.d);

  if (v.noise) {
    const src = c.createBufferSource();
    src.buffer = noiseBuffer(c);
    const hp = c.createBiquadFilter();
    hp.type = "highpass";
    hp.frequency.value = v.hp ?? 800;
    if (v.lp) {
      const lp = c.createBiquadFilter();
      lp.type = "lowpass";
      lp.frequency.value = v.lp;
      src.connect(hp).connect(lp).connect(gain).connect(dest);
    } else {
      src.connect(hp).connect(gain).connect(dest);
    }
    src.start(t0);
    src.stop(t0 + v.d + 0.02);
    return;
  }

  const osc = c.createOscillator();
  osc.type = v.w ?? "sine";
  osc.frequency.setValueAtTime(v.f ?? 440, t0);
  if (v.to) osc.frequency.exponentialRampToValueAtTime(Math.max(v.to, 1), t0 + v.d);
  osc.connect(gain).connect(dest);
  osc.start(t0);
  osc.stop(t0 + v.d + 0.02);
}

function playSynth(audio: AudioContext, name: SoundName, volume: number, pack: SoundPack) {
  const level = Math.min(1, Math.max(0, volume)) * BASE_LEVEL;
  const voices = (SYNTH_PACKS[pack] ?? CLASSIC)[name];
  if (!voices) return;
  for (const v of voices) play(audio, v, level);
}

export function playSound(name: SoundName, volume: number, pack: SoundPack = "classic", ts3Path = "") {
  try {
    ctx ??= new AudioContext();
    const audio = ctx;
    const filename = isTs3Pack(pack) ? WAV_PACKS[pack]?.[name] : undefined;
    const run = () => {
      if (isTs3Pack(pack) && filename && ts3Path.trim()) {
        void loadBuffer(audio, ts3Path.trim(), pack, filename).then((buf) => {
          if (!buf) {
            playSynth(audio, name, volume, "classic");
            return;
          }
          try { activeClip?.stop(); } catch { /* already ended */ }
          const src = audio.createBufferSource();
          src.buffer = buf;
          const gain = audio.createGain();
          gain.gain.value = Math.min(1.2, Math.max(0, volume) * 0.95);
          src.connect(gain).connect(output(audio));
          activeClip = src;
          src.onended = () => { if (activeClip === src) activeClip = null; };
          src.start();
        });
        return;
      }
      playSynth(audio, name, volume, isTs3Pack(pack) ? "classic" : pack);
    };
    if (audio.state === "suspended") {
      void audio.resume().then(run).catch(() => {});
    } else {
      run();
    }
  } catch {
    /* audio may be unavailable; sounds are optional */
  }
}
