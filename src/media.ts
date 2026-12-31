// Chat attachments and voice messages: how they are written into a chat message and read back.
//
// The message text is a single link, so people on other TeamSpeak clients see "📎 name (size)" and nothing
// breaks. Quorum recognises the link and shows the file instead:
//   [url=qmedia://<id>/<kind>/<size>/<durationMs>/<name>]📎 name (size)[/url]

import type { MediaKind, PreparedMedia } from "./types";

export interface MediaRef {
  mid: string;
  kind: MediaKind;
  size: number;
  durMs: number;
  name: string;
}

/** A file larger than this is refused before anything is read (the backend enforces the same limit). */
export const MAX_FILE_BYTES = 512 * 1024 * 1024;

const TOKEN = /^\[url=qmedia:\/\/([0-9a-f]{24})\/(image|video|audio|voice|file)\/(\d+)\/(\d+)\/([^\]/]*)\][\s\S]*\[\/url\]$/i;

export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(bytes < 10 * 1024 ? 1 : 0)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(bytes < 10 * 1024 * 1024 ? 1 : 0)} MB`;
  return `${(bytes / 1024 / 1024 / 1024).toFixed(1)} GB`;
}

export function formatDuration(ms: number): string {
  const total = Math.max(0, Math.round(ms / 1000));
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, "0")}`;
}

/** Keep the encoded name short enough for a chat message, keeping the extension. */
function shortName(name: string): string {
  let n = name.replace(/[\u0000-\u001f]/g, "").trim() || "file";
  if (encodeURIComponent(n).length <= 300) return n;
  const dot = n.lastIndexOf(".");
  const ext = dot > 0 && n.length - dot <= 8 ? n.slice(dot) : "";
  let stem = ext ? n.slice(0, dot) : n;
  while (stem.length > 1 && encodeURIComponent(stem + ext).length > 300) stem = stem.slice(0, -1);
  return stem + ext;
}

export function makeMediaText(p: PreparedMedia): string {
  const name = shortName(p.name);
  const label = p.kind === "voice"
    ? `🎤 Voice message (${formatDuration(p.durMs)})`
    : `📎 ${name.replace(/[[\]]/g, "")} (${formatSize(p.size)})`;
  return `[url=qmedia://${p.mid}/${p.kind}/${p.size}/${Math.round(p.durMs)}/${encodeURIComponent(name)}]${label}[/url]`;
}

/** The attachment a chat message is made of, if it is one. */
export function parseMediaText(text: string): MediaRef | null {
  const m = TOKEN.exec(text.trim());
  if (!m) return null;
  let name = "file";
  try { name = decodeURIComponent(m[5]) || "file"; } catch { /* keep the default */ }
  return { mid: m[1].toLowerCase(), kind: m[2].toLowerCase() as MediaKind, size: Number(m[3]), durMs: Number(m[4]), name };
}

/** Should this be fetched without the person asking? Small pictures and voice messages only. */
export function wantsAutoFetch(ref: MediaRef): boolean {
  switch (ref.kind) {
    case "image": return ref.size <= 20 * 1024 * 1024;
    case "voice": return ref.size <= 8 * 1024 * 1024;
    case "audio": return ref.size <= 8 * 1024 * 1024;
    default: return false;
  }
}
