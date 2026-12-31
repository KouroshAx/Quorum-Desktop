import { Fragment, useState, type ReactNode } from "react";
import type { ChannelInfo, ClientInfo, StatusId } from "./types";
import { EMOJI_SHORTCODES } from "./emojiData";

export interface ChannelNode {
  channel: ChannelInfo;
  children: ChannelNode[];
  clients: ClientInfo[];
}

/** TeamSpeak orders siblings as a linked list: `order` is the id of the channel above (0 = first). */
function sortSiblings(list: ChannelInfo[]): ChannelInfo[] {
  const remaining = [...list].sort((a, b) => a.id - b.id);
  const out: ChannelInfo[] = [];
  let prev = 0;
  while (remaining.length) {
    const idx = remaining.findIndex((c) => c.order === prev);
    const next = idx >= 0 ? remaining.splice(idx, 1)[0] : remaining.shift()!;
    out.push(next);
    prev = next.id;
  }
  return out;
}

export function buildTree(channels: ChannelInfo[], clients: ClientInfo[]): ChannelNode[] {
  const byParent = new Map<number, ChannelInfo[]>();
  for (const c of channels) {
    const list = byParent.get(c.parent) ?? [];
    list.push(c);
    byParent.set(c.parent, list);
  }
  const build = (parent: number): ChannelNode[] =>
    sortSiblings(byParent.get(parent) ?? []).map((channel) => ({
      channel,
      children: build(channel.id),
      clients: clients.filter((c) => c.channel === channel.id).sort((a, b) => a.name.localeCompare(b.name)),
    }));
  return build(0);
}

export interface Spacer {
  align: "left" | "center" | "right";
  /** `[*spacer]`: the text is repeated to fill the whole row. */
  repeat: boolean;
  text: string;
}

/**
 * TeamSpeak "spacer" channels are dividers, not rooms: `[spacer]`, `[cspacer]` (centred), `[rspacer]`
 * (right) and `[*spacer]` (text repeated to fill the row), each optionally followed by an id like `1` or `38h`.
 * Only top-level channels count, as in the official client.
 */
export function parseSpacer(name: string): Spacer | null {
  const m = /^\[(\*?)([clr]?)spacer[^\]]*\](.*)$/i.exec(name.trim());
  if (!m) return null;
  const kind = m[2].toLowerCase();
  return {
    align: kind === "c" ? "center" : kind === "r" ? "right" : "left",
    repeat: m[1] === "*",
    text: m[3].trim(),
  };
}

/**
 * A channel name for display. Many servers use `[spacerN]` names for real rooms, not just dividers, so the code
 * in front is dropped. If nothing readable follows the code, the full name is kept.
 */
export function channelLabel(name: string): string {
  const m = /^\s*\[(\*?)([clr]?)spacer[^\]]*\](.*)$/i.exec(name);
  const rest = m ? m[3].trim() : "";
  return m && /[\p{L}\p{N}]/u.test(rest) ? rest : name;
}

/** A spacer that is only decoration (lines, symbols, nothing). One with real words may be a room. */
export function isDecorativeSpacer(c: { name: string; parent: number }): boolean {
  const sp = c.parent === 0 ? parseSpacer(c.name) : null;
  return sp !== null && !/[\p{L}\p{N}]/u.test(sp.text);
}

/** Keep channels whose name matches, plus any branch that contains a match or a matching person. */
export function filterTree(nodes: ChannelNode[], q: string): ChannelNode[] {
  const out: ChannelNode[] = [];
  for (const n of nodes) {
    const kids = filterTree(n.children, q);
    const nameHit = n.channel.name.toLowerCase().includes(q);
    const people = nameHit ? n.clients : n.clients.filter((c) => c.name.toLowerCase().includes(q));
    if (nameHit || people.length > 0 || kids.length > 0) out.push({ channel: n.channel, children: kids, clients: people });
  }
  return out;
}

export function initials(name: string): string {
  const clean = name.replace(/[^\p{L}\p{N} ]/gu, "").trim();
  if (!clean) return "?";
  const parts = clean.split(/\s+/);
  return (parts.length > 1 ? parts[0][0] + parts[1][0] : clean.slice(0, 2)).toUpperCase();
}

/** Stable hue per name so avatars keep their colour across sessions. */
export function hueOf(name: string): number {
  let h = 0;
  for (let i = 0; i < name.length; i++) h = (h * 31 + name.charCodeAt(i)) % 360;
  return h;
}

export function formatTime(ts: number): string {
  return new Date(ts).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

export function dayKey(ts: number): string {
  const d = new Date(ts);
  return `${d.getFullYear()}-${d.getMonth()}-${d.getDate()}`;
}

export function formatDayDivider(ts: number): string {
  const d = new Date(ts);
  const now = new Date();
  if (dayKey(ts) === dayKey(now.getTime())) return "Today";
  const yest = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1);
  if (dayKey(ts) === dayKey(yest.getTime())) return "Yesterday";
  return d.toLocaleDateString([], { month: "long", day: "numeric", year: d.getFullYear() === now.getFullYear() ? undefined : "numeric" });
}

// --------------------------------------------------- rich chat rendering

const REPLY_RE = /^\[quote=([^\]]*)\]([\s\S]*?)\[\/quote\]\r?\n?([\s\S]*)$/i;

export interface ParsedReply {
  author: string;
  snippet: string;
  body: string;
}

export function formatReplyWire(author: string, snippet: string, body: string): string {
  const a = author.replace(/[\[\]\r\n]/g, "").trim().slice(0, 40) || "User";
  const s = snippet.replace(/\s+/g, " ").trim().slice(0, 140);
  return `[quote=${a}]${s}[/quote]\n${body}`;
}

export function parseReplyWire(text: string): ParsedReply | null {
  const m = REPLY_RE.exec(text);
  if (!m) return null;
  return { author: m[1].trim() || "User", snippet: m[2].trim(), body: m[3] };
}

/** Matches Unicode emoji sequences (extended pictographics, ZWJ sequences, keycaps, and regional flags). */
const EMOJI_SEQ_RE = /(?:\p{Regional_Indicator}{2}|[#*0-9]\uFE0F?\u20E3|\p{Extended_Pictographic}(?:\uFE0F|\p{Emoji_Modifier})?(?:\u200D\p{Extended_Pictographic}(?:\uFE0F|\p{Emoji_Modifier})?)*)/gu;

/** True when a message consists solely of 1–8 emojis (Discord-style jumbo emoji). */
export function isEmojiOnly(text: string): boolean {
  const trimmed = text.trim();
  if (!trimmed) return false;
  const matches = trimmed.match(EMOJI_SEQ_RE);
  if (!matches || matches.length === 0 || matches.length > 8) return false;
  const rest = trimmed.replace(EMOJI_SEQ_RE, "").replace(/[\s\uFE0F\u200D]/g, "");
  return rest.length === 0;
}

export function mentionsMe(text: string, ownName?: string | null): boolean {
  if (!text) return false;
  if (/(?:^|\s)@(?:everyone|here)\b/i.test(text)) return true;
  const name = ownName?.trim();
  if (!name) return false;
  const escaped = name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return new RegExp(`(?:^|\\s)@${escaped}(?=$|[\\s.,!?;:)])`, "i").test(text);
}

function Spoiler({ children }: { children: ReactNode }) {
  const [shown, setShown] = useState(false);
  return (
    <span
      className={`chat-spoiler${shown ? " open" : ""}`}
      role="button"
      tabIndex={0}
      aria-label={shown ? "Spoiler revealed" : "Reveal spoiler"}
      onClick={() => setShown((s) => !s)}
      onKeyDown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); setShown((s) => !s); } }}
    >
      <span>{children}</span>
    </span>
  );
}

function CodeBlock({ lang, code, onCopy }: { lang: string; code: string; onCopy?: (text: string) => void }) {
  const [copied, setCopied] = useState(false);
  const copy = () => {
    if (onCopy) onCopy(code);
    else void navigator.clipboard?.writeText(code).catch(() => {});
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1400);
  };
  return (
    <div className="chat-codeblock">
      <div className="chat-codeblock-head">
        <span>{lang || "code"}</span>
        <button type="button" onClick={copy}>{copied ? "Copied" : "Copy"}</button>
      </div>
      <pre><code>{code}</code></pre>
    </div>
  );
}

function safeUrl(u: string): string | null {
  return /^https?:\/\//i.test(u) ? u : null;
}

const OTHER_TAGS = /\[\/?(?:color|size|center|left|right|img|list|\*|code|quote)(?:=[^\]]*)?\]/gi;

/** Wraps emoji runs inside a plain text string in enlarged `<span className="chat-emoji">`. */
function wrapEmojis(s: string, keyPrefix: string): ReactNode[] {
  if (!s) return [];
  const out: ReactNode[] = [];
  let last = 0;
  let k = 0;
  for (const m of s.matchAll(EMOJI_SEQ_RE)) {
    const idx = m.index ?? 0;
    if (idx > last) out.push(s.slice(last, idx));
    out.push(<span key={`${keyPrefix}e${k++}`} className="chat-emoji">{m[0]}</span>);
    last = idx + m[0].length;
  }
  if (last < s.length) out.push(s.slice(last));
  return out;
}

export interface ChatRenderOpts {
  ownName?: string | null;
  clientNames?: string[];
  onCopy?: (text: string) => void;
}

const INLINE_RE = /\[url(?:=([^\]]+))?\]([\s\S]*?)\[\/url\]|(https?:\/\/[^\s<>[\]]+)|`([^`\n]+)`|\|\|([^|\n][\s\S]*?)\|\||\*\*([^\n*][\s\S]*?)\*\*|\[b\]([\s\S]*?)\[\/b\]|__([^_\n][\s\S]*?)__|\[u\]([\s\S]*?)\[\/u\]|~~([^~\n][\s\S]*?)~~|\[s\]([\s\S]*?)\[\/s\]|(?<!\*)\*([^*\n]+)\*(?!\*)|\[i\]([\s\S]*?)\[\/i\]/gi;

function renderTextWithMentions(s: string, keyPrefix: string, opts?: ChatRenderOpts): ReactNode[] {
  const cleaned = s.replace(OTHER_TAGS, "");
  if (!cleaned.includes("@")) return wrapEmojis(cleaned, keyPrefix);
  const names = (opts?.clientNames ?? []).filter(Boolean).sort((a, b) => b.length - a.length);
  const ownLower = opts?.ownName?.trim().toLowerCase() ?? "";
  const extra = names.map((n) => n.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  const mentionRe = new RegExp(`(^|\\s)(@(?:everyone|here${extra.length ? "|" + extra.join("|") : "|[\\p{L}\\p{N}_.-]{2,32}"}))(?=$|[\\s.,!?;:)])`, "giu");
  const out: ReactNode[] = [];
  let last = 0;
  let k = 0;
  for (const m of cleaned.matchAll(mentionRe)) {
    const idx = m.index ?? 0;
    const lead = m[1];
    const token = m[2];
    const start = idx + lead.length;
    if (start > last) out.push(...wrapEmojis(cleaned.slice(last, start), `${keyPrefix}t${k++}`));
    const lower = token.slice(1).toLowerCase();
    const isSelf = lower === "everyone" || lower === "here" || (!!ownLower && lower === ownLower);
    out.push(<span key={`${keyPrefix}m${k++}`} className={`chat-mention${isSelf ? " self" : ""}`}>{token}</span>);
    last = start + token.length;
  }
  if (last < cleaned.length) out.push(...wrapEmojis(cleaned.slice(last), `${keyPrefix}z`));
  return out;
}

function renderInline(text: string, openUrl: (url: string) => void, keyPrefix: string, opts?: ChatRenderOpts, depth = 0): ReactNode[] {
  if (depth > 3) return renderTextWithMentions(text, keyPrefix, opts);
  const out: ReactNode[] = [];
  let last = 0;
  let k = 0;
  for (const m of text.matchAll(INLINE_RE)) {
    const idx = m.index ?? 0;
    if (idx > last) out.push(...renderTextWithMentions(text.slice(last, idx), `${keyPrefix}p${k++}`, opts));
    const subKey = `${keyPrefix}i${k++}`;
    if (m[1] !== undefined || m[2] !== undefined || m[3] !== undefined) {
      const href = safeUrl((m[1] ?? m[2] ?? m[3] ?? "").trim());
      const label = m[1] ? m[2].replace(OTHER_TAGS, "") : (m[2] ?? m[3] ?? "");
      out.push(
        href ? (
          <a key={subKey} href={href} onClick={(e) => { e.preventDefault(); openUrl(href); }}>{label}</a>
        ) : (
          <Fragment key={subKey}>{renderTextWithMentions(label, subKey, opts)}</Fragment>
        ),
      );
    } else if (m[4] !== undefined) {
      out.push(<code key={subKey} className="chat-code">{m[4]}</code>);
    } else if (m[5] !== undefined) {
      out.push(<Spoiler key={subKey}>{renderInline(m[5], openUrl, subKey, opts, depth + 1)}</Spoiler>);
    } else if (m[6] !== undefined || m[7] !== undefined) {
      out.push(<strong key={subKey}>{renderInline(m[6] ?? m[7], openUrl, subKey, opts, depth + 1)}</strong>);
    } else if (m[8] !== undefined || m[9] !== undefined) {
      out.push(<u key={subKey}>{renderInline(m[8] ?? m[9], openUrl, subKey, opts, depth + 1)}</u>);
    } else if (m[10] !== undefined || m[11] !== undefined) {
      out.push(<s key={subKey}>{renderInline(m[10] ?? m[11], openUrl, subKey, opts, depth + 1)}</s>);
    } else if (m[12] !== undefined || m[13] !== undefined) {
      out.push(<em key={subKey}>{renderInline(m[12] ?? m[13], openUrl, subKey, opts, depth + 1)}</em>);
    }
    last = idx + m[0].length;
  }
  if (last < text.length) out.push(...renderTextWithMentions(text.slice(last), `${keyPrefix}e`, opts));
  return out;
}

function renderBlocks(text: string, openUrl: (url: string) => void, keyPrefix: string, opts?: ChatRenderOpts): ReactNode[] {
  const lines = text.split(/\r?\n/);
  const out: ReactNode[] = [];
  let i = 0;
  let k = 0;
  while (i < lines.length) {
    if (lines[i].startsWith("> ") || lines[i] === ">") {
      const quoted: string[] = [];
      while (i < lines.length && (lines[i].startsWith("> ") || lines[i] === ">")) {
        quoted.push(lines[i].replace(/^>\s?/, ""));
        i++;
      }
      out.push(
        <blockquote key={`${keyPrefix}q${k++}`} className="chat-quote">
          {renderInline(quoted.join("\n"), openUrl, `${keyPrefix}qi${k}`, opts)}
        </blockquote>,
      );
    } else {
      const plain: string[] = [];
      while (i < lines.length && !(lines[i].startsWith("> ") || lines[i] === ">")) {
        plain.push(lines[i]);
        i++;
      }
      const chunk = plain.join("\n");
      if (chunk || out.length === 0) {
        out.push(<Fragment key={`${keyPrefix}t${k++}`}>{renderInline(chunk, openUrl, `${keyPrefix}ti${k}`, opts)}</Fragment>);
      }
    }
  }
  return out;
}

const CODEBLOCK_RE = /```([a-z0-9_+-]*)\r?\n?([\s\S]*?)```/gi;

/** Render TeamSpeak chat with links, Discord Markdown (bold, italic, underline, strike, spoilers, code blocks, quotes, mentions) and enlarged emojis. */
export function renderChatText(text: string, openUrl: (url: string) => void, opts?: ChatRenderOpts): ReactNode[] {
  const out: ReactNode[] = [];
  let last = 0;
  let k = 0;
  for (const m of text.matchAll(CODEBLOCK_RE)) {
    const idx = m.index ?? 0;
    if (idx > last) {
      const before = text.slice(last, idx).replace(/\r?\n$/, "");
      if (before) out.push(...renderBlocks(before, openUrl, `b${k++}`, opts));
    }
    const lang = (m[1] ?? "").trim();
    const code = (m[2] ?? "").replace(/\r?\n$/, "");
    out.push(<CodeBlock key={`cb${k++}`} lang={lang} code={code} onCopy={opts?.onCopy} />);
    last = idx + m[0].length;
    if (text[last] === "\r") last++;
    if (text[last] === "\n") last++;
  }
  if (last < text.length) out.push(...renderBlocks(text.slice(last), openUrl, `b${k++}`, opts));
  return out;
}

/** Turn a KeyboardEvent into the accelerator string the Rust side registers. */
export function acceleratorFromEvent(e: KeyboardEvent): string | null {
  if (["ControlLeft", "ControlRight", "ShiftLeft", "ShiftRight", "AltLeft", "AltRight", "MetaLeft", "MetaRight"].includes(e.code)) {
    return null;
  }
  const mods: string[] = [];
  if (e.ctrlKey) mods.push("Control");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");
  if (e.metaKey) mods.push("Super");
  return [...mods, e.code].join("+");
}

export function prettyAccelerator(acc: string): string {
  if (!acc) return "Not set";
  return acc
    .split("+")
    .map((p) => p.replace(/^Key/, "").replace(/^Digit/, "").replace("Control", "Ctrl"))
    .join(" + ");
}

// ------------------------------------------------------------- status

export function statusOf(away: string | null): StatusId {
  if (away === null) return "online";
  return away.trim().toLowerCase() === "busy" ? "busy" : "away";
}

export function awayMessageFor(status: StatusId, text: string): string | null {
  if (status === "online") return null;
  if (status === "busy") return "Busy";
  return text.trim() || "Away";
}

// ------------------------------------------------------------- avatars

/** Crop to a centred square and shrink, so stored pictures stay small. */
export function fileToAvatar(file: File, size = 96): Promise<string> {
  return new Promise((resolve, reject) => {
    const url = URL.createObjectURL(file);
    const img = new Image();
    img.onload = () => {
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = size;
      const g = canvas.getContext("2d");
      if (!g) { URL.revokeObjectURL(url); reject(new Error("Canvas unavailable")); return; }
      const side = Math.min(img.width, img.height);
      g.drawImage(img, (img.width - side) / 2, (img.height - side) / 2, side, side, 0, 0, size, size);
      URL.revokeObjectURL(url);
      resolve(canvas.toDataURL("image/jpeg", 0.85));
    };
    img.onerror = () => { URL.revokeObjectURL(url); reject(new Error("That file is not an image")); };
    img.src = url;
  });
}

// ------------------------------------------------------- chat helpers

export function expandShortcodes(text: string): string {
  return text.replace(/:([a-z0-9_+-]+):/gi, (m, code: string) => EMOJI_SHORTCODES[code.toLowerCase()] ?? m);
}

const IMAGE_RE = /\.(png|jpe?g|gif|webp|avif)(?:[?#]\S*)?$/i;

export interface LinkInfo { url: string; host: string; image: boolean }

/** Links found in a message, for previews. Only http(s). */
export function extractLinks(text: string): LinkInfo[] {
  const found = new Map<string, LinkInfo>();
  for (const m of text.matchAll(/\[url(?:=([^\]]+))?\]([\s\S]*?)\[\/url\]|(https?:\/\/[^\s<>[\]]+)/gi)) {
    const url = (m[1] ?? m[2] ?? m[3] ?? "").trim();
    if (!/^https?:\/\//i.test(url) || found.has(url)) continue;
    try {
      found.set(url, { url, host: new URL(url).hostname.replace(/^www\./, ""), image: IMAGE_RE.test(new URL(url).pathname + new URL(url).search) });
    } catch { /* not a valid URL */ }
  }
  return [...found.values()].slice(0, 3);
}

// -------------------------------------------------------- channel icons

import type { LucideIcon } from "lucide-react";
import { Gamepad2, Hash, Headphones, Home, MessageCircle, Moon, Music, Shield, Swords, Users, Video, Wrench } from "lucide-react";

const ICON_RULES: Array<[RegExp, LucideIcon]> = [
  [/afk|away|sleep|idle|zzz/i, Moon],
  [/music|radio|dj|listen|tunes|jukebox/i, Music],
  [/game|gaming|play|lfg|raid|squad|match/i, Gamepad2],
  [/team|clan|guild|party|group/i, Users],
  [/war|fight|pvp|battle|arena/i, Swords],
  [/movie|stream|watch|video|cinema|film/i, Video],
  [/admin|mod|staff|private|secret/i, Shield],
  [/support|help|tech|dev|build|work/i, Wrench],
  [/chill|lounge|hang|talk|chat|general/i, MessageCircle],
  [/lobby|home|main|welcome|hub/i, Home],
  [/voice|call|mic|podcast/i, Headphones],
];

export function iconFor(name: string): LucideIcon {
  for (const [re, icon] of ICON_RULES) if (re.test(name)) return icon;
  return Hash;
}

/** Shrink a wallpaper so it fits comfortably in local storage. */
export function fileToWallpaper(file: File, maxWidth = 1600): Promise<string> {
  return new Promise((resolve, reject) => {
    const url = URL.createObjectURL(file);
    const img = new Image();
    img.onload = () => {
      const scale = Math.min(1, maxWidth / img.width);
      const canvas = document.createElement("canvas");
      canvas.width = Math.round(img.width * scale);
      canvas.height = Math.round(img.height * scale);
      const g = canvas.getContext("2d");
      if (!g) { URL.revokeObjectURL(url); reject(new Error("Canvas unavailable")); return; }
      g.drawImage(img, 0, 0, canvas.width, canvas.height);
      URL.revokeObjectURL(url);
      resolve(canvas.toDataURL("image/jpeg", 0.78));
    };
    img.onerror = () => { URL.revokeObjectURL(url); reject(new Error("That file is not an image")); };
    img.src = url;
  });
}
